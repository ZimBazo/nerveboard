use super::*;
use std::{env, path::Path, process::Command};

use nerveboard_outbox::LocalState;
use rusqlite::Connection;
use tempfile::tempdir;

#[path = "bold.rs"]
mod bold;
#[path = "rejection.rs"]
mod rejection;
#[path = "structure.rs"]
mod structure;

async fn server() -> Result<(Server, Scope)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let page = Uuid::now_v7();
    let scope = Scope {
        server: format!("http://{}", listener.local_addr()?),
        user_id: Uuid::now_v7(),
        page_id: page,
    };
    Ok((Server { listener, page }, scope))
}

fn open(scope: &Scope, path: &Path, access: BlockAccess) -> Result<LiveNote> {
    Ok(LiveNote::open_blocks_persistent(
        Client::new(&scope.server)?,
        &Handle::current(),
        access,
        scope.clone(),
        path.to_owned(),
    ))
}

fn insert(live: &LiveNote, at: u64, text: &str) -> Result<LiveState> {
    let state = live.state();
    run(
        live,
        &state,
        BlockCommand::Insert {
            at: caret(live, &state, "p", at)?.head,
            text: text.into(),
        },
    )
}

fn packets(local: &LocalState) -> Vec<(Uuid, Vec<u8>)> {
    local
        .changes
        .iter()
        .map(|c| (c.id, c.update.clone()))
        .collect()
}

async fn wait_for_fifo(db: &Outbox, scope: &Scope, count: usize) -> Result<LocalState> {
    timeout(LIMIT, async {
        loop {
            let disk = db.restore_local(scope)?;
            if disk.changes.len() == count {
                return Ok(disk);
            }
            tokio::task::yield_now().await;
        }
    })
    .await?
}

async fn refused(socket: &mut Socket, code: &str) -> Result<()> {
    send(
        socket,
        ServerMessage::Error {
            error: ApiError {
                code: code.into(),
                message: "refused".into(),
            },
        },
    )
    .await
}

#[tokio::test]
async fn immediate_drop_reopen_and_lost_ack_keep_exact_fifo_snapshot_and_empty_history()
-> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    wait(&live, |s| s.ready).await;
    insert(&live, 0, "я🚲")?;
    insert(&live, 3, " хвост")?;
    insert(&live, 9, "!")?;
    // No await between the accepted commands, drop, and reopen.
    drop(live);
    drop(socket);
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    socket = server.snapshot(0, vec![]).await?;
    let state = wait(&live, |s| s.ready).await;
    assert_eq!(texts(&state), ["я🚲 хвост!"]);
    assert_eq!(state.pending, 3);
    assert_eq!(state.held, 0);
    assert!(!view(&state).can_undo && !view(&state).can_redo);
    assert!(view(&state).selection.is_none());
    let db = Outbox::open(&path)?;
    let local = db.restore_local(&scope)?;
    let expected = packets(&local);
    assert_eq!(expected.len(), 3);
    let stored_snapshot = local.snapshot.unwrap().bytes;
    assert_eq!(
        BlockNote::from_snapshot(&stored_snapshot)?.blocks()?,
        view(&state).blocks.as_ref()
    );
    assert_eq!(push(&mut socket).await?, expected[0]);
    no_push(&mut socket).await; // No pipelining across a possible refusal.
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    peer.apply(&expected[0].1)?;
    // Server committed the first packet, but its ACK is lost across a restart.
    drop(live);
    drop(socket);
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(1, peer.note().snapshot()?).await?;
    let restored = wait(&live, |s| s.ready).await;
    assert_eq!(restored.pending, 3); // Presence in snapshot is NOT confirmation.
    assert_eq!(texts(&restored), ["я🚲 хвост!"]);
    for (index, packet) in expected.iter().enumerate() {
        assert_eq!(&push(&mut socket).await?, packet);
        // Check the atomic disk pair before the mock acknowledges transmission.
        let disk = db.restore_local(&scope)?;
        assert_eq!(packets(&disk), expected[index..]);
        assert_eq!(disk.snapshot.unwrap().bytes, stored_snapshot);
        peer.apply(&packet.1)?;
        applied(&mut socket, (index + 1) as i64, packet.clone()).await?;
    }
    let synced = wait(&live, |s| s.pending == 0).await;
    assert_eq!(view(&synced).blocks.as_ref(), peer.note().blocks()?);
    assert!(!view(&synced).can_undo);
    assert!(db.restore_local(&scope)?.changes.is_empty());
    // A fully ACKed local snapshot must not replace newer server state on open.
    drop(live);
    drop(socket);
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(4, BlockNote::new()?.snapshot()?).await?;
    assert_eq!(texts(&wait(&live, |s| s.ready).await), [""]);
    no_push(&mut socket).await;
    Ok(())
}

