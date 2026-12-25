use super::*;
use BlockCommand::{Redo, Undo};
use BlockKind::{NumberedItem, Paragraph};

fn assert_selection(state: &LiveState, block: &str, anchor: u64, head: u64) {
    assert_eq!(
        view(state).selection_points,
        Some(((block.into(), anchor), (block.into(), head)))
    );
}

#[tokio::test]
async fn numbered_enter_reset_and_join_are_fifo_steps_with_personal_history() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    peer.insert("p", 0, "🚲аб")?;
    let mut replica = BlockNote::from_snapshot(&peer.note().snapshot()?)?;
    let mut socket = server.snapshot(0, replica.snapshot()?).await?;
    let initial = wait(&live, |s| s.ready).await;
    let selected = run(
        &live,
        &initial,
        BlockCommand::Select(Some(caret(&live, &initial, "p", 2)?)),
    )?;
    let numbered = run(
        &live,
        &selected,
        BlockCommand::SetKind {
            block: "p".into(),
            kind: NumberedItem,
        },
    )?;
    assert_selection(&numbered, "p", 2, 2);
    assert_eq!(view(&numbered).blocks[0].number, Some(1));

    // The key event carries its own reverse range, not the stored caret.
    let selection =
        live.block_selection(view(&numbered).displayed, ("p".into(), 3), ("p".into(), 2))?;
    let split = run(&live, &numbered, BlockCommand::Enter { selection })?;
    let right = &view(&split).blocks[1];
    assert_eq!(texts(&split), ["🚲", "б"]);
    assert_eq!((right.kind, right.number), (NumberedItem, Some(2)));
    assert_selection(&split, &right.id, 0, 0);
    let backspace = |state: &LiveState| {
        run(
            &live,
            state,
            BlockCommand::BackspaceAtStart {
                selection: view(state).selection.clone().unwrap(),
            },
        )
    };
    let reset = backspace(&split)?;
    assert_selection(&reset, &right.id, 0, 0);
    assert_eq!(view(&reset).blocks[1].kind, Paragraph);
    assert_eq!(view(&reset).blocks[1].number, None);
    let joined = backspace(&reset)?;
    assert_selection(&joined, "p", 2, 2);
    assert_eq!(texts(&joined), ["🚲б"]);
    assert_eq!(joined.pending, 4);

    // The peer hasn't seen the split, reset or join yet.
    let task = Uuid::from_u128(456);
    let text = (Uuid::now_v7(), peer.insert("p", 4, "!")?);
    let link = (Uuid::now_v7(), peer.insert_task("p", 5, task)?);
    let db = Outbox::open(&path)?;
    let disk = wait_for_fifo(&db, &scope, 4).await?;
    let fifo = packets(&disk);
    let snapshot = disk.snapshot.unwrap();
    assert_eq!(
        BlockNote::from_snapshot(&snapshot.bytes)?.blocks()?,
        view(&joined).blocks.as_ref()
    );
    for (i, state) in [&numbered, &split, &reset, &joined].into_iter().enumerate() {
        let packet = push(&mut socket).await?;
        assert_eq!(packet, fifo[i]);
        assert_eq!(packets(&db.restore_local(&scope)?), fifo[i..]);
        replica.apply(&packet.1)?;
        assert_eq!(replica.blocks()?, view(state).blocks.as_ref());
        peer.apply(&packet.1)?;
        if i == 0 {
            no_push(&mut socket).await;
        }
        applied(&mut socket, i as i64 + 1, packet).await?;
    }
    let synced = wait(&live, |s| s.pending == 0).await;
    assert_eq!(view(&synced), view(&joined));
    assert_eq!(db.restore_local(&scope)?.snapshot, Some(snapshot));

    applied(&mut socket, 5, text.clone()).await?;
    applied(&mut socket, 5, text).await?;
    applied(&mut socket, 6, link).await?;
    let mut current = wait(&live, |s| s.revision == 6).await;
    assert_eq!(texts(&current), ["🚲б!\u{fffc}"]);
    assert_eq!(view(&current).blocks.as_ref(), peer.note().blocks()?);
    let before_undo = view(&current).blocks.clone();
    for (i, (command, expected, block, anchor, head)) in [
        (Undo, &reset, right.id.as_str(), 0, 0),
        (Undo, &split, &right.id, 0, 0),
        (Undo, &numbered, "p", 3, 2),
        (Undo, &selected, "p", 2, 2),
        (Redo, &numbered, "p", 2, 2),
        (Redo, &split, &right.id, 0, 0),
        (Redo, &reset, &right.id, 0, 0),
        (Redo, &joined, "p", 2, 2),
    ]
    .into_iter()
    .enumerate()
    {
        let edited = run(&live, &current, command)?;
        assert_eq!(edited.pending, 1);
        let packet = push(&mut socket).await?;
        peer.apply(&packet.1)?;
        applied(&mut socket, 7 + i as i64, packet).await?;
        current = wait(&live, |s| s.pending == 0).await;
        let state = view(&current);
        assert_eq!(state.blocks.as_ref(), peer.note().blocks()?);
        assert_selection(&current, block, anchor, head);
        assert_eq!(state.blocks.len(), view(expected).blocks.len());
        for (actual, original) in state.blocks.iter().zip(view(expected).blocks.iter()) {
            assert_eq!(actual.id, original.id);
            assert_eq!(actual.kind, original.kind);
            assert_eq!(actual.number, original.number);
        }
        let last = state.blocks.last().unwrap();
        let prefix = &view(expected).blocks.last().unwrap().text;
        assert_eq!(last.text, format!("{prefix}!\u{fffc}"));
        assert_eq!(
            last.tasks,
            [(prefix.encode_utf16().count() as u64 + 1, task)]
        );
        assert_eq!((state.can_undo, state.can_redo), (i != 3, i != 7));
    }
    assert_eq!(view(&current).blocks, before_undo);
    assert!(db.restore_local(&scope)?.changes.is_empty());
    no_push(&mut socket).await;
    Ok(())
}

