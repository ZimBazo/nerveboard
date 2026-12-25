use super::{Any, Kind, Replica};
use nerveboard_sync::Error;
pub(super) use nerveboard_sync::blocks::{
    Note as Verified,
    format::{encode_pair, id},
};

impl Replica {
    pub(super) fn try_open(client: u64, snapshot: &[u8]) -> Result<Self, Error> {
        let verified = Verified::from_snapshot(snapshot)?;
        if client == 0 || verified.state_vector().get(&client) != 0 {
            return Err(Error::InvalidNote);
        }
        let mut replica = Self::open(client, snapshot);
        replica.verified = Some(verified);
        Ok(replica)
    }

    pub(super) fn try_apply(&mut self, update: &[u8]) -> Result<(), Error> {
        let checked = self.checked_merge(update)?;
        self.apply(update);
        self.verified = Some(checked);
        Ok(())
    }

    pub(super) fn checked_merge(&mut self, update: &[u8]) -> Result<Verified, Error> {
        let mut snapshot = self.snapshot();
        // The session may retain deleted text for personal undo. Only
        // normalize local bytes, never an oversized incoming snapshot.
        if snapshot.len() > nerveboard_core::MAX_SNAPSHOT_BYTES {
            snapshot = y_octo::Doc::try_from_binary_v1(snapshot)?.encode_update_v1()?;
        }
        // Catch up with local typing without decoding the whole document.
        // Clocks are only a hint: a deletion can leave them unchanged.
        let previous = self.verified.take();
        let mut local = None;
        if let Some(copy) = &previous {
            let state = copy.state_vector();
            if state != self.state() {
                local = Some(self.doc.encode_diff_v1(&state.encode_v1()?)?);
            }
        }
        let current = match (previous, local) {
            (Some(copy), Some(delta)) if delta.len() <= nerveboard_core::MAX_UPDATE_BYTES => {
                Some(copy.into_merged(&delta)?)
            }
            (copy, _) => copy,
        };
        let base = match current {
            Some(copy) if copy.snapshot()? == snapshot => copy,
            _ => Verified::from_snapshot(&snapshot)?,
        };
        base.into_merged(update)
    }
}

#[test]
fn split_retries_and_history() -> Result<(), Error> {
    let mut a = Replica::new_note(2);
    let mut b = Replica::try_open(3, &a.snapshot())?;
    b.try_apply(&a.insert("p", 0, "а🚲"))?;
    let (right, split) = a.split_block("p", 1);
    for _ in 0..2 {
        b.try_apply(&split)?;
    }
    b.assert_blocks(&[("p", "а"), (&right, "🚲")]);
    b.try_apply(&a.undo().unwrap())?;
    b.assert_blocks(&[("p", "а🚲")]);
    b.try_apply(&a.redo().unwrap())?;
    b.try_apply(&a.move_before(&right, Some("p")))?;
    let mut note = Verified::from_snapshot(&b.snapshot())?;
    assert_eq!(note.block_ids()?, [right.as_str(), "p"]);
    let join = a.join_previous("p");
    b.try_apply(&join)?;
    note.apply(&join)?;
    assert_eq!(note.block(&right)?.unwrap().text, "🚲а");
    let deletion = a.delete(&[&right]);
    b.try_apply(&deletion)?;
    note.apply(&deletion)?;
    assert!(note.blocks()?.is_empty());
    assert!(note.block(&right)?.is_none());
    let (fresh, input) = a.type_after_deletion("новый");
    note.apply(&input)?;
    assert_eq!(note.block_ids()?, [fresh.as_str()]);
    b.try_apply(&input)?;
    b.try_apply(&input)?;
    assert!(Replica::try_open(2, &b.snapshot()).is_err());
    Replica::try_open(4, &b.snapshot())?.assert_blocks(&[(&fresh, "новый")]);
    Ok(())
}

#[test]
fn concurrent_splits_cannot_claim_the_same_id() -> Result<(), Error> {
    let mut a = Replica::new_note(2);
    let mut b = Replica::new_note(3);
    let text = a.insert("p", 0, "abc");
    b.try_apply(&text)?;
    let id = a.next_id();
    assert_ne!(id, b.next_id());
    let left = a.split("p", 1, &id);
    let right = b.split("p", 2, &id);
    // The forged ID must fail even when its legitimate owner has not arrived.
    let mut receiver = Replica::new_note(4);
    receiver.try_apply(&text)?;
    assert!(matches!(
        receiver.try_apply(&right),
        Err(Error::InvalidNote)
    ));
    receiver.try_apply(&left)?;
    let before = a.snapshot();
    assert!(matches!(a.try_apply(&right), Err(Error::InvalidNote)));
    assert_eq!(a.snapshot(), before);
    a.undo().unwrap();
    a.assert_blocks(&[("p", "abc")]);
    Ok(())
}

