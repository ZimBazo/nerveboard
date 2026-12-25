use super::*;
use nerveboard_live::{
    BlockStorage,
    RejectionDecision::{DiscardQueue, RetryHead},
    RejectionReview,
};

async fn closed(socket: &mut Socket) -> Result<()> {
    assert!(matches!(
        timeout(LIMIT, socket.next()).await?,
        None | Some(Err(_) | Ok(Message::Close(_)))
    ));
    Ok(())
}

async fn rejected(
    server: &Server,
    scope: &Scope,
    path: &Path,
) -> Result<(LiveNote, RejectionReview)> {
    let live = open(scope, path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    wait(&live, |s| s.ready).await;
    insert(&live, 0, "Да")?;
    let first = push(&mut socket).await?;
    insert(&live, 2, "!")?;
    insert(&live, 3, " хвост")?;
    assert!(live.state().rejection.is_none());
    refused(&mut socket, "page_full").await?;
    let state = wait(&live, |s| s.rejection.is_some()).await;
    closed(&mut socket).await?;
    assert!(!state.ready && !state.connected && state.draft_durable);
    assert_eq!((state.pending, state.held), (3, 3));
    let review = state.rejection.unwrap();
    assert_eq!(review.draft(), "Да! хвост");
    let disk = Outbox::open(path)?.restore_local(scope)?;
    assert_eq!(review.changes(), disk.changes);
    assert_eq!(packets(&disk)[0], first);
    assert!(review.changes()[0].rejected);
    Ok((live, review))
}

async fn reopened(
    server: &Server,
    scope: &Scope,
    path: &Path,
) -> Result<(LiveNote, RejectionReview)> {
    let live = open(scope, path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    let review = wait(&live, |s| s.rejection.is_some())
        .await
        .rejection
        .unwrap();
    closed(&mut socket).await?;
    Ok((live, review))
}

#[tokio::test]
async fn retry_requires_fresh_open_replays_exact_fifo_and_only_ack_removes() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let (live, review) = rejected(&server, &scope, &path).await?;
    let db = Outbox::open(&path)?;
    let expected = packets(&db.restore_local(&scope)?);
    let receipt = live.resolve_rejection(&review, RetryHead)?;
    assert!(live.resolve_rejection(&review, DiscardQueue).is_err());
    receipt.await?;
    assert!(insert(&live, 0, "stale").is_err());
    assert!(live.state().rejection.is_none());
    assert_eq!(packets(&db.restore_local(&scope)?), expected);
    drop(live);

    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    peer.insert("p", 0, "коллега")?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(1, peer.note().snapshot()?).await?;
    let state = wait(&live, |s| s.ready).await;
    assert_eq!((state.pending, state.held), (3, 0));
    assert!(!view(&state).can_undo);
    for (i, packet) in expected.iter().enumerate() {
        assert_eq!(&push(&mut socket).await?, packet);
        assert_eq!(packets(&db.restore_local(&scope)?), expected[i..]);
        peer.apply(&packet.1)?;
        applied(&mut socket, i as i64 + 2, packet.clone()).await?;
    }
    let state = wait(&live, |s| s.pending == 0).await;
    assert_eq!(view(&state).blocks.as_ref(), peer.note().blocks()?);
    assert!(db.restore_local(&scope)?.changes.is_empty());
    no_push(&mut socket).await;
    Ok(())
}

#[tokio::test]
async fn retry_stops_at_a_new_refusal_or_the_next_recorded_barrier() -> Result<()> {
    for again in [true, false] {
        let dir = tempdir()?;
        let path = dir.path().join("outbox.db");
        let (server, scope) = server().await?;
        let (mut live, mut review) = rejected(&server, &scope, &path).await?;
        let db = Outbox::open(&path)?;
        if !again {
            db.reject(&scope, review.changes()[1].id)?;
            (live, review) = reopened(&server, &scope, &path).await?;
        }
        let before = db.restore_local(&scope)?;
        live.resolve_rejection(&review, RetryHead)?.await?;
        drop(live);
        let live = open(&scope, &path, BlockAccess::ReadWrite)?;
        let mut socket = server.snapshot(0, vec![]).await?;
        let first = push(&mut socket).await?;
        assert_eq!(first, packets(&before)[0]);
        let state = wait(&live, |s| s.blocks.is_some()).await;
        assert!(state.rejection.is_none());
        if again {
            refused(&mut socket, "forbidden").await?;
        } else {
            assert_eq!((state.pending, state.held), (3, 2));
            applied(&mut socket, 1, first).await?;
        }
        let stopped = wait(&live, |s| s.rejection.is_some()).await;
        closed(&mut socket).await?;
        assert!(!stopped.ready && stopped.draft_durable);
        let current = stopped.rejection.unwrap();
        assert_eq!(current.changes(), &before.changes[usize::from(!again)..]);
        assert_eq!(current.draft(), review.draft());
        assert!(live.resolve_rejection(&review, RetryHead).is_err());
        assert_eq!(db.restore_local(&scope)?.changes, current.changes());
    }
    Ok(())
}

#[tokio::test]
async fn discard_keeps_export_but_opens_only_the_server_document_for_editing() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let (live, review) = rejected(&server, &scope, &path).await?;
    live.resolve_rejection(&review, DiscardQueue)?.await?;
    assert!(!live.state().ready);
    drop(live);
    let db = Outbox::open(&path)?;
    assert!(db.restore_local(&scope)?.changes.is_empty());
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    peer.insert("p", 0, "сервер")?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(4, peer.note().snapshot()?).await?;
    let state = wait(&live, |s| s.ready).await;
    assert_eq!((state.pending, state.held), (0, 0));
    assert!(state.rejection.is_none() && state.draft_durable);
    assert_eq!(state.draft.as_deref(), Some(review.draft()));
    assert_eq!(texts(&state), ["сервер"]);
    no_push(&mut socket).await;
    insert(&live, 6, "!")?;
    let next = push(&mut socket).await?;
    peer.apply(&next.1)?;
    assert_eq!(peer.note().blocks()?[0].text, "сервер!");
    applied(&mut socket, 5, next).await?;
    let state = wait(&live, |s| s.pending == 0).await;
    assert!(state.draft.is_none() && !state.draft_durable);
    assert!(db.restore_local(&scope)?.snapshot.unwrap().draft.is_none());
    Ok(())
}