#[tokio::test]
async fn persistent_reconnect_retains_replica_undo_and_exact_retry() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    wait(&live, |s| s.ready).await;
    insert(&live, 0, "мой")?;
    let lost = push(&mut socket).await?;
    let disk = Outbox::open(&path)?.restore_local(&scope)?;
    assert_eq!(packets(&disk), std::slice::from_ref(&lost));
    assert_eq!(
        BlockNote::from_snapshot(&disk.snapshot.unwrap().bytes)?.blocks()?,
        view(&live.state()).blocks.as_ref()
    );
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    peer.apply(&lost.1)?;
    drop(socket);
    wait(&live, |s| !s.connected).await;
    insert(&live, 3, "!")?;
    peer.insert("p", 3, " чужой")?;
    let mut socket = server.snapshot(2, peer.note().snapshot()?).await?;
    assert_eq!(push(&mut socket).await?, lost);
    applied(&mut socket, 1, lost).await?;
    let next = push(&mut socket).await?;
    peer.apply(&next.1)?;
    applied(&mut socket, 3, next).await?;
    let joined = wait(&live, |s| s.connected && s.pending == 0).await;
    assert!(view(&joined).can_undo);
    let undone = run(&live, &joined, BlockCommand::Undo)?;
    peer.apply(&push(&mut socket).await?.1)?;
    assert_eq!(view(&undone).blocks.as_ref(), peer.note().blocks()?);
    assert_eq!(texts(&undone), ["мой чужой"]);
    // Editor::apply/merge would reject advancing a different/occupied local ID;
    // successful local undo after reconnect also exercises that same identity.
    Ok(())
}

#[tokio::test]
async fn refusal_in_middle_pauses_owner_drains_all_accepted_jobs_and_holds_tail_after_restart()
-> Result<()> {
    for code in [
        "invalid_update",
        "page_full",
        "page_archived",
        "forbidden",
        "internal_error",
    ] {
        let dir = tempdir()?;
        let path = dir.path().join("outbox.db");
        let (server, scope) = server().await?;
        let live = open(&scope, &path, BlockAccess::ReadWrite)?;
        let task = Uuid::from_u128(456);
        let mut peer = Editor::new(BlockNote::new()?, 42)?;
        peer.insert_task("p", 0, task)?;
        let mut socket = server.snapshot(0, peer.note().snapshot()?).await?;
        wait(&live, |s| s.ready).await;
        insert(&live, 0, "prefix")?;
        let first = push(&mut socket).await?;
        peer.apply(&first.1)?;
        applied(&mut socket, 1, first).await?;
        wait(&live, |s| s.pending == 0).await;
        insert(&live, 6, " rejected")?;
        let middle = push(&mut socket).await?;
        // Queue a burst without yielding. The pause must wait for these jobs,
        // not just for the packet already received by the transport.
        for _ in 0..20 {
            insert(&live, 0, "🚲")?;
        }
        refused(&mut socket, code).await?;
        let paused = wait(&live, |s| !s.ready).await;
        assert_eq!(paused.pending, 21);
        assert_eq!(paused.held, 21);
        assert!(view(&paused).can_undo);
        assert!(paused.error.as_deref().unwrap().contains("refused"));
        assert!(run(&live, &paused, BlockCommand::Undo).is_err());
        let saved = wait(&live, |s| s.draft_durable).await;
        for command in formatting_and_key_commands(caret(&live, &saved, "p", 0)?) {
            assert!(run(&live, &saved, command).is_err());
            assert_eq!(live.state(), saved);
        }
        let db = Outbox::open(&path)?;
        let disk = db.restore_local(&scope)?;
        let review = saved.rejection.as_ref().unwrap();
        assert_eq!(review.changes(), disk.changes);
        assert_eq!(Some(review.draft()), saved.draft.as_deref());
        assert_eq!(disk.changes.len(), 21);
        assert_eq!(disk.changes[0].id, middle.0);
        assert_eq!(disk.changes[0].update, middle.1);
        assert!(disk.changes[0].rejected);
        assert!(disk.changes[1..].iter().all(|c| !c.rejected));
        let snapshot = disk.snapshot.as_ref().unwrap();
        assert_eq!(
            BlockNote::from_snapshot(&snapshot.bytes)?.blocks()?,
            view(&saved).blocks.as_ref()
        );
        let Some(text) = saved.draft else {
            panic!("missing readable draft")
        };
        assert_eq!(snapshot.draft.as_deref(), Some(text.as_ref()));
        assert!(text.contains(&format!("[task:{task}]")));
        assert_eq!(
            db.block_profile_status(&scope.server, scope.user_id)?
                .pending,
            21
        );
        drop(live);
        drop(socket);
        let live = open(&scope, &path, BlockAccess::ReadWrite)?;
        let mut socket = server.snapshot(1, peer.note().snapshot()?).await?;
        let restored = wait(&live, |s| s.blocks.is_some()).await;
        assert!(!restored.ready && !restored.connected);
        assert_eq!((restored.pending, restored.held), (21, 21));
        assert!(
            restored
                .error
                .as_deref()
                .unwrap()
                .contains("recorded server refusal")
        );
        assert_eq!(restored.draft, Some(text));
        assert!(restored.draft_durable);
        assert!(!view(&restored).can_undo && !view(&restored).can_redo);
        assert_eq!(db.restore_local(&scope)?, disk);
        // Closing without another Push is stronger than merely a short timeout.
        let closed = timeout(LIMIT, socket.next()).await?;
        assert!(matches!(
            closed,
            None | Some(Err(_) | Ok(Message::Close(_)))
        ));
    }
    Ok(())
}