#[test]
fn missing_dependency_can_be_retried_without_losing_local_redo() -> Result<(), Error> {
    let mut a = Replica::new_note(2);
    let mut b = Replica::new_note(3);
    a.try_apply(&b.insert("p", 0, "!"))?;
    a.try_apply(&b.undo().unwrap())?;
    let before = b.snapshot();
    let text = a.insert("p", 0, "ab");
    let (_, split) = a.split_block("p", 1);
    assert!(matches!(b.try_apply(&split), Err(Error::Incomplete)));
    assert!(matches!(
        Replica::try_open(4, &split),
        Err(Error::Incomplete)
    ));
    assert_eq!(b.snapshot(), before);
    b.try_apply(&text)?;
    b.try_apply(&split)?;
    b.try_apply(&split)?;
    a.try_apply(&b.redo().unwrap())?;
    assert!(a.layout() == b.layout());
    Ok(())
}

#[test]
fn malformed_records_do_not_reach_the_layout() -> Result<(), Error> {
    let mut a = Replica::new_note(2);
    let mut b = Replica::new_note(3);
    let (right, split) = a.split_block("p", 0);
    b.try_apply(&split)?;
    let before = b.snapshot();
    for (array, value) in [
        (a.roots.clone(), Any::from("moves")),
        (a.roots.clone(), Any::from(right.as_str())),
        (a.roots.clone(), Any::from("p")),
        (a.splits.clone(), Any::from("p")),
        (a.splits.clone(), Any::from(right.as_str())),
        (a.moves.clone(), Any::Array(vec![Any::Null])),
        (
            a.moves.clone(),
            Any::Array(vec!["9.1".into(), encode_pair("p", "p")]),
        ),
        (a.joins.clone(), encode_pair("p", "9.1")),
        (a.deletions.clone(), encode_pair(&right, &right)),
        (a.deletions.clone(), Any::from("p:p")),
    ] {
        let mut bad = Replica::open(5, &before);
        let update = bad.append(array, value).unwrap();
        assert!(matches!(b.try_apply(&update), Err(Error::InvalidNote)));
        assert!(matches!(
            Replica::try_open(6, &bad.snapshot()),
            Err(Error::InvalidNote)
        ));
        assert_eq!(b.snapshot(), before);
    }
    assert!(b.try_apply(&[255]).is_err());
    assert_eq!(b.snapshot(), before);
    Ok(())
}

#[test]
fn inactive_marker_is_still_an_address() -> Result<(), Error> {
    let mut a = Replica::new_note(2);
    let mut b = Replica::new_note(3);
    let (_, split) = a.split_block("p", 0);
    b.try_apply(&split)?;
    b.try_apply(&a.undo().unwrap())?;
    let before = b.snapshot();
    let removal = a.doc.text_remove_root("p", 0, 1)?.unwrap();
    assert!(matches!(
        b.try_apply(&removal.update),
        Err(Error::InvalidNote)
    ));
    assert_eq!(b.snapshot(), before);

    // Both snapshots look valid alone. Neither merge order may lose
    // an address that was present on the other replica.
    let mut intact = Verified::from_snapshot(&before)?;
    let mut removed = Verified::from_snapshot(&a.snapshot())?;
    let without_marker = removed.snapshot()?;
    assert!(matches!(intact.merge(&removed), Err(Error::InvalidNote)));
    assert!(matches!(removed.merge(&intact), Err(Error::InvalidNote)));
    assert_eq!(intact.snapshot()?, before);
    assert_eq!(removed.snapshot()?, without_marker);
    Ok(())
}

#[test]
fn style_records_must_belong_to_their_owner() -> Result<(), Error> {
    let mut a = Replica::new_note(2);
    a.insert("p", 0, "аб");
    let other = a.next_id();
    a.create(&other);
    a.insert(&other, 0, "вг");
    a.set_bold("p", 0..1, true).unwrap();
    let source = a.style_target("bold/p");
    let span = a.values(&source).pop().unwrap();
    let before = a.snapshot();
    let mut b = Replica::try_open(3, &before)?;
    for (key, value) in [
        ("kind/p", Any::from("unknown")),
        ("kind/9.1", Any::from("heading")),
        ("bold/p", encode_pair("p", "p")),
        (&format!("bold/{other}"), span.clone()),
        ("bold/9.1", span),
    ] {
        let mut bad = Replica::open(5, &before);
        let target = bad.style_target(key);
        let update = bad.append(target, value).unwrap();
        assert!(matches!(b.try_apply(&update), Err(Error::InvalidNote)));
        assert!(matches!(
            Replica::try_open(6, &bad.snapshot()),
            Err(Error::InvalidNote)
        ));
        assert_eq!(b.snapshot(), before);
    }
    Ok(())
}

