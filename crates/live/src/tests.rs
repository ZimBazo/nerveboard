//! Deterministic event/command interleavings, without transport timing or disk.
use super::*;
use nerveboard_core::Snapshot;
use nerveboard_sync::blocks;

fn opened() -> (
    LiveNote,
    mpsc::Sender<Event>,
    mpsc::UnboundedReceiver<ClientMessage>,
) {
    let (outgoing, queued) = mpsc::unbounded_channel();
    let (events, incoming) = mpsc::channel(16);
    let live = LiveNote {
        editor: RefCell::new(Editor {
            document: BlockEditor::new(BlockAccess::ReadWrite),
            command_version: 0,
            state: LiveState::default(),
            incoming,
        }),
        outgoing,
        storage: None,
        task: tokio::spawn(std::future::pending()),
    };
    events
        .try_send(snapshot(
            Page {
                id: Uuid::now_v7(),
                space_id: Uuid::now_v7(),
                title: "Synthetic".into(),
                revision: 0,
                archived: false,
            },
            blocks::Note::new().unwrap().snapshot().unwrap(),
        ))
        .unwrap();
    assert!(live.state().ready);
    (live, events, queued)
}

fn snapshot(page: Page, update: Vec<u8>) -> Event {
    Event::Snapshot {
        snapshot: Snapshot { page, update },
        recovered: 0,
        draft: None,
        held: 0,
        blocked: None,
        draft_durable: false,
    }
}

fn token(live: &LiveNote) -> DisplayedRevision {
    live.state().blocks.unwrap().displayed
}

fn caret(live: &LiveNote, displayed: DisplayedRevision, at: u64) -> Selection {
    live.block_selection(displayed, ("p".into(), at), ("p".into(), at))
        .unwrap()
}

fn bytes(live: &LiveNote) -> Vec<u8> {
    live.editor
        .borrow()
        .document
        .editor()
        .unwrap()
        .note()
        .snapshot()
        .unwrap()
}

#[tokio::test]
async fn ack_between_anchor_creation_and_command_keeps_original_intent_and_enqueues_once()
-> Result<()> {
    let (live, events, mut queued) = opened();
    let initial = token(&live);
    let first = live.command(
        initial,
        BlockCommand::Insert {
            at: caret(&live, initial, 0).head,
            text: "В".into(),
        },
    )?;
    let displayed = first.blocks.unwrap().displayed;
    let at = caret(&live, displayed, 1).head;
    events.try_send(Event::Confirmed(1))?;
    // command() itself drains ACK, not a surface poll or reconstructed intent.
    let next = live.command(
        displayed,
        BlockCommand::Insert {
            at,
            text: "с".into(),
        },
    )?;
    assert_eq!(next.pending, 1);
    assert_eq!(next.blocks.unwrap().blocks[0].text, "Вс");
    assert_eq!(queued.len(), 2);
    let ClientMessage::Push {
        update: first,
        change_id: a,
    } = queued.try_recv()?;
    let ClientMessage::Push {
        update: second,
        change_id: b,
    } = queued.try_recv()?;
    assert_ne!(a, b);
    let mut peer = blocks::Note::new()?;
    peer.apply(&first)?;
    peer.apply(&second)?;
    assert_eq!(peer.blocks()?, live.state().blocks.unwrap().blocks.as_ref());
    assert!(queued.is_empty());
    Ok(())
}

#[tokio::test]
async fn ack_duplicate_offline_reconnect_and_draft_status_preserve_semantic_revision() -> Result<()>
{
    let (live, events, mut queued) = opened();
    let mut peer = blocks::Editor::new(blocks::Note::new()?, 42)?;
    let remote = peer.insert("p", 0, "peer")?;
    events.try_send(Event::Remote {
        revision: 1,
        update: remote.clone(),
    })?;
    let initial = token(&live);
    live.command(
        initial,
        BlockCommand::Insert {
            at: caret(&live, initial, 0).head,
            text: "я🚲".into(),
        },
    )?;
    let ClientMessage::Push { update, .. } = queued.try_recv()?;
    let before = live.state();
    let displayed = before.blocks.as_ref().unwrap().displayed;
    let original = caret(&live, displayed, 3);
    let mut page = before.page.clone().unwrap();
    page.revision = 12;
    for event in [
        Event::Confirmed(1),
        Event::Remote {
            revision: 1,
            update,
        }, // duplicate own echo, no model change
        Event::Remote {
            revision: 1,
            update: remote,
        }, // duplicate actual peer packet
        Event::Offline("Synthetic disconnect".into()),
        snapshot(page, bytes(&live)), // same content; only server revision/connectivity
        Event::DraftSaved,
    ] {
        let version = live.version();
        events.try_send(event)?;
        assert!(live.version() > version);
        assert_eq!(caret(&live, displayed, 3), original); // drains event
        assert_eq!(token(&live), displayed);
        assert_eq!(live.state().blocks, before.blocks);
        assert!(queued.is_empty());
    }
    let after = live.state();
    assert_eq!(after.pending, 0);
    assert!(after.connected && after.ready && after.error.is_none());
    assert_eq!(after.revision, 12);
    // Old anchors remain accepted by sync too, not merely by the live envelope.
    live.command(
        displayed,
        BlockCommand::Replace {
            selection: original,
            text: "!".into(),
        },
    )?;
    assert_eq!(queued.len(), 1);
    Ok(())
}

