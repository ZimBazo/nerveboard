//! Public v1 API, independent of the prototype editor and its undo stacks.
use nerveboard_core::{MAX_SNAPSHOT_BYTES, MAX_UPDATE_BYTES};
use nerveboard_sync::{
    Error,
    blocks::{Bias, Block, Editor, Kind, Note, Selection, merge_snapshot},
};
use uuid::Uuid;
use y_octo::{Doc, DocOptions};

const NOTE: &[u8] = include_bytes!("blocks/fixtures/note-v1.bin");
const INSERT: &[u8] = include_bytes!("blocks/fixtures/insert-v1.bin");

fn writer(client: u64, snapshot: &[u8]) -> Doc {
    let mut doc = DocOptions::from_identity(client, String::new()).build();
    doc.apply_update_from_binary_v1(snapshot).unwrap();
    doc
}

#[test]
fn golden_block_in_display_order() -> Result<(), Error> {
    let mut note = Note::from_snapshot(NOTE)?;
    assert_eq!(note.block_ids()?, ["7.4"]);
    let mut expected = note.block("7.4")?.unwrap();
    assert_eq!(expected.id, "7.4");
    assert_eq!(expected.kind, Kind::Heading);
    assert_eq!(expected.text, "🚲Я\u{fffc}");
    assert_eq!(expected.tasks, [(3, Uuid::from_u128(42))]);
    assert_eq!(expected.bold, vec![0..2]);
    assert_eq!(note.blocks()?.as_slice(), std::slice::from_ref(&expected));
    assert!(note.block("p")?.is_none()); // joined into 7.4
    assert!(note.block("7.6")?.is_none()); // deleted
    assert!(note.block("unknown")?.is_none());
    assert_eq!(note.snapshot()?, NOTE);

    expected.text.insert(0, '!');
    expected.tasks[0].0 += 1;
    expected.bold[0] = 0..3;
    for _ in 0..2 {
        note.apply(INSERT)?;
        assert_eq!(note.block("7.4")?.as_ref(), Some(&expected));
    }
    assert!(note.apply(&[0xff]).is_err());
    assert_eq!(note.blocks()?, [expected]);
    Ok(())
}

#[test]
fn common_root_and_golden_packets() -> Result<(), Error> {
    let mut note = Note::new()?;
    let empty = note.snapshot()?;
    assert_eq!(note.block_ids()?, ["p"]);
    let first = note.block("p")?.unwrap();
    assert_eq!(first.kind, Kind::Paragraph);
    assert!(first.text.is_empty() && first.tasks.is_empty() && first.bold.is_empty());
    assert_eq!(empty, Note::new()?.snapshot()?);
    assert_eq!(note.state_vector().get(&0), 1);
    assert_eq!(Note::from_snapshot(&empty)?.snapshot()?, empty);

    let golden = Note::from_snapshot(NOTE)?;
    assert_eq!(golden.snapshot()?, NOTE);
    note.merge(&golden)?;
    assert_eq!(note.blocks()?, golden.blocks()?);
    assert_eq!(note.snapshot()?, NOTE);
    let expected = merge_snapshot(NOTE, INSERT)?;
    assert_ne!(expected, NOTE);
    for _ in 0..2 {
        note.apply(INSERT)?;
        assert_eq!(note.snapshot()?, expected);
    }
    assert_eq!(merge_snapshot(&expected, INSERT)?, expected);
    assert_eq!(Note::from_snapshot(&expected)?.snapshot()?, expected);
    Ok(())
}

#[test]
fn golden_kind_changes_round_trip_through_server_merge() -> Result<(), Error> {
    let golden = include_bytes!("blocks/fixtures/kinds-v1.bin");
    let mut author = Editor::new(Note::new()?, 7)?;
    let mut server = Vec::new();
    for kind in [
        Kind::Heading,
        Kind::Heading2,
        Kind::Checkbox(false),
        Kind::Checkbox(true),
        Kind::Paragraph,
        Kind::BulletedItem,
        Kind::NumberedItem,
    ] {
        let packet = author.set_kind("p", kind)?.unwrap();
        assert!(author.set_kind("p", kind)?.is_none());
        server = merge_snapshot(&server, &packet)?;
        assert_eq!(merge_snapshot(&server, &packet)?, server);
        let reopened = Editor::new(Note::from_snapshot(&server)?, 8)?;
        assert_eq!(reopened.note().block("p")?.unwrap().kind, kind);
        assert_eq!(reopened.note().blocks()?, author.note().blocks()?);
    }
    assert_eq!(author.note().snapshot()?, golden.as_slice());
    assert_eq!(server, golden.as_slice());
    Ok(())
}

#[test]
fn every_other_kind_interrupts_numbering_without_changing_content() -> Result<(), Error> {
    use Kind::*;
    let mut author = Editor::new(Note::new()?, 1)?;
    author.set_kind("p", NumberedItem)?;
    let (middle, _) = author.split("p", 0)?;
    let (last, _) = author.split(&middle, 0)?;
    let task = Uuid::from_u128(42);
    author.insert(&last, 0, "🚲Я")?;
    author.insert_task(&last, 2, task)?;
    author.set_bold(&last, 3..4, true)?;
    assert_eq!(author.note().block(&last)?.unwrap().number, Some(3));
    for kind in [
        Paragraph,
        Heading,
        Heading2,
        BulletedItem,
        Checkbox(false),
        Checkbox(true),
    ] {
        author.set_kind(&middle, kind)?;
        let snapshot = author.note().snapshot()?;
        let reopened = Editor::new(Note::from_snapshot(&snapshot)?, 2)?;
        let note = reopened.note();
        let item = note.block(&last)?.unwrap();
        assert_eq!(item.text, "🚲\u{fffc}Я");
        assert_eq!(item.tasks, [(2, task)]);
        assert_eq!(item.bold, vec![3..4]);
        let at = note.anchor(&last, 3, Bias::Before)?;
        assert_eq!(note.resolve(&at)?, Some((last.clone(), 3)));
        let blocks = note.blocks()?;
        assert_eq!(blocks[2], item);
        assert_eq!(
            blocks.iter().map(|b| b.number).collect::<Vec<_>>(),
            [Some(1), None, Some(1)]
        );
        assert_eq!(note.snapshot()?, snapshot);
        assert!(!reopened.can_undo() && !reopened.can_redo());
    }
    Ok(())
}

#[test]
fn invalid_kind_is_rejected_even_before_a_valid_record() -> Result<(), Error> {
    let mut editor = Editor::new(Note::new()?, 2)?;
    let before = editor.note().snapshot()?;
    for bad in [
        "heading1".into(),
        "heading3".into(),
        "numbered:1".into(),
        y_octo::Any::Null,
    ] {
        let doc = writer(3, &before);
        let mut kinds = doc.get_or_create_array("kind/p")?;
        kinds.push(bad)?;
        kinds.push(y_octo::Any::from("heading2"))?;
        let packet = doc.encode_state_as_update_v1(&editor.note().state_vector())?;
        assert!(matches!(
            Note::from_snapshot(&doc.encode_update_v1()?),
            Err(Error::InvalidNote)
        ));
        assert!(matches!(
            merge_snapshot(&before, &packet),
            Err(Error::InvalidNote)
        ));
        assert!(matches!(editor.apply(&packet), Err(Error::InvalidNote)));
        assert_eq!(editor.note().snapshot()?, before);
    }
    Ok(())
}

#[test]
fn invalid_input_never_replaces_the_last_good_state() -> Result<(), Error> {
    // Immutable Yjs V1: client 126, root Y.Text "default" containing "x".
    // Valid codec, intentionally not the block schema. No legacy constructor.
    let wrong_schema = b"\x01\x01\x7e\x00\x04\x01\x07default\x01x\x00";
    assert_eq!(Doc::try_from_binary_v1(wrong_schema)?.keys(), ["default"]);
    let mut note = Note::from_snapshot(NOTE)?;
    let mut trailing = INSERT.to_vec();
    trailing.push(1);
    for bad in [
        &[][..],
        &[0xff],
        &INSERT[..INSERT.len() - 1],
        &trailing,
        wrong_schema,
    ] {
        assert!(Note::from_snapshot(bad).is_err());
        assert!(note.apply(bad).is_err());
        assert_eq!(note.snapshot()?, NOTE);
        assert!(merge_snapshot(NOTE, bad).is_err());
    }
    note.apply(INSERT)?;
    Ok(())
}