#[tokio::test]
async fn recovery_sends_only_prefix_keeps_independent_tail_and_task_uuid_in_sqlite_draft()
-> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let db = Outbox::open(&path)?;
    let mut author = Editor::new(BlockNote::new()?, 17)?;
    let task = Uuid::from_u128(123);
    let mut version = None;
    let mut expected = Vec::new();
    for index in 0..3 {
        let update = match index {
            0 => author.insert("p", 0, "draft ")?,
            1 => author.insert_task("p", 6, task)?,
            _ => author.insert("p", 7, " tail")?,
        };
        let id = Uuid::now_v7();
        version = Some(db.enqueue_with_snapshot(
            &scope,
            id,
            &update,
            &author.note().snapshot()?,
            version,
        )?);
        expected.push((id, update));
    }
    let mut independent = Editor::new(BlockNote::new()?, 18)?;
    let update = independent.insert("p", 0, "independent ")?;
    author.apply(&update)?;
    let id = Uuid::now_v7();
    db.enqueue_with_snapshot(&scope, id, &update, &author.note().snapshot()?, version)?;
    expected.push((id, update));
    db.reject(&scope, expected[1].0)?;
    let before = db.restore_local(&scope)?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    let restored = wait(&live, |s| s.blocks.is_some()).await;
    assert_eq!((restored.pending, restored.held), (4, 3));
    assert!(restored.rejection.is_none());
    assert!(!restored.ready);
    assert_eq!(texts(&restored), ["draft "]);
    assert_eq!(push(&mut socket).await?, expected[0]);
    // Forged ACK for a held/never-sent independent tail is NOT a confirmation.
    applied(&mut socket, 9, expected[3].clone()).await?;
    let unchanged = wait(&live, |s| s.revision == 9).await;
    assert!(unchanged.rejection.is_none());
    assert_eq!((unchanged.pending, unchanged.held), (4, 3));
    assert_eq!(packets(&db.restore_local(&scope)?), expected);
    applied(&mut socket, 1, expected[0].clone()).await?;
    let held = wait(&live, |s| s.pending == 3 && s.rejection.is_some()).await;
    assert!(!held.ready && held.held == 3);
    let saved = db.restore_local(&scope)?;
    assert_eq!(saved.changes, before.changes[1..]);
    assert_eq!(held.rejection.as_ref().unwrap().changes(), saved.changes);
    assert_eq!(
        saved.snapshot.as_ref().unwrap().bytes,
        before.snapshot.unwrap().bytes
    );
    let text = saved.snapshot.unwrap().draft.unwrap();
    assert!(text.contains(&format!("[task:{task}]")));
    assert_eq!(held.draft, Some(text.clone().into()));
    drop(live);
    drop(socket);
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut server_note = BlockNote::new()?;
    server_note.apply(&expected[0].1)?;
    let mut socket = server.snapshot(1, server_note.snapshot()?).await?;
    let state = wait(&live, |s| s.blocks.is_some()).await;
    assert_eq!((state.pending, state.held), (3, 3));
    assert_eq!(state.draft, Some(text.into()));
    assert!(matches!(
        timeout(LIMIT, socket.next()).await?,
        None | Some(Err(_) | Ok(Message::Close(_)))
    ));
    Ok(())
}

