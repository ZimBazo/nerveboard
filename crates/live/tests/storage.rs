use std::time::Duration;

use anyhow::Result;
use nerveboard_core::ClientMessage;
use nerveboard_live::{
    BlockStorage,
    recovery::{DraftSource, RecoveryStop, recover_blocks},
};
use nerveboard_outbox::{Outbox, Scope};
use nerveboard_sync::blocks;
use tempfile::tempdir;
use tokio::{sync::mpsc, time::timeout};
use uuid::Uuid;

const LIMIT: Duration = Duration::from_secs(5);

fn scope() -> Scope {
    Scope {
        server: "https://synthetic.example/board".into(),
        user_id: Uuid::from_u128(1),
        page_id: Uuid::from_u128(2),
    }
}

fn push(update: Vec<u8>) -> ClientMessage {
    ClientMessage::Push {
        change_id: Uuid::now_v7(),
        update,
    }
}

fn packet(push: &ClientMessage) -> (Uuid, Vec<u8>) {
    let ClientMessage::Push { change_id, update } = push;
    (*change_id, update.clone())
}

#[tokio::test]
async fn fifo_drop_reopen_keeps_every_accepted_command_and_original_packet() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.sqlite3");
    let (outgoing, mut sent) = mpsc::unbounded_channel();
    let storage = BlockStorage::new(path.clone(), scope(), outgoing.clone());
    assert!(storage.restore().await?.changes.is_empty());
    let mut editor = blocks::Editor::new(blocks::Note::new()?, 17)?;
    let mut expected = Vec::new();
    let first = push(editor.insert("p", 0, "я🚲 хвост")?);
    expected.push(packet(&first));
    storage.enqueue(first, editor.note().snapshot()?);
    let (right, split) = editor.split("p", 3)?;
    let split = push(split);
    expected.push(packet(&split));
    storage.enqueue(split, editor.note().snapshot()?);
    let move_block = push(editor.move_before(&right, Some("p"))?);
    expected.push(packet(&move_block));
    storage.enqueue(move_block, editor.note().snapshot()?);
    let task = Uuid::from_u128(123);
    let link = push(editor.insert_task(&right, 1, task)?);
    expected.push(packet(&link));
    let local = editor.note().snapshot()?;
    storage.enqueue(link, local.clone());
    // No await/flush between final enqueue, drop and new restore.
    drop(storage);
    let reopened = BlockStorage::new(path.clone(), scope(), outgoing);
    let state = timeout(LIMIT, reopened.restore()).await??;
    assert_eq!(
        state
            .changes
            .iter()
            .map(|c| (c.id, c.update.clone()))
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(state.snapshot.as_ref().unwrap().bytes, local);
    for expected in &expected {
        let actual = timeout(LIMIT, sent.recv()).await?.unwrap();
        assert_eq!(&packet(&actual), expected);
    }
    // A delivered transport message always has a complete durable pair.
    assert_eq!(Outbox::open(&path)?.restore_local(&scope())?, state);
    reopened.reject(expected[1].0);
    let paused = timeout(LIMIT, reopened.restore()).await??;
    let snapshot = paused.snapshot.as_ref().unwrap();
    let recovered = recover_blocks(&[], &paused.changes, Some(&snapshot.bytes))?;
    assert_eq!(recovered.replay.len(), 1);
    assert_eq!(recovered.held.len(), 3);
    assert!(matches!(
        recovered.blocked,
        Some(RecoveryStop::ServerRejected)
    ));
    let draft = recovered.draft.unwrap()?;
    assert_eq!(draft.source, DraftSource::LocalSnapshot);
    assert_eq!(draft.text, format!(" [task:{task}]хвост\nя🚲"));
    reopened
        .save_draft(snapshot.version, draft.text.clone())
        .await?;
    reopened.ack(expected[0].0).await?;
    drop(reopened);
    let disk = Outbox::open(&path)?.restore_local(&scope())?;
    assert_eq!(disk.changes, paused.changes[1..]);
    let snapshot = disk.snapshot.unwrap();
    assert_eq!(snapshot.bytes, local);
    assert_eq!(snapshot.draft, Some(draft.text));
    let recovery = recover_blocks(&[], &disk.changes, Some(&snapshot.bytes))?;
    assert!(recovery.replay.is_empty());
    assert_eq!(recovery.held.len(), 3);
    assert_eq!(recovery.draft.unwrap()?.snapshot, local);
    assert!(!dir.path().join("drafts").exists());
    Ok(())
}

#[tokio::test]
async fn stale_writer_sends_nothing_and_stops_dependent_jobs() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.sqlite3");
    let (outgoing, mut sent) = mpsc::unbounded_channel();
    let storage = BlockStorage::new(path.clone(), scope(), outgoing);
    storage.restore().await?;
    let mut editor = blocks::Editor::new(blocks::Note::new()?, 17)?;
    // Another writer advances this scope after our restore. The stale snapshot
    // must fail atomically instead of replacing that writer's full local state.
    let disk = Outbox::open(&path)?;
    disk.enqueue_with_snapshot(&scope(), Uuid::now_v7(), &[1], &[11], None)?;
    let before = disk.restore_local(&scope())?;
    storage.enqueue(
        push(editor.insert("p", 0, "first")?),
        editor.note().snapshot()?,
    );
    storage.enqueue(
        push(editor.insert("p", 5, " dependent")?),
        editor.note().snapshot()?,
    );
    let error = timeout(LIMIT, storage.failed()).await?;
    assert!(error.contains("Stale local snapshot"));
    assert!(timeout(LIMIT, storage.restore()).await?.is_err());
    assert!(sent.try_recv().is_err());
    assert_eq!(disk.restore_local(&scope())?, before);
    Ok(())
}

