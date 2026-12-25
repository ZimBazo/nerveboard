use super::*;
use BlockCommand::{Redo, Select, SetBold, Undo};
use nerveboard_sync::blocks::merge_snapshot;

// The reconnect snapshot already includes the first change and a peer edit.
async fn replay_after_lost_ack(
    server: &Server,
    peer: &mut Editor,
    db: &Outbox,
    scope: &Scope,
    fifo: &[(Uuid, Vec<u8>)],
) -> Result<Socket> {
    let mut socket = server.snapshot(2, peer.note().snapshot()?).await?;
    let retry = push(&mut socket).await?;
    assert_eq!(retry, fifo[0]);
    no_push(&mut socket).await;
    assert_eq!(packets(&db.restore_local(scope)?), fifo);
    applied(&mut socket, 1, retry).await?;
    let second = push(&mut socket).await?;
    assert_eq!(second, fifo[1]);
    assert_eq!(packets(&db.restore_local(scope)?), fifo[1..]);
    peer.apply(&second.1)?;
    applied(&mut socket, 3, second).await?;
    Ok(socket)
}

#[tokio::test]
async fn bold_and_partial_clear_survive_lost_ack_and_undo_around_peer_input() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    let task = Uuid::from_u128(456);
    peer.insert("p", 0, "а🚲бвг")?;
    peer.insert_task("p", 3, task)?;
    let seed = peer.note().snapshot()?;
    let mut socket = server.snapshot(0, seed.clone()).await?;
    let initial = wait(&live, |s| s.ready).await;
    let range = |state: &LiveState, from, to| {
        live.block_selection(view(state).displayed, ("p".into(), from), ("p".into(), to))
    };
    let selection = range(&initial, 6, 1)?;
    let selected = run(&live, &initial, Select(Some(selection.clone())))?;
    let bold = run(
        &live,
        &selected,
        SetBold {
            selection,
            enabled: true,
        },
    )?;
    assert_eq!(view(&bold).blocks[0].bold, vec![1..6]);
    assert_eq!(
        view(&bold).selection_points,
        view(&selected).selection_points
    );
    let first = push(&mut socket).await?;
    let db = Outbox::open(&path)?;
    let disk = db.restore_local(&scope)?;
    assert_eq!(packets(&disk), std::slice::from_ref(&first));
    let full = merge_snapshot(&seed, &first.1)?;
    assert_eq!(disk.snapshot.unwrap().bytes, full);

    // Clear only the link and the next letter, not the stored reverse selection.
    let cleared = run(
        &live,
        &bold,
        SetBold {
            selection: range(&bold, 3, 5)?,
            enabled: false,
        },
    )?;
    assert_eq!(view(&cleared).blocks[0].bold, [1..3, 5..6]);
    assert_eq!(
        view(&cleared).selection_points,
        view(&selected).selection_points
    );
    assert_eq!((bold.pending, cleared.pending), (1, 2));
    let disk = wait_for_fifo(&db, &scope, 2).await?;
    let fifo = packets(&disk);
    assert_eq!(fifo[0], first);
    assert_ne!(fifo[0].0, fifo[1].0);
    assert_eq!(
        disk.snapshot.unwrap().bytes,
        merge_snapshot(&full, &fifo[1].1)?
    );
    no_push(&mut socket).await;

    // The server has the first packet and a concurrent insertion but lost the ACK.
    peer.insert("p", 4, "!")?;
    peer.apply(&first.1)?;
    drop(socket);
    wait(&live, |s| !s.connected).await;
    let mut socket = replay_after_lost_ack(&server, &mut peer, &db, &scope, &fifo).await?;
    let mut current = wait(&live, |s| s.pending == 0).await;
    let check = |state: &LiveState, peer: &Editor| -> Result<()> {
        let state = view(state);
        assert_eq!(state.blocks.as_ref(), peer.note().blocks()?);
        assert_eq!(state.blocks[0].text, "а🚲\u{fffc}!бвг");
        assert_eq!(state.blocks[0].tasks, [(3, task)]);
        assert_eq!(
            state.selection_points,
            Some((("p".into(), 7), ("p".into(), 1)))
        );
        Ok(())
    };
    check(&current, &peer)?;
    assert_eq!(view(&current).blocks[0].bold, [1..3, 6..7]);
    for (i, command) in [Undo, Undo, Redo, Redo].into_iter().enumerate() {
        let edited = run(&live, &current, command)?;
        assert_eq!(edited.pending, 1);
        let packet = push(&mut socket).await?;
        peer.apply(&packet.1)?;
        applied(&mut socket, 4 + i as i64, packet).await?;
        current = wait(&live, |s| s.pending == 0).await;
        check(&current, &peer)?;
        let state = view(&current);
        match i {
            0 | 2 => assert_eq!(state.blocks[0].bold, vec![1..7]),
            1 => assert!(state.blocks[0].bold.is_empty()),
            _ => assert_eq!(state.blocks[0].bold, [1..3, 6..7]),
        }
        assert_eq!((state.can_undo, state.can_redo), (i != 1, i != 3));
    }
    assert!(db.restore_local(&scope)?.changes.is_empty());
    no_push(&mut socket).await;
    Ok(())
}

