//! Personal history through the same API used by the application.
use nerveboard_core::{MAX_SNAPSHOT_BYTES, MAX_UPDATE_BYTES};
use nerveboard_sync::{
    Error,
    blocks::{Bias, Block, Editor, Kind, Note, Selection, merge_snapshot},
};
use uuid::Uuid;
use y_octo::DocOptions;

fn peers(text: &str) -> Result<(Editor, Editor), Error> {
    let mut doc = DocOptions::from_identity(1, String::new()).build();
    doc.apply_update_from_binary_v1(Note::new()?.snapshot()?)?;
    doc.get_or_create_text("p")?.insert(0, text)?;
    let bytes = doc.encode_update_v1()?;
    Ok((
        Editor::new(Note::from_snapshot(&bytes)?, 2)?,
        Editor::new(Note::from_snapshot(&bytes)?, 3)?,
    ))
}

fn range(a: &Editor, from: u64, to: u64) -> Result<Selection, Error> {
    Ok(Selection {
        anchor: a.note().anchor("p", from, Bias::Before)?,
        head: a.note().anchor("p", to, Bias::Before)?,
    })
}

fn assert_range(a: &Editor, from: u64, to: u64) -> Result<(), Error> {
    let selection = a.selection().unwrap();
    assert_eq!(
        a.note().resolve_selection(selection)?,
        Some((("p".into(), from), ("p".into(), to)))
    );
    Ok(())
}

fn deliver(a: &Editor, b: &mut Editor, packet: Vec<u8>) -> Result<(), Error> {
    b.apply(&packet)?;
    b.apply(&packet)?;
    assert_eq!(a.note().blocks()?, b.note().blocks()?);
    Ok(())
}

#[test]
fn undo_first_input_preserves_peer_and_reopening_resets_history() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 2)?;
    let mut b = Editor::new(Note::new()?, 3)?;
    assert!(!a.can_undo() && !a.can_redo());
    b.apply(&a.insert("p", 0, "А")?)?;
    assert!(!b.can_undo());
    a.apply(&b.insert("p", 1, "Б")?)?;
    let packet = a.undo()?.unwrap();
    deliver(&a, &mut b, packet)?;
    assert_eq!(a.note().block("p")?.unwrap().text, "Б");
    assert!(!a.can_undo() && a.can_redo());
    let mut fresh = Editor::new(Note::from_snapshot(&a.note().snapshot()?)?, 4)?;
    assert!(fresh.undo()?.is_none() && fresh.redo()?.is_none());
    assert!(fresh.selection().is_none());
    a.apply(&b.insert("p", 1, "!")?)?;
    let packet = a.redo()?.unwrap();
    deliver(&a, &mut b, packet)?;
    assert_eq!(a.note().block("p")?.unwrap().text, "АБ!");
    a.undo()?;
    a.insert("p", 0, "x")?;
    assert!(!a.can_redo());
    Ok(())
}

#[test]
fn selection_and_peer_input_survive_repeated_undo_redo() -> Result<(), Error> {
    let (mut a, mut b) = peers("abcd")?;
    let selected = range(&a, 3, 1)?;
    let (_, update) = a.replace_selection(&selected, "Я🚲")?.unwrap();
    a.apply(&b.insert("p", 2, "!")?)?;
    b.apply(&update)?;
    for _ in 0..3 {
        assert_range(&a, 4, 4)?;
        let undo = a.undo()?.unwrap();
        deliver(&a, &mut b, undo)?;
        assert_eq!(a.note().block("p")?.unwrap().text, "ab!cd");
        assert_range(&a, 4, 1)?;
        let redo = a.redo()?.unwrap();
        deliver(&a, &mut b, redo)?;
        assert_eq!(a.note().block("p")?.unwrap().text, "aЯ🚲!d");
    }
    Ok(())
}

#[test]
fn changing_kind_and_its_history_preserve_concurrent_text_and_task() -> Result<(), Error> {
    for (kind, number) in [
        (Kind::Heading2, None),
        (Kind::BulletedItem, None),
        (Kind::NumberedItem, Some(1)),
    ] {
        let (mut a, mut b) = peers("А")?;
        let task = Uuid::from_u128(42);
        let change = a.set_kind("p", kind)?.unwrap();
        a.apply(&b.insert("p", 1, "🚲")?)?;
        a.apply(&b.insert_task("p", 3, task)?)?;
        let mut expected = b.note().block("p")?.unwrap();
        assert_eq!(expected.text, "А🚲\u{fffc}");
        assert_eq!(expected.tasks, [(3, task)]);
        deliver(&a, &mut b, change)?;
        expected.kind = kind;
        expected.number = number;
        assert_eq!(a.note().block("p")?.unwrap(), expected);

        let undo = a.undo()?.unwrap();
        deliver(&a, &mut b, undo)?;
        expected.kind = Kind::Paragraph;
        expected.number = None;
        assert_eq!(a.note().block("p")?.unwrap(), expected);
        assert!(!a.can_undo());
        let redo = a.redo()?.unwrap();
        deliver(&a, &mut b, redo)?;
        expected.kind = kind;
        expected.number = number;
        assert_eq!(a.note().block("p")?.unwrap(), expected);
        assert!(!a.can_redo());
    }
    Ok(())
}