#[test]
fn deletion_can_invalidate_a_checked_copy_without_advancing_clocks() -> Result<(), Error> {
    let mut author = Replica::new_note(2);
    let mut receiver = Replica::new_note(3);
    let (_, split) = author.split_block("p", 0);
    receiver.try_apply(&split)?;
    let clocks = receiver.state();
    // Simulate a broken local edit that removes the marker of an active split.
    receiver.doc.ensure_root("p", super::YTypeKind::Text)?;
    receiver.doc.text_remove_root("p", 0, 1)?;
    assert_eq!(receiver.state(), clocks);
    let before = receiver.snapshot();
    let update = author.insert("p", 0, "!");
    assert!(matches!(
        receiver.try_apply(&update),
        Err(Error::InvalidNote)
    ));
    assert_eq!(receiver.snapshot(), before);
    Ok(())
}

#[test]
fn rejected_merge_does_not_poison_the_next_update() -> Result<(), Error> {
    let mut a = Replica::new_note(2);
    let mut b = Replica::new_note(3);
    b.try_apply(&a.insert("p", 0, "аб"))?;
    let before = b.snapshot();
    let mut bad = Replica::open(4, &before);
    let invalid = bad.append(bad.splits.clone(), "missing").unwrap();
    assert!(matches!(b.try_apply(&invalid), Err(Error::InvalidNote)));
    assert_eq!(b.snapshot(), before);
    let valid = a.insert("p", 1, "!");
    b.try_apply(&valid)?;
    b.try_apply(&valid)?;
    a.try_apply(&b.insert("p", 3, "?"))?;
    b.try_apply(&a.undo().unwrap())?;
    super::assert_replicas(&mut a, &mut b, &[("p", "аб?")]);
    Ok(())
}

#[test]
fn deleted_format_anchors_still_belong_to_the_original_source() -> Result<(), Error> {
    let mut a = Replica::new_note(2);
    a.insert("p", 0, "а🚲б");
    let other = a.next_id();
    a.create(&other);
    a.insert(&other, 0, "вг");
    a.set_bold("p", 1..3, true).unwrap();
    let styles = a.style_target("bold/p");
    let span = a.values(&styles).pop().unwrap();
    let mut b = Replica::try_open(3, &a.snapshot())?;
    b.try_apply(&a.doc.text_remove_root("p", 0, 4)?.unwrap().update)?;
    let before = b.snapshot();
    let wrong = a.style_target(&format!("bold/{other}"));
    let update = a.append(wrong, span).unwrap();
    assert!(matches!(b.try_apply(&update), Err(Error::InvalidNote)));
    assert_eq!(b.snapshot(), before);
    Replica::try_open(4, &before)?;
    Ok(())
}

#[test]
fn block_format_v1() -> Result<(), Error> {
    let mut author = Replica::new_note(7);
    author.insert("p", 0, "Я🚲Б");
    let (right, _) = author.split_block("p", 1);
    let (last, _) = author.split_block(&right, 2);
    author.insert_task("p", 1, uuid::Uuid::from_u128(42));
    author.set_kind(&right, Kind::Heading).unwrap();
    author.set_bold(&right, 0..2, true).unwrap();
    author.move_before(&right, Some("p"));
    author.join_previous("p");
    author.delete(&[&last]);

    let snapshot = include_bytes!("fixtures/note-v1.bin");
    assert_eq!(author.snapshot(), snapshot.as_slice());
    let mut reader = Replica::try_open(8, snapshot)?;
    reader.assert_blocks(&[("7.4", "🚲Я\u{fffc}")]);
    assert_eq!(reader.kind("7.4"), Kind::Heading);
    assert_eq!(reader.content("7.4").bold, vec![0..2]);
    assert_eq!(reader.content("7.4"), author.content(&right));
    assert!(reader.undo().is_none());
    let update = include_bytes!("fixtures/insert-v1.bin");
    assert_eq!(reader.insert("7.4", 0, "!"), update.as_slice());
    for _ in 0..2 {
        author.try_apply(update)?;
    }
    author.assert_blocks(&[("7.4", "!🚲Я\u{fffc}")]);
    author.try_apply(&reader.undo().unwrap())?;
    author.assert_blocks(&[("7.4", "🚲Я\u{fffc}")]);
    author.try_apply(&reader.redo().unwrap())?;
    assert_eq!(reader.content("7.4"), author.content(&right));
    Ok(())
}
