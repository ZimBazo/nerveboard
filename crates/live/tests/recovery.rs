use anyhow::Result;
use nerveboard_core::{MAX_SNAPSHOT_BYTES, MAX_UPDATE_BYTES};
use nerveboard_live::recovery::{DraftSource, RecoveryStop, recover_blocks};
use nerveboard_outbox::StoredChange;
use nerveboard_sync::{Error, blocks};
use uuid::Uuid;

fn stored(update: Vec<u8>) -> StoredChange {
    StoredChange {
        id: Uuid::now_v7(),
        update,
        rejected: false,
    }
}

fn chain() -> Result<(blocks::Editor, Vec<StoredChange>, Uuid)> {
    let mut author = blocks::Editor::new(blocks::Note::new()?, 17)?;
    let task = Uuid::from_u128(123);
    let mut changes = vec![stored(author.insert("p", 0, "я🚲 хвост")?)];
    let (right, split) = author.split("p", 3)?;
    changes.push(stored(split));
    changes.push(stored(author.move_before(&right, Some("p"))?));
    changes.push(stored(author.insert_task(&right, 1, task)?));
    Ok((author, changes, task))
}

fn original(changes: &[StoredChange]) -> Vec<(Uuid, Vec<u8>, bool)> {
    changes
        .iter()
        .map(|c| (c.id, c.update.clone(), c.rejected))
        .collect()
}

#[test]
fn fifo_insert_split_move_task_and_reopen_with_empty_history() -> Result<()> {
    let (author, changes, _) = chain()?;
    let server = blocks::Note::new()?.snapshot()?;
    let before = (server.clone(), original(&changes));
    let recovered = recover_blocks(&server, &changes, None)?;
    assert_eq!(recovered.replay.len(), 4);
    assert!(std::ptr::eq(recovered.replay, changes.as_slice()));
    assert!(recovered.held.is_empty());
    assert!(recovered.blocked.is_none());
    assert!(recovered.draft.is_none());
    let note = blocks::Note::from_snapshot(&recovered.snapshot)?;
    assert_eq!(note.blocks()?, author.note().blocks()?);
    assert_eq!(note.state_vector(), author.note().state_vector());
    assert!(blocks::Editor::new(blocks::Note::from_snapshot(&recovered.snapshot)?, 17).is_err());
    let reopened = blocks::Editor::new(note, 18)?;
    assert!(!reopened.can_undo() && !reopened.can_redo());
    assert!(reopened.selection().is_none());
    assert_eq!((server, original(&changes)), before);
    Ok(())
}

#[test]
fn lost_ack_replays_original_packets_even_when_already_in_server_snapshot() -> Result<()> {
    let (author, changes, _) = chain()?;
    for count in 0..=changes.len() {
        let mut server = blocks::Note::new()?;
        for change in &changes[..count] {
            server.apply(&change.update)?;
        }
        let recovered = recover_blocks(&server.snapshot()?, &changes, None)?;
        assert_eq!(original(recovered.replay), original(&changes));
        assert!(recovered.held.is_empty()); // Inclusion is not an ACK.
        assert_eq!(
            blocks::Note::from_snapshot(&recovered.snapshot)?.blocks()?,
            author.note().blocks()?
        );
        let repeated = recover_blocks(&recovered.snapshot, &changes, None)?;
        assert_eq!(repeated.snapshot, recovered.snapshot);
    }
    Ok(())
}

#[test]
fn server_refusal_holds_entire_tail_including_an_independent_packet() -> Result<()> {
    let (author, mut changes, task) = chain()?;
    changes[1].rejected = true;
    let mut independent = blocks::Editor::new(blocks::Note::new()?, 23)?;
    changes.push(stored(independent.insert("p", 0, "чужое")?));
    let before = original(&changes);
    let server = blocks::Note::new()?.snapshot()?;
    let local = author.note().snapshot()?;
    let recovered = recover_blocks(&server, &changes, Some(&local))?;
    assert_eq!(recovered.replay.len(), 1);
    assert!(matches!(
        recovered.blocked,
        Some(RecoveryStop::ServerRejected)
    ));
    assert!(std::ptr::eq(recovered.held, &changes[1..]));
    assert_eq!(original(recovered.held), before[1..]);
    let draft = recovered.draft.unwrap()?;
    assert_eq!(draft.source, DraftSource::LocalSnapshot);
    assert_eq!(draft.snapshot, local);
    assert_eq!(draft.text, format!(" [task:{task}]хвост\nя🚲"));
    assert_eq!(original(&changes), before);
    // A locally valid merge does not revoke a recorded server rejection.
    let again = recover_blocks(&local, &changes, None)?;
    assert_eq!(again.replay.len(), 1);
    assert_eq!(again.held.len(), 4);
    Ok(())
}

