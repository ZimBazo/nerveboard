//! Group moves through the application editor and the server's v1 merge.
use nerveboard_sync::{
    Error,
    blocks::{Bias, Editor, Kind, Note, Selection, format, merge_snapshot},
};
use uuid::Uuid;
use y_octo::{Any, DocOptions};

fn seed() -> Result<(Editor, [String; 4]), Error> {
    let mut seed = Editor::new(Note::new()?, 1)?;
    seed.insert("p", 0, "а🚲вгд")?;
    let (e, _) = seed.split("p", 5)?;
    let (d, _) = seed.split("p", 4)?;
    let (c, _) = seed.split("p", 3)?;
    let (b, _) = seed.split("p", 1)?;
    Ok((seed, [b, c, d, e]))
}

fn deliver(peer: &mut Editor, packet: &[u8], author: &Editor) -> Result<(), Error> {
    let snapshot = merge_snapshot(&peer.note().snapshot()?, packet)?;
    assert_eq!(merge_snapshot(&snapshot, packet)?, snapshot);
    peer.apply(packet)?;
    peer.apply(packet)?;
    assert_eq!(peer.note().blocks()?, author.note().blocks()?);
    assert_eq!(
        Note::from_snapshot(&snapshot)?.blocks()?,
        author.note().blocks()?
    );
    Ok(())
}

#[test]
fn joined_block_moves_with_its_section_in_one_record_and_undo_keeps_peer_input() -> Result<(), Error>
{
    let (mut seed, [b, c, d, _]) = seed()?;
    seed.set_kind(&b, Kind::Heading)?;
    seed.set_kind(&c, Kind::Checkbox(true))?;
    seed.join_previous(&d)?;
    seed.set_bold(&c, 0..1, true)?;
    let snapshot = seed.note().snapshot()?;
    let mut editor = Editor::new(Note::from_snapshot(&snapshot)?, 2)?;
    let mut peer = Editor::new(Note::from_snapshot(&snapshot)?, 3)?;
    editor.set_selection(Some(Selection {
        anchor: editor.note().anchor(&c, 1, Bias::Before)?,
        head: editor.note().anchor(&b, 0, Bias::Before)?,
    }))?;
    let selection = editor.selection_points(editor.selection().unwrap())?;
    let packet = editor.move_blocks_before(&[&b, &c], Some("p"))?.unwrap();
    assert_eq!(editor.note().state_vector().get(&2), 1);
    let task = Uuid::from_u128(42);
    editor.apply(&peer.insert(&c, 2, "!")?)?;
    editor.apply(&peer.insert_task(&c, 3, task)?)?;
    let original = peer.note().blocks()?;
    assert_eq!(original[2].text, "вг!\u{fffc}");
    assert_eq!(original[2].tasks, [(3, task)]);
    let mut moved = peer.note().blocks()?;
    moved[..3].rotate_left(1);
    assert_eq!(editor.note().blocks()?, moved);
    deliver(&mut peer, &packet, &editor)?;
    for undo in [true, false] {
        let packet = if undo { editor.undo()? } else { editor.redo()? }.unwrap();
        deliver(&mut peer, &packet, &editor)?;
        assert_eq!(
            &editor.note().blocks()?,
            if undo { &original } else { &moved }
        );
        assert_eq!(
            editor.selection_points(editor.selection().unwrap())?,
            selection
        );
        assert_eq!((editor.can_undo(), editor.can_redo()), (!undo, undo));
    }
    Ok(())
}

#[test]
fn overlapping_peer_move_wins_and_survives_undo_of_the_earlier_group() -> Result<(), Error> {
    let (seed, [b, c, d, e]) = seed()?;
    let snapshot = seed.note().snapshot()?;
    let mut local = Editor::new(Note::from_snapshot(&snapshot)?, 2)?;
    let mut peer = Editor::new(Note::from_snapshot(&snapshot)?, 3)?;
    let first = local.move_blocks_before(&[&b, &c], None)?.unwrap();
    // The peer sees the new order and moves the entire group back into the middle.
    peer.apply(&first)?;
    let later = peer.move_blocks_before(&[&b, &c], Some(&e))?.unwrap();
    deliver(&mut local, &later, &peer)?;
    let winner = peer.note().blocks()?;
    assert_eq!(
        winner.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
        ["p", &d, &b, &c, &e]
    );
    let undo = local.undo()?.unwrap();
    deliver(&mut peer, &undo, &local)?;
    assert_eq!(local.note().blocks()?, winner);
    let undo = peer.undo()?.unwrap();
    deliver(&mut local, &undo, &peer)?;
    assert_eq!(peer.note().blocks()?, seed.note().blocks()?);
    Ok(())
}