#[test]
fn numbering_counts_only_visible_heads_after_split_join_and_deletion() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 1)?;
    a.set_kind("p", Kind::NumberedItem)?;
    let (middle, _) = a.split("p", 0)?;
    let (last, _) = a.split(&middle, 0)?;
    let list = [("p", Some(1)), (middle.as_str(), Some(2)), (&last, Some(3))];
    assert_numbers(a.note(), &list)?;
    a.undo()?;
    assert_numbers(a.note(), &list[..2])?;
    a.redo()?;
    assert_numbers(a.note(), &list)?;

    let pair = [("p", Some(1)), (last.as_str(), Some(2))];
    a.join_previous(&middle)?;
    assert_numbers(a.note(), &pair)?;
    assert!(a.note().block(&middle)?.is_none());
    a.undo()?;
    assert_numbers(a.note(), &list)?;
    a.set_kind(&middle, Kind::Heading)?;
    let separated = [("p", Some(1)), (middle.as_str(), None), (&last, Some(1))];
    assert_numbers(a.note(), &separated)?;
    a.delete(&[&middle])?;
    assert_numbers(a.note(), &pair)?;
    assert!(a.note().block(&middle)?.is_none());
    a.undo()?;
    assert_numbers(a.note(), &separated)?;
    a.redo()?;
    assert_numbers(a.note(), &pair)?;
    a.delete(&["p"])?;
    assert_numbers(a.note(), &[(&last, Some(1))])
}

fn assert_numbers(note: &Note, expected: &[(&str, Option<usize>)]) -> Result<(), Error> {
    let blocks = note.blocks()?;
    assert_eq!(blocks.len(), expected.len());
    for (block, &(id, number)) in blocks.iter().zip(expected) {
        assert_eq!((block.id.as_str(), block.number), (id, number));
        assert_eq!(note.block(id)?.as_ref(), Some(block));
    }
    Ok(())
}

#[test]
fn numbering_converges_after_concurrent_move_and_kind_change() -> Result<(), Error> {
    let mut seed = Editor::new(Note::new()?, 1)?;
    let (middle, _) = seed.split("p", 0)?;
    let (last, _) = seed.split(&middle, 0)?;
    seed.set_kind("p", Kind::NumberedItem)?;
    seed.set_kind(&last, Kind::NumberedItem)?;
    let snapshot = seed.note().snapshot()?;
    let mut a = Editor::new(Note::from_snapshot(&snapshot)?, 2)?;
    let mut b = Editor::new(Note::from_snapshot(&snapshot)?, 3)?;
    let movement = a.move_before(&last, Some(&middle))?;
    let change = b.set_kind(&middle, Kind::NumberedItem)?.unwrap();
    let original_order = [("p", Some(1)), (middle.as_str(), Some(2)), (&last, Some(3))];
    let moved = [("p", Some(1)), (last.as_str(), Some(2)), (&middle, Some(3))];
    assert_numbers(
        a.note(),
        &[("p", Some(1)), (&last, Some(2)), (&middle, None)],
    )?;
    assert_numbers(b.note(), &original_order)?;
    a.apply(&change)?;
    a.apply(&change)?;
    deliver(&a, &mut b, movement)?;
    assert_numbers(a.note(), &moved)?;
    let undo = a.undo()?.unwrap();
    deliver(&a, &mut b, undo)?;
    assert_numbers(a.note(), &original_order)?;
    assert!(!a.can_undo());
    let redo = a.redo()?.unwrap();
    deliver(&a, &mut b, redo)?;
    assert_numbers(a.note(), &moved)
}