#[tokio::test]
async fn ack_for_a_queued_but_unsent_packet_does_not_remove_it_or_confirm_snapshot_recovery()
-> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    wait(&live, |s| s.ready).await;
    insert(&live, 0, "first")?;
    let first = push(&mut socket).await?;
    insert(&live, 5, " second")?;
    let db = Outbox::open(&path)?;
    let second = packets(&wait_for_fifo(&db, &scope, 2).await?)[1].clone();
    applied(&mut socket, 8, second.clone()).await?;
    let state = wait(&live, |s| s.revision == 8).await;
    assert_eq!(state.pending, 2);
    assert_eq!(
        packets(&db.restore_local(&scope)?),
        [first.clone(), second.clone()]
    );
    no_push(&mut socket).await;
    applied(&mut socket, 1, first.clone()).await?;
    assert_eq!(push(&mut socket).await?, second);
    applied(&mut socket, 1, first).await?; // A duplicate is remote input, not ACK.
    applied(&mut socket, 2, second).await?;
    let synced = wait(&live, |s| s.pending == 0).await;
    assert_eq!(texts(&synced), ["first second"]);
    assert_eq!(synced.revision, 8);
    assert!(db.restore_local(&scope)?.changes.is_empty());
    Ok(())
}

#[tokio::test]
async fn legacy_queue_is_held_without_adoption_and_read_only_never_replays_saved_bytes()
-> Result<()> {
    for legacy in [false, true] {
        let dir = tempdir()?;
        let path = dir.path().join("outbox.db");
        let (server, scope) = server().await?;
        let db = Outbox::open(&path)?;
        let mut author = Editor::new(BlockNote::new()?, 17)?;
        let packet = (Uuid::now_v7(), author.insert("p", 0, "local")?);
        if legacy {
            // Deliberately corrupt the pair contract, without a legacy writer API.
            Connection::open(&path)?.execute(
                "INSERT INTO outbox(server,user_id,page_id,change_id,update_data) VALUES (?1,?2,?3,?4,?5)",
                (&scope.server, scope.user_id, scope.page_id, packet.0, &packet.1),
            )?;
        } else {
            db.enqueue_with_snapshot(
                &scope,
                packet.0,
                &packet.1,
                &author.note().snapshot()?,
                None,
            )?;
        }
        let before = db.restore_local(&scope)?;
        let live = open(
            &scope,
            &path,
            if legacy {
                BlockAccess::ReadWrite
            } else {
                BlockAccess::ReadOnly
            },
        )?;
        let mut socket = server.snapshot(0, vec![]).await?;
        let state = wait(&live, |s| s.blocks.is_some()).await;
        assert_eq!((state.pending, state.held), (1, 1));
        assert!(!state.ready);
        assert!(state.error.is_some());
        assert!(run(&live, &state, BlockCommand::Undo).is_err());
        assert!(matches!(
            timeout(LIMIT, socket.next()).await?,
            None | Some(Err(_) | Ok(Message::Close(_)))
        ));
        let after = db.restore_local(&scope)?;
        assert_eq!(after.changes, before.changes);
        assert_eq!(
            after.snapshot.as_ref().map(|s| &s.bytes),
            before.snapshot.as_ref().map(|s| &s.bytes)
        );
        if legacy {
            assert!(after.snapshot.is_none());
        }
    }
    Ok(())
}

