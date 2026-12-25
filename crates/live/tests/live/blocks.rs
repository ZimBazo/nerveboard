use super::*;
use nerveboard_live::{BlockAccess, BlockCommand, BlockKind, BlockState};
use nerveboard_sync::blocks::{Editor, Note as BlockNote, Selection};

#[path = "blocks/persistent.rs"]
mod persistent;

async fn open(access: BlockAccess) -> Result<(Server, LiveNote)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let client = Client::new(&format!("http://{}", listener.local_addr()?))?;
    let page = Uuid::now_v7();
    let live = LiveNote::open_blocks(client, page, &Handle::current(), access);
    Ok((Server { listener, page }, live))
}

fn view(state: &LiveState) -> &BlockState {
    state.blocks.as_ref().unwrap()
}

fn caret(live: &LiveNote, state: &LiveState, block: &str, at: u64) -> Result<Selection> {
    live.block_selection(
        view(state).displayed,
        (block.into(), at),
        (block.into(), at),
    )
}

fn run(live: &LiveNote, state: &LiveState, command: BlockCommand) -> Result<LiveState> {
    live.command(view(state).displayed, command)
}

fn formatting_and_key_commands(selection: Selection) -> [BlockCommand; 4] {
    [
        BlockCommand::SetKind {
            block: "p".into(),
            kind: BlockKind::Heading2,
        },
        BlockCommand::SetBold {
            selection: selection.clone(),
            enabled: true,
        },
        BlockCommand::Enter {
            selection: selection.clone(),
        },
        BlockCommand::BackspaceAtStart { selection },
    ]
}

fn texts(state: &LiveState) -> Vec<&str> {
    view(state)
        .blocks
        .iter()
        .map(|block| block.text.as_str())
        .collect()
}