#[test]
fn structural_and_style_steps_keep_the_marker_and_foreign_text() -> Result<(), Error> {
    let (mut a, mut b) = peers("abcd")?;
    a.set_selection(Some(range(&a, 1, 3)?))?;
    b.apply(&a.set_kind("p", Kind::Checkbox(true))?.unwrap())?;
    let (right, split) = a.split("p", 2)?;
    b.apply(&split)?;
    b.apply(&a.move_before(&right, Some("p"))?)?;
    b.apply(&a.join_previous("p")?)?;
    b.apply(&a.set_bold(&right, 1..3, true)?.unwrap())?;
    b.apply(&a.insert_task(&right, 1, Uuid::from_u128(42))?)?;
    a.apply(&b.insert(&right, 1, "!")?)?;
    b.apply(&a.delete(&[&right])?)?;
    let (fresh, packet) = a.type_after_deletion("X")?;
    b.apply(&packet)?;
    a.apply(&b.insert(&fresh, 1, "Y")?)?;
    let expected = b.note().blocks()?;
    for _ in 0..2 {
        for _ in 0..8 {
            let packet = a.undo()?.unwrap();
            deliver(&a, &mut b, packet)?;
        }
        assert!(!a.can_undo());
        let blocks = a.note().blocks()?;
        assert_eq!(blocks[0].text, "abc!d");
        assert_eq!(blocks[0].kind, Kind::Paragraph);
        assert_eq!(blocks[1].text, "Y");
        assert_range(&a, 1, 3)?;
        for _ in 0..8 {
            let packet = a.redo()?.unwrap();
            deliver(&a, &mut b, packet)?;
        }
        assert_eq!(a.note().blocks()?, expected);
    }
    Ok(())
}

#[test]
fn rejected_undo_preserves_both_stacks_and_selection() -> Result<(), Error> {
    let (mut a, mut b) = peers(&"a".repeat(MAX_UPDATE_BYTES))?;
    let selected = range(&a, 0, MAX_UPDATE_BYTES as u64)?;
    b.apply(&a.replace_selection(&selected, "")?.unwrap().1)?;
    b.apply(&a.insert("p", 0, "x")?)?;
    b.apply(&a.undo()?.unwrap())?;
    a.apply(&b.insert("p", 0, "!")?)?;
    let before = a.note().snapshot()?;
    let cursor = a.selection().cloned();
    for _ in 0..2 {
        assert!(matches!(a.undo(), Err(Error::UpdateTooLarge { .. })));
        assert!(a.can_undo() && a.can_redo());
        assert_eq!(a.note().snapshot()?, before);
        assert_eq!(a.selection(), cursor.as_ref());
    }
    let redo = a.redo()?.unwrap();
    deliver(&a, &mut b, redo)?;
    assert!(a.note().block("p")?.unwrap().text.contains('!'));
    Ok(())
}

#[test]
fn full_note_can_retry_undo_after_remote_deletion() -> Result<(), Error> {
    let (mut a, mut b) = peers(&"a".repeat(MAX_SNAPSHOT_BYTES - 256))?;
    let selected = range(&a, 0, 512)?;
    b.apply(&a.replace_selection(&selected, "")?.unwrap().1)?;
    a.apply(&b.insert("p", 0, &"b".repeat(400))?)?;
    let before = a.note().snapshot()?;
    assert!(matches!(a.undo(), Err(Error::SnapshotTooLarge { .. })));
    assert_eq!(before, a.note().snapshot()?);
    assert!(a.can_undo() && !a.can_redo());
    let remove = range(&b, 0, 400)?;
    a.apply(&b.replace_selection(&remove, "")?.unwrap().1)?;
    let packet = a.undo()?.unwrap();
    deliver(&a, &mut b, packet)?;
    assert_range(&a, 0, 512)?;
    let packet = a.redo()?.unwrap();
    deliver(&a, &mut b, packet)?;
    assert_range(&a, 0, 0)
}

#[test]
fn oversized_redo_can_be_refused_repeatedly() -> Result<(), Error> {
    let (mut a, mut b) = peers("a")?;
    let mut probe = DocOptions::from_identity(2, String::new()).build();
    probe.apply_update_from_binary_v1(a.note().snapshot()?)?;
    probe
        .get_or_create_text("p")?
        .insert(0, "x".repeat(MAX_UPDATE_BYTES))?;
    let size = probe
        .encode_state_as_update_v1(&a.note().state_vector())?
        .len();
    let packet = a.insert("p", 0, &"x".repeat(2 * MAX_UPDATE_BYTES - size))?;
    assert_eq!(packet.len(), MAX_UPDATE_BYTES);
    b.apply(&packet)?;
    b.apply(&a.undo()?.unwrap())?;
    let before = a.note().snapshot()?;
    for _ in 0..2 {
        assert!(matches!(a.redo(), Err(Error::UpdateTooLarge { .. })));
        assert!(a.can_redo() && !a.can_undo());
        assert_range(&a, 0, 0)?;
        assert_eq!(a.note().snapshot()?, before);
    }
    b.apply(&a.insert("p", 0, "!")?)?;
    assert!(!a.can_redo());
    assert_eq!(a.note().blocks()?, b.note().blocks()?);
    Ok(())
}