#[tokio::test]
async fn no_op_and_refused_keys_keep_both_stacks_selection_and_disk() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    wait(&live, |s| s.ready).await;
    let typed = insert(&live, 0, "🚲")?;
    let old = caret(&live, &typed, "p", 0)?;
    let numbered = run(
        &live,
        &typed,
        BlockCommand::SetKind {
            block: "p".into(),
            kind: NumberedItem,
        },
    )?;
    run(&live, &numbered, BlockCommand::Undo)?;
    for revision in 1..=3 {
        let packet = push(&mut socket).await?;
        applied(&mut socket, revision, packet).await?;
    }
    let before = wait(&live, |s| s.pending == 0).await;
    assert!(view(&before).can_undo && view(&before).can_redo);
    assert_selection(&before, "p", 2, 2);
    let db = Outbox::open(&path)?;
    let disk = db.restore_local(&scope)?;
    for command in [
        BlockCommand::SetKind {
            block: "p".into(),
            kind: Paragraph,
        },
        BlockCommand::SetBold {
            selection: caret(&live, &before, "p", 0)?,
            enabled: false,
        },
        BlockCommand::BackspaceAtStart {
            selection: caret(&live, &before, "p", 0)?,
        },
    ] {
        assert_eq!(run(&live, &before, command)?, before);
    }
    for command in formatting_and_key_commands(old) {
        let error = run(&live, &typed, command).unwrap_err();
        assert!(matches!(
            error.downcast_ref::<EditError>(),
            Some(EditError::StaleSelection)
        ));
    }
    for command in [
        BlockCommand::SetKind {
            block: "missing".into(),
            kind: NumberedItem,
        },
        BlockCommand::BackspaceAtStart {
            selection: caret(&live, &before, "p", 2)?,
        },
    ] {
        let error = run(&live, &before, command).unwrap_err();
        assert!(matches!(
            error.downcast_ref::<EditError>(),
            Some(EditError::InvalidUpdate)
        ));
    }
    assert_eq!(live.state(), before);
    no_push(&mut socket).await;
    assert_eq!(db.restore_local(&scope)?, disk);
    let redone = run(&live, &before, BlockCommand::Redo)?;
    assert_eq!(view(&redone).blocks[0].number, Some(1));
    let packet = push(&mut socket).await?;
    applied(&mut socket, 4, packet).await?;
    wait(&live, |s| s.pending == 0).await;
    Ok(())
}