#[test]
fn concurrent_overlapping_groups_converge_without_duplicating_any_block() -> Result<(), Error> {
    let (seed, [b, c, d, _]) = seed()?;
    let snapshot = seed.note().snapshot()?;
    let mut a = Editor::new(Note::from_snapshot(&snapshot)?, 2)?;
    let mut b_peer = Editor::new(Note::from_snapshot(&snapshot)?, 3)?;
    let first = a.move_blocks_before(&[&b, &c], None)?.unwrap();
    let second = b_peer.move_blocks_before(&[&c, &d], Some("p"))?.unwrap();
    let second_only = b_peer.note().blocks()?;
    a.apply(&second)?;
    deliver(&mut b_peer, &first, &a)?;
    let mut blocks = a.note().blocks()?;
    blocks.sort_by(|a, b| a.id.cmp(&b.id));
    let mut original = seed.note().blocks()?;
    original.sort_by(|a, b| a.id.cmp(&b.id));
    assert_eq!(blocks, original);
    let undo = a.undo()?.unwrap();
    deliver(&mut b_peer, &undo, &a)?;
    assert_eq!(a.note().blocks()?, second_only);
    Ok(())
}

#[test]
fn no_op_and_stale_or_malformed_moves_preserve_both_stacks_and_selection() -> Result<(), Error> {
    let (mut editor, [b, c, d, e]) = seed()?;
    editor.delete(&[&d])?;
    editor.join_previous(&e)?;
    editor.set_kind(&c, Kind::Heading)?;
    editor.undo()?;
    let before = editor.note().snapshot()?;
    let revision = editor.note().revision();
    let selection = editor.selection().cloned();
    assert_eq!(editor.move_blocks_before(&["p", &b], Some(&c))?, None);
    assert_eq!(editor.move_blocks_before(&[&b, &c], None)?, None);
    for (group, target) in [
        (vec![], None),
        (vec!["p", &b], Some("p")),
        (vec!["p", &b], Some(&b)),
        (vec!["p", &c], None),
        (vec![&c, &b], None),
        (vec![&b, &b], None),
        (vec![&d], None),
        (vec![&e], Some("p")),
        (vec!["p"], Some(&d)),
        (vec!["p"], Some(&e)),
        (vec!["p", "missing"], None),
        (vec!["p"], Some("missing")),
    ] {
        assert!(matches!(
            editor.move_blocks_before(&group, target),
            Err(Error::InvalidUpdate)
        ));
    }
    assert_eq!(editor.note().snapshot()?, before);
    assert_eq!(editor.note().revision(), revision);
    assert_eq!(editor.selection(), selection.as_ref());
    assert!(editor.can_undo() && editor.can_redo());
    editor.redo()?;
    assert_eq!(editor.note().block(&c)?.unwrap().kind, Kind::Heading);
    Ok(())
}

#[test]
fn too_many_ranges_for_one_packet_leave_the_document_untouched() -> Result<(), Error> {
    // Long valid source IDs make the encoded range pairs exceed the packet
    // limit while the initial snapshot comfortably fits the document limit.
    let mut doc = DocOptions::from_identity(u64::MAX, String::new()).build();
    doc.apply_update_from_binary_v1(Note::new()?.snapshot()?)?;
    let mut roots = doc.get_or_create_array("roots")?;
    let ids: Vec<_> = (0..5000).map(|i| format::id(u64::MAX, i)).collect();
    for id in &ids {
        roots.push(Any::from(id.as_str()))?;
    }
    let mut editor = Editor::new(Note::from_snapshot(&doc.encode_update_v1()?)?, 2)?;
    let before = editor.note().snapshot()?;
    let group = ids.iter().map(String::as_str).collect::<Vec<_>>();
    assert!(matches!(
        editor.move_blocks_before(&group, Some("p")),
        Err(Error::UpdateTooLarge { .. })
    ));
    assert_eq!(editor.note().snapshot()?, before);
    assert!(!editor.can_undo() && !editor.can_redo());
    Ok(())
}