#[test]
fn refused_but_locally_valid_bytes_can_supply_a_readable_full_queue_draft() -> Result<()> {
    let (author, mut changes, task) = chain()?;
    changes[1].rejected = true;
    let recovered = recover_blocks(&[], &changes, None)?;
    let draft = recovered.draft.unwrap()?;
    assert_eq!(draft.source, DraftSource::QueuePrefix { applied: 4 });
    assert_eq!(draft.text, format!(" [task:{task}]хвост\nя🚲"));
    assert_eq!(
        blocks::Note::from_snapshot(&draft.snapshot)?.blocks()?,
        author.note().blocks()?
    );
    assert_eq!(recovered.held.len(), 3); // Draft decoding never releases the tail.
    Ok(())
}

#[test]
fn incomplete_middle_does_not_skip_forward_to_a_later_dependency() -> Result<()> {
    let (_, mut changes, _) = chain()?;
    changes.swap(1, 2); // Move needs the split, even though it appears later.
    let before = original(&changes);
    let recovered = recover_blocks(&[], &changes, None)?;
    assert!(matches!(
        recovered.blocked,
        Some(RecoveryStop::Local(Error::Incomplete))
    ));
    assert_eq!(recovered.replay.len(), 1);
    assert_eq!(original(recovered.held), before[1..]);
    let draft = recovered.draft.unwrap()?;
    assert_eq!(draft.source, DraftSource::QueuePrefix { applied: 1 });
    assert_eq!(draft.text, "я🚲 хвост");
    assert_eq!(draft.snapshot, recovered.snapshot);
    assert_eq!(original(&changes), before);
    Ok(())
}

#[test]
fn invalid_and_oversized_middle_keep_original_bytes_and_readable_local_snapshot() -> Result<()> {
    let (author, changes, task) = chain()?;
    let local = author.note().snapshot()?;
    for invalid in [
        Vec::new(),
        vec![255],
        // Valid Yjs V1 Y.Text "default", not the block schema.
        b"\x01\x01\x7e\x00\x04\x01\x07default\x01x\x00".to_vec(),
        vec![0; MAX_UPDATE_BYTES + 1],
    ] {
        let queue = vec![
            stored(changes[0].update.clone()),
            stored(invalid.clone()),
            stored(changes[1].update.clone()),
        ];
        let before = original(&queue);
        let recovered = recover_blocks(&[], &queue, Some(&local))?;
        assert_eq!(recovered.replay.len(), 1);
        assert_eq!(original(recovered.held), before[1..]);
        if invalid.len() > MAX_UPDATE_BYTES {
            assert!(matches!(
                recovered.blocked,
                Some(RecoveryStop::Local(Error::UpdateTooLarge { .. }))
            ));
        } else {
            assert!(matches!(recovered.blocked, Some(RecoveryStop::Local(_))));
        }
        let draft = recovered.draft.unwrap()?;
        assert_eq!(draft.snapshot, local);
        assert!(draft.text.contains(&format!("[task:{task}]")));
        assert_eq!(original(&queue), before);
        let partial = recover_blocks(&[], &queue, None)?.draft.unwrap()?;
        assert_eq!(partial.source, DraftSource::QueuePrefix { applied: 1 });
        assert_eq!(partial.text, "я🚲 хвост");
    }
    Ok(())
}

#[test]
fn invalid_local_draft_does_not_destroy_recovery_or_claim_complete_text() -> Result<()> {
    let (_, mut changes, _) = chain()?;
    changes[1].rejected = true;
    let invalid = vec![255];
    let recovered = recover_blocks(&[], &changes, Some(&invalid))?;
    assert_eq!(recovered.replay.len(), 1);
    assert_eq!(recovered.held.len(), 3);
    assert!(recovered.draft.unwrap().is_err());
    assert_eq!(invalid, [255]);
    Ok(())
}