#[tokio::test]
async fn stale_ack_reject_draft_or_version_never_refreshes_user_confirmation() -> Result<()> {
    for race in ["ack", "reject", "draft", "version", "disk fault"] {
        let dir = tempdir()?;
        let path = dir.path().join("outbox.db");
        let (server, scope) = server().await?;
        let (live, review) = rejected(&server, &scope, &path).await?;
        let db = Outbox::open(&path)?;
        let before = db.restore_local(&scope)?;
        match race {
            "ack" => db.ack(&scope, review.changes()[2].id)?,
            "reject" => db.reject(&scope, review.changes()[1].id)?,
            "draft" => db.save_draft(&scope, before.snapshot.unwrap().version, "другой")?,
            "version" => {
                db.resolve_rejection(&scope, &before, RetryHead)?;
                db.reject(&scope, review.changes()[0].id)?;
                assert_eq!(before.changes, db.restore_local(&scope)?.changes);
            }
            _ => Connection::open(&path)?.execute_batch("CREATE TRIGGER fail_version BEFORE UPDATE OF version ON outbox_local BEGIN SELECT RAISE(FAIL, 'injected failure'); END;")?,
        }
        let changed = db.restore_local(&scope)?;
        let error = live
            .resolve_rejection(&review, DiscardQueue)?
            .await
            .unwrap_err();
        assert!(error.to_string().contains(if race == "disk fault" {
            "injected failure"
        } else {
            "Stale"
        }));
        assert!(live.resolve_rejection(&review, RetryHead).is_err());
        assert_eq!(db.restore_local(&scope)?, changed);
        let stopped = live.state();
        assert!(stopped.rejection.is_none() && !stopped.ready);
        assert_eq!(stopped.draft.as_deref(), Some(review.draft()));
    }
    Ok(())
}

#[tokio::test]
async fn sessions_cannot_exchange_reviews_or_commit_two_competing_decisions() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let (first, a) = rejected(&server, &scope, &path).await?;
    let (second, b) = reopened(&server, &scope, &path).await?;
    assert_eq!(a.changes(), b.changes());
    assert!(second.resolve_rejection(&a, DiscardQueue).is_err());
    assert!(first.resolve_rejection(&b, RetryHead).is_err());
    let first_receipt = first.resolve_rejection(&a, RetryHead)?;
    let second_receipt = second.resolve_rejection(&b, DiscardQueue)?;
    let (retry, discard) = tokio::join!(first_receipt, second_receipt);
    retry?;
    assert!(discard.unwrap_err().to_string().contains("Stale"));
    let disk = Outbox::open(&path)?.restore_local(&scope)?;
    assert_eq!(disk.changes.len(), 3);
    assert!(!disk.changes[0].rejected);
    assert!(first.state().rejection.is_none() && second.state().rejection.is_none());
    Ok(())
}

#[tokio::test]
async fn queued_decision_checks_session_and_access_again_on_the_writer() -> Result<()> {
    for close in [false, true] {
        let dir = tempdir()?;
        let path = dir.path().join("outbox.db");
        let (server, scope) = server().await?;
        let (live, review) = rejected(&server, &scope, &path).await?;
        let (outgoing, _) = tokio::sync::mpsc::unbounded_channel();
        let writer = BlockStorage::new(path.clone(), scope.clone(), outgoing);
        let before = writer.restore().await?;
        // Keep an idempotent reject ahead of our decision on the shared FIFO.
        let lock = Connection::open(&path)?;
        lock.execute_batch("BEGIN IMMEDIATE")?;
        writer.reject(review.changes()[0].id);
        let receipt = live.resolve_rejection(&review, DiscardQueue)?;
        if close {
            drop(live);
        } else {
            live.set_access(BlockAccess::ReadOnly);
            live.set_access(BlockAccess::ReadWrite);
        }
        lock.execute_batch("COMMIT")?;
        assert!(
            receipt
                .await
                .unwrap_err()
                .to_string()
                .contains("closed or permissions changed")
        );
        assert_eq!(writer.restore().await?, before);
    }
    Ok(())
}