#[test]
fn split_and_cross_block_selection_survive_a_refused_command() -> Result<(), Error> {
    let (mut a, mut b) = peers("abcd")?;
    let (right, split) = a.split("p", 2)?;
    b.apply(&split)?;
    let selected = Selection {
        anchor: a.note().anchor(&right, 1, Bias::Before)?,
        head: a.note().anchor("p", 1, Bias::After)?,
    };
    let (_, packet) = a.replace_selection(&selected, "Я")?.unwrap();
    b.apply(&packet)?;
    b.apply(&a.undo()?.unwrap())?;
    let before = a.note().snapshot()?;
    assert!(matches!(
        a.insert("p", 0, &"x".repeat(MAX_UPDATE_BYTES)),
        Err(Error::UpdateTooLarge { .. })
    ));
    assert_eq!(before, a.note().snapshot()?);
    assert!(a.can_undo() && a.can_redo());
    assert_eq!(
        a.note().resolve_selection(a.selection().unwrap())?,
        Some(((right.clone(), 1), ("p".into(), 1)))
    );
    b.apply(&a.undo()?.unwrap())?;
    assert_range(&a, 2, 2)?;
    b.apply(&a.redo()?.unwrap())?;
    assert_eq!(a.note().block_ids()?, ["p", &right]);
    b.apply(&a.redo()?.unwrap())?;
    assert_eq!(a.note().blocks()?, b.note().blocks()?);
    assert_eq!(b.note().block("p")?.unwrap().text, "aЯd");
    assert_range(&a, 2, 2)
}

#[test]
fn live_selection_keeps_its_bias_across_remote_undo_and_redo() -> Result<(), Error> {
    let (mut a, mut b) = peers("ab")?;
    a.apply(&b.insert("p", 1, "🚲Я")?)?;
    a.set_selection(Some(Selection {
        anchor: a.note().anchor("p", 3, Bias::Before)?,
        head: a.note().anchor("p", 3, Bias::After)?,
    }))?;
    a.apply(&b.undo()?.unwrap())?;
    assert_range(&a, 1, 1)?;
    a.apply(&b.redo()?.unwrap())?;
    assert_range(&a, 1, 4)?;
    assert!(!a.can_undo() && !a.can_redo());
    Ok(())
}

#[test]
fn reconnect_snapshot_over_packet_limit_preserves_history_and_rejects_local_id_collision()
-> Result<(), Error> {
    let (mut a, mut b) = peers(&"a".repeat(MAX_UPDATE_BYTES))?;
    b.apply(&a.insert("p", 0, "мой")?)?;
    b.insert("p", 3, "чужой")?;
    let snapshot = b.note().snapshot()?;
    assert!(snapshot.len() > MAX_UPDATE_BYTES);
    assert!(matches!(
        a.apply(&snapshot),
        Err(Error::UpdateTooLarge { .. })
    ));
    let full = Note::from_snapshot(&snapshot)?;
    a.merge(&full)?;
    a.merge(&full)?;
    assert!(a.can_undo() && !a.can_redo());
    b.apply(&a.undo()?.unwrap())?;
    assert!(a.note().block("p")?.unwrap().text.starts_with("чужой"));
    assert_eq!(a.note().blocks()?, b.note().blocks()?);

    let mut impostor = Editor::new(Note::new()?, 2)?;
    impostor.insert("p", 0, "x".repeat(64).as_str())?;
    let before = a.note().snapshot()?;
    assert!(matches!(
        a.merge(impostor.note()),
        Err(Error::InvalidUpdate)
    ));
    assert_eq!(a.note().snapshot()?, before);
    assert!(a.can_redo());
    Ok(())
}

