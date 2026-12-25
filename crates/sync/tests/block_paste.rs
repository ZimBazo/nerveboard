use nerveboard_core::{MAX_SNAPSHOT_BYTES, MAX_UPDATE_BYTES};
use nerveboard_sync::{
    Error,
    blocks::{Bias, Block, Editor, Kind, Note, Selection, merge_snapshot},
};
use uuid::Uuid;
use y_octo::DocOptions;

fn row(kind: Kind, text: &str) -> Block {
    Block {
        id: "p".into(),
        text: text.into(),
        kind,
        number: Some(77),
        tasks: vec![],
        bold: vec![],
    }
}

fn deliver(a: &Editor, b: &mut Editor, packet: Vec<u8>) -> Result<(), Error> {
    let merged = merge_snapshot(&b.note().snapshot()?, &packet)?;
    assert_eq!(Note::from_snapshot(&merged)?.blocks()?, a.note().blocks()?);
    b.apply(&packet)?;
    b.apply(&packet)?;
    assert_eq!(a.note().blocks()?, b.note().blocks()?);
    Ok(())
}

#[test]
fn rich_group_round_trips_in_one_step_with_peer_edits() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 2)?;
    let mut b = Editor::new(Note::new()?, 3)?;
    let mut task = row(Kind::Checkbox(true), "🚲\u{fffc}\u{fffc}Я\n\u{fffc}!");
    task.tasks = vec![(3, Uuid::from_u128(42)), (6, Uuid::from_u128(43))];
    task.bold = vec![0..2, 3..7];
    let mut rows = [row(Kind::Heading2, ""), row(Kind::NumberedItem, "А"), task];
    a.apply(&b.insert("p", 0, "АБ")?)?;
    a.set_selection(Some(Selection {
        anchor: a.note().anchor("p", 2, Bias::Before)?,
        head: a.note().anchor("p", 0, Bias::Before)?,
    }))?;
    let change = a.paste_before(&rows, Some("p"))?;
    deliver(&a, &mut b, change)?;
    let inserted = a.note().blocks()?;
    assert_eq!(inserted.len(), 4);
    assert_eq!(inserted[3].id, "p");
    for (i, row) in rows.iter_mut().enumerate() {
        assert_ne!(row.id, inserted[i].id);
        row.id = inserted[i].id.clone();
        row.number = (i == 1).then_some(1);
        assert_eq!(*row, inserted[i]);
    }
    let last = &rows[2].id;
    assert_eq!(
        a.selection_points(a.selection().unwrap())?.1,
        (last.clone(), 8)
    );
    a.apply(&b.insert(last, 8, "+")?)?;
    rows[2].text.push('+');
    for _ in 0..2 {
        let undo = a.undo()?.unwrap();
        deliver(&a, &mut b, undo)?;
        assert!(!a.can_undo() && a.can_redo());
        assert_eq!(a.note().block_ids()?, ["p"]);
        assert_eq!(
            a.selection_points(a.selection().unwrap())?,
            (("p".into(), 2), ("p".into(), 0))
        );
        let redo = a.redo()?.unwrap();
        deliver(&a, &mut b, redo)?;
        assert!(a.can_undo() && !a.can_redo());
        assert_eq!(a.note().blocks()?[..3], rows);
        assert_eq!(
            a.selection_points(a.selection().unwrap())?.1,
            (last.clone(), 8)
        );
    }
    Ok(())
}

#[test]
fn empty_rows_in_an_empty_note_can_all_be_undone() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 1)?;
    let mut b = Editor::new(Note::new()?, 2)?;
    b.apply(&a.delete(&["p"])?)?;
    let rows = [row(Kind::Paragraph, ""), row(Kind::Heading, "")];
    let packet = a.paste_before(&rows, None)?;
    deliver(&a, &mut b, packet)?;
    let after = a.note().blocks()?;
    assert_eq!(after.len(), 2);
    assert_eq!(
        a.selection_points(a.selection().unwrap())?.1,
        (after[1].id.clone(), 0)
    );
    let undo = a.undo()?.unwrap();
    deliver(&a, &mut b, undo)?;
    assert!(a.note().blocks()?.is_empty());
    assert!(a.selection().is_none());
    let redo = a.redo()?.unwrap();
    deliver(&a, &mut b, redo)?;
    assert_eq!(a.note().blocks()?, after);
    Ok(())
}

#[test]
fn duplicates_use_their_own_sources_and_renumber_after_a_move() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 1)?;
    a.set_kind("p", Kind::NumberedItem)?;
    let (second, _) = a.split("p", 0)?;
    a.insert("p", 0, "первый")?;
    a.insert(&second, 0, "второй")?;
    a.move_before("p", None)?;
    let rows = a.note().blocks()?;
    a.paste_before(&rows, None)?;
    let all = a.note().blocks()?;
    assert_eq!(
        all.iter().map(|b| b.number.unwrap()).collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );
    assert_eq!(all[0..2], rows);
    assert_eq!(all[2].text, "второй");
    assert_eq!(all[3].text, "первый");
    a.insert(&all[2].id, 0, "!")?;
    assert_eq!(a.note().blocks()?[..2], rows);
    a.undo()?;
    a.undo()?;
    assert_eq!(a.note().blocks()?, rows);
    Ok(())
}