#[test]
fn incomplete_packet_can_be_retried_after_its_dependency() -> Result<(), Error> {
    let mut note = Note::new()?;
    let initial = note.snapshot()?;
    assert!(matches!(note.apply(INSERT), Err(Error::Incomplete)));
    assert_eq!(note.snapshot()?, initial);
    assert!(matches!(
        merge_snapshot(&[], INSERT),
        Err(Error::Incomplete)
    ));
    let delta = writer(9, NOTE).encode_state_as_update_v1(&note.state_vector())?;
    assert_eq!(merge_snapshot(&[], &delta)?, NOTE);
    note.apply(&delta)?;
    note.apply(INSERT)?;
    assert_eq!(note.snapshot()?, merge_snapshot(NOTE, INSERT)?);
    Ok(())
}

#[test]
fn concurrent_snapshots_converge_in_both_orders() -> Result<(), Error> {
    let mut left = Note::from_snapshot(NOTE)?;
    left.apply(INSERT)?;
    let other = writer(9, NOTE);
    other.get_or_create_text("p")?.insert(0, "Ж")?;
    let mut right = Note::from_snapshot(&other.encode_update_v1()?)?;
    let first = Note::from_snapshot(&left.snapshot()?)?;
    left.merge(&right)?;
    right.merge(&first)?;
    assert_eq!(left.snapshot()?, right.snapshot()?);
    let merged = writer(10, &left.snapshot()?);
    let text = merged.get_or_create_text("p")?.to_string();
    assert!(text.contains('!') && text.contains('Ж'));
    Ok(())
}

#[test]
fn snapshot_and_packet_have_independent_inclusive_limits() -> Result<(), Error> {
    let empty = Note::new()?.snapshot()?;
    let make = |n| {
        let doc = writer(2, &empty);
        doc.get_or_create_text("p")
            .unwrap()
            .insert(0, "a".repeat(n))
            .unwrap();
        doc.encode_update_v1().unwrap()
    };
    let overhead = make(MAX_SNAPSHOT_BYTES).len() - MAX_SNAPSHOT_BYTES;
    let full = make(MAX_SNAPSHOT_BYTES - overhead);
    assert_eq!(full.len(), MAX_SNAPSHOT_BYTES);
    let mut note = Note::new()?;
    assert!(matches!(
        note.apply(&full),
        Err(Error::UpdateTooLarge { .. })
    ));
    note.merge(&Note::from_snapshot(&full)?)?;
    assert_eq!(note.snapshot()?, full);
    let over = make(MAX_SNAPSHOT_BYTES - overhead + 1);
    assert!(matches!(
        Note::from_snapshot(&over),
        Err(Error::SnapshotTooLarge { .. })
    ));
    let mut more = Note::from_snapshot(&empty)?;
    let change = writer(3, &empty);
    change.get_or_create_text("p")?.insert(0, "!")?;
    let packet = change.encode_state_as_update_v1(&more.state_vector())?;
    more.apply(&packet)?;
    assert!(matches!(
        note.merge(&more),
        Err(Error::SnapshotTooLarge { .. })
    ));
    assert!(matches!(
        note.apply(&packet),
        Err(Error::SnapshotTooLarge { .. })
    ));
    assert_eq!(note.snapshot()?, full);
    assert!(matches!(
        merge_snapshot(&empty, &vec![0; MAX_UPDATE_BYTES + 1]),
        Err(Error::UpdateTooLarge { .. })
    ));
    Ok(())
}

#[test]
fn split_and_typing_at_the_cut_converge() -> Result<(), Error> {
    for client in [1, 3] {
        let mut a = Editor::new(Note::new()?, 2)?;
        let mut b = Editor::new(Note::new()?, client)?;
        b.apply(&a.insert("p", 0, "🚲Я")?)?;
        let (right, split) = a.split("p", 2)?;
        assert_eq!(right, "2.3");
        let typed = b.insert("p", 2, "!")?;
        for _ in 0..2 {
            a.apply(&typed)?;
            b.apply(&split)?;
        }
        assert_eq!(a.note().blocks()?, b.note().blocks()?);
        assert_eq!(a.note().block_ids()?, ["p", "2.3"]);
        let blocks = a.note().blocks()?;
        assert_eq!(blocks[0].text.clone() + &blocks[1].text, "🚲!Я");
        let later = b.insert(&right, 0, "x")?;
        a.apply(&later)?;
        let reopened = Note::from_snapshot(&a.note().snapshot()?)?;
        assert_eq!(reopened.blocks()?, b.note().blocks()?);
        assert!(reopened.block(&right)?.unwrap().text.starts_with('x'));
        assert!(Editor::new(reopened, 2).is_err());
    }
    Ok(())
}

#[test]
fn concurrent_splits_keep_both_addresses() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 5)?;
    let mut b = Editor::new(Note::new()?, 6)?;
    b.apply(&a.insert("p", 0, "ab")?)?;
    let (left, first) = a.split("p", 1)?;
    let (right, second) = b.split("p", 1)?;
    a.apply(&second)?;
    b.apply(&first)?;
    let x = a.insert(&left, 0, "x")?;
    let y = b.insert(&right, 0, "y")?;
    a.apply(&y)?;
    b.apply(&x)?;
    assert_eq!(a.note().blocks()?, b.note().blocks()?);
    assert_eq!(a.note().block_ids()?, ["p", "5.2", "6.0"]);
    assert_eq!(a.note().block(&left)?.unwrap().text, "x");
    assert_eq!(a.note().block(&right)?.unwrap().text, "yb");
    Ok(())
}

#[test]
fn rejected_edits_leave_the_next_id_available() -> Result<(), Error> {
    assert!(Editor::new(Note::new()?, 0).is_err());
    let mut a = Editor::new(Note::new()?, 8)?;
    let mut collision = Editor::new(Note::new()?, 8)?;
    assert!(a.apply(&collision.insert("p", 0, "x")?).is_err());
    let echo = a.insert("p", 0, "🚲")?;
    a.apply(&echo)?;
    let before = a.note().snapshot()?;
    for (id, at) in [("p", 1), ("p", 3), ("missing", 0)] {
        assert!(a.insert(id, at, "!").is_err());
        assert!(a.split(id, at).is_err());
    }
    assert!(matches!(
        a.insert("p", 0, &"a".repeat(MAX_UPDATE_BYTES)),
        Err(Error::UpdateTooLarge { .. })
    ));
    assert_eq!(a.note().snapshot()?, before);
    let (right, packet) = a.split("p", 2)?;
    assert_eq!(right, "8.2");
    assert_eq!(merge_snapshot(&before, &packet)?, a.note().snapshot()?);
    Ok(())
}

#[test]
fn edit_joined_heading_on_golden_snapshot() -> Result<(), Error> {
    let mut a = Editor::new(Note::from_snapshot(NOTE)?, 42)?;
    let mut peer = Note::from_snapshot(NOTE)?;
    peer.apply(&a.insert("7.4", 2, "!")?)?;
    let (right, packet) = a.split("7.4", 3)?;
    peer.apply(&packet)?;
    assert_eq!(peer.blocks()?, a.note().blocks()?);
    let heading = peer.block("7.4")?.unwrap();
    assert_eq!(heading.kind, Kind::Heading);
    assert_eq!(heading.text, "🚲!");
    let paragraph = peer.block(&right)?.unwrap();
    assert_eq!(paragraph.kind, Kind::Paragraph);
    assert_eq!(paragraph.text, "Я\u{fffc}");
    assert_eq!(paragraph.tasks, [(1, Uuid::from_u128(42))]);
    Ok(())
}

#[test]
fn local_packet_limit_includes_encoding_overhead() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 4)?;
    let before = a.note().snapshot()?;
    let probe = writer(4, &before);
    probe
        .get_or_create_text("p")?
        .insert(0, "a".repeat(MAX_UPDATE_BYTES))?;
    let size = probe
        .encode_state_as_update_v1(&a.note().state_vector())?
        .len();
    let n = 2 * MAX_UPDATE_BYTES - size;
    assert!(matches!(
        a.insert("p", 0, &"a".repeat(n + 1)),
        Err(Error::UpdateTooLarge { .. })
    ));
    assert_eq!(a.note().snapshot()?, before);
    let packet = a.insert("p", 0, &"a".repeat(n))?;
    assert_eq!(packet.len(), MAX_UPDATE_BYTES);
    assert_eq!(merge_snapshot(&before, &packet)?, a.note().snapshot()?);
    Ok(())
}

