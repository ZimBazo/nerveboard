//! Offline input for the eight-account and deployment checks.
use std::io::{self, Write};

use anyhow::{Result, bail, ensure};
use nerveboard_core::ClientMessage;
use nerveboard_sync::blocks::{Editor, Note, merge_snapshot};
use serde_json::{Value, json};
use uuid::Uuid;

struct Page {
    pushes: Vec<ClientMessage>,
    snapshot: Vec<u8>,
}

impl Page {
    fn new(first_id: u128, updates: Vec<Vec<u8>>) -> Result<Self> {
        // The server starts with empty storage, but readers see Note::new().
        let mut snapshot = Vec::new();
        let mut pushes = Vec::new();
        for (index, update) in updates.into_iter().enumerate() {
            snapshot = merge_snapshot(&snapshot, &update)?;
            pushes.push(ClientMessage::Push {
                change_id: Uuid::from_u128(first_id + index as u128),
                update,
            });
        }
        Ok(Self { pushes, snapshot })
    }

    fn json(&self) -> Value {
        json!({"pushes": self.pushes, "snapshot": self.snapshot})
    }
}

fn team() -> Result<Page> {
    let mut updates = Vec::new();
    for turn in 0..10 {
        for member in 0..8 {
            // Each insert must also work as the first arrival on an empty page.
            let mut editor = Editor::new(Note::new()?, updates.len() as u64 + 1)?;
            updates.push(editor.insert("p", 0, &format!("[{member}:{turn}]"))?);
        }
    }
    Page::new(1, updates)
}

fn deployment(task: Uuid) -> Result<(Page, Page)> {
    let mut pilot = Editor::new(Note::new()?, 1)?;
    let pilot = Page::new(
        81,
        vec![
            pilot.insert("p", 0, "Pilot ")?,
            pilot.insert_task("p", 6, task)?,
        ],
    )?;
    let mut restored = Editor::new(Note::new()?, 1)?;
    let restored = Page::new(83, vec![restored.insert("p", 0, "Restored")?])?;
    Ok((pilot, restored))
}

fn main() -> Result<()> {
    let mut fixture = json!({"format": "block-pushes-v1", "initial": Note::new()?.snapshot()?});
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [mode] if mode == "team" => fixture["team"] = team()?.json(),
        [mode, id] if mode == "deployment" => {
            let task = Uuid::parse_str(id)?;
            ensure!(task.to_string() == *id && !task.is_nil(), "Invalid task ID");
            let (pilot, restored) = deployment(task)?;
            fixture["task_id"] = json!(task);
            fixture["pilot"] = pilot.json();
            fixture["restored"] = restored.json();
        }
        _ => bail!("Expected team or deployment <task UUID>"),
    }
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &fixture)?;
    writeln!(out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nerveboard_sync::blocks::{Block, Kind};
    use std::collections::HashSet;

    fn paragraph(snapshot: &[u8]) -> Result<Block> {
        let note = Note::from_snapshot(snapshot)?;
        assert_eq!(note.block_ids()?, ["p"]);
        let block = note.block("p")?.unwrap();
        assert_eq!(block.kind, Kind::Paragraph);
        Ok(block)
    }

    #[test]
    fn team_inserts_are_independent_and_converge_after_replay() -> Result<()> {
        let initial = Note::new()?.snapshot()?;
        assert_eq!(paragraph(&initial)?.text, "");
        let page = team()?;
        assert_eq!(page.pushes.len(), 80);
        let mut ids = HashSet::new();
        let mut reversed = initial.clone();
        let merged = paragraph(&page.snapshot)?;
        assert!(merged.tasks.is_empty());
        assert_eq!(merged.text.len(), 80 * "[0:0]".len());
        for (index, push) in page.pushes.iter().enumerate().rev() {
            let ClientMessage::Push { change_id, update } = push;
            assert!(ids.insert(change_id));
            let label = format!("[{}:{}]", index % 8, index / 8);
            let first = merge_snapshot(&[], update)?;
            assert_eq!(first, merge_snapshot(&initial, update)?);
            assert_eq!(paragraph(&first)?.text, label);
            assert_eq!(merged.text.matches(&label).count(), 1);
            reversed = merge_snapshot(&reversed, update)?;
            assert_eq!(merge_snapshot(&reversed, update)?, reversed);
        }
        assert_eq!(reversed, page.snapshot);
        Ok(())
    }

    #[test]
    fn deployment_embeds_the_given_task_and_restores_a_separate_page() -> Result<()> {
        let task = Uuid::now_v7();
        let (pilot, restored) = deployment(task)?;
        let [
            ClientMessage::Push { update: text, .. },
            ClientMessage::Push { update: link, .. },
        ] = pilot.pushes.as_slice()
        else {
            panic!("Expected text followed by a task link");
        };
        assert!(merge_snapshot(&[], link).is_err());
        let first = merge_snapshot(&[], text)?;
        assert_eq!(paragraph(&first)?.text, "Pilot ");
        assert_eq!(merge_snapshot(&first, link)?, pilot.snapshot);
        let block = paragraph(&pilot.snapshot)?;
        assert_eq!(block.text, "Pilot \u{fffc}");
        assert_eq!(block.tasks, [(6, task)]);
        assert_eq!(restored.pushes.len(), 1);
        let block = paragraph(&restored.snapshot)?;
        assert_eq!(block.text, "Restored");
        assert!(block.tasks.is_empty());
        Ok(())
    }

    #[test]
    fn malformed_updates_and_nil_task_are_rejected() -> Result<()> {
        assert!(deployment(Uuid::nil()).is_err());
        let mut editor = Editor::new(Note::new()?, 1)?;
        let mut update = editor.insert("p", 0, "Restored")?;
        update.truncate(update.len() / 2);
        assert!(Page::new(1, vec![update]).is_err());
        Ok(())
    }
}