#[test]
fn undo_concurrent_with_a_peer_split_hides_both_fragments_until_redo() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 1)?;
    let mut b = Editor::new(Note::new()?, 2)?;
    b.apply(&a.paste_before(&[row(Kind::Paragraph, "🚲я")], None)?)?;
    let left = b.note().blocks()?[1].id.clone();
    let (right, split) = b.split(&left, 2)?;
    let typing = b.insert(&right, 1, "!")?;
    let expected = b.note().blocks()?;
    let undo = a.undo()?.unwrap();
    a.apply(&split)?;
    a.apply(&typing)?;
    deliver(&a, &mut b, undo)?;
    assert_eq!(a.note().block_ids()?, ["p"]);
    let redo = a.redo()?.unwrap();
    deliver(&a, &mut b, redo)?;
    assert_eq!(a.note().blocks()?, expected);
    assert_eq!(a.note().block(&right)?.unwrap().text, "я!");
    Ok(())
}

#[test]
fn concurrent_pastes_into_the_same_gap_keep_each_group_together() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 1)?;
    let mut b = Editor::new(Note::new()?, 2)?;
    let group = |text| [row(Kind::Heading, text), row(Kind::Paragraph, text)];
    let first = a.paste_before(&group("А"), Some("p"))?;
    let second = b.paste_before(&group("Б"), Some("p"))?;
    let theirs = b.note().blocks()?;
    a.apply(&second)?;
    deliver(&a, &mut b, first)?;
    let all = a.note().blocks()?;
    assert_eq!(all.len(), 5);
    assert_eq!(all[4].id, "p");
    assert_eq!(all[0].text, all[1].text);
    assert_eq!(all[2].text, all[3].text);
    assert_ne!(all[0].text, all[2].text);
    let undo = a.undo()?.unwrap();
    deliver(&a, &mut b, undo)?;
    assert_eq!(a.note().blocks()?, theirs);
    let redo = a.redo()?.unwrap();
    deliver(&a, &mut b, redo)?;
    assert_eq!(a.note().blocks()?, all);
    Ok(())
}

#[test]
fn invalid_content_and_targets_preserve_both_stacks_and_selection() -> Result<(), Error> {
    let mut a = Editor::new(Note::new()?, 1)?;
    a.insert("p", 0, "аб")?;
    let (hidden, _) = a.split("p", 2)?;
    a.undo()?;
    let selection = Selection {
        anchor: a.note().anchor("p", 2, Bias::Before)?,
        head: a.note().anchor("p", 0, Bias::Before)?,
    };
    a.set_selection(Some(selection.clone()))?;
    let snapshot = a.note().snapshot()?;
    let valid = || row(Kind::Paragraph, "🚲\u{fffc}\u{fffc}а");
    let task = Uuid::from_u128(42);
    let mut rejects = |bad: Block| {
        assert!(matches!(bad.validate_content(), Err(Error::InvalidUpdate)));
        assert!(matches!(
            a.paste_before(&[valid(), bad], None),
            Err(Error::InvalidUpdate)
        ));
    };
    for tasks in [
        vec![(1, task)],
        vec![(4, task)],
        vec![(5, task)],
        vec![(u64::MAX, task)],
        vec![(2, Uuid::nil())],
        vec![(2, task), (2, task)],
        vec![(3, task), (2, task)],
    ] {
        rejects(Block { tasks, ..valid() });
    }
    for (start, end) in [(0, 1), (1, 2), (2, 2), (4, 3), (3, 6), (0, u64::MAX)] {
        rejects(Block {
            bold: std::iter::once(start..end).collect(),
            ..valid()
        });
    }
    rejects(Block {
        bold: vec![0..3, 2..4],
        ..valid()
    });
    rejects(Block {
        bold: vec![2..4, 0..2],
        ..valid()
    });
    assert!(matches!(
        a.paste_before(&[], None),
        Err(Error::InvalidUpdate)
    ));
    for target in [&*hidden, "missing"] {
        assert!(matches!(
            a.paste_before(&[valid()], Some(target)),
            Err(Error::InvalidUpdate)
        ));
    }
    assert_eq!(a.note().snapshot()?, snapshot);
    assert_eq!(a.selection(), Some(&selection));
    assert!(a.can_undo() && a.can_redo());
    a.redo()?;
    assert_eq!(a.note().block_ids()?, ["p", &hidden]);
    Ok(())
}

#[test]
fn encoded_packet_and_snapshot_limits_are_atomic() -> Result<(), Error> {
    let mut doc = DocOptions::from_identity(1, String::new()).build();
    doc.apply_update_from_binary_v1(Note::new()?.snapshot()?)?;
    doc.get_or_create_text("p")?
        .insert(0, "x".repeat(MAX_SNAPSHOT_BYTES - 256))?;
    let mut a = Editor::new(Note::from_snapshot(&doc.encode_update_v1()?)?, 2)?;
    let before = a.note().snapshot()?;
    for size in [MAX_UPDATE_BYTES + 1, MAX_UPDATE_BYTES - 16] {
        let oversized = row(Kind::Paragraph, &"a".repeat(size));
        assert!(matches!(
            a.paste_before(&[oversized], None),
            Err(Error::UpdateTooLarge { .. })
        ));
    }
    let large = row(Kind::BulletedItem, &"a".repeat(512));
    assert!(matches!(
        a.paste_before(&[large], None),
        Err(Error::SnapshotTooLarge { .. })
    ));
    assert_eq!(a.note().snapshot()?, before);
    assert!(!a.can_undo() && !a.can_redo());
    assert!(a.selection().is_none());
    Ok(())
}