#[test]
fn split_checks_the_whole_snapshot_before_publishing() -> Result<(), Error> {
    let seed = Note::new()?.snapshot()?;
    let make = |n| -> Result<_, Error> {
        let doc = writer(2, &seed);
        doc.get_or_create_text("p")?.insert(0, "a".repeat(n))?;
        Editor::new(Note::from_snapshot(&doc.encode_update_v1()?)?, 3)
    };
    let probe_len = MAX_SNAPSHOT_BYTES - 1024;
    let mut probe = make(probe_len)?;
    probe.split("p", 1)?;
    let n = probe_len + MAX_SNAPSHOT_BYTES - probe.note().snapshot()?.len();
    let mut exact = make(n)?;
    let before = exact.note().snapshot()?;
    let (_, packet) = exact.split("p", 1)?;
    let full = exact.note().snapshot()?;
    assert_eq!(full.len(), MAX_SNAPSHOT_BYTES);
    assert_eq!(merge_snapshot(&before, &packet)?, full);
    assert!(matches!(
        exact.insert("p", 0, "!"),
        Err(Error::SnapshotTooLarge { .. })
    ));
    assert_eq!(exact.note().snapshot()?, full);

    let mut over = make(n + 1)?;
    let before = over.note().snapshot()?;
    assert!(matches!(
        over.split("p", 1),
        Err(Error::SnapshotTooLarge { .. })
    ));
    assert_eq!(over.note().snapshot()?, before);
    assert_eq!(over.note().block_ids()?, ["p"]);
    assert_eq!(over.note().state_vector().get(&3), 0);
    let packet = over.insert("p", 0, "!")?;
    assert_eq!(merge_snapshot(&before, &packet)?, over.note().snapshot()?);
    Ok(())
}

#[test]
fn concurrent_first_input_and_empty_split_preserve_text() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 1)?;
    let mut b = Editor::new(Note::new()?, 2)?;
    let (right, split) = a.split("p", 0)?;
    let x = a.insert(&right, 0, "x")?;
    let y = b.insert("p", 0, "y")?;
    assert!(matches!(b.apply(&x), Err(Error::Incomplete)));
    a.apply(&y)?;
    b.apply(&split)?;
    b.apply(&x)?;
    assert_eq!(a.note().blocks()?, b.note().blocks()?);
    assert_eq!(a.note().block_ids()?, ["p", "1.0"]);
    let text: String = a.note().blocks()?.into_iter().map(|b| b.text).collect();
    assert!(text == "xy" || text == "yx");
    Ok(())
}

#[test]
fn split_checkbox_sends_the_new_kind_with_the_marker() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 2)?;
    let mut peer = Note::new()?;
    peer.apply(&a.set_kind("p", Kind::Checkbox(true))?.unwrap())?;
    let (right, split) = a.split("p", 0)?;
    peer.apply(&split)?;
    assert_eq!(peer.block("p")?.unwrap().kind, Kind::Checkbox(true));
    assert_eq!(peer.block(&right)?.unwrap().kind, Kind::Checkbox(false));
    assert_eq!(peer.blocks()?, a.note().blocks()?);
    Ok(())
}

fn three_paragraphs() -> Result<(Editor, Editor), Error> {
    let doc = writer(1, &Note::new()?.snapshot()?);
    let mut roots = doc.get_or_create_array("roots")?;
    roots.push(y_octo::Any::from("1.0"))?;
    roots.push(y_octo::Any::from("1.1"))?;
    for (id, text) in [("p", "ab"), ("1.0", "cd"), ("1.1", "ef")] {
        doc.get_or_create_text(id)?.insert(0, text)?;
    }
    let snapshot = doc.encode_update_v1()?;
    Ok((
        Editor::new(Note::from_snapshot(&snapshot)?, 2)?,
        Editor::new(Note::from_snapshot(&snapshot)?, 3)?,
    ))
}

fn check_blocks(a: &Editor, b: &Editor, expected: &[(&str, &str)]) -> Result<(), Error> {
    let blocks = a.note().blocks()?;
    assert_eq!(blocks, b.note().blocks()?);
    let restored = Note::from_snapshot(&a.note().snapshot()?)?;
    assert_eq!(blocks, restored.blocks()?);
    let actual: Vec<_> = blocks
        .iter()
        .map(|b| (b.id.as_str(), b.text.as_str()))
        .collect();
    assert_eq!(actual, expected);
    Ok(())
}

#[test]
fn split_moved_fragment_with_concurrent_input() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 2)?;
    let mut b = Editor::new(Note::new()?, 3)?;
    b.apply(&a.insert("p", 0, "🚲abcd")?)?;
    let (second, split) = a.split("p", 2)?;
    b.apply(&split)?;
    let moved = a.move_before(&second, Some("p"))?;
    let (third, cut) = a.split(&second, 2)?;
    let typed = b.insert(&second, 3, "!")?;
    a.apply(&typed)?;
    for _ in 0..2 {
        b.apply(&moved)?;
        b.apply(&cut)?;
    }
    check_blocks(&a, &b, &[(&second, "ab"), (&third, "c!d"), ("p", "🚲")])?;
    a.apply(&b.insert(&third, 1, "?")?)?;
    check_blocks(&a, &b, &[(&second, "ab"), (&third, "c?!d"), ("p", "🚲")])
}

#[test]
fn split_moved_join_across_sources_with_concurrent_input() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    let join = a.join_previous("1.0")?;
    let moved = a.move_before("p", None)?;
    let (middle, cut) = a.split("p", 1)?;
    let left = b.insert("p", 2, "!")?;
    let right = b.insert("1.0", 0, "?")?;
    for _ in 0..2 {
        a.apply(&left)?;
        a.apply(&right)?;
        b.apply(&join)?;
        b.apply(&moved)?;
        b.apply(&cut)?;
    }
    check_blocks(&a, &b, &[("1.1", "ef"), ("p", "a"), (&middle, "b!?cd")])?;
    let (tail, seam) = b.split(&middle, 2)?;
    a.apply(&seam)?;
    check_blocks(
        &a,
        &b,
        &[("1.1", "ef"), ("p", "a"), (&middle, "b!"), (&tail, "?cd")],
    )?;
    assert!(a.note().block("1.0")?.is_none());
    Ok(())
}

#[test]
fn move_breaks_join_without_attaching_an_unrelated_neighbor() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    let join = a.join_previous("1.0")?;
    let typed = b.insert("1.0", 1, "!")?;
    let moved = b.move_before("1.1", Some("1.0"))?;
    a.apply(&typed)?;
    a.apply(&moved)?;
    b.apply(&join)?;
    check_blocks(&a, &b, &[("p", "ab"), ("1.1", "ef"), ("1.0", "c!d")])
}

#[test]
fn structure_requires_visible_neighbors() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    b.apply(&a.join_previous("1.0")?)?;
    let before = a.note().snapshot()?;
    assert!(a.join_previous("p").is_err());
    assert!(a.move_before("p", Some("p")).is_err());
    for id in ["1.0", "missing"] {
        assert!(a.move_before(id, None).is_err());
        assert!(a.move_before("p", Some(id)).is_err());
        assert!(a.join_previous(id).is_err());
    }
    assert_eq!(a.note().snapshot()?, before);
    b.apply(&a.join_previous("1.1")?)?;
    check_blocks(&a, &b, &[("p", "abcdef")])
}

// Inspect hidden content on a disposable copy, without an editor undo stack.
fn without_deletions(note: &Note) -> Result<Note, Error> {
    let doc = writer(99, &note.snapshot()?);
    let mut deletions = doc.get_or_create_array("deletions")?;
    deletions.remove(0, deletions.len())?;
    Note::from_snapshot(&doc.encode_update_v1()?)
}