#[test]
fn enter_replaces_reverse_cross_block_selection_in_one_step_preserving_peer() -> Result<(), Error> {
    let (mut seed, _) = peers("аб🚲вг")?;
    let (middle, _) = seed.split("p", 2)?;
    let (last, _) = seed.split(&middle, 2)?;
    let snapshot = seed.note().snapshot()?;
    let mut a = Editor::new(Note::from_snapshot(&snapshot)?, 4)?;
    let mut b = Editor::new(Note::from_snapshot(&snapshot)?, 5)?;
    let selection = Selection {
        anchor: a.note().anchor(&last, 1, Bias::Before)?,
        head: a.note().anchor("p", 1, Bias::Before)?,
    };
    let (right, packet) = a.split_selection(&selection)?;
    // This edit is concurrent with Enter, not a reconstruction of its text.
    a.apply(&b.insert(&last, 2, "!")?)?;
    b.apply(&packet)?;
    assert_eq!(
        a.note()
            .blocks()?
            .iter()
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>(),
        ["а", "г!"]
    );
    assert_eq!(
        a.note().resolve_selection(a.selection().unwrap())?,
        Some(((right.clone(), 0), (right.clone(), 0)))
    );
    deliver(&a, &mut b, a.note().snapshot()?)?;
    let packet = a.undo()?.unwrap();
    deliver(&a, &mut b, packet)?;
    assert!(!a.can_undo() && a.can_redo());
    assert_eq!(
        a.note().resolve_selection(a.selection().unwrap())?,
        Some(((last.clone(), 1), ("p".into(), 1)))
    );
    assert_eq!(
        a.note()
            .blocks()?
            .iter()
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>(),
        ["аб", "🚲", "вг!"]
    );
    let packet = a.redo()?.unwrap();
    deliver(&a, &mut b, packet)?;
    assert_eq!(
        a.note().resolve_selection(a.selection().unwrap())?,
        Some(((right.clone(), 0), (right, 0)))
    );
    Ok(())
}

#[test]
fn refused_enter_keeps_snapshot_direction_and_both_history_stacks() -> Result<(), Error> {
    let (mut a, mut b) = peers("я🚲в")?;
    b.apply(&a.insert("p", 0, "x")?)?;
    b.apply(&a.insert("p", 0, "y")?)?;
    b.apply(&a.undo()?.unwrap())?;
    let selected = range(&a, 5, 2)?;
    a.set_selection(Some(selected.clone()))?;
    a.apply(&b.insert("p", 0, "!")?)?;
    let before = a.note().snapshot()?;
    let selection = a.selection().cloned();
    assert!(matches!(
        a.split_selection(&selected),
        Err(Error::StaleSelection)
    ));
    assert_eq!(a.note().snapshot()?, before);
    assert_eq!(a.selection(), selection.as_ref());
    assert!(a.can_undo() && a.can_redo());
    Ok(())
}

#[test]
fn enter_across_reordered_fragments_keeps_ids_tasks_and_one_history_step() -> Result<(), Error> {
    let (mut seed, _) = peers("аб🚲вг")?;
    let (right, _) = seed.split("p", 2)?;
    seed.move_before(&right, Some("p"))?;
    seed.insert_task("p", 1, Uuid::from_u128(42))?;
    let snapshot = seed.note().snapshot()?;
    let mut a = Editor::new(Note::from_snapshot(&snapshot)?, 7)?;
    let selected = Selection {
        anchor: a.note().anchor("p", 1, Bias::Before)?,
        head: a.note().anchor(&right, 2, Bias::Before)?,
    };
    let before = a.note().blocks()?;
    let (new_right, _) = a.split_selection(&selected)?;
    let blocks = a.note().blocks()?;
    assert_eq!(
        blocks.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
        [&right, &new_right]
    );
    assert_eq!(
        blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(),
        ["🚲", "\u{fffc}б"]
    );
    assert_eq!(blocks[1].tasks, [(0, Uuid::from_u128(42))]);
    a.undo()?;
    assert_eq!(a.note().blocks()?, before);
    assert!(!a.can_undo() && a.can_redo());
    assert_eq!(
        a.note().resolve_selection(a.selection().unwrap())?,
        Some((("p".into(), 1), (right, 2)))
    );
    a.redo()?;
    assert_eq!(a.note().blocks()?, blocks);
    Ok(())
}

#[test]
fn join_places_caret_at_unicode_seam_and_history_restores_selection() -> Result<(), Error> {
    let (mut a, _) = peers("я🚲ёж")?;
    let (right, _) = a.split("p", 3)?;
    let before = Selection::caret(a.note().anchor(&right, 0, Bias::Before)?);
    a.set_selection(Some(before))?;
    a.join_previous(&right)?;
    assert_range(&a, 3, 3)?;
    a.undo()?;
    assert_eq!(
        a.note().resolve_selection(a.selection().unwrap())?,
        Some(((right.clone(), 0), (right, 0)))
    );
    a.redo()?;
    assert_range(&a, 3, 3)
}

fn assert_caret(editor: &Editor, id: &str, at: u64) -> Result<(), Error> {
    let caret = (id.to_owned(), at);
    assert_eq!(
        editor
            .note()
            .resolve_selection(editor.selection().unwrap())?,
        Some((caret.clone(), caret))
    );
    Ok(())
}