#[tokio::test]
async fn group_move_replays_one_packet_and_undo_keeps_a_peer_link() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    peer.insert("p", 0, "а🚲в")?;
    let (empty, _) = peer.split("p", 1)?;
    let (middle, _) = peer.split(&empty, 0)?;
    let (last, _) = peer.split(&middle, 2)?;
    let seed = peer.note().snapshot()?;
    let mut socket = server.snapshot(0, seed.clone()).await?;
    let initial = wait(&live, |s| s.ready).await;
    let selected = run(
        &live,
        &initial,
        BlockCommand::Select(Some(caret(&live, &initial, &middle, 2)?)),
    )?;
    let move_before = |target| BlockCommand::MoveBlocksBefore {
        blocks: vec![empty.clone(), middle.clone()],
        before: target,
    };
    let moved = run(&live, &selected, move_before(None))?;
    assert_eq!(moved.pending, 1);
    assert_eq!(texts(&moved), ["а", "в", "", "🚲"]);
    assert_selection(&moved, &middle, 2, 2);
    let packet = push(&mut socket).await?;
    let db = Outbox::open(&path)?;
    let disk = db.restore_local(&scope)?;
    assert_eq!(packets(&disk), std::slice::from_ref(&packet));
    assert_eq!(
        disk.snapshot.as_ref().unwrap().bytes,
        nerveboard_sync::blocks::merge_snapshot(&seed, &packet.1)?
    );

    // Validate against a displayed revision even for a would-be no-op.
    let current = live.state();
    assert_eq!(run(&live, &current, move_before(None))?, current);
    let stale = run(&live, &selected, move_before(None)).unwrap_err();
    assert!(matches!(
        stale.downcast_ref::<EditError>(),
        Some(EditError::StaleSelection)
    ));
    let invalid = run(&live, &current, move_before(Some(middle.clone()))).unwrap_err();
    assert!(matches!(
        invalid.downcast_ref::<EditError>(),
        Some(EditError::InvalidUpdate)
    ));
    assert_eq!(live.state(), current);
    assert_eq!(db.restore_local(&scope)?, disk);
    no_push(&mut socket).await;

    // The server has merged the move and a concurrent task link, but the
    // original acknowledgement was lost.
    let task = Uuid::from_u128(456);
    peer.insert_task(&middle, 0, task)?;
    peer.apply(&packet.1)?;
    drop(socket);
    wait(&live, |s| !s.connected).await;
    let mut socket = server.snapshot(2, peer.note().snapshot()?).await?;
    let retry = push(&mut socket).await?;
    assert_eq!(retry, packet);
    peer.apply(&retry.1)?;
    applied(&mut socket, 1, retry).await?;
    let mut current = wait(&live, |s| s.pending == 0).await;
    assert_eq!(texts(&current), ["а", "в", "", "\u{fffc}🚲"]);
    assert_eq!(view(&current).blocks.as_ref(), peer.note().blocks()?);
    for (revision, command, index) in [(3, Undo, 2), (4, Redo, 3)] {
        let edited = run(&live, &current, command)?;
        assert_eq!(edited.pending, 1);
        let packet = push(&mut socket).await?;
        peer.apply(&packet.1)?;
        applied(&mut socket, revision, packet).await?;
        current = wait(&live, |s| s.pending == 0).await;
        let state = view(&current);
        assert_eq!(state.blocks.as_ref(), peer.note().blocks()?);
        assert_eq!(state.blocks[index - 1].id, empty);
        assert_eq!(state.blocks[index].id, middle);
        assert_eq!(state.blocks[index].tasks, [(0, task)]);
        assert_eq!((state.can_undo, state.can_redo), (index == 3, index == 2));
        assert_selection(&current, &middle, 3, 3);
    }
    live.set_access(BlockAccess::ReadOnly);
    let read_only = live.state();
    assert!(run(&live, &read_only, move_before(Some(last))).is_err());
    assert_eq!(live.state(), read_only);
    no_push(&mut socket).await;
    assert!(db.restore_local(&scope)?.changes.is_empty());
    Ok(())
}