#[test]
fn deletion_keeps_concurrent_text_and_move_in_both_snapshots() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    let deleted = a.delete(&["1.0"])?;
    let moved = b.move_before("1.0", Some("p"))?;
    let typed = b.insert("1.0", 1, "🚲")?;
    let expected = b.note().blocks()?;
    // Reopen before the late insertion arrives.
    a.apply(&moved)?;
    let mut restored = Editor::new(Note::from_snapshot(&a.note().snapshot()?)?, 4)?;
    for _ in 0..2 {
        restored.apply(&typed)?;
        b.apply(&deleted)?;
    }
    check_blocks(&restored, &b, &[("p", "ab"), ("1.1", "ef")])?;
    for peer in [&restored, &b] {
        assert_eq!(without_deletions(peer.note())?.blocks()?, expected);
    }
    Ok(())
}

#[test]
fn deletion_covers_concurrent_splits_but_stops_at_the_old_boundary() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 2)?;
    let mut b = Editor::new(Note::new()?, 3)?;
    b.apply(&a.insert("p", 0, "abcdef")?)?;
    let (neighbor, initial) = a.split("p", 4)?;
    b.apply(&initial)?;
    let deleted = a.delete(&["p"])?;
    let (middle, first) = b.split("p", 1)?;
    let (tail, second) = b.split(&middle, 1)?;
    let typed = b.insert(&tail, 1, "!")?;
    let expected = b.note().blocks()?;
    b.apply(&deleted)?;
    for update in [first, second, typed] {
        a.apply(&update)?;
    }
    check_blocks(&a, &b, &[(&neighbor, "ef")])?;
    for peer in [&a, &b] {
        assert_eq!(without_deletions(peer.note())?.blocks()?, expected);
    }
    Ok(())
}

#[test]
fn concurrent_join_keeps_the_undeleted_side() -> Result<(), Error> {
    for (deleted, survivor, text) in [("p", "1.0", "cd!"), ("1.0", "p", "ab!")] {
        let (mut a, mut b) = three_paragraphs()?;
        let removal = a.delete(&[deleted])?;
        a.apply(&b.insert(survivor, 2, "!")?)?;
        a.apply(&b.join_previous("1.0")?)?;
        let expected = b.note().blocks()?;
        b.apply(&removal)?;
        check_blocks(&a, &b, &[(survivor, text), ("1.1", "ef")])?;
        assert_eq!(without_deletions(a.note())?.blocks()?, expected);
    }
    Ok(())
}

#[test]
fn group_deletion_and_fresh_input_are_atomic() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    b.apply(&a.join_previous("1.0")?)?;
    let before = a.note().snapshot()?;
    assert!(a.type_after_deletion("x").is_err());
    for ids in [&[][..], &["p", "p"], &["p", "1.0"], &["1.1", "missing"]] {
        assert!(a.delete(ids).is_err());
    }
    assert_eq!(a.note().snapshot()?, before);
    let removed = a.delete(&["1.1", "p"])?;
    b.apply(&removed)?;
    check_blocks(&a, &b, &[])?;
    let empty = a.note().snapshot()?;
    assert!(a.insert("p", 0, "x").is_err());
    assert!(a.type_after_deletion("").is_err());
    assert!(matches!(
        a.type_after_deletion(&"a".repeat(MAX_UPDATE_BYTES)),
        Err(Error::UpdateTooLarge { .. })
    ));
    assert_eq!(a.note().snapshot()?, empty);
    let (id, packet) = a.type_after_deletion("Ж")?;
    assert_eq!(id, "2.4");
    b.apply(&packet)?;
    check_blocks(&a, &b, &[(&id, "Ж")])?;
    assert_eq!(merge_snapshot(&empty, &packet)?, a.note().snapshot()?);
    Ok(())
}

#[test]
fn concurrent_input_after_last_deletion_creates_distinct_paragraphs() -> Result<(), Error> {
    let mut initial = Editor::new(Note::new()?, 1)?;
    initial.insert("p", 0, "old")?;
    initial.delete(&["p"])?;
    let empty = initial.note().snapshot()?;
    let mut a = Editor::new(Note::from_snapshot(&empty)?, 2)?;
    let mut b = Editor::new(Note::from_snapshot(&empty)?, 3)?;
    let (left, x) = a.type_after_deletion("А")?;
    let (right, y) = b.type_after_deletion("Б")?;
    assert_ne!(left, right);
    for _ in 0..2 {
        a.apply(&y)?;
        b.apply(&x)?;
    }
    check_blocks(&a, &b, &[(&left, "А"), (&right, "Б")])?;
    a.apply(&b.insert(&left, 1, "!")?)?;
    check_blocks(&a, &b, &[(&left, "А!"), (&right, "Б")])?;
    assert_eq!(
        without_deletions(a.note())?.block("p")?.unwrap().text,
        "old"
    );
    Ok(())
}

type ExpectedPoint<'a> = (&'a str, u64);

fn check_selection(
    a: &Editor,
    b: &Editor,
    selection: &Selection,
    expected: Option<(ExpectedPoint<'_>, ExpectedPoint<'_>)>,
) -> Result<(), Error> {
    let expected = expected
        .map(|((anchor, start), (head, end))| ((anchor.to_owned(), start), (head.to_owned(), end)));
    for note in [a.note(), b.note()] {
        assert_eq!(note.resolve_selection(selection)?, expected);
        let restored = Note::from_snapshot(&note.snapshot()?)?;
        assert_eq!(restored.resolve_selection(selection)?, expected);
    }
    Ok(())
}

#[test]
fn concurrent_typing_keeps_both_selection_boundaries() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 2)?;
    let mut b = Editor::new(Note::new()?, 3)?;
    b.apply(&a.insert("p", 0, "a🚲b")?)?;
    let selection = Selection {
        anchor: a.note().anchor("p", 1, Bias::After)?,
        head: a.note().anchor("p", 3, Bias::Before)?,
    };
    let left = a.insert("p", 1, "!")?;
    let right = b.insert("p", 3, "?")?;
    a.apply(&right)?;
    b.apply(&left)?;
    check_blocks(&a, &b, &[("p", "a!🚲?b")])?;
    check_selection(&a, &b, &selection, Some((("p", 2), ("p", 4))))
}

#[test]
fn split_bias_and_backward_selection_follow_moved_text() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    let cut = Selection {
        anchor: a.note().anchor("p", 1, Bias::Before)?,
        head: a.note().anchor("p", 1, Bias::After)?,
    };
    let backward = Selection {
        anchor: a.note().anchor("1.1", 1, Bias::Before)?,
        head: a.note().anchor("p", 2, Bias::After)?,
    };
    let (right, split) = b.split("p", 1)?;
    a.apply(&split)?;
    check_selection(&a, &b, &cut, Some((("p", 1), (&right, 0))))?;
    let moved = b.move_before("1.1", Some(&right))?;
    let typed = a.insert("1.1", 0, "🚲")?;
    a.apply(&moved)?;
    b.apply(&typed)?;
    check_selection(&a, &b, &backward, Some((("1.1", 3), (&right, 1))))?;
    a.apply(&b.join_previous(&right)?)?;
    check_selection(&a, &b, &backward, Some((("1.1", 3), ("1.1", 5))))?;
    check_selection(&a, &b, &cut, Some((("p", 1), ("1.1", 4))))
}

#[test]
fn joined_seam_tracks_different_sources_after_concurrent_input() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    let joined = a.join_previous("1.0")?;
    let seam = Selection {
        anchor: a.note().anchor("p", 2, Bias::Before)?,
        head: a.note().anchor("p", 2, Bias::After)?,
    };
    let left = b.insert("p", 2, "!")?;
    let right = b.insert("1.0", 0, "?")?;
    b.apply(&joined)?;
    a.apply(&left)?;
    a.apply(&right)?;
    check_selection(&a, &b, &seam, Some((("p", 2), ("p", 4))))?;
    let (tail, split) = a.split("p", 3)?;
    b.apply(&split)?;
    check_selection(&a, &b, &seam, Some((("p", 2), (&tail, 1))))
}

#[test]
fn deleted_cursor_prefers_next_then_previous_then_new_paragraph() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    let cursor = a.note().anchor("1.0", 1, Bias::After)?;
    let selection = Selection {
        anchor: cursor.clone(),
        head: cursor,
    };
    a.apply(&b.delete(&["1.0"])?)?;
    check_selection(&a, &b, &selection, Some((("1.1", 0), ("1.1", 0))))?;
    assert!(a.note().anchor("1.0", 0, Bias::Before).is_err());
    a.apply(&b.delete(&["1.1"])?)?;
    check_selection(&a, &b, &selection, Some((("p", 2), ("p", 2))))?;
    a.apply(&b.delete(&["p"])?)?;
    check_selection(&a, &b, &selection, None)?;
    let (fresh, packet) = b.type_after_deletion("Я")?;
    a.apply(&packet)?;
    check_selection(&a, &b, &selection, Some(((&fresh, 0), (&fresh, 0))))
}

