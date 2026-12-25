use super::*;
use nerveboard_outbox::{IssueCreation, Outbox};

impl Harness {
    fn reopen(&mut self, page: Page, access: BlockAccess) -> LiveNote {
        self.runtime.block_on(async {
            let live = LiveNote::open_blocks_persistent(
                Client::new(&self.scope.server).unwrap(),
                &tokio::runtime::Handle::current(),
                access,
                self.scope.clone(),
                self.path.clone(),
            );
            let (tcp, _) = timeout(LIMIT, self.listener.accept())
                .await
                .unwrap()
                .unwrap();
            self.socket = accept_async(tcp).await.unwrap();
            send(
                &mut self.socket,
                ServerMessage::Snapshot {
                    snapshot: Snapshot {
                        page,
                        update: self.peer.note().snapshot().unwrap(),
                    },
                },
            )
            .await
            .unwrap();
            wait(&live, |state| state.ready).await;
            live
        })
    }

    fn creation(&self) -> Option<IssueCreation> {
        Outbox::open(&self.path)
            .unwrap()
            .issue_creation(&self.scope, Uuid::nil())
            .unwrap()
    }
}

fn lost_response(cx: &mut TestAppContext, mock: &IssueMock) -> (Harness, Page, String) {
    let (harness, live) = Harness::open_seeded(BlockAccess::ReadWrite, true, |peer| {
        peer.insert("p", 0, "Решение 🙂")?;
        let (right, _) = peer.split("p", 10)?;
        peer.insert(&right, 0, "Решение 🙂")?;
        Ok(())
    });
    let page = live.state().page.unwrap();
    let source = live.state().blocks.unwrap().blocks[1].id.clone();
    let (handle, host) = host_with_client(
        cx,
        live,
        true,
        mock.client.clone(),
        mock.runtime.handle().clone(),
    );
    cx.update_window(handle.into(), |_, window, cx| {
        host.read(cx)
            .surface
            .clone()
            .update(cx, |s, cx| s.select(11..21, false, window, cx));
        window.render_frame(cx);
        window.click("create-note-issue", cx);
    })
    .unwrap();
    wait_host(cx, &host, &mock.runtime, |host| {
        !host.links.creation_in_flight()
    });
    let saved = harness.creation().unwrap();
    let payload: serde_json::Value = serde_json::from_str(&saved.payload).unwrap();
    assert_eq!(payload["block_id"], source);
    assert_eq!(payload["offset"], 10);
    assert_eq!(payload["revision"], 0);
    assert_eq!(payload["input"]["title"], "Решение 🙂");
    let first = &mock.requests.lock().unwrap()[0];
    assert!(first.starts_with("PUT "));
    assert!(first.contains(&saved.request_id.to_string()));
    cx.update_window(handle.into(), |_, window, _| window.remove_window())
        .unwrap();
    drop(host);
    cx.run_until_parked();
    (harness, page, source)
}

fn retry(
    cx: &mut TestAppContext,
    mock: &IssueMock,
    live: LiveNote,
) -> (
    gpui::WindowHandle<crate::notes::Editor>,
    gpui::Entity<crate::notes::Editor>,
) {
    let (handle, host) = host_with_client(
        cx,
        live,
        true,
        mock.client.clone(),
        mock.runtime.handle().clone(),
    );
    cx.update_window(handle.into(), |_, window, cx| {
        host.read(cx)
            .surface
            .clone()
            .update(cx, |s, cx| s.select(1..1, false, window, cx));
        window.render_frame(cx);
        assert_eq!(
            window.find("create-note-issue").label(),
            Some("Повторить создание")
        );
        assert_eq!(
            mock.requests
                .lock()
                .unwrap()
                .iter()
                .filter(|r| r.starts_with("PUT "))
                .count(),
            1
        );
        window.click("create-note-issue", cx);
    })
    .unwrap();
    wait_host(cx, &host, &mock.runtime, |host| {
        !host.links.creation_in_flight()
    });
    let requests = mock.requests.lock().unwrap();
    let puts: Vec<_> = requests.iter().filter(|r| r.starts_with("PUT ")).collect();
    assert_eq!(puts.len(), 2);
    assert_eq!(puts[0].lines().next(), puts[1].lines().next());
    assert_eq!(
        puts[0].split_once("\r\n\r\n").unwrap().1,
        puts[1].split_once("\r\n\r\n").unwrap().1
    );
    (handle, host)
}

#[gpui_kit::test]
fn reopened_request_uses_the_second_identical_block_and_fifo_owns_undo_before_ack(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let mock = IssueMock::new(true);
    let (mut harness, page, source) = lost_response(cx, &mock);
    let live = harness.reopen(page.clone(), BlockAccess::ReadWrite);
    let (handle, host) = retry(cx, &mock, live);
    cx.update_window(handle.into(), |_, window, cx| {
        let view = host.read(cx).state.blocks.as_ref().unwrap();
        assert!(view.blocks[0].tasks.is_empty());
        assert_eq!(view.blocks[1].id, source);
        assert_eq!(view.blocks[1].tasks, vec![(10, mock.issue.id)]);
        window.render_frame(cx);
        window.click("undo", cx);
        window.remove_window();
    })
    .unwrap();
    drop(host);
    cx.run_until_parked();
    // No ACK and no wait for the disk writer before reopening.
    let live = harness.reopen(page, BlockAccess::ReadWrite);
    assert_eq!(live.state().pending, 2);
    assert!(
        live.state()
            .blocks
            .unwrap()
            .blocks
            .iter()
            .all(|b| b.tasks.is_empty())
    );
    assert!(harness.creation().is_none());
    assert!(live.take_issue_creation().is_none());
    harness.acknowledge(&live);
    assert_eq!(
        harness.peer.note().blocks().unwrap()[1].tasks,
        vec![(10, mock.issue.id)]
    );
    harness.acknowledge(&live);
    harness.runtime.block_on(wait(&live, |s| s.pending == 0));
    assert!(harness.peer.note().blocks().unwrap()[1].tasks.is_empty());
    assert!(harness.creation().is_none());
    harness.no_push(&live);
}