// Start with a fresh history. The original packet alone must reproduce the
// entire change on the server, including any replacement and new block kind.
fn assert_step(
    editor: &mut Editor,
    seed: &Note,
    selection: &Selection,
    packet: &[u8],
    caret: (&str, u64),
) -> Result<(), Error> {
    let after = editor.note().blocks()?;
    let server = merge_snapshot(&seed.snapshot()?, packet)?;
    assert_eq!(merge_snapshot(&server, packet)?, server);
    assert_eq!(Note::from_snapshot(&server)?.blocks()?, after);
    assert_caret(editor, caret.0, caret.1)?;

    let server = merge_snapshot(&server, &editor.undo()?.unwrap())?;
    assert!(!editor.can_undo() && editor.can_redo());
    assert_eq!(editor.note().blocks()?, seed.blocks()?);
    assert_eq!(Note::from_snapshot(&server)?.blocks()?, seed.blocks()?);
    assert_eq!(
        editor
            .note()
            .resolve_selection(editor.selection().unwrap())?,
        seed.resolve_selection(selection)?
    );
    let server = merge_snapshot(&server, &editor.redo()?.unwrap())?;
    assert!(editor.can_undo() && !editor.can_redo());
    assert_eq!(editor.note().blocks()?, after);
    assert_eq!(Note::from_snapshot(&server)?.blocks()?, after);
    assert_caret(editor, caret.0, caret.1)
}

#[test]
fn enter_preserves_left_and_continues_only_list_items() -> Result<(), Error> {
    use Kind::*;
    let task = Uuid::from_u128(42);
    for (kind, next) in [
        (Paragraph, Paragraph),
        (Heading, Paragraph),
        (Heading2, Paragraph),
        (BulletedItem, BulletedItem),
        (NumberedItem, NumberedItem),
        (Checkbox(false), Checkbox(false)),
        (Checkbox(true), Checkbox(false)),
    ] {
        let mut seed = Editor::new(Note::new()?, 1)?;
        seed.insert("p", 0, "🚲")?;
        seed.insert_task("p", 2, task)?;
        seed.set_kind("p", kind)?;
        for (at, prefix, suffix) in [
            (0, "", "🚲\u{fffc}"),
            (2, "🚲", "\u{fffc}"),
            (3, "🚲\u{fffc}", ""),
        ] {
            let mut a = Editor::new(Note::from_snapshot(&seed.note().snapshot()?)?, 2)?;
            let caret = range(&a, at, at)?;
            let packet = a.enter(&caret)?;
            let [left, right]: [Block; 2] = a.note().blocks()?.try_into().unwrap();
            assert_eq!(left.id, "p");
            assert_ne!(right.id, left.id);
            assert_eq!((left.kind, left.text.as_str()), (kind, prefix));
            assert_eq!((right.kind, right.text.as_str()), (next, suffix));
            if at == 3 {
                assert_eq!(left.tasks, [(2, task)]);
                assert!(right.tasks.is_empty());
            } else {
                assert!(left.tasks.is_empty());
                assert_eq!(right.tasks, [(2 - at, task)]);
            }
            assert_step(&mut a, seed.note(), &caret, &packet, (&right.id, 0))?;
        }
    }
    Ok(())
}

#[test]
fn empty_item_enter_exits_in_place_but_explicit_split_still_splits() -> Result<(), Error> {
    use Kind::*;
    for kind in [BulletedItem, NumberedItem, Checkbox(false), Checkbox(true)] {
        let mut seed = Editor::new(Note::new()?, 1)?;
        seed.set_kind("p", kind)?;
        let mut a = Editor::new(Note::from_snapshot(&seed.note().snapshot()?)?, 2)?;
        let caret = range(&a, 0, 0)?;
        let packet = a.enter(&caret)?;
        assert_eq!(a.note().blocks()?, Note::new()?.blocks()?);
        assert_step(&mut a, seed.note(), &caret, &packet, ("p", 0))?;
        let (right, _) = seed.split("p", 0)?;
        assert_eq!(seed.note().block_ids()?, ["p", &right]);
        assert_eq!(seed.note().block("p")?.unwrap().kind, kind);
    }
    Ok(())
}