#[test]
fn invalid_server_snapshot_is_an_error_even_for_an_empty_queue() -> Result<()> {
    for bytes in [vec![255], vec![0; MAX_SNAPSHOT_BYTES + 1]] {
        let before = bytes.clone();
        assert!(recover_blocks(&bytes, &[], None).is_err());
        assert_eq!(bytes, before);
    }
    let recovered = recover_blocks(&[], &[], None)?;
    assert_eq!(
        blocks::Note::from_snapshot(&recovered.snapshot)?.block_ids()?,
        ["p"]
    );
    Ok(())
}

#[test]
fn exact_update_limit_is_replayable_and_refusal_at_each_position_keeps_a_partition() -> Result<()> {
    let mut probe = blocks::Editor::new(blocks::Note::new()?, 17)?;
    let text = "x".repeat(MAX_UPDATE_BYTES - 128);
    let overhead = probe.insert("p", 0, &text)?.len() - text.len();
    let mut author = blocks::Editor::new(blocks::Note::new()?, 17)?;
    let update = author.insert("p", 0, &"x".repeat(MAX_UPDATE_BYTES - overhead))?;
    assert_eq!(update.len(), MAX_UPDATE_BYTES);
    let queue = [stored(update)];
    assert_eq!(recover_blocks(&[], &queue, None)?.replay.len(), 1);

    for stop in 0..4 {
        let (_, mut changes, _) = chain()?;
        changes[stop].rejected = true;
        let before = original(&changes);
        let recovered = recover_blocks(&[], &changes, None)?;
        assert_eq!(recovered.replay.len(), stop);
        assert_eq!(recovered.held.len(), changes.len() - stop);
        let preserved = original(recovered.replay)
            .into_iter()
            .chain(original(recovered.held))
            .collect::<Vec<_>>();
        assert_eq!(preserved, before);
    }
    Ok(())
}

#[test]
fn literal_object_replacement_character_is_not_misreported_as_a_task() -> Result<()> {
    let mut author = blocks::Editor::new(blocks::Note::new()?, 17)?;
    let mut change = stored(author.insert("p", 0, "🚲\u{fffc}")?);
    change.rejected = true;
    let task = Uuid::from_u128(124);
    let queue = [change, stored(author.insert_task("p", 3, task)?)];
    let recovered = recover_blocks(&[], &queue, None)?;
    assert_eq!(
        recovered.draft.unwrap()?.text,
        format!("🚲\u{fffc}[task:{task}]")
    );
    Ok(())
}

#[test]
fn competing_for_snapshot_space_holds_accepted_local_input_and_its_dependencies() -> Result<()> {
    let mut seed = blocks::Editor::new(blocks::Note::new()?, 11)?;
    let mut remaining = MAX_SNAPSHOT_BYTES - 4096;
    while remaining != 0 {
        let size = remaining.min(MAX_UPDATE_BYTES - 1024);
        seed.insert("p", 0, &"a".repeat(size))?;
        remaining -= size;
    }
    let base = seed.note().snapshot()?;
    let mut author = blocks::Editor::new(blocks::Note::from_snapshot(&base)?, 17)?;
    let mut peer = blocks::Editor::new(blocks::Note::from_snapshot(&base)?, 23)?;
    let changes = [
        stored(author.insert("p", 0, "я")?),
        stored(author.insert("p", 0, &"b".repeat(2500))?),
        stored(author.insert_task("p", 0, Uuid::from_u128(125))?),
    ];
    peer.insert("p", 0, &"c".repeat(2500))?;
    let server = peer.note().snapshot()?;
    let local = author.note().snapshot()?;
    let before = (server.clone(), local.clone(), original(&changes));
    let recovered = recover_blocks(&server, &changes, Some(&local))?;
    assert_eq!(recovered.replay.len(), 1);
    assert_eq!(recovered.held.len(), 2);
    assert!(matches!(
        recovered.blocked,
        Some(RecoveryStop::Local(Error::SnapshotTooLarge { .. }))
    ));
    let draft = recovered.draft.unwrap()?;
    assert_eq!(draft.snapshot, local);
    assert!(
        draft
            .text
            .starts_with("[task:00000000-0000-0000-0000-00000000007d]bbb")
    );
    assert_eq!((server, local, original(&changes)), before);
    Ok(())
}