#[tokio::test]
async fn cross_block_bold_and_partial_clear_replay_as_two_personal_steps() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    let task = Uuid::from_u128(456);
    peer.insert("p", 0, "а🚲бвгде")?;
    let (empty, _) = peer.split("p", 4)?;
    let (middle, _) = peer.split(&empty, 0)?;
    let (last, _) = peer.split(&middle, 1)?;
    peer.insert_task(&middle, 1, task)?;
    let seed = peer.note().snapshot()?;
    let mut socket = server.snapshot(0, seed.clone()).await?;
    let initial = wait(&live, |s| s.ready).await;
    assert_eq!(texts(&initial), ["а🚲б", "", "в\u{fffc}", "где"]);
    let points = ((last.clone(), 2), ("p".into(), 1));
    let selection =
        live.block_selection(view(&initial).displayed, points.0.clone(), points.1.clone())?;
    let selected = run(&live, &initial, Select(Some(selection.clone())))?;
    let bold = run(
        &live,
        &selected,
        SetBold {
            selection,
            enabled: true,
        },
    )?;
    assert_eq!(view(&bold).selection_points.as_ref(), Some(&points));
    let first = push(&mut socket).await?;
    let db = Outbox::open(&path)?;
    let disk = db.restore_local(&scope)?;
    assert_eq!(packets(&disk), std::slice::from_ref(&first));
    let full = merge_snapshot(&seed, &first.1)?;
    assert_eq!(disk.snapshot.unwrap().bytes, full);
    assert_eq!(
        BlockNote::from_snapshot(&full)?.blocks()?,
        view(&bold).blocks.as_ref()
    );

    // The peer types before seeing our formatting. Its snapshot includes the
    // first packet, but the ACK is lost and we clear a smaller range offline.
    peer.insert("p", 0, "!")?;
    let plain = peer.note().blocks()?;
    let mut all = peer.note().blocks()?;
    all[0].bold.push(2..5);
    all[2].bold.push(0..2);
    all[3].bold.push(0..2);
    let mut edges = peer.note().blocks()?;
    edges[0].bold.push(2..4);
    edges[3].bold.push(1..2);
    peer.apply(&first.1)?;
    assert_eq!(peer.note().blocks()?, all);
    drop(socket);
    let offline = wait(&live, |s| !s.connected).await;
    let inner =
        live.block_selection(view(&offline).displayed, ("p".into(), 3), (last.clone(), 1))?;
    let cleared = run(
        &live,
        &offline,
        SetBold {
            selection: inner,
            enabled: false,
        },
    )?;
    assert_eq!(view(&cleared).selection_points.as_ref(), Some(&points));
    assert_eq!((bold.pending, cleared.pending), (1, 2));
    let disk = wait_for_fifo(&db, &scope, 2).await?;
    let fifo = packets(&disk);
    assert_eq!(fifo[0], first);
    assert_ne!(fifo[0].0, fifo[1].0);
    let partial = merge_snapshot(&full, &fifo[1].1)?;
    assert_eq!(disk.snapshot.unwrap().bytes, partial);
    assert_eq!(
        BlockNote::from_snapshot(&partial)?.blocks()?,
        view(&cleared).blocks.as_ref()
    );

    let mut socket = replay_after_lost_ack(&server, &mut peer, &db, &scope, &fifo).await?;
    let mut current = wait(&live, |s| s.pending == 0).await;
    assert_eq!(texts(&current), ["!а🚲б", "", "в\u{fffc}", "где"]);
    assert_eq!(view(&current).blocks[2].tasks, [(1, task)]);
    let shifted = ((last, 2), ("p".into(), 2));
    assert_eq!(view(&current).blocks.as_ref(), edges);
    assert_eq!(peer.note().blocks()?, edges);
    assert_eq!(view(&current).selection_points.as_ref(), Some(&shifted));
    for (i, (command, expected)) in [(Undo, &all), (Undo, &plain), (Redo, &all), (Redo, &edges)]
        .into_iter()
        .enumerate()
    {
        assert_eq!(run(&live, &current, command)?.pending, 1);
        let packet = push(&mut socket).await?;
        peer.apply(&packet.1)?;
        applied(&mut socket, 4 + i as i64, packet).await?;
        current = wait(&live, |s| s.pending == 0).await;
        let state = view(&current);
        assert_eq!(state.blocks.as_ref(), expected.as_slice());
        assert_eq!(state.blocks.as_ref(), peer.note().blocks()?);
        assert_eq!(state.selection_points.as_ref(), Some(&shifted));
        assert_eq!((state.can_undo, state.can_redo), (i != 1, i != 3));
    }
    assert!(db.restore_local(&scope)?.changes.is_empty());
    no_push(&mut socket).await;
    Ok(())
}