#[gpui_kit::test]
fn read_only_and_archive_leave_request_intact_then_deleted_source_requires_explicit_insert(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let mock = IssueMock::new(true);
    let (mut harness, mut page, source) = lost_response(cx, &mock);
    let original = harness.creation();
    for (access, archived) in [
        (BlockAccess::ReadOnly, false),
        (BlockAccess::ReadWrite, true),
    ] {
        page.archived = archived;
        let live = harness.reopen(page.clone(), access);
        assert!(live.take_issue_creation().is_none());
        assert!(
            live.prepare_issue_creation(original.clone().unwrap(), true)
                .is_err()
        );
        harness.no_push(&live);
        assert_eq!(harness.creation(), original);
    }
    page.archived = false;
    harness.peer.delete(&[&source]).unwrap();
    page.revision += 1;
    let live = harness.reopen(page, BlockAccess::ReadWrite);
    let (handle, host) = retry(cx, &mock, live);
    assert_eq!(harness.creation(), original);
    cx.update_window(handle.into(), |_, window, cx| {
        let surface = host.read(cx).surface.clone();
        harness.no_push(&surface.read(cx).live);
        window.render_frame(cx);
        assert_eq!(
            window.find("create-note-issue").label(),
            Some("Вставить ссылку")
        );
        window.click("create-note-issue", cx);
        surface.update(cx, |s, _| harness.flush(&s.live, &mut s.input));
    })
    .unwrap();
    assert_eq!(
        harness.peer.note().blocks().unwrap()[0].tasks,
        vec![(1, mock.issue.id)]
    );
    assert!(harness.creation().is_none());
}

#[gpui_kit::test]
fn same_block_is_not_enough_after_a_revision_change_or_with_a_recovered_local_edit(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    for queued in [false, true] {
        let mock = IssueMock::new(true);
        let (mut harness, mut page, _) = lost_response(cx, &mock);
        if queued {
            let live = harness.reopen(page.clone(), BlockAccess::ReadWrite);
            let displayed = live.state().blocks.unwrap().displayed;
            let at = live
                .block_selection(displayed, ("p".into(), 0), ("p".into(), 0))
                .unwrap()
                .head;
            live.command(
                displayed,
                BlockCommand::Insert {
                    at,
                    text: "x".into(),
                },
            )
            .unwrap();
        } else {
            harness.peer.insert("p", 0, "x").unwrap();
            page.revision += 1;
        }
        let live = harness.reopen(page, BlockAccess::ReadWrite);
        let (handle, host) = retry(cx, &mock, live);
        cx.update_window(handle.into(), |_, window, cx| {
            assert!(host.read(cx).task_ids().is_empty());
            assert_eq!(host.read(cx).state.pending, usize::from(queued));
            window.render_frame(cx);
            assert_eq!(
                window.find("create-note-issue").label(),
                Some("Вставить ссылку")
            );
            window.remove_window();
        })
        .unwrap();
        assert!(harness.creation().is_some());
        drop(host);
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn archived_or_already_linked_result_completes_without_a_new_packet(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for archived in [true, false] {
        let mock = IssueMock::with_archive(true, archived);
        let (mut harness, mut page, _) = lost_response(cx, &mock);
        if !archived {
            harness.peer.insert_task("p", 1, mock.issue.id).unwrap();
            page.revision += 1;
        }
        let live = harness.reopen(page.clone(), BlockAccess::ReadWrite);
        let (handle, host) = retry(cx, &mock, live);
        cx.update_window(handle.into(), |_, window, cx| {
            harness.no_push(&host.read(cx).surface.read(cx).live);
            assert!(!host.read(cx).links.has_pending_creation());
            assert_eq!(host.read(cx).task_ids().len(), usize::from(!archived));
            window.render_frame(cx);
            assert_eq!(
                window.find("create-note-issue").label(),
                Some("Создать задачу")
            );
            window.remove_window();
        })
        .unwrap();
        drop(host);
        cx.run_until_parked();
        let live = harness.reopen(page, BlockAccess::ReadWrite);
        assert!(live.take_issue_creation().is_none());
        assert!(harness.creation().is_none());
    }
}

#[gpui_kit::test]
fn concurrent_issue_request_blocks_put_until_reopen(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (harness, live) = Harness::open_profile("текст", BlockAccess::ReadWrite, false, true);
    let mock = IssueMock::new(false);
    let (handle, host) = host_with_client(
        cx,
        live,
        true,
        mock.client.clone(),
        mock.runtime.handle().clone(),
    );
    let other = IssueCreation {
        space_id: Uuid::nil(),
        request_id: Uuid::now_v7(),
        payload: "another editor".into(),
    };
    Outbox::open(&harness.path)
        .unwrap()
        .prepare_issue_creation(&harness.scope, &other, false)
        .unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        host.read(cx)
            .surface
            .clone()
            .update(cx, |s, cx| s.select(0..5, false, window, cx));
        window.render_frame(cx);
        window.click("create-note-issue", cx);
    })
    .unwrap();
    wait_host(cx, &host, &mock.runtime, |host| {
        !host.links.creation_in_flight()
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("create-note-issue").label(),
            Some("Откройте заметку заново")
        );
        assert_eq!(window.find("create-note-issue").disabled(), Some(true));
    })
    .unwrap();
    assert!(mock.requests.lock().unwrap().is_empty());
    assert_eq!(harness.creation(), Some(other));
}