#[tokio::test]
async fn paste_retries_the_same_ids_after_ack_loss_and_refuses_invalid_rows() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let (server, scope) = server().await?;
    let live = open(&scope, &path, BlockAccess::ReadWrite)?;
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    peer.insert("p", 0, "🚲")?;
    let id = Uuid::now_v7();
    peer.insert_task("p", 2, id)?;
    peer.set_bold("p", 0..3, true)?;
    peer.split("p", 3)?;
    let seed = peer.note().snapshot()?;
    let mut socket = server.snapshot(0, seed.clone()).await?;
    let initial = wait(&live, |s| s.ready).await;
    let paste = |blocks| BlockCommand::PasteBefore {
        blocks,
        before: Some("p".into()),
    };
    let pasted = run(&live, &initial, paste(view(&initial).blocks.to_vec()))?;
    assert_eq!(pasted.pending, 1);
    let copies = &view(&pasted).blocks;
    assert_eq!(copies[0].tasks, [(2, id)]);
    assert_eq!(copies[0].bold, copies[2].bold);
    assert_ne!(copies[0].id, copies[2].id);
    assert_ne!(copies[1].id, copies[3].id);
    assert_selection(&pasted, &copies[1].id, 0, 0);
    let original = push(&mut socket).await?;
    let db = Outbox::open(&path)?;
    let disk = db.restore_local(&scope)?;
    assert_eq!(packets(&disk), std::slice::from_ref(&original));
    // The editing session retains deleted records for personal undo.
    // Reopening the persisted snapshot compacts them just like server merge.
    let restored = BlockNote::from_snapshot(&disk.snapshot.as_ref().unwrap().bytes)?;
    assert_eq!(restored.blocks()?, copies.as_ref());
    assert_eq!(
        restored.snapshot()?,
        nerveboard_sync::blocks::merge_snapshot(&seed, &original.1)?
    );
    let mut malformed = copies.to_vec();
    malformed[2].tasks[0].0 = 1;
    let current = live.state();
    assert!(run(&live, &current, paste(malformed)).is_err());
    assert_eq!(live.state(), current);
    assert_eq!(db.restore_local(&scope)?, disk);
    peer.apply(&original.1)?;
    drop(socket);
    wait(&live, |s| !s.connected).await;
    let mut socket = server.snapshot(1, peer.note().snapshot()?).await?;
    let retry = push(&mut socket).await?;
    assert_eq!(retry, original);
    applied(&mut socket, 1, retry).await?;
    let current = wait(&live, |s| s.pending == 0).await;
    assert_eq!(view(&current).blocks, *copies);
    let undone = run(&live, &current, Undo)?;
    assert_eq!(view(&undone).blocks, view(&initial).blocks);
    assert!(view(&undone).can_redo && !view(&undone).can_undo);
    let undo = push(&mut socket).await?;
    applied(&mut socket, 2, undo).await?;
    wait(&live, |s| s.pending == 0).await;
    live.set_access(BlockAccess::ReadOnly);
    let reader = live.state();
    assert!(run(&live, &reader, paste(copies.to_vec())).is_err());
    assert_eq!(live.state(), reader);
    no_push(&mut socket).await;
    assert!(db.restore_local(&scope)?.changes.is_empty());
    Ok(())
}