#[test]
fn caret_is_local_and_requires_a_utf16_boundary() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 2)?;
    let before = a.note().anchor("p", 0, Bias::Before)?;
    let after = a.note().anchor("p", 0, Bias::After)?;
    let empty = Note::from_snapshot(&a.note().snapshot()?)?;
    assert_eq!(empty.resolve(&before)?, Some(("p".into(), 0)));
    a.insert("p", 0, "🚲")?;
    let snapshot = a.note().snapshot()?;
    assert_eq!(a.note().resolve(&before)?, Some(("p".into(), 0)));
    assert_eq!(a.note().resolve(&after)?, Some(("p".into(), 2)));
    assert!(a.note().anchor("p", 1, Bias::After).is_err());
    assert!(a.note().anchor("p", 3, Bias::After).is_err());
    let inside = a.note().anchor("p", 2, Bias::Before)?;
    assert_eq!(empty.resolve(&inside)?, None);
    assert_eq!(a.note().snapshot()?, snapshot);
    Ok(())
}

fn range(
    note: &Note,
    start: ExpectedPoint<'_>,
    end: ExpectedPoint<'_>,
) -> Result<Selection, Error> {
    Ok(Selection {
        anchor: note.anchor(start.0, start.1, Bias::After)?,
        head: note.anchor(end.0, end.1, Bias::Before)?,
    })
}

#[test]
fn backward_replacement_preserves_concurrent_typing_and_caret() -> Result<(), Error> {
    for replacement in ["", "Я🚲"] {
        let mut a = Editor::new(Note::new()?, 2)?;
        let mut b = Editor::new(Note::new()?, 3)?;
        b.apply(&a.insert("p", 0, "abcd")?)?;
        let selection = range(a.note(), ("p", 3), ("p", 1))?;
        let (caret, edit) = a.replace_selection(&selection, replacement)?.unwrap();
        let input = b.insert("p", 2, "!")?;
        a.apply(&input)?;
        b.apply(&edit)?;
        check_blocks(&a, &b, &[("p", &format!("a{replacement}!d"))])?;
        let offset = 1 + replacement.encode_utf16().count() as u64;
        let copy = Note::from_snapshot(&b.note().snapshot()?)?;
        for note in [a.note(), b.note(), &copy] {
            assert_eq!(note.resolve(&caret)?, Some(("p".into(), offset)));
        }
    }
    Ok(())
}

#[test]
fn cross_block_edit_keeps_input_in_every_source() -> Result<(), Error> {
    for replacement in ["", "🚲"] {
        let (mut a, mut b) = three_paragraphs()?;
        let selection = range(a.note(), ("p", 1), ("1.1", 1))?;
        let (caret, edit) = a.replace_selection(&selection, replacement)?.unwrap();
        a.apply(&b.insert("p", 2, "1")?)?;
        a.apply(&b.insert("1.0", 1, "2")?)?;
        a.apply(&b.insert("1.1", 0, "3")?)?;
        b.apply(&edit)?;
        b.apply(&edit)?;
        check_blocks(&a, &b, &[("p", &format!("a{replacement}123f"))])?;
        let offset = 1 + replacement.encode_utf16().count() as u64;
        assert_eq!(a.note().resolve(&caret)?, Some(("p".into(), offset)));
        assert_eq!(b.note().resolve(&caret)?, a.note().resolve(&caret)?);
    }
    Ok(())
}

#[test]
fn delete_boundary_then_edit_one_reordered_source() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 2)?;
    let mut b = Editor::new(Note::new()?, 3)?;
    b.apply(&a.insert("p", 0, "abcdef")?)?;
    let (right, split) = a.split("p", 3)?;
    b.apply(&split)?;
    b.apply(&a.move_before(&right, Some("p"))?)?;
    let seam = range(a.note(), (&right, 3), ("p", 0))?;
    let (caret, edit) = a.replace_selection(&seam, "")?.unwrap();
    b.apply(&edit)?;
    check_blocks(&a, &b, &[(&right, "defabc")])?;
    assert_eq!(a.note().resolve(&caret)?, Some((right.clone(), 3)));
    let selected = range(a.note(), (&right, 1), (&right, 5))?;
    let (caret, edit) = a.replace_selection(&selected, "!")?.unwrap();
    a.apply(&b.insert(&right, 4, "Я")?)?;
    b.apply(&edit)?;
    check_blocks(&a, &b, &[(&right, "d!Яc")])?;
    assert_eq!(a.note().resolve(&caret)?, Some((right, 2)));
    Ok(())
}

#[test]
fn stale_selection_cannot_edit_new_neighbors_or_late_input() -> Result<(), Error> {
    for action in ["move", "delete", "insert", "erase", "outside"] {
        let (mut a, mut b) = three_paragraphs()?;
        let selected = range(a.note(), ("p", 1), ("1.0", 1))?;
        let change = match action {
            "move" => b.move_before("1.0", None)?,
            "delete" => b.delete(&["1.0"])?,
            "insert" => b.insert("p", 2, "!")?,
            "outside" => b.insert("1.1", 0, "!")?,
            _ => {
                let text = range(b.note(), ("p", 1), ("p", 2))?;
                b.replace_selection(&text, "")?.unwrap().1
            }
        };
        a.apply(&change)?;
        assert!(a.note().resolve_selection(&selected)?.is_some());
        let snapshot = a.note().snapshot()?;
        for replacement in ["", "!"] {
            assert!(matches!(
                a.replace_selection(&selected, replacement),
                Err(Error::StaleSelection)
            ));
        }
        assert_eq!(a.note().snapshot()?, snapshot);
        assert_eq!(a.note().blocks()?, b.note().blocks()?);
    }
    Ok(())
}

#[test]
fn empty_range_and_rejected_edits_keep_selection_current() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    let input = b.insert("p", 0, "a")?;
    a.apply(&input)?;
    let point = range(a.note(), ("p", 1), ("p", 1))?;
    let snapshot = a.note().snapshot()?;
    let mut reopened = Editor::new(Note::from_snapshot(&snapshot)?, 4)?;
    assert_eq!(
        reopened.note().resolve_selection(&point)?,
        a.note().resolve_selection(&point)?
    );
    assert!(matches!(
        reopened.replace_selection(&point, "!"),
        Err(Error::StaleSelection)
    ));
    assert!(a.replace_selection(&point, "")?.is_none());
    assert!(matches!(
        a.replace_selection(&point, &"x".repeat(MAX_UPDATE_BYTES)),
        Err(Error::UpdateTooLarge { .. })
    ));
    a.apply(&input)?;
    assert_eq!(a.note().snapshot()?, snapshot);
    let (caret, update) = a.replace_selection(&point, "!")?.unwrap();
    b.apply(&update)?;
    assert_eq!(a.note().resolve(&caret)?, Some(("p".into(), 2)));
    check_blocks(&a, &b, &[("p", "a!ab"), ("1.0", "cd"), ("1.1", "ef")])
}

#[test]
fn caret_follows_replacement_at_concurrent_edges() -> Result<(), Error> {
    for (author, peer) in [(2, 3), (3, 2)] {
        let mut a = Editor::new(Note::new()?, author)?;
        let mut b = Editor::new(Note::new()?, peer)?;
        b.apply(&a.insert("p", 0, "abcd")?)?;
        let selection = range(a.note(), ("p", 1), ("p", 3))?;
        let (caret, packet) = a.replace_selection(&selection, "Я")?.unwrap();
        a.apply(&b.insert("p", 3, ">")?)?;
        a.apply(&b.insert("p", 1, "<")?)?;
        b.apply(&packet)?;
        let text = a.note().block("p")?.unwrap().text;
        assert!(matches!(text.as_str(), "a<Я>d" | "aЯ<>d"));
        let offset = text.split_once('Я').unwrap().0.encode_utf16().count() as u64 + 1;
        assert_eq!(b.note().resolve(&caret)?, Some(("p".into(), offset)));
        assert_eq!(a.note().blocks()?, b.note().blocks()?);
    }
    Ok(())
}