#[tokio::test]
async fn boundaries_invalid_positions_stale_and_revoked_bold_preserve_history_and_fifo()
-> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    peer.insert("p", 0, "🚲аб")?;
    let (empty, _) = peer.split("p", 3)?;
    let (right, _) = peer.split(&empty, 0)?;
    let mut socket = server.snapshot(0, peer.note().snapshot()?).await?;
    let initial = wait(&live, |s| s.ready).await;
    let displayed = view(&initial).displayed;
    let old = live.block_selection(displayed, ("p".into(), 0), (right.clone(), 1))?;
    let set = |selection| SetBold {
        selection,
        enabled: true,
    };
    let selected = run(&live, &initial, Select(Some(old.clone())))?;
    let bold = run(&live, &selected, set(old.clone()))?;
    let cleared = run(
        &live,
        &bold,
        SetBold {
            selection: view(&bold).selection.clone().unwrap(),
            enabled: false,
        },
    )?;
    run(&live, &cleared, Undo)?;
    for revision in 1..=2 {
        let packet = push(&mut socket).await?;
        applied(&mut socket, revision, packet).await?;
    }
    let undo = push(&mut socket).await?;
    let before = wait(&live, |s| s.pending == 1).await;
    assert!(view(&before).can_undo && view(&before).can_redo);
    assert_eq!(view(&before).blocks, view(&bold).blocks);
    assert_eq!(
        view(&before).selection_points,
        view(&selected).selection_points
    );
    let db = Outbox::open(&path)?;
    let disk = db.restore_local(&scope)?;
    assert_eq!(packets(&disk), std::slice::from_ref(&undo));
    let displayed = view(&before).displayed;
    for (start, end) in [(0, 1), (1, 3), (0, 4)] {
        let error = live
            .block_selection(displayed, ("p".into(), start), ("p".into(), end))
            .unwrap_err();
        assert!(matches!(
            error.downcast_ref::<EditError>(),
            Some(EditError::InvalidUpdate)
        ));
    }
    for (from, to) in [
        (("p".into(), 3), (empty, 0)),
        ((right.clone(), 0), ("p".into(), 3)),
    ] {
        let boundaries = live.block_selection(displayed, from, to)?;
        assert_eq!(run(&live, &before, set(boundaries))?, before);
    }
    let fresh = view(&before).selection.clone().unwrap();
    for (state, selection) in [
        (&initial, fresh.clone()),
        (
            &before,
            Selection {
                anchor: old.anchor,
                ..fresh.clone()
            },
        ),
        (
            &before,
            Selection {
                head: old.head,
                ..fresh.clone()
            },
        ),
    ] {
        let error = run(&live, state, set(selection)).unwrap_err();
        assert!(matches!(
            error.downcast_ref::<EditError>(),
            Some(EditError::StaleSelection)
        ));
    }
    assert_eq!(live.state(), before);
    live.set_access(BlockAccess::ReadOnly);
    let revoked = live.state();
    assert!(run(&live, &revoked, set(fresh)).is_err());
    assert_eq!(live.state(), revoked);
    no_push(&mut socket).await;
    assert_eq!(db.restore_local(&scope)?, disk);
    live.set_access(BlockAccess::ReadWrite);
    applied(&mut socket, 3, undo).await?;
    let synced = wait(&live, |s| s.pending == 0).await;
    let redone = run(&live, &synced, Redo)?;
    assert_eq!(view(&redone).blocks, view(&cleared).blocks);
    let packet = push(&mut socket).await?;
    assert_eq!(
        db.restore_local(&scope)?.snapshot.unwrap().bytes,
        merge_snapshot(&disk.snapshot.unwrap().bytes, &packet.1)?
    );
    applied(&mut socket, 4, packet).await?;
    wait(&live, |s| s.pending == 0).await;
    Ok(())
}