#[tokio::test]
async fn sqlite_write_failure_never_sends_or_leaves_a_partial_pair() -> Result<()> {
    for existing in [false, true] {
        let dir = tempdir()?;
        let path = dir.path().join("outbox.db");
        let (outgoing, mut sent) = mpsc::unbounded_channel();
        let storage = BlockStorage::new(path.clone(), scope(), outgoing);
        storage.restore().await?;
        let mut editor = blocks::Editor::new(blocks::Note::new()?, 17)?;
        if existing {
            storage.enqueue(
                push(editor.insert("p", 0, "seed")?),
                editor.note().snapshot()?,
            );
            timeout(LIMIT, sent.recv()).await?.unwrap();
        }
        let disk = Outbox::open(&path)?;
        let before = disk.restore_local(&scope())?;
        let sql = rusqlite::Connection::open(&path)?;
        let operation = if existing { "UPDATE" } else { "INSERT" };
        sql.execute_batch(&format!("CREATE TRIGGER fault AFTER {operation} ON outbox_local BEGIN SELECT RAISE(FAIL, 'injected write failure'); END;"))?;
        storage.enqueue(
            push(editor.insert("p", 0, "failed")?),
            editor.note().snapshot()?,
        );
        storage.enqueue(
            push(editor.insert("p", 0, "dependent")?),
            editor.note().snapshot()?,
        );
        let error = timeout(LIMIT, storage.failed()).await?;
        assert!(error.contains("Saving block change and local snapshot"));
        assert!(error.contains("injected write failure"));
        assert!(timeout(LIMIT, storage.restore()).await?.is_err());
        assert!(sent.try_recv().is_err());
        drop(storage);
        assert_eq!(disk.restore_local(&scope())?, before);
        drop(disk);
        assert_eq!(Outbox::open(&path)?.restore_local(&scope())?, before);
    }
    Ok(())
}

#[tokio::test]
async fn open_failure_and_missing_restore_never_reach_transport() -> Result<()> {
    let dir = tempdir()?;
    let blocked = dir.path().join("not-a-directory");
    std::fs::write(&blocked, "synthetic")?;
    let (outgoing, mut sent) = mpsc::unbounded_channel();
    let storage = BlockStorage::new(blocked.join("outbox.db"), scope(), outgoing.clone());
    storage.enqueue(push(vec![1]), vec![11]);
    assert!(
        timeout(LIMIT, storage.failed())
            .await?
            .contains("outbox directory")
    );
    assert!(sent.try_recv().is_err());
    let path = dir.path().join("outbox.db");
    let missing = BlockStorage::new(path.clone(), scope(), outgoing);
    missing.enqueue(push(vec![2]), vec![22]);
    assert!(
        timeout(LIMIT, missing.failed())
            .await?
            .contains("Restore local block state")
    );
    assert!(sent.try_recv().is_err());
    assert!(
        Outbox::open(&path)?
            .restore_local(&scope())?
            .snapshot
            .is_none()
    );
    Ok(())
}

#[tokio::test]
async fn clean_snapshot_recovers_without_personal_history_after_ack_and_reopen() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (outgoing, mut sent) = mpsc::unbounded_channel();
    let storage = BlockStorage::new(path.clone(), scope(), outgoing);
    storage.restore().await?;
    let mut author = blocks::Editor::new(blocks::Note::new()?, 17)?;
    let push = push(author.insert("p", 0, "чистый 🚲")?);
    let id = packet(&push).0;
    let local = author.note().snapshot()?;
    storage.enqueue(push, local.clone());
    timeout(LIMIT, sent.recv()).await?.unwrap();
    storage.ack(id).await?;
    drop(storage);
    let state = Outbox::open(&path)?.restore_local(&scope())?;
    assert!(state.changes.is_empty());
    assert_eq!(state.snapshot.as_ref().unwrap().bytes, local);
    // The server supplies confirmed state; local snapshots are draft-only,
    // never a replacement for fresh server state during normal recovery.
    let recovered = recover_blocks(
        &local,
        &state.changes,
        state.snapshot.as_ref().map(|s| s.bytes.as_slice()),
    )?;
    assert!(recovered.held.is_empty() && recovered.replay.is_empty());
    let mut editor = blocks::Editor::new(blocks::Note::from_snapshot(&recovered.snapshot)?, 18)?;
    assert_eq!(editor.note().blocks()?, author.note().blocks()?);
    assert!(!editor.can_undo() && !editor.can_redo());
    assert!(editor.selection().is_none());
    assert!(editor.undo()?.is_none() && editor.redo()?.is_none());
    Ok(())
}
