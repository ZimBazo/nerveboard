//! Single-sample sync smoke test, without transport, storage or UI.
use nerveboard_sync::{
    Error,
    blocks::{Block, Editor, Kind, Note, format},
};
use std::time::Instant;
use y_octo::{Any, DocOptions};

const ROWS: usize = 1000;
const GROUP: usize = 32;

// The independent-source workload from docs/editor-stress.md. Build the
// fixture directly so setup doesn't run thousands of history trials.
fn fixture() -> Result<Vec<u8>, Error> {
    let mut doc = DocOptions::from_identity(1, String::new()).build();
    doc.apply_update_from_binary_v1(Note::new()?.snapshot()?)?;
    let mut roots = doc.get_or_create_array("roots")?;
    let mut ids = vec!["p".to_owned()];
    for i in 0..ROWS - 1 {
        let id = format::id(1, i as u64);
        roots.push(Any::from(id.as_str()))?;
        ids.push(id);
    }
    for id in &ids {
        doc.get_or_create_text(id)?.insert(0, "я".repeat(128))?;
    }
    let format_row = |id: &str, round: usize, kind: Kind| -> Result<(), Error> {
        if round == 1 {
            doc.get_or_create_array(format!("{}{id}", format::KIND))?
                .push(Any::from(kind.encode()))?;
        }
        let text = doc.get_or_create_text(id)?;
        let span = format::encode_bold(32..96, round % 2 == 1, |i, assoc| {
            text.relative_position(i, assoc)
        })?;
        doc.get_or_create_array(format!("{}{id}", format::BOLD))?
            .push(Any::Array(vec![span]))?;
        Ok(())
    };
    format_row(&ids[ROWS - 1], 1, Kind::Heading)?;
    for round in 1..=10 {
        for id in &ids[..ROWS - 1] {
            format_row(id, round, Kind::Checkbox(false))?;
        }
    }
    Ok(doc.encode_update_v1()?)
}

fn measure(
    label: &str,
    editor: &mut Editor,
    command: impl FnOnce(&mut Editor) -> Result<Vec<u8>, Error>,
) -> Result<Vec<Block>, Error> {
    let start = Instant::now();
    let packet = command(editor)?;
    let elapsed = start.elapsed();
    let start = Instant::now();
    let blocks = editor.note().blocks()?;
    let projection = start.elapsed();
    println!(
        "{label}: command_us={} blocks_us={} packet_bytes={} snapshot_bytes={}",
        elapsed.as_micros(),
        projection.as_micros(),
        packet.len(),
        editor.note().snapshot()?.len(),
    );
    Ok(blocks)
}

#[test]
#[ignore = "single-sample sync timing, run alone with --nocapture"]
fn paste_move_and_personal_history_on_formatted_note() -> Result<(), Error> {
    let snapshot = fixture()?;
    println!(
        "rows={ROWS} group={GROUP} snapshot_bytes={}",
        snapshot.len()
    );
    let mut editor = Editor::new(Note::from_snapshot(&snapshot)?, 2)?;
    let original = editor.note().blocks()?;
    assert_eq!(original.len(), ROWS);
    assert_eq!(original[ROWS - 1].kind, Kind::Heading);
    assert_eq!(original[ROWS - 1].bold, vec![32..96]);
    let source = &original[ROWS - GROUP..];
    let pasted = measure("paste", &mut editor, |e| e.paste_before(source, Some("p")))?;
    assert_eq!(pasted[GROUP..], original);
    for (copy, row) in pasted[..GROUP].iter().zip(source) {
        assert_ne!(copy.id, row.id);
        assert_eq!(copy.text, row.text);
        assert_eq!(copy.kind, row.kind);
        assert_eq!(copy.bold, row.bold);
    }
    let ids: Vec<_> = pasted[..GROUP].iter().map(|b| b.id.as_str()).collect();
    let moved = measure("move", &mut editor, |e| {
        Ok(e.move_blocks_before(&ids, None)?.unwrap())
    })?;
    assert_eq!(moved[..ROWS], original);
    assert_eq!(moved[ROWS..], pasted[..GROUP]);
    for (label, expected) in [("undo move", &pasted), ("undo paste", &original)] {
        let actual = measure(label, &mut editor, |e| Ok(e.undo()?.unwrap()))?;
        assert_eq!(&actual, expected);
    }
    assert!(!editor.can_undo());
    for (label, expected) in [("redo paste", &pasted), ("redo move", &moved)] {
        let actual = measure(label, &mut editor, |e| Ok(e.redo()?.unwrap()))?;
        assert_eq!(&actual, expected);
    }
    assert!(!editor.can_redo());
    Ok(())
}