#[test]
fn deleting_all_text_keeps_a_caret_and_a_writable_block() -> Result<(), Error> {
    let mut a = Editor::new(Note::from_snapshot(NOTE)?, 42)?;
    let mut b = Editor::new(Note::from_snapshot(NOTE)?, 43)?;
    let all = range(a.note(), ("7.4", 0), ("7.4", 4))?;
    let (caret, packet) = a.replace_selection(&all, "")?.unwrap();
    b.apply(&packet)?;
    check_blocks(&a, &b, &[("7.4", "")])?;
    let heading = b.note().block("7.4")?.unwrap();
    assert!(heading.tasks.is_empty() && heading.bold.is_empty());
    assert_eq!(heading.kind, Kind::Heading);
    assert_eq!(a.note().resolve(&caret)?, Some(("7.4".into(), 0)));
    let point = Selection {
        anchor: caret.clone(),
        head: caret,
    };
    let (_, packet) = a.replace_selection(&point, "x")?.unwrap();
    b.apply(&packet)?;
    check_blocks(&a, &b, &[("7.4", "x")])
}

#[test]
fn concurrent_kind_changes_converge_and_allow_a_later_reset() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    let heading = a.set_kind("p", Kind::Heading)?.unwrap();
    let checked = b.set_kind("p", Kind::Checkbox(true))?.unwrap();
    let typed = b.insert("p", 1, "!")?;
    for _ in 0..2 {
        b.apply(&heading)?;
        a.apply(&checked)?;
        a.apply(&typed)?;
    }
    check_blocks(&a, &b, &[("p", "a!b"), ("1.0", "cd"), ("1.1", "ef")])?;
    assert_eq!(a.note().block("p")?.unwrap().kind, Kind::Checkbox(true));
    b.apply(&a.set_kind("p", Kind::Paragraph)?.unwrap())?;
    assert_eq!(b.note().block("p")?.unwrap().kind, Kind::Paragraph);
    assert_eq!(a.note().blocks()?, b.note().blocks()?);
    Ok(())
}

#[test]
fn task_at_concurrent_heading_split_survives_rejoin() -> Result<(), Error> {
    let task = Uuid::from_u128(42);
    for peer in [1, 3] {
        let mut a = Editor::new(Note::new()?, 2)?;
        let mut b = Editor::new(Note::new()?, peer)?;
        b.apply(&a.insert("p", 0, "🚲Я")?)?;
        b.apply(&a.set_kind("p", Kind::Heading)?.unwrap())?;
        let (right, split) = a.split("p", 2)?;
        let link = b.insert_task("p", 2, task)?;
        for _ in 0..2 {
            a.apply(&link)?;
            b.apply(&split)?;
        }
        let (left_text, right_text) = if peer < 2 {
            ("🚲\u{fffc}", "Я")
        } else {
            ("🚲", "\u{fffc}Я")
        };
        check_blocks(&a, &b, &[("p", left_text), (&right, right_text)])?;
        assert_eq!(a.note().block("p")?.unwrap().kind, Kind::Heading);
        assert_eq!(a.note().block(&right)?.unwrap().kind, Kind::Paragraph);
        a.apply(&b.join_previous(&right)?)?;
        check_blocks(&a, &b, &[("p", "🚲\u{fffc}Я")])?;
        let block = a.note().block("p")?.unwrap();
        assert_eq!(block.tasks, [(2, task)]);
        assert_eq!(block.kind, Kind::Heading);
    }
    Ok(())
}

#[test]
fn join_keeps_concurrent_kind_and_task_on_the_right_source() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    let task = Uuid::from_u128(7);
    b.apply(&a.set_kind("p", Kind::Heading)?.unwrap())?;
    let mut c = Editor::new(Note::from_snapshot(&a.note().snapshot()?)?, 5)?;
    let separate = c.move_before("1.1", Some("1.0"))?;
    let join = a.join_previous("1.0")?;
    a.apply(&b.set_kind("1.0", Kind::Checkbox(true))?.unwrap())?;
    a.apply(&b.insert_task("1.0", 1, task)?)?;
    b.apply(&join)?;
    check_blocks(&a, &b, &[("p", "abc\u{fffc}d"), ("1.1", "ef")])?;
    let joined = a.note().block("p")?.unwrap();
    assert_eq!(joined.kind, Kind::Heading);
    assert_eq!(joined.tasks, [(3, task)]);
    let mut restored = Editor::new(Note::from_snapshot(&a.note().snapshot()?)?, 4)?;
    restored.apply(&separate)?;
    b.apply(&separate)?;
    check_blocks(
        &restored,
        &b,
        &[("p", "ab"), ("1.1", "ef"), ("1.0", "c\u{fffc}d")],
    )?;
    let right = restored.note().block("1.0")?.unwrap();
    assert_eq!(right.kind, Kind::Checkbox(true));
    assert_eq!(right.tasks, [(1, task)]);
    Ok(())
}

#[test]
fn selection_removes_only_the_selected_task_during_parallel_input() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 2)?;
    let mut b = Editor::new(Note::new()?, 3)?;
    let first = Uuid::from_u128(42);
    let second = Uuid::from_u128(43);
    b.apply(&a.insert("p", 0, "🚲Я\u{fffc}")?)?;
    b.apply(&a.insert_task("p", 2, first)?)?;
    let selected = range(a.note(), ("p", 2), ("p", 3))?;
    let (caret, removal) = a.replace_selection(&selected, "")?.unwrap();
    a.apply(&b.insert_task("p", 4, second)?)?;
    a.apply(&b.insert("p", 0, "!")?)?;
    b.apply(&removal)?;
    check_blocks(&a, &b, &[("p", "!🚲Я\u{fffc}\u{fffc}")])?;
    assert_eq!(b.note().block("p")?.unwrap().tasks, [(4, second)]);
    assert_eq!(b.note().resolve(&caret)?, Some(("p".into(), 3)));
    Ok(())
}

#[test]
fn invalid_task_or_kind_does_not_invalidate_selection() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    b.apply(&a.join_previous("1.0")?)?;
    b.apply(&a.insert("p", 0, "🚲")?)?;
    let selected = range(a.note(), ("p", 0), ("p", 2))?;
    let before = a.note().snapshot()?;
    assert!(a.set_kind("p", Kind::Paragraph)?.is_none());
    for id in ["1.0", "missing"] {
        assert!(a.set_kind(id, Kind::Heading).is_err());
        assert!(a.insert_task(id, 0, Uuid::from_u128(42)).is_err());
    }
    assert!(a.insert_task("p", 0, Uuid::nil()).is_err());
    assert!(a.insert_task("p", 1, Uuid::from_u128(42)).is_err());
    assert_eq!(a.note().snapshot()?, before);
    let (_, update) = a.replace_selection(&selected, "!")?.unwrap();
    b.apply(&update)?;
    check_blocks(&a, &b, &[("p", "!abcd"), ("1.1", "ef")])
}

#[test]
fn task_in_joined_text_moves_selection_but_blocks_a_stale_replacement() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    b.apply(&a.join_previous("1.0")?)?;
    let selected = range(a.note(), ("p", 1), ("p", 4))?;
    let task = Uuid::from_u128(17);
    a.apply(&b.insert_task("p", 3, task)?)?;
    check_selection(&a, &b, &selected, Some((("p", 1), ("p", 5))))?;
    assert!(matches!(
        a.replace_selection(&selected, ""),
        Err(Error::StaleSelection)
    ));
    assert_eq!(a.note().block("p")?.unwrap().tasks, [(3, task)]);
    let current = range(a.note(), ("p", 1), ("p", 5))?;
    let (caret, packet) = a.replace_selection(&current, "Я")?.unwrap();
    b.apply(&packet)?;
    check_blocks(&a, &b, &[("p", "aЯ"), ("1.1", "ef")])?;
    assert!(b.note().block("p")?.unwrap().tasks.is_empty());
    assert_eq!(b.note().resolve(&caret)?, Some(("p".into(), 2)));
    Ok(())
}