#[test]
fn enter_counts_a_task_in_a_joined_tail_and_keeps_concurrent_typing() -> Result<(), Error> {
    let mut seed = Editor::new(Note::new()?, 1)?;
    let (tail, _) = seed.split("p", 0)?;
    seed.set_kind("p", Kind::Checkbox(true))?;
    seed.set_kind(&tail, Kind::Heading)?;
    let task = Uuid::from_u128(42);
    seed.insert_task(&tail, 0, task)?;
    seed.join_previous(&tail)?;
    let snapshot = seed.note().snapshot()?;
    let mut a = Editor::new(Note::from_snapshot(&snapshot)?, 2)?;
    let mut b = Editor::new(Note::from_snapshot(&snapshot)?, 3)?;
    let packet = a.enter(&range(&a, 0, 0)?)?;
    a.apply(&b.insert("p", 1, "!")?)?;
    deliver(&a, &mut b, packet)?;
    let split = a.note().blocks()?;
    assert_eq!(split.len(), 2);
    assert_eq!(split[0].kind, Kind::Checkbox(true));
    assert_eq!(split[1].kind, Kind::Checkbox(false));
    assert_eq!(split[1].text, "\u{fffc}!");
    assert_eq!(split[1].tasks, [(0, task)]);
    let undo = a.undo()?.unwrap();
    deliver(&a, &mut b, undo)?;
    assert_eq!(a.note().block_ids()?, ["p"]);
    assert_eq!(a.note().block("p")?.unwrap().text, "\u{fffc}!");
    assert_caret(&a, "p", 0)?;
    let redo = a.redo()?.unwrap();
    deliver(&a, &mut b, redo)?;
    assert_eq!(a.note().blocks()?, split);
    assert_caret(&a, &split[1].id, 0)
}

#[test]
fn enter_replaces_a_range_from_an_empty_item_using_display_order() -> Result<(), Error> {
    let mut seed = Editor::new(Note::new()?, 1)?;
    let (last, _) = seed.split("p", 0)?;
    seed.set_kind("p", Kind::NumberedItem)?;
    seed.set_kind(&last, Kind::Heading2)?;
    seed.insert(&last, 0, "🚲")?;
    seed.insert_task(&last, 0, Uuid::from_u128(1))?;
    let task = Uuid::from_u128(2);
    seed.insert_task(&last, 3, task)?;
    for reverse in [false, true] {
        let mut a = Editor::new(Note::from_snapshot(&seed.note().snapshot()?)?, 2)?;
        let mut selected = Selection {
            anchor: a.note().anchor("p", 0, Bias::Before)?,
            head: a.note().anchor(&last, 3, Bias::Before)?,
        };
        if reverse {
            std::mem::swap(&mut selected.anchor, &mut selected.head);
        }
        let packet = a.enter(&selected)?;
        let [left, right]: [Block; 2] = a.note().blocks()?.try_into().unwrap();
        assert_eq!(left, seed.note().block("p")?.unwrap());
        assert_ne!(right.id, last);
        assert_eq!(right.kind, Kind::NumberedItem);
        assert_eq!(right.text, "\u{fffc}");
        assert_eq!(right.tasks, [(0, task)]);
        assert_step(&mut a, seed.note(), &selected, &packet, (&right.id, 0))?;
    }
    Ok(())
}

#[test]
fn backspace_resets_even_the_first_block_and_stops_at_first_paragraph() -> Result<(), Error> {
    use Kind::*;
    for kind in [
        Heading,
        Heading2,
        BulletedItem,
        NumberedItem,
        Checkbox(false),
        Checkbox(true),
    ] {
        let mut seed = Editor::new(Note::new()?, 1)?;
        seed.insert_task("p", 0, Uuid::from_u128(42))?;
        seed.set_kind("p", kind)?;
        let mut a = Editor::new(Note::from_snapshot(&seed.note().snapshot()?)?, 2)?;
        let caret = range(&a, 0, 0)?;
        let packet = a.backspace_at_start(&caret)?.unwrap();
        let mut expected = seed.note().block("p")?.unwrap();
        expected.kind = Paragraph;
        expected.number = None;
        assert_eq!(a.note().blocks()?, [expected]);
        assert_step(&mut a, seed.note(), &caret, &packet, ("p", 0))?;
        let before = a.note().snapshot()?;
        assert!(a.backspace_at_start(&range(&a, 0, 0)?)?.is_none());
        assert_eq!(a.note().snapshot()?, before);
        a.undo()?;
        assert_eq!(a.note().blocks()?, seed.note().blocks()?);
    }
    Ok(())
}

