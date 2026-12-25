//! Offline fixture for scripts/native-recovery.py. See docs/testing.md (B6.6a).
use std::io::{self, Write};

use anyhow::{Result, ensure};
use nerveboard_core::{ClientMessage, MAX_UPDATE_BYTES};
use nerveboard_sync::blocks::{Editor, Note, merge_snapshot};
use serde_json::json;
use uuid::Uuid;

const BLOCK: &str = "p";

struct Fixture {
    seed_pushes: Vec<ClientMessage>,
    snapshot: Vec<u8>,
    text: String,
}

fn fixture() -> Result<Fixture> {
    // Literal newlines bound the length of each shaped line without making
    // cmd-a/backspace join blocks. ASCII also makes UTF-16 offsets unambiguous.
    let line = "a".repeat(1023) + "\n";
    let mut text = line.repeat((MAX_UPDATE_BYTES + 1).div_ceil(line.len()));
    text.truncate(MAX_UPDATE_BYTES + 1);
    let (left, right) = text.split_at(MAX_UPDATE_BYTES / 2);

    let mut author = Editor::new(Note::new()?, 1)?;
    let mut snapshot = Vec::new();
    let mut seed_pushes = Vec::new();
    for (index, (offset, chunk)) in [(0, left), (left.len() as u64, right)]
        .into_iter()
        .enumerate()
    {
        let update = author.insert(BLOCK, offset, chunk)?;
        ensure!(update.len() <= MAX_UPDATE_BYTES);
        snapshot = merge_snapshot(&snapshot, &update)?;
        let push = ClientMessage::Push {
            change_id: Uuid::from_u128(index as u128 + 1),
            update,
        };
        // Server WebSocket limit includes the decimal-byte array and envelope.
        ensure!(serde_json::to_vec(&push)?.len() <= 4 * MAX_UPDATE_BYTES + 1024);
        seed_pushes.push(push);
    }
    Ok(Fixture {
        seed_pushes,
        snapshot,
        text,
    })
}

fn main() -> Result<()> {
    let Fixture {
        seed_pushes,
        snapshot,
        text,
    } = fixture()?;
    let artifact = json!({
        "format": "native-oversized-undo-v1",
        "seed_pushes": seed_pushes,
        "snapshot": snapshot,
        "blocks": [{"id": BLOCK, "text": text}],
    });
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &artifact)?;
    writeln!(out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nerveboard_sync::{
        Error,
        blocks::{Bias, Kind, Selection},
    };

    fn publish(server: &mut Vec<u8>, peer: &mut Editor, update: Vec<u8>) -> Result<()> {
        *server = merge_snapshot(server, &update)?;
        peer.apply(&update)?;
        Ok(())
    }

    fn assert_view(note: &Note, text: &str) -> Result<()> {
        assert_eq!(note.block_ids()?, [BLOCK]);
        let block = note.block(BLOCK)?.unwrap();
        assert_eq!(block.kind, Kind::Paragraph);
        assert_eq!(block.text, text);
        assert!(block.tasks.is_empty());
        Ok(())
    }

    fn assert_refused(
        editor: &mut Editor,
        peer: &Editor,
        server: &[u8],
        has_redo: bool,
    ) -> Result<()> {
        let before = editor.note().snapshot()?;
        let peer_before = peer.note().snapshot()?;
        let server_before = server.to_vec();
        let revision = editor.note().revision();
        let selection = editor.selection().unwrap().clone();
        let points = editor.note().resolve_selection(&selection)?.unwrap();
        assert_eq!(points.0, points.1);
        for _ in 0..2 {
            assert!(matches!(
                editor.undo(),
                Err(Error::UpdateTooLarge {
                    max_bytes: MAX_UPDATE_BYTES
                })
            ));
            assert_eq!(editor.note().snapshot()?, before);
            assert_eq!(peer.note().snapshot()?, peer_before);
            assert_eq!(server, server_before);
            assert_eq!(editor.note().revision(), revision);
            assert_eq!(editor.selection(), Some(&selection));
            assert_eq!(
                editor.note().resolve_selection(&selection)?,
                Some(points.clone())
            );
            assert!(editor.can_undo());
            assert_eq!(editor.can_redo(), has_redo);
        }
        Ok(())
    }

    fn replay(with_redo: bool) -> Result<()> {
        let Fixture {
            seed_pushes,
            snapshot,
            text,
        } = fixture()?;
        let mut server = Vec::new();
        for push in seed_pushes {
            let ClientMessage::Push { update, .. } = push;
            server = merge_snapshot(&server, &update)?;
        }
        assert_eq!(server, snapshot);
        assert_eq!(text.len(), MAX_UPDATE_BYTES + 1);

        let mut a = Editor::new(Note::from_snapshot(&server)?, 2)?;
        let mut b = Editor::new(Note::from_snapshot(&server)?, 3)?;
        for editor in [&a, &b] {
            assert_view(editor.note(), &text)?;
            assert!(!editor.can_undo() && !editor.can_redo());
        }

        let all = Selection {
            anchor: a.note().anchor(BLOCK, 0, Bias::Before)?,
            head: a.note().anchor(BLOCK, text.len() as u64, Bias::Before)?,
        };
        a.set_selection(Some(all.clone()))?;
        publish(
            &mut server,
            &mut b,
            a.replace_selection(&all, "")?.unwrap().1,
        )?;
        for note in [a.note(), b.note(), &Note::from_snapshot(&server)?] {
            assert_view(note, "")?;
        }

        if with_redo {
            // Give A work on both stacks while leaving the same visible text.
            publish(&mut server, &mut b, a.insert(BLOCK, 0, "?")?)?;
            publish(&mut server, &mut b, a.undo()?.unwrap())?;
            assert_view(b.note(), "")?;
        }
        let end = Selection::caret(b.note().anchor(BLOCK, 0, Bias::Before)?);
        publish(
            &mut server,
            &mut a,
            b.replace_selection(&end, "!")?.unwrap().1,
        )?;
        for note in [a.note(), b.note(), &Note::from_snapshot(&server)?] {
            assert_view(note, "!")?;
        }
        assert_refused(&mut a, &b, &server, with_redo)?;
        if with_redo {
            publish(&mut server, &mut b, a.redo()?.unwrap())?;
            let text = &a.note().block(BLOCK)?.unwrap().text;
            assert!(matches!(text.as_str(), "!?" | "?!"));
            assert_view(b.note(), text)?;
            publish(&mut server, &mut b, a.undo()?.unwrap())?;
            assert_view(a.note(), "!")?;
            assert_refused(&mut a, &b, &server, true)?;
        }
        Ok(())
    }

    #[test]
    fn native_sequence_refuses_over_the_binary_update_limit() -> Result<()> {
        replay(false)
    }

    #[test]
    fn refused_undo_preserves_a_nonempty_redo_branch() -> Result<()> {
        replay(true)
    }
}