#[test]
fn bold_selection_keeps_the_single_block_wire_format() -> Result<(), Error> {
    let mut direct = Editor::new(Note::from_snapshot(NOTE)?, 42)?;
    let mut anchored = Editor::new(Note::from_snapshot(NOTE)?, 42)?;
    for enabled in [true, false, false] {
        let selected = range(anchored.note(), ("7.4", 4), ("7.4", 2))?;
        assert_eq!(
            anchored.set_bold_selection(&selected, enabled)?.unwrap(),
            direct.set_bold("7.4", 2..4, enabled)?.unwrap()
        );
    }
    Ok(())
}

#[test]
fn bold_selection_skips_hidden_fragments_in_the_same_source() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 1)?;
    a.insert("p", 0, "абвгде")?;
    let (hidden, _) = a.split("p", 2)?;
    let (last, _) = a.split(&hidden, 2)?;
    a.delete(&[&hidden])?;
    let selection = range(a.note(), ("p", 1), (&last, 1))?;
    a.set_bold_selection(&selection, true)?.unwrap();
    let restored = without_deletions(a.note())?;
    assert_eq!(restored.block_ids()?, ["p", &hidden, &last]);
    assert_eq!(restored.block("p")?.unwrap().bold, vec![1..2]);
    assert!(restored.block(&hidden)?.unwrap().bold.is_empty());
    assert_eq!(restored.block(&last)?.unwrap().bold, vec![0..1]);
    Ok(())
}

#[test]
fn bold_selection_and_partial_clear_follow_display_order_in_one_step_each() -> Result<(), Error> {
    let (mut seed, _) = three_paragraphs()?;
    let (first, _) = seed.split("p", 1)?;
    seed.move_before(&first, Some("p"))?;
    seed.join_previous("p")?;
    seed.insert(&first, 1, "🚲Я")?;
    let (middle, _) = seed.split("1.0", 0)?;
    seed.insert(&middle, 1, "\u{fffc}")?;
    let task = Uuid::from_u128(42);
    seed.insert_task(&middle, 2, task)?;
    seed.insert("1.1", 1, "ё")?;
    for id in [&first, "1.0", &middle] {
        seed.set_kind(id, Kind::NumberedItem)?;
    }
    seed.set_kind("1.1", Kind::Checkbox(true))?;
    let plain = seed.note().blocks()?;
    assert_eq!(plain[0].text, "b🚲Яa");
    assert!(plain[1].text.is_empty());
    assert_eq!(plain[2].number, Some(3));
    assert_eq!(plain[2].text, "c\u{fffc}\u{fffc}d");
    assert_eq!(plain[2].tasks, [(2, task)]);
    let mut bold = seed.note().blocks()?;
    bold[0].bold.push(1..5);
    bold[2].bold.push(0..4);
    bold[3].bold.push(0..2);
    let mut partial = seed.note().blocks()?;
    partial[0].bold.push(1..3);
    partial[3].bold.push(1..2);

    let from = (first.as_str(), 1);
    let to = ("1.1", 2);
    for (anchor, head) in [(from, to), (to, from)] {
        let mut server = seed.note().snapshot()?;
        let mut a = Editor::new(Note::from_snapshot(&server)?, 4)?;
        let selected = range(a.note(), anchor, head)?;
        let points = a.selection_points(&selected)?;
        a.set_selection(Some(selected.clone()))?;
        let mut check = |a: &Editor, packet: Vec<u8>, expected: &[Block]| -> Result<(), Error> {
            server = merge_snapshot(&server, &packet)?;
            assert_eq!(merge_snapshot(&server, &packet)?, server);
            let reopened = Editor::new(Note::from_snapshot(&server)?, 5)?;
            assert!(!reopened.can_undo() && !reopened.can_redo());
            assert_eq!(reopened.note().blocks()?, expected);
            assert_eq!(a.note().blocks()?, expected);
            assert_eq!(a.selection_points(a.selection().unwrap())?, points);
            Ok(())
        };
        let packet = a.set_bold_selection(&selected, true)?.unwrap();
        check(&a, packet, &bold)?;
        let inner = range(a.note(), ("1.1", 1), (&first, 3))?;
        let packet = a.set_bold_selection(&inner, false)?.unwrap();
        check(&a, packet, &partial)?;
        for expected in [&bold, &plain] {
            let undo = a.undo()?.unwrap();
            check(&a, undo, expected)?;
        }
        assert!(!a.can_undo() && a.can_redo());
        for expected in [&bold, &partial] {
            let redo = a.redo()?.unwrap();
            check(&a, redo, expected)?;
        }
        assert!(a.can_undo() && !a.can_redo());
    }
    Ok(())
}

#[test]
fn bold_selection_history_preserves_concurrent_input_task_and_peer_style() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    let mut server = a.note().snapshot()?;
    let selected = range(a.note(), ("1.1", 1), ("p", 1))?;
    a.set_selection(Some(selected.clone()))?;
    let bold = a.set_bold_selection(&selected, true)?.unwrap();
    let task = Uuid::from_u128(123);
    for packet in [
        b.insert("p", 1, "🚲")?,
        b.insert_task("1.0", 1, task)?,
        b.insert("1.1", 1, "Я")?,
        b.set_bold("1.0", 1..2, true)?.unwrap(),
    ] {
        server = merge_snapshot(&server, &packet)?;
        a.apply(&packet)?;
        a.apply(&packet)?;
    }
    let peer_only = b.note().blocks()?;
    assert_eq!(peer_only[1].bold, vec![1..2]);
    let mut both = b.note().blocks()?;
    both[0].bold.push(1..4);
    both[1].bold[0] = 0..3;
    both[2].bold.push(0..2);
    let mut check = |a: &Editor, packet: Vec<u8>, expected: &[Block]| -> Result<(), Error> {
        b.apply(&packet)?;
        b.apply(&packet)?;
        server = merge_snapshot(&server, &packet)?;
        assert_eq!(Note::from_snapshot(&server)?.blocks()?, expected);
        assert_eq!(a.note().blocks()?, expected);
        check_blocks(
            a,
            &b,
            &[("p", "a🚲b"), ("1.0", "c\u{fffc}d"), ("1.1", "eЯf")],
        )?;
        assert_eq!(a.note().block("1.0")?.unwrap().tasks, [(1, task)]);
        let current = a.selection().unwrap();
        a.check_selection(current)?;
        check_selection(a, &b, current, Some((("1.1", 2), ("p", 1))))
    };
    check(&a, bold, &both)?;
    let undo = a.undo()?.unwrap();
    check(&a, undo, &peer_only)?;
    assert!(!a.can_undo() && a.can_redo());
    let redo = a.redo()?.unwrap();
    check(&a, redo, &both)?;
    assert!(a.can_undo() && !a.can_redo());
    Ok(())
}

#[test]
fn bold_selection_rejects_either_stale_end_and_ignores_only_boundaries() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    let stale = range(a.note(), ("1.1", 1), ("p", 1))?;
    let middle = range(b.note(), ("1.0", 0), ("1.0", 2))?;
    a.apply(&b.replace_selection(&middle, "")?.unwrap().1)?;
    a.set_kind("p", Kind::Heading)?;
    a.insert("p", 1, "!")?;
    a.undo()?.unwrap();
    let active = range(a.note(), ("1.1", 1), ("p", 1))?;
    a.set_selection(Some(active.clone()))?;
    let before = a.note().snapshot()?;
    for enabled in [true, false] {
        for (from, to) in [
            (("p", 1), ("p", 1)),
            (("p", 2), ("1.0", 0)),
            (("1.1", 0), ("p", 2)),
        ] {
            let empty = range(a.note(), from, to)?;
            assert!(a.set_bold_selection(&empty, enabled)?.is_none());
        }
        for invalid in [
            Selection {
                anchor: stale.anchor.clone(),
                head: active.head.clone(),
            },
            Selection {
                anchor: active.anchor.clone(),
                head: stale.head.clone(),
            },
        ] {
            assert!(matches!(
                a.set_bold_selection(&invalid, enabled),
                Err(Error::StaleSelection)
            ));
        }
    }
    assert_eq!(a.note().snapshot()?, before);
    assert_eq!(a.selection(), Some(&active));
    a.check_selection(&active)?;
    assert!(a.can_undo() && a.can_redo());
    a.redo()?.unwrap();
    assert_eq!(a.note().block("p")?.unwrap().text, "a!b");
    a.undo()?.unwrap();
    a.undo()?.unwrap();
    assert_eq!(a.note().blocks()?, b.note().blocks()?);
    Ok(())
}