#[tokio::test]
async fn refusal_commits_even_if_owner_drops_without_consuming_pause() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    wait(&live, |s| s.ready).await;
    insert(&live, 0, "refused")?;
    let packet = push(&mut socket).await?;
    insert(&live, 7, " tail")?;
    refused(&mut socket, "page_full").await?;
    let db = Outbox::open(&path)?;
    // Do not poll LiveNote: transport is waiting for the owner's pause signal.
    timeout(LIMIT, async {
        loop {
            if db.restore_local(&scope).unwrap().changes[0].rejected {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    drop(live);
    drop(socket);
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    let state = wait(&live, |s| s.blocks.is_some() && s.draft_durable).await;
    assert_eq!((state.pending, state.held), (2, 2));
    assert_eq!(state.draft, Some("refused tail".into()));
    assert!(!state.ready && !view(&state).can_undo);
    let local = db.restore_local(&scope)?;
    assert_eq!(
        (local.changes[0].id, &local.changes[0].update),
        (packet.0, &packet.1)
    );
    assert!(local.changes[0].rejected);
    assert!(matches!(
        timeout(LIMIT, socket.next()).await?,
        None | Some(Err(_) | Ok(Message::Close(_)))
    ));
    Ok(())
}

#[tokio::test]
async fn draft_write_failure_keeps_readable_memory_and_original_held_fifo_without_transmission()
-> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let db = Outbox::open(&path)?;
    let mut author = Editor::new(BlockNote::new()?, 17)?;
    let update = author.insert("p", 0, "readable")?;
    let id = Uuid::now_v7();
    db.enqueue_with_snapshot(&scope, id, &update, &author.note().snapshot()?, None)?;
    db.reject(&scope, id)?;
    let before = db.restore_local(&scope)?;
    let sql = rusqlite::Connection::open(&path)?;
    sql.execute_batch("CREATE TRIGGER draft_fault AFTER UPDATE OF draft ON outbox_local BEGIN SELECT RAISE(FAIL, 'injected draft failure'); END;")?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    let state = wait(&live, |s| {
        s.error
            .as_deref()
            .is_some_and(|e| e.contains("injected draft failure"))
    })
    .await;
    assert!(state.rejection.is_none());
    assert_eq!((state.pending, state.held), (1, 1));
    assert!(!state.ready && !state.draft_durable);
    assert_eq!(state.draft, Some("readable".into()));
    assert_eq!(db.restore_local(&scope)?, before);
    assert!(matches!(
        timeout(LIMIT, socket.next()).await?,
        None | Some(Err(_) | Ok(Message::Close(_)))
    ));
    Ok(())
}

#[tokio::test]
async fn persistent_scope_isolation_on_server_user_and_page() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (mut server, scope) = server().await?;
    let mut scopes = [scope.clone(), scope.clone(), scope.clone(), scope.clone()];
    scopes[1].server.push_str("/other");
    scopes[2].user_id = Uuid::now_v7();
    scopes[3].page_id = Uuid::now_v7();
    let db = Outbox::open(&path)?;
    let mut originals = Vec::new();
    for (index, scope) in scopes.iter().enumerate() {
        let mut author = Editor::new(BlockNote::new()?, 17)?;
        let packet = (
            Uuid::now_v7(),
            author.insert("p", 0, &format!("scope-{index}"))?,
        );
        db.enqueue_with_snapshot(scope, packet.0, &packet.1, &author.note().snapshot()?, None)?;
        originals.push(packet);
    }
    for (index, scope) in scopes.iter().enumerate() {
        server.page = scope.page_id;
        let live = open(scope, &path, BlockAccess::ReadWrite)?;
        let mut socket = server.snapshot(0, vec![]).await?;
        let state = wait(&live, |s| s.ready).await;
        assert_eq!(texts(&state), [format!("scope-{index}")]);
        assert_eq!(state.pending, 1);
        assert_eq!(push(&mut socket).await?, originals[index]);
        applied(&mut socket, 1, originals[index].clone()).await?;
        wait(&live, |s| s.pending == 0).await;
        for (other, scope) in scopes.iter().enumerate() {
            let disk = db.restore_local(scope)?;
            assert_eq!(
                packets(&disk),
                if other <= index {
                    vec![]
                } else {
                    vec![originals[other].clone()]
                }
            );
            assert_eq!(
                BlockNote::from_snapshot(&disk.snapshot.unwrap().bytes)?.blocks()?[0].text,
                format!("scope-{other}")
            );
        }
    }
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn real_sqlite_write_error_stops_all_dependent_jobs_and_retains_unsaved_memory() -> Result<()>
{
    const CHILD: &str = "NERVEBOARD_B33_FILE_LIMIT";
    if let Some(path) = env::var_os(CHILD) {
        let path = std::path::PathBuf::from(path);
        let (server, scope) = server().await?;
        let live = open(&scope, &path, BlockAccess::ReadWrite)?;
        let mut socket = server.snapshot(0, vec![]).await?;
        wait(&live, |s| s.ready).await;
        // Both packet and snapshot fit model limits, but cannot fit in the WAL
        // under RLIMIT_FSIZE. SIGXFSZ is ignored by the launcher so SQLite returns
        // the actual OS write error instead of killing the process.
        let text = "x".repeat(96 * 1024);
        // Hold the writer briefly so both commands are deterministically
        // accepted before the first write fails (not after failure is visible).
        let lock = rusqlite::Connection::open(&path)?;
        lock.execute_batch("BEGIN IMMEDIATE")?;
        insert(&live, 0, &text)?;
        insert(&live, 0, "dependent ")?;
        lock.execute_batch("COMMIT")?;
        let state = wait(&live, |s| !s.ready).await;
        assert!(state.error.as_deref().unwrap().contains("Local outbox"));
        assert!(state.error.as_deref().unwrap().contains("disk I/O error"));
        assert_eq!((state.pending, state.held), (2, 2));
        assert!(!state.draft_durable);
        assert_eq!(texts(&state), [format!("dependent {text}")]);
        assert_eq!(state.draft, Some(format!("dependent {text}").into()));
        assert!(run(&live, &state, BlockCommand::Undo).is_err());
        assert!(matches!(
            timeout(LIMIT, socket.next()).await?,
            None | Some(Err(_) | Ok(Message::Close(_)))
        ));
        return Ok(());
    }
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let result = Command::new("python3")
        .args([
            "-B",
            "-c",
            r"
import os, resource, signal, sys
signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
resource.setrlimit(resource.RLIMIT_FSIZE, (128 * 1024, 128 * 1024))
os.execv(sys.argv[1], sys.argv[1:])
",
        ])
        .arg(env::current_exe()?)
        .args(["--exact", std::thread::current().name().unwrap()])
        .env(CHILD, &path)
        .output()?;
    assert!(result.status.success(), "{result:?}");
    // Read after process termination without its file-size restriction. SQLite
    // recovered the failed WAL; neither half of the atomic pair survived.
    let sql = rusqlite::Connection::open(&path)?;
    assert_eq!(
        sql.query_row("SELECT COUNT(*) FROM outbox", [], |r| r.get::<_, i64>(0))?,
        0
    );
    assert_eq!(
        sql.query_row("SELECT COUNT(*) FROM outbox_local", [], |r| r
            .get::<_, i64>(0))?,
        0
    );
    Ok(())
}

#[tokio::test]
async fn wire_json_errors_and_model_limits_never_enable_input_or_bypass_disk() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    // Keep the cost of encoding the oversized fixture outside the client's connection deadlines.
    let oversized = server.snapshot_frame(0, vec![0; nerveboard_core::MAX_SNAPSHOT_BYTES + 1])?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.accept().await?;
    socket
        .send(Message::text(
            r#"{"type":"snapshot","snapshot":{"update":"bad"}}"#,
        ))
        .await?;
    let malformed = wait(&live, |s| s.error.is_some()).await;
    assert!(!malformed.ready && malformed.pending == 0);
    assert!(malformed.error.unwrap().contains("Invalid page sync JSON"));
    drop(socket);
    let mut socket = server.accept().await?;
    socket.send(oversized).await?;
    let stopped = wait(&live, |s| {
        s.error
            .as_deref()
            .is_some_and(|e| e.contains("snapshot exceeds"))
    })
    .await;
    assert!(!stopped.ready && !stopped.draft_durable);
    assert_eq!((stopped.pending, stopped.held), (0, 0));
    // No validated view/token exists, so no command can even be constructed
    // from this open. The socket closes without a Push or a disk snapshot.
    assert!(stopped.blocks.is_none());
    assert!(matches!(
        timeout(LIMIT, socket.next()).await?,
        None | Some(Err(_) | Ok(Message::Close(_)))
    ));
    assert!(
        Outbox::open(&path)?
            .restore_local(&scope)?
            .snapshot
            .is_none()
    );
    Ok(())
}

#[tokio::test]
async fn local_merge_barrier_and_invalid_draft_keep_original_bytes_and_do_not_claim_server_text_as_draft()
-> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let db = Outbox::open(&path)?;
    let mut author = Editor::new(BlockNote::new()?, 17)?;
    let first = (Uuid::now_v7(), author.insert("p", 0, "prefix")?);
    let version =
        db.enqueue_with_snapshot(&scope, first.0, &first.1, &author.note().snapshot()?, None)?;
    let bad = (Uuid::now_v7(), vec![255]);
    let version = db.enqueue_with_snapshot(&scope, bad.0, &bad.1, &[255], Some(version))?;
    let mut independent = Editor::new(BlockNote::new()?, 18)?;
    let tail = (Uuid::now_v7(), independent.insert("p", 0, "independent")?);
    db.enqueue_with_snapshot(&scope, tail.0, &tail.1, &[255], Some(version))?;
    let before = db.restore_local(&scope)?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    let state = wait(&live, |s| s.blocks.is_some()).await;
    assert_eq!((state.pending, state.held), (3, 2));
    assert!(!state.ready && !state.draft_durable);
    assert!(state.error.unwrap().contains("local draft unavailable"));
    assert!(state.draft.is_none());
    assert_eq!(push(&mut socket).await?, first);
    applied(&mut socket, 1, first).await?;
    let held = wait(&live, |s| s.pending == 2).await;
    assert_eq!(held.held, 2);
    assert!(!held.ready && held.error.is_some());
    let disk = db.restore_local(&scope)?;
    assert_eq!(disk.changes, before.changes[1..]);
    assert_eq!(disk.snapshot, before.snapshot);
    assert!(matches!(
        timeout(LIMIT, socket.next()).await?,
        None | Some(Err(_) | Ok(Message::Close(_)))
    ));
    Ok(())
}