async fn no_push(socket: &mut Socket) {
    assert!(
        timeout(Duration::from_millis(50), socket.next())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn insert_split_move_undo_redo_preserve_concurrent_input_and_duplicate_delivery() -> Result<()>
{
    let (server, live) = open(BlockAccess::ReadWrite).await?;
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    let mut socket = server.snapshot(0, peer.note().snapshot()?).await?;
    let initial = wait(&live, |s| s.ready).await;
    assert_eq!(texts(&initial), [""]);
    assert!(!view(&initial).can_undo && !view(&initial).can_redo);
    let input = run(
        &live,
        &initial,
        BlockCommand::Insert {
            at: caret(&live, &initial, "p", 0)?.head,
            text: "аб🚲в".into(),
        },
    )?;
    assert_eq!(texts(&input), ["аб🚲в"]);
    let packet = push(&mut socket).await?;
    peer.apply(&packet.1)?;
    peer.apply(&packet.1)?;
    assert!(!peer.can_undo());
    applied(&mut socket, 1, packet).await?;
    let input = wait(&live, |s| s.pending == 0).await;
    let split = run(
        &live,
        &input,
        BlockCommand::Split {
            at: caret(&live, &input, "p", 2)?.head,
        },
    )?;
    assert_eq!(texts(&split), ["аб", "🚲в"]);
    let right = view(&split).blocks[1].id.clone();
    let packet = push(&mut socket).await?;
    peer.apply(&packet.1)?;
    applied(&mut socket, 2, packet).await?;
    let split = wait(&live, |s| s.pending == 0).await;

    // Peer edits the right fragment before seeing our move.
    let foreign = peer.insert(&right, 2, "!")?;
    run(
        &live,
        &split,
        BlockCommand::MoveBefore {
            block: right.clone(),
            before: Some("p".into()),
        },
    )?;
    let movement = push(&mut socket).await?;
    peer.apply(&movement.1)?;
    applied(&mut socket, 3, (Uuid::now_v7(), foreign.clone())).await?;
    applied(&mut socket, 3, (Uuid::now_v7(), foreign)).await?;
    applied(&mut socket, 4, movement.clone()).await?;
    // An ACK echo after confirmation is just idempotent remote input.
    applied(&mut socket, 4, movement).await?;
    let moved = wait(&live, |s| s.pending == 0 && s.revision == 4).await;
    assert_eq!(texts(&moved), ["🚲!в", "аб"]);
    assert_eq!(view(&moved).blocks.as_ref(), peer.note().blocks()?);
    assert!(view(&moved).can_undo && !view(&moved).can_redo);
    no_push(&mut socket).await;

    let undone = run(&live, &live.state(), BlockCommand::Undo)?;
    assert_eq!(texts(&undone), ["аб", "🚲!в"]);
    let packet = push(&mut socket).await?;
    peer.apply(&packet.1)?;
    peer.apply(&packet.1)?;
    applied(&mut socket, 5, packet).await?;
    let undone = wait(&live, |s| s.pending == 0).await;
    assert!(view(&undone).can_undo && view(&undone).can_redo);
    let redone = run(&live, &undone, BlockCommand::Redo)?;
    assert_eq!(texts(&redone), ["🚲!в", "аб"]);
    let packet = push(&mut socket).await?;
    peer.apply(&packet.1)?;
    applied(&mut socket, 6, packet).await?;
    let final_state = wait(&live, |s| s.pending == 0).await;
    assert_eq!(view(&final_state).blocks.as_ref(), peer.note().blocks()?);
    no_push(&mut socket).await;
    Ok(())
}

#[tokio::test]
async fn enter_exits_empty_item_but_direct_split_and_join_still_change_structure() -> Result<()> {
    let (server, live) = open(BlockAccess::ReadWrite).await?;
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    peer.set_kind("p", BlockKind::BulletedItem)?;
    let mut socket = server.snapshot(0, peer.note().snapshot()?).await?;
    let initial = wait(&live, |s| s.ready).await;
    let exited = run(
        &live,
        &initial,
        BlockCommand::Enter {
            selection: caret(&live, &initial, "p", 0)?,
        },
    )?;
    assert_eq!(texts(&exited), [""]);
    assert_eq!(view(&exited).blocks[0].kind, BlockKind::Paragraph);
    assert_eq!(
        view(&exited).selection_points,
        Some((("p".into(), 0), ("p".into(), 0)))
    );
    let mut item = run(&live, &exited, BlockCommand::Undo)?;
    assert!(!view(&item).can_undo);
    for direct in [true, false] {
        let selection = caret(&live, &item, "p", 0)?;
        let split = if direct {
            BlockCommand::Split { at: selection.head }
        } else {
            BlockCommand::SplitSelection { selection }
        };
        let two = run(&live, &item, split)?;
        assert_eq!(texts(&two), ["", ""]);
        let right = &view(&two).blocks[1];
        assert_eq!(right.kind, BlockKind::BulletedItem);
        item = run(
            &live,
            &two,
            BlockCommand::JoinPrevious {
                right: right.id.clone(),
            },
        )?;
        assert_eq!(view(&item).blocks, view(&initial).blocks);
    }
    assert_eq!(item.pending, 6);
    for revision in 1..=6 {
        let packet = push(&mut socket).await?;
        peer.apply(&packet.1)?;
        applied(&mut socket, revision, packet).await?;
    }
    let synced = wait(&live, |s| s.pending == 0).await;
    assert_eq!(view(&synced).blocks.as_ref(), peer.note().blocks()?);
    Ok(())
}

#[tokio::test]
async fn unseen_peer_event_and_old_anchors_reject_before_selection_history_or_enqueue() -> Result<()>
{
    let (server, live) = open(BlockAccess::ReadWrite).await?;
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    let mut socket = server.snapshot(0, peer.note().snapshot()?).await?;
    let initial = wait(&live, |s| s.ready).await;
    let selection = caret(&live, &initial, "p", 0)?;
    let selected = run(
        &live,
        &initial,
        BlockCommand::Select(Some(selection.clone())),
    )?;
    let remote = peer.insert("p", 0, "чужое🚲")?;
    applied(&mut socket, 1, (Uuid::now_v7(), remote)).await?;
    timeout(LIMIT, async {
        while live.version() == selected.version {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    let error = run(
        &live,
        &selected,
        BlockCommand::Insert {
            at: selection.head.clone(),
            text: "lost".into(),
        },
    )
    .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<EditError>(),
        Some(EditError::StaleSelection)
    ));
    let current = live.state();
    assert_eq!(texts(&current), ["чужое🚲"]);
    assert_eq!(current.pending, 0);
    assert!(!view(&current).can_undo && !view(&current).can_redo);
    // Even with the latest envelope, anchors from the old document are invalid.
    for command in [
        BlockCommand::Select(Some(selection.clone())),
        BlockCommand::Split {
            at: selection.head.clone(),
        },
        BlockCommand::Enter {
            selection: selection.clone(),
        },
        BlockCommand::BackspaceAtStart {
            selection: selection.clone(),
        },
        BlockCommand::Replace {
            selection,
            text: "lost".into(),
        },
    ] {
        let error = run(&live, &current, command).unwrap_err();
        assert!(matches!(
            error.downcast_ref::<EditError>(),
            Some(EditError::StaleSelection)
        ));
        assert_eq!(live.state(), current);
    }
    assert!(
        live.block_selection(view(&selected).displayed, ("p".into(), 0), ("p".into(), 0))
            .is_err()
    );
    no_push(&mut socket).await;
    Ok(())
}

#[tokio::test]
async fn read_only_and_archived_sessions_allow_selection_but_never_write() -> Result<()> {
    for access in [BlockAccess::ReadOnly, BlockAccess::ReadWrite] {
        let (server, live) = open(access).await?;
        let mut socket = server.snapshot(0, BlockNote::new()?.snapshot()?).await?;
        let mut state = wait(&live, |s| s.ready).await;
        if access == BlockAccess::ReadWrite {
            let mut page = state.page.clone().unwrap();
            page.archived = true;
            send(
                &mut socket,
                ServerMessage::Snapshot {
                    snapshot: Snapshot {
                        page,
                        update: BlockNote::new()?.snapshot()?,
                    },
                },
            )
            .await?;
            state = wait(&live, |s| s.page.as_ref().unwrap().archived).await;
        }
        let selected = run(
            &live,
            &state,
            BlockCommand::Select(Some(caret(&live, &state, "p", 0)?)),
        )?;
        for command in [
            BlockCommand::Insert {
                at: caret(&live, &selected, "p", 0)?.head,
                text: "denied".into(),
            },
            BlockCommand::InsertTask {
                at: caret(&live, &selected, "p", 0)?.head,
                task: Uuid::now_v7(),
            },
            BlockCommand::Split {
                at: caret(&live, &selected, "p", 0)?.head,
            },
            BlockCommand::SplitSelection {
                selection: caret(&live, &selected, "p", 0)?,
            },
            BlockCommand::JoinPrevious { right: "p".into() },
            BlockCommand::Delete {
                blocks: vec!["p".into()],
            },
            BlockCommand::TypeAfterDeletion {
                text: "denied".into(),
            },
            BlockCommand::MoveBefore {
                block: "p".into(),
                before: None,
            },
            BlockCommand::Undo,
            BlockCommand::Redo,
        ]
        .into_iter()
        .chain(formatting_and_key_commands(caret(
            &live, &selected, "p", 0,
        )?)) {
            assert!(run(&live, &selected, command).is_err());
            assert_eq!(live.state(), selected);
        }
        no_push(&mut socket).await;
    }
    Ok(())
}

#[tokio::test]
async fn no_content_disconnect_and_reconnect_preserve_displayed_intent_and_single_push()
-> Result<()> {
    let (server, live) = open(BlockAccess::ReadWrite).await?;
    let peer = BlockNote::new()?;
    let socket = server.snapshot(0, peer.snapshot()?).await?;
    let initial = wait(&live, |s| s.ready).await;
    let original = caret(&live, &initial, "p", 0)?;
    drop(socket);
    let offline = wait(&live, |s| !s.connected).await;
    assert_eq!(view(&offline), view(&initial));
    let mut socket = server.snapshot(0, peer.snapshot()?).await?;
    let reconnected = wait(&live, |s| s.connected).await;
    assert!(reconnected.version > initial.version);
    assert_eq!(view(&reconnected), view(&initial));
    let edited = run(
        &live,
        &initial,
        BlockCommand::Insert {
            at: original.head,
            text: "после сети".into(),
        },
    )?;
    assert_eq!(edited.pending, 1);
    let packet = push(&mut socket).await?;
    applied(&mut socket, 1, packet.clone()).await?;
    let confirmed = wait(&live, |s| s.pending == 0).await;
    assert_eq!(view(&confirmed), view(&edited));
    // A duplicate already-confirmed packet follows the remote/no-op branch.
    applied(&mut socket, 1, packet).await?;
    wait(&live, |s| s.version > confirmed.version).await;
    assert_eq!(view(&live.state()), view(&edited));
    no_push(&mut socket).await;
    Ok(())
}

#[tokio::test]
async fn reconnect_replays_original_bytes_and_id_without_resetting_history() -> Result<()> {
    let (server, live) = open(BlockAccess::ReadWrite).await?;
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    let initial = wait(&live, |s| s.ready).await;
    run(
        &live,
        &initial,
        BlockCommand::Insert {
            at: caret(&live, &initial, "p", 0)?.head,
            text: "мой".into(),
        },
    )?;
    let lost = push(&mut socket).await?;
    peer.apply(&lost.1)?;
    drop(socket);
    let offline = wait(&live, |s| !s.connected).await;
    assert!(offline.ready && offline.error.is_some());
    run(
        &live,
        &offline,
        BlockCommand::Insert {
            at: caret(&live, &offline, "p", 3)?.head,
            text: "!".into(),
        },
    )?;
    assert_eq!(live.state().pending, 2);
    peer.insert("p", 3, " чужой")?;
    let mut socket = server.snapshot(2, peer.note().snapshot()?).await?;
    assert_eq!(push(&mut socket).await?, lost);
    applied(&mut socket, 1, lost).await?;
    let later = push(&mut socket).await?;
    peer.apply(&later.1)?;
    applied(&mut socket, 3, later).await?;
    let joined = wait(&live, |s| s.connected && s.pending == 0).await;
    assert_eq!(view(&joined).blocks.as_ref(), peer.note().blocks()?);
    assert!(texts(&joined)[0].contains(" чужой") && texts(&joined)[0].contains('!'));
    let undone = run(&live, &joined, BlockCommand::Undo)?;
    assert_eq!(texts(&undone), ["мой чужой"]);
    let inverse = push(&mut socket).await?;
    peer.apply(&inverse.1)?;
    assert_eq!(view(&undone).blocks.as_ref(), peer.note().blocks()?);
    applied(&mut socket, 4, inverse).await?;
    let confirmed = wait(&live, |s| s.pending == 0).await;
    let original_undone = run(&live, &confirmed, BlockCommand::Undo)?;
    assert_eq!(texts(&original_undone), [" чужой"]);
    peer.apply(&push(&mut socket).await?.1)?;
    assert_eq!(
        view(&original_undone).blocks.as_ref(),
        peer.note().blocks()?
    );
    Ok(())
}

#[tokio::test]
async fn rejected_v1_push_stops_without_running_legacy_recovery() -> Result<()> {
    for code in ["page_full", "invalid_update", "forbidden", "page_archived"] {
        let (server, live) = open(BlockAccess::ReadWrite).await?;
        let mut socket = server.snapshot(0, vec![]).await?;
        let initial = wait(&live, |s| s.ready).await;
        let edited = run(
            &live,
            &initial,
            BlockCommand::Insert {
                at: caret(&live, &initial, "p", 0)?.head,
                text: "черновик".into(),
            },
        )?;
        push(&mut socket).await?;
        send(
            &mut socket,
            ServerMessage::Error {
                error: ApiError {
                    code: code.into(),
                    message: "refused".into(),
                },
            },
        )
        .await?;
        let stopped = wait(&live, |s| !s.ready).await;
        assert_eq!(view(&stopped).blocks, view(&edited).blocks);
        assert_eq!(stopped.pending, 1);
        assert!(view(&stopped).can_undo);
        assert!(stopped.error.unwrap().contains("refused"));
        assert_eq!(stopped.draft.as_deref(), Some("черновик"));
        assert_eq!(stopped.held, 1);
        assert!(run(&live, &edited, BlockCommand::Undo).is_err());
        assert!(
            timeout(Duration::from_millis(350), server.listener.accept())
                .await
                .is_err()
        );
    }
    Ok(())
}

#[tokio::test]
async fn silent_socket_cannot_hold_a_push_forever() -> Result<()> {
    let (server, live) = open(BlockAccess::ReadWrite).await?;
    let mut socket = server.snapshot(0, vec![]).await?;
    let initial = wait(&live, |s| s.ready).await;
    run(
        &live,
        &initial,
        BlockCommand::Insert {
            at: caret(&live, &initial, "p", 0)?.head,
            text: "first".into(),
        },
    )?;
    let missing = push(&mut socket).await?;
    time::pause();
    time::advance(Duration::from_secs(20)).await;
    time::resume();
    wait(&live, |s| !s.connected).await;
    let mut retry = server.snapshot(0, vec![]).await?;
    assert_eq!(push(&mut retry).await?, missing);
    applied(&mut retry, 1, missing).await?;
    assert_eq!(texts(&wait(&live, |s| s.pending == 0).await), ["first"]);
    Ok(())
}

#[tokio::test]
async fn dropping_the_editor_cancels_an_incomplete_handshake() -> Result<()> {
    let (server, live) = open(BlockAccess::ReadWrite).await?;
    let mut socket = server.accept().await?;
    drop(live);
    let closed = timeout(LIMIT, socket.next()).await?;
    assert!(matches!(
        closed,
        None | Some(Err(_) | Ok(Message::Close(_)))
    ));
    Ok(())
}

#[tokio::test]
async fn oversized_paste_leaves_blocks_pending_selection_and_history_intact() -> Result<()> {
    let (server, live) = open(BlockAccess::ReadWrite).await?;
    let mut socket = server.snapshot(0, vec![]).await?;
    let initial = wait(&live, |s| s.ready).await;
    run(
        &live,
        &initial,
        BlockCommand::Insert {
            at: caret(&live, &initial, "p", 0)?.head,
            text: "первая".into(),
        },
    )?;
    let first = push(&mut socket).await?;
    let before = live.state();
    let error = run(
        &live,
        &before,
        BlockCommand::Insert {
            at: caret(&live, &before, "p", 6)?.head,
            text: "я".repeat(MAX_UPDATE_BYTES),
        },
    )
    .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<EditError>(),
        Some(EditError::UpdateTooLarge { .. })
    ));
    assert_eq!(live.state(), before);
    no_push(&mut socket).await;
    applied(&mut socket, 1, first.clone()).await?;
    let before = wait(&live, |s| s.pending == 0).await;
    let undone = run(&live, &before, BlockCommand::Undo)?;
    assert_eq!(texts(&undone), [""]);
    let inverse = push(&mut socket).await?;
    let mut peer = Editor::new(BlockNote::new()?, 42)?;
    peer.apply(&first.1)?;
    peer.apply(&inverse.1)?;
    assert_eq!(peer.note().block("p")?.unwrap().text, "");
    applied(&mut socket, 2, inverse).await?;
    let state = wait(&live, |s| s.pending == 0).await;
    run(
        &live,
        &state,
        BlockCommand::Insert {
            at: caret(&live, &state, "p", 0)?.head,
            text: "исправлено".into(),
        },
    )?;
    peer.apply(&push(&mut socket).await?.1)?;
    assert_eq!(peer.note().block("p")?.unwrap().text, "исправлено");
    Ok(())
}