#[test]
fn bold_selection_refuses_oversized_packet_or_snapshot_atomically() -> Result<(), Error> {
    // Separate sources give the relative positions long root names even for
    // one-letter blocks. Build the fixture without thousands of editor commands.
    let make = |sources: usize, padding| -> Result<_, Error> {
        let client = 1_u64 << 52;
        let doc = writer(client, &Note::new()?.snapshot()?);
        let mut roots = doc.get_or_create_array("roots")?;
        for i in 0..sources {
            roots.push(y_octo::Any::from(format!("{client}.{i}")))?;
        }
        for i in 0..sources {
            doc.get_or_create_text(format!("{client}.{i}"))?
                .insert(0, "x")?;
        }
        doc.get_or_create_text("p")?
            .insert(0, "a".repeat(padding))?;
        let mut a = Editor::new(Note::from_snapshot(&doc.encode_update_v1()?)?, 2)?;
        a.set_kind("p", Kind::Heading)?;
        a.insert("p", 0, "!")?;
        a.undo()?.unwrap();
        Ok(a)
    };
    let probe = MAX_SNAPSHOT_BYTES - 1024;
    let padding = probe + MAX_SNAPSHOT_BYTES - make(1, probe)?.note().snapshot()?.len();
    for (sources, len) in [(4096, 1), (1, padding)] {
        let mut a = make(sources, len)?;
        let last = *a.note().block_ids()?.last().unwrap();
        let selected = range(a.note(), (last, 1), ("p", 0))?;
        a.set_selection(Some(selected.clone()))?;
        let before = a.note().snapshot()?;
        let error = a.set_bold_selection(&selected, true).unwrap_err();
        if sources == 1 {
            assert_eq!(before.len(), MAX_SNAPSHOT_BYTES);
            assert!(matches!(error, Error::SnapshotTooLarge { .. }));
        } else {
            assert!(matches!(error, Error::UpdateTooLarge { .. }));
        }
        assert_eq!(a.note().snapshot()?, before);
        assert_eq!(a.selection(), Some(&selected));
        a.check_selection(&selected)?;
        assert!(a.can_undo() && a.can_redo());
        a.undo()?.unwrap();
        assert!(!a.can_undo());
        assert_eq!(a.note().block("p")?.unwrap().kind, Kind::Paragraph);
    }
    Ok(())
}

#[test]
fn concurrent_bold_and_clear_resolve_only_the_overlap() -> Result<(), Error> {
    let mut seed = Editor::new(Note::new()?, 1)?;
    seed.insert("p", 0, "abcdef")?;
    seed.set_bold("p", 0..3, true)?;
    let base = seed.note().snapshot()?;
    for (first, second) in [(2, 3), (3, 2)] {
        let mut a = Editor::new(Note::from_snapshot(&base)?, first)?;
        let mut b = Editor::new(Note::from_snapshot(&base)?, second)?;
        let clear = a.set_bold("p", 1..4, false)?.unwrap();
        let add = b.set_bold("p", 2..5, true)?.unwrap();
        for _ in 0..2 {
            a.apply(&add)?;
            b.apply(&clear)?;
        }
        check_blocks(&a, &b, &[("p", "abcdef")])?;
        let start = if first < second { 2 } else { 4 };
        assert_eq!(a.note().block("p")?.unwrap().bold, [0..1, start..5]);
    }
    Ok(())
}

#[test]
fn concurrent_typing_inherits_bold_or_clear_at_both_edges() -> Result<(), Error> {
    for enabled in [true, false] {
        let mut a = Editor::new(Note::new()?, 2)?;
        let mut b = Editor::new(Note::new()?, 3)?;
        b.apply(&a.insert("p", 0, "а🚲б")?)?;
        if !enabled {
            b.apply(&a.set_bold("p", 0..4, true)?.unwrap())?;
        }
        let style = a.set_bold("p", 1..3, enabled)?.unwrap();
        a.apply(&b.insert("p", 3, ">")?)?;
        a.apply(&b.insert("p", 1, "<")?)?;
        b.apply(&style)?;
        check_blocks(&a, &b, &[("p", "а<🚲>б")])?;
        let bold = a.note().block("p")?.unwrap().bold;
        if enabled {
            assert_eq!(bold, vec![1..5]);
        } else {
            assert_eq!(bold, [0..1, 5..6]);
        }
    }
    Ok(())
}

#[test]
fn one_bold_packet_covers_three_joined_sources() -> Result<(), Error> {
    let (mut a, mut b) = three_paragraphs()?;
    b.apply(&a.join_previous("1.0")?)?;
    b.apply(&a.join_previous("1.1")?)?;
    let base = a.note().snapshot()?;
    let bold = a.set_bold("p", 0..6, true)?.unwrap();
    assert_eq!(merge_snapshot(&base, &bold)?, a.note().snapshot()?);
    b.apply(&bold)?;
    assert_eq!(b.note().block("p")?.unwrap().bold, vec![0..6]);
    let clear = a.set_bold("p", 1..5, false)?.unwrap();
    a.apply(&b.insert("p", 3, "!")?)?;
    b.apply(&clear)?;
    check_blocks(&a, &b, &[("p", "abc!def")])?;
    assert_eq!(b.note().block("p")?.unwrap().bold, [0..1, 6..7]);
    let mut restored = Editor::new(Note::from_snapshot(&a.note().snapshot()?)?, 4)?;
    let (right, split) = restored.split("p", 4)?;
    b.apply(&split)?;
    check_blocks(&restored, &b, &[("p", "abc!"), (&right, "def")])?;
    assert_eq!(b.note().block("p")?.unwrap().bold, vec![0..1]);
    assert_eq!(b.note().block(&right)?.unwrap().bold, vec![2..3]);
    Ok(())
}

#[test]
fn bold_follows_reordered_fragments_of_one_source() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 2)?;
    let mut b = Editor::new(Note::new()?, 3)?;
    b.apply(&a.insert("p", 0, "abcdef")?)?;
    let (right, split) = a.split("p", 3)?;
    b.apply(&split)?;
    b.apply(&a.move_before(&right, Some("p"))?)?;
    b.apply(&a.join_previous("p")?)?;
    b.apply(&a.set_bold(&right, 1..5, true)?.unwrap())?;
    check_blocks(&a, &b, &[(&right, "defabc")])?;
    assert_eq!(b.note().block(&right)?.unwrap().bold, vec![1..5]);
    let clear = b.set_bold(&right, 2..4, false)?.unwrap();
    let inserted = a.insert(&right, 3, "!")?;
    b.apply(&inserted)?;
    a.apply(&clear)?;
    check_blocks(&a, &b, &[(&right, "def!abc")])?;
    assert_eq!(a.note().block(&right)?.unwrap().bold, [1..2, 5..6]);
    Ok(())
}

#[test]
fn invalid_or_empty_formatting_does_not_change_the_note() -> Result<(), Error> {
    let mut a = Editor::new(Note::from_snapshot(NOTE)?, 42)?;
    let selected = range(a.note(), ("7.4", 0), ("7.4", 2))?;
    let before = a.note().snapshot()?;
    assert!(a.set_bold("7.4", 1..1, false)?.is_none());
    for (block, start, end) in [
        ("7.4", 0, 1),
        ("7.4", 1, 3),
        ("7.4", 2, 5),
        ("7.4", 3, 2),
        ("p", 0, 1),
        ("7.6", 0, 1),
        ("missing", 0, 1),
    ] {
        assert!(a.set_bold(block, start..end, true).is_err());
    }
    assert_eq!(a.note().snapshot()?, before);
    let (_, edit) = a.replace_selection(&selected, "x")?.unwrap();
    let mut b = Editor::new(Note::from_snapshot(NOTE)?, 43)?;
    b.apply(&edit)?;
    b.apply(&a.set_bold("7.4", 0..3, true)?.unwrap())?;
    b.apply(&a.set_bold("7.4", 1..2, false)?.unwrap())?;
    check_blocks(&a, &b, &[("7.4", "xЯ\u{fffc}")])?;
    let block = a.note().block("7.4")?.unwrap();
    assert_eq!(block.bold, [0..1, 2..3]);
    assert_eq!(block.tasks, [(2, Uuid::from_u128(42))]);
    Ok(())
}