#[tokio::test]
async fn persistent_fresh_read_only_and_archived_restore_never_transmit() -> Result<()> {
    for archived in [false, true] {
        let dir = tempdir()?;
        let path = dir.path().join("outbox.db");
        let (server, scope) = server().await?;
        let db = Outbox::open(&path)?;
        let access = if archived {
            BlockAccess::ReadWrite
        } else {
            BlockAccess::ReadOnly
        };
        if archived {
            let mut author = Editor::new(BlockNote::new()?, 17)?;
            let update = author.insert("p", 0, "local")?;
            db.enqueue_with_snapshot(
                &scope,
                Uuid::now_v7(),
                &update,
                &author.note().snapshot()?,
                None,
            )?;
        }
        let live = open(&scope, &path, access)?;
        let mut socket = server.accept().await?;
        send(
            &mut socket,
            ServerMessage::Snapshot {
                snapshot: Snapshot {
                    page: Page {
                        id: scope.page_id,
                        space_id: Uuid::nil(),
                        title: String::new(),
                        revision: 0,
                        archived,
                    },
                    update: vec![],
                },
            },
        )
        .await?;
        let state = wait(&live, |s| s.blocks.is_some()).await;
        if archived {
            assert!(!state.ready);
            assert_eq!((state.pending, state.held), (1, 1));
            assert!(state.error.is_some());
            assert!(matches!(
                timeout(LIMIT, socket.next()).await?,
                None | Some(Err(_) | Ok(Message::Close(_)))
            ));
        } else {
            assert!(state.ready && state.pending == 0);
            let selected = run(
                &live,
                &state,
                BlockCommand::Select(Some(caret(&live, &state, "p", 0)?)),
            )?;
            assert!(insert(&live, 0, "denied").is_err());
            assert!(run(&live, &selected, BlockCommand::Undo).is_err());
            assert_eq!(live.state(), selected);
            no_push(&mut socket).await;
            assert!(db.restore_local(&scope)?.snapshot.is_none());
        }
    }
    Ok(())
}