#[test]
fn backspace_then_join_preserves_peer_text_task_and_checked_predecessor() -> Result<(), Error> {
    let mut seed = Editor::new(Note::new()?, 1)?;
    seed.insert("p", 0, "🚲я")?;
    let (right, _) = seed.split("p", 2)?;
    seed.set_kind("p", Kind::Checkbox(true))?;
    seed.set_kind(&right, Kind::Heading2)?;
    let snapshot = seed.note().snapshot()?;
    let mut a = Editor::new(Note::from_snapshot(&snapshot)?, 2)?;
    let mut b = Editor::new(Note::from_snapshot(&snapshot)?, 3)?;
    let caret = Selection::caret(a.note().anchor(&right, 0, Bias::Before)?);
    let reset = a.backspace_at_start(&caret)?.unwrap();
    a.apply(&b.insert(&right, 1, "!")?)?;
    deliver(&a, &mut b, reset)?;
    assert_eq!(a.note().block(&right)?.unwrap().kind, Kind::Paragraph);
    assert_caret(&a, &right, 0)?;

    let caret = a.selection().unwrap().clone();
    let join = a.backspace_at_start(&caret)?.unwrap();
    let task = Uuid::from_u128(42);
    a.apply(&b.insert_task(&right, 1, task)?)?;
    deliver(&a, &mut b, join)?;
    let joined = a.note().blocks()?;
    assert_eq!(a.note().block_ids()?, ["p"]);
    assert_eq!(joined[0].kind, Kind::Checkbox(true));
    assert_eq!(joined[0].text, "🚲я\u{fffc}!");
    assert_eq!(joined[0].tasks, [(3, task)]);
    assert_caret(&a, "p", 2)?;
    for kind in [Kind::Paragraph, Kind::Heading2] {
        let undo = a.undo()?.unwrap();
        deliver(&a, &mut b, undo)?;
        let block = a.note().block(&right)?.unwrap();
        assert_eq!(block.kind, kind);
        assert_eq!(block.text, "я\u{fffc}!");
        assert_eq!(block.tasks, [(1, task)]);
        assert_caret(&a, &right, 0)?;
    }
    assert!(!a.can_undo());
    for (id, at) in [(right.as_str(), 0), ("p", 2)] {
        let redo = a.redo()?.unwrap();
        deliver(&a, &mut b, redo)?;
        assert_caret(&a, id, at)?;
    }
    assert_eq!(a.note().blocks()?, joined);
    Ok(())
}

#[test]
fn structural_refusals_preserve_selection_revision_and_both_stacks() -> Result<(), Error> {
    let (mut a, mut b) = peers("🚲")?;
    b.apply(&a.set_kind("p", Kind::BulletedItem)?.unwrap())?;
    b.apply(&a.insert("p", 2, "я")?)?;
    b.apply(&a.undo()?.unwrap())?;
    let stale = range(&a, 0, 0)?;
    a.apply(&b.insert("p", 2, "!")?)?;
    let selected = range(&a, 2, 0)?;
    a.set_selection(Some(selected.clone()))?;
    let before = a.note().snapshot()?;
    assert!(matches!(a.enter(&stale), Err(Error::StaleSelection)));
    assert!(matches!(
        a.backspace_at_start(&stale),
        Err(Error::StaleSelection)
    ));
    for invalid in [&selected, &range(&a, 2, 2)?] {
        assert!(matches!(
            a.backspace_at_start(invalid),
            Err(Error::InvalidUpdate)
        ));
    }
    assert_eq!(a.note().snapshot()?, before);
    assert_eq!(a.selection(), Some(&selected));
    a.check_selection(&selected)?;
    assert!(a.can_undo() && a.can_redo());
    let redo = a.redo()?.unwrap();
    deliver(&a, &mut b, redo)?;
    assert!(a.note().block("p")?.unwrap().text.contains('я'));
    Ok(())
}

#[test]
fn full_snapshot_refuses_the_whole_list_edit_including_the_split_marker() -> Result<(), Error> {
    let make = |len| -> Result<_, Error> {
        let (mut a, _) = peers(&"a".repeat(len))?;
        a.set_kind("p", Kind::NumberedItem)?;
        Ok(a)
    };
    let probe = MAX_SNAPSHOT_BYTES - 1024;
    let mut a = make(probe + MAX_SNAPSHOT_BYTES - make(probe)?.note().snapshot()?.len())?;
    let before = a.note().snapshot()?;
    assert_eq!(before.len(), MAX_SNAPSHOT_BYTES);
    let selected = range(&a, 2, 1)?;
    a.set_selection(Some(selected.clone()))?;
    assert!(matches!(
        a.enter(&selected),
        Err(Error::SnapshotTooLarge { .. })
    ));
    assert!(matches!(
        a.backspace_at_start(&range(&a, 0, 0)?),
        Err(Error::SnapshotTooLarge { .. })
    ));
    assert_eq!(a.note().snapshot()?, before);
    assert_eq!(a.selection(), Some(&selected));
    a.check_selection(&selected)?;
    a.undo()?.unwrap();
    assert_eq!(a.note().block("p")?.unwrap().kind, Kind::Paragraph);
    assert!(!a.can_undo());
    Ok(())
}