#[tokio::test]
async fn pause_never_saves_its_text_over_another_writers_newer_snapshot() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    wait(&live, |s| s.ready).await;
    insert(&live, 0, "мой")?;
    let first = push(&mut socket).await?;
    refused(&mut socket, "forbidden").await?;
    let db = Outbox::open(&path)?;
    // The transport cannot collect the owner's readable text until state() runs.
    let version = timeout(LIMIT, async {
        loop {
            let disk = db.restore_local(&scope).unwrap();
            if disk.changes[0].rejected {
                break disk.snapshot.unwrap().version;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    peer.apply(&first.1)?;
    let update = peer.insert("p", 3, " и чужой")?;
    db.enqueue_with_snapshot(
        &scope,
        Uuid::now_v7(),
        &update,
        &peer.note().snapshot()?,
        Some(version),
    )?;
    let expected = db.restore_local(&scope)?;
    let stopped = wait(&live, |s| {
        s.error
            .as_deref()
            .is_some_and(|e| e.contains("Paused queue changed"))
    })
    .await;
    assert!(!stopped.ready && !stopped.draft_durable && stopped.rejection.is_none());
    assert_eq!(stopped.draft.as_deref(), Some("мой"));
    assert_eq!(db.restore_local(&scope)?, expected);
    Ok(())
}

async fn page_snapshot(socket: &mut Socket, id: Uuid, archived: bool) -> Result<()> {
    send(
        socket,
        ServerMessage::Snapshot {
            snapshot: Snapshot {
                page: Page {
                    id,
                    space_id: Uuid::nil(),
                    title: String::new(),
                    revision: 1,
                    archived,
                },
                update: vec![],
            },
        },
    )
    .await
}

#[tokio::test]
async fn revoked_review_stays_invalid_and_reopen_checks_permissions_before_retry() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let (live, review) = rejected(&server, &scope, &path).await?;
    let db = Outbox::open(&path)?;
    let before = db.restore_local(&scope)?;
    live.set_access(BlockAccess::ReadOnly);
    assert!(live.resolve_rejection(&review, RetryHead).is_err());
    live.set_access(BlockAccess::ReadWrite);
    assert!(live.resolve_rejection(&review, DiscardQueue).is_err());
    assert_eq!(db.restore_local(&scope)?, before);
    drop(live);
    for retry in [false, true] {
        if retry {
            let (live, review) = reopened(&server, &scope, &path).await?;
            live.resolve_rejection(&review, RetryHead)?.await?;
        }
        let expected = db.restore_local(&scope)?;
        for archived in [true, false] {
            let live = open(&scope, &path, BlockAccess::ReadWrite)?;
            let mut socket = server.accept().await?;
            if !archived {
                live.set_access(BlockAccess::ReadOnly);
            }
            page_snapshot(&mut socket, scope.page_id, archived).await?;
            closed(&mut socket).await?;
            let stopped = live.state();
            assert_eq!((stopped.pending, stopped.held), (3, 3));
            assert!(!stopped.ready && stopped.rejection.is_none());
            assert_eq!(db.restore_local(&scope)?, expected);
        }
    }
    Ok(())
}

#[tokio::test]
async fn permission_or_archive_change_during_replay_stops_before_the_second_push() -> Result<()> {
    for archived in [true, false] {
        let dir = tempdir()?;
        let path = dir.path().join("outbox.db");
        let (server, scope) = server().await?;
        let (live, review) = rejected(&server, &scope, &path).await?;
        live.resolve_rejection(&review, RetryHead)?.await?;
        drop(live);
        let live = open(&scope, &path, BlockAccess::ReadWrite)?;
        let mut socket = server.snapshot(0, vec![]).await?;
        let first = push(&mut socket).await?;
        if archived {
            page_snapshot(&mut socket, scope.page_id, true).await?;
            wait(&live, |s| s.page.as_ref().is_some_and(|p| p.archived)).await;
        } else {
            live.set_access(BlockAccess::ReadOnly);
        }
        applied(&mut socket, 2, first).await?;
        closed(&mut socket).await?;
        let state = live.state();
        assert!(!state.ready && state.rejection.is_none());
        assert_eq!((state.pending, state.held), (2, 2));
        assert_eq!(
            Outbox::open(&path)?.restore_local(&scope)?.changes,
            review.changes()[1..]
        );
    }
    Ok(())
}