#[tokio::test]
async fn real_model_selection_page_access_and_session_changes_reject_old_intent() -> Result<()> {
    for change in [
        "insert",
        "delete-only",
        "hidden",
        "selection",
        "page",
        "access",
        "session",
    ] {
        let (live, events, mut queued) = opened();
        let mut peer = blocks::Editor::new(blocks::Note::new()?, 42)?;
        let seed = peer.insert("p", 0, "аб")?;
        events.try_send(Event::Remote {
            revision: 1,
            update: seed,
        })?;
        let displayed = token(&live);
        let original = caret(&live, displayed, 1);
        match change {
            "insert" | "delete-only" | "hidden" => {
                let update = match change {
                    "insert" => peer.insert("p", 0, "чужой")?,
                    "delete-only" => {
                        let vector = peer.note().state_vector();
                        let selection = blocks::Selection {
                            anchor: peer.note().anchor("p", 0, blocks::Bias::Before)?,
                            head: peer.note().anchor("p", 1, blocks::Bias::Before)?,
                        };
                        let update = peer.replace_selection(&selection, "")?.unwrap().1;
                        assert_eq!(peer.note().state_vector(), vector);
                        update
                    }
                    _ => {
                        // Same visible text/order is NOT proof that anchors remain valid.
                        let inserted = peer.insert("p", 0, "x")?;
                        let removed = peer.undo()?.unwrap();
                        events.try_send(Event::Remote {
                            revision: 2,
                            update: inserted,
                        })?;
                        removed
                    }
                };
                events.try_send(Event::Remote {
                    revision: 3,
                    update,
                })?;
            }
            "selection" => {
                live.command(displayed, BlockCommand::Select(Some(original.clone())))?;
            }
            "page" => {
                let mut page = live.state().page.unwrap();
                page.title = "Renamed".into();
                events.try_send(snapshot(page, peer.note().snapshot()?))?;
            }
            "access" => {
                live.set_access(BlockAccess::ReadOnly);
                live.set_access(BlockAccess::ReadWrite);
            }
            "session" => {
                let (other, _, _) = opened();
                assert!(other.command(displayed, BlockCommand::Undo).is_err());
                continue;
            }
            _ => unreachable!(),
        }
        let current = token(&live);
        assert_ne!(current, displayed, "{change}");
        let before = live.state();
        let saved = bytes(&live);
        assert!(
            live.block_selection(displayed, ("p".into(), 0), ("p".into(), 0))
                .is_err()
        );
        assert!(
            live.command(
                displayed,
                BlockCommand::Insert {
                    at: original.head.clone(),
                    text: "lost".into()
                }
            )
            .is_err()
        );
        assert!(live.command(displayed, BlockCommand::Undo).is_err());
        if matches!(change, "insert" | "delete-only" | "hidden") {
            // Latest live envelope cannot launder stale sync anchors.
            assert!(
                live.command(
                    current,
                    BlockCommand::Replace {
                        selection: original,
                        text: "lost".into()
                    }
                )
                .is_err()
            );
        }
        assert_eq!(bytes(&live), saved);
        assert_eq!(live.state(), before);
        assert!(queued.try_recv().is_err());
    }
    Ok(())
}

#[tokio::test]
async fn stopped_or_archived_session_blocks_writes_even_without_content_change() -> Result<()> {
    let mut peer = blocks::Editor::new(blocks::Note::new()?, 42)?;
    peer.insert("p", 0, "аб")?;
    let (right, _) = peer.split("p", 1)?;
    for stopped in [false, true] {
        let (live, events, queued) = opened();
        events.try_send(snapshot(
            live.state().page.unwrap(),
            peer.note().snapshot()?,
        ))?;
        let displayed = token(&live);
        let original = caret(&live, displayed, 0);
        let across = live.block_selection(displayed, ("p".into(), 0), (right.clone(), 1))?;
        let saved = bytes(&live);
        if stopped {
            events.try_send(Event::Stopped("Synthetic session revoked".into()))?;
            assert_eq!(token(&live), displayed); // ready gate, independent of token
        } else {
            let mut page = live.state().page.unwrap();
            page.archived = true;
            events.try_send(snapshot(page, saved.clone()))?;
        }
        let current = token(&live);
        for revision in [displayed, current] {
            assert!(
                live.command(
                    revision,
                    BlockCommand::Insert {
                        at: original.head.clone(),
                        text: "denied".into()
                    }
                )
                .is_err()
            );
            assert!(
                live.command(
                    revision,
                    BlockCommand::SetBold {
                        selection: across.clone(),
                        enabled: true,
                    }
                )
                .is_err()
            );
            assert!(live.command(revision, BlockCommand::Undo).is_err());
        }
        assert_eq!(bytes(&live), saved);
        assert_eq!(live.state().pending, 0);
        assert!(queued.is_empty());
    }
    Ok(())
}
