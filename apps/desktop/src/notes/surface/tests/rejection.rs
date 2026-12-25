//! Drive the shell's real persistent open, GPUI controls and writer. The parked
//! runtime lets a test change profile between the receipt and the role response.
use super::*;
use crate::{Desktop, notes};
use gpui::{App, Entity, Window};
use gpui_kit::base::Root;
use nerveboard_core::{Role, Space, User};
use nerveboard_outbox::{LocalState, Outbox, Scope};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Fixture {
    app: Entity<Desktop>,
    host: Entity<notes::Editor>,
    window: gpui::WindowHandle<Root>,
    runtime: Runtime,
    listener: TcpListener,
    socket: Socket,
    page: Page,
    space: Space,
    scope: Scope,
    db: Outbox,
    _profile: tempfile::TempDir,
}

impl Fixture {
    fn open(cx: &mut TestAppContext, width: f32) -> Self {
        cx.update(gpui_kit::init);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let space = Space {
            id: Uuid::now_v7(),
            workspace_id: Uuid::now_v7(),
            name: "Тест".into(),
            role: Role::Member,
        };
        let page = Page {
            id: Uuid::now_v7(),
            space_id: space.id,
            title: "Проверка очереди".into(),
            revision: 1,
            archived: false,
        };
        let scope = Scope {
            server: format!("http://{}", listener.local_addr().unwrap()),
            user_id: Uuid::now_v7(),
            page_id: page.id,
        };
        let profile = tempfile::tempdir().unwrap();
        let path = crate::profile::Profile::new(&scope.server, scope.user_id)
            .note_outbox_under(profile.path());
        let db = Outbox::open(&path).unwrap();
        let mut desktop = None;
        let window = cx.open_window(size(px(width), px(860.)), |window, cx| {
            let view = cx.new(|cx| {
                let mut app = Desktop::new(runtime.handle().clone(), window, cx);
                app.test_data_dir = Some(profile.path().into());
                app.client = Some(Client::new(&scope.server).unwrap());
                app.user = Some(User {
                    id: scope.user_id,
                    email: "test@example.org".into(),
                    display_name: "Тест".into(),
                });
                app.set_space(Some(space.clone()), vec![page.clone()], window, cx);
                app
            });
            desktop = Some(view.clone());
            Root::new(view, window, cx)
        });
        let app = desktop.unwrap();
        let host = cx.read(|cx| app.read(cx).editor.clone().unwrap());
        let socket = runtime.block_on(connect(&listener, &page, ""));
        let fixture = Self {
            app,
            host,
            window,
            runtime,
            listener,
            socket,
            page,
            space,
            scope,
            db,
            _profile: profile,
        };
        fixture.wait_for(cx, |host| host.state.ready);
        fixture
    }

    fn wait_for(&self, cx: &mut TestAppContext, predicate: impl Fn(&notes::Editor) -> bool) {
        let start = std::time::Instant::now();
        loop {
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(90));
            if cx.read(|cx| predicate(self.host.read(cx))) {
                return;
            }
            assert!(start.elapsed() < LIMIT, "editor did not observe result");
            self.runtime
                .block_on(async { tokio::time::sleep(Duration::from_millis(1)).await });
        }
    }

    fn frame(&self, cx: &mut TestAppContext, action: impl FnOnce(&mut Window, &mut App)) {
        cx.update_window(self.window.into(), |_, window, cx| {
            window.render_frame(cx);
            action(window, cx);
        })
        .unwrap();
    }

    fn disk(&self) -> LocalState {
        self.db.restore_local(&self.scope).unwrap()
    }

    fn type_text(&self, cx: &mut TestAppContext, chunks: &[&str]) {
        self.frame(cx, |window, cx| {
            let surface = self.host.read(cx).surface.clone();
            surface.update(cx, |s, cx| {
                for text in chunks {
                    s.replace_text_in_range(None, text, window, cx);
                }
            });
        });
    }

    fn reject(&mut self, cx: &mut TestAppContext) -> LocalState {
        self.runtime.block_on(async {
            let frame = timeout(LIMIT, self.socket.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let ClientMessage::Push { .. } =
                serde_json::from_str(frame.to_text().unwrap()).unwrap();
            send(
                &mut self.socket,
                ServerMessage::Error {
                    error: nerveboard_core::ApiError {
                        code: "page_full".into(),
                        message: "Synthetic refusal".into(),
                    },
                },
            )
            .await
            .unwrap();
        });
        self.wait_for(cx, |host| host.state.rejection.is_some());
        self.disk()
    }

    fn role(&self, cx: &mut TestAppContext, role: Role) {
        let start = std::time::Instant::now();
        let mut request = loop {
            cx.run_until_parked();
            if let Ok(Ok((socket, _))) = self
                .runtime
                .block_on(async { timeout(Duration::from_millis(5), self.listener.accept()).await })
            {
                break socket;
            }
            assert!(start.elapsed() < LIMIT, "role request missing");
        };
        let mut space = self.space.clone();
        space.role = role;
        self.runtime.block_on(async {
            let mut bytes = [0; 4096];
            let n = timeout(LIMIT,request.read(&mut bytes)).await.unwrap().unwrap();
            assert!(String::from_utf8_lossy(&bytes[..n]).starts_with(&format!("GET /api/v1/workspaces/{}/spaces ", space.workspace_id)));
            let body = serde_json::to_string(&[space]).unwrap();
            request.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        });
    }

    fn reopen(&mut self, cx: &mut TestAppContext, role: Role, server_text: &str) {
        let old = cx.read(|cx| self.host.read(cx).surface.clone());
        self.role(cx, role);
        self.wait_for(cx, |host| host.surface != old);
        self.frame(cx, |window, cx| {
            assert!(self.host.focus_handle(cx).is_focused(window));
            assert!(!self.host.update(cx, |host, cx| host.can_leave(cx)));
        });
        self.page.revision += 1;
        self.page.title = "Свежая версия".into();
        self.socket = self
            .runtime
            .block_on(connect(&self.listener, &self.page, server_text));
        self.wait_for(cx, |host| host.state.page.is_some());
        cx.read(|cx| assert_eq!(self.app.read(cx).pages[0].title, self.page.title));
    }
}

async fn connect(listener: &TcpListener, page: &Page, text: &str) -> Socket {
    let mut peer = Editor::new(Note::new().unwrap(), 42).unwrap();
    if !text.is_empty() {
        peer.insert("p", 0, text).unwrap();
    }
    let (tcp, _) = timeout(LIMIT, listener.accept()).await.unwrap().unwrap();
    let mut socket = accept_async(tcp).await.unwrap();
    let snapshot = Snapshot {
        page: page.clone(),
        update: peer.note().snapshot().unwrap(),
    };
    send(&mut socket, ServerMessage::Snapshot { snapshot })
        .await
        .unwrap();
    socket
}

#[gpui_kit::test]
fn review_cancel_copy_and_retry_replay_original_fifo_once(cx: &mut TestAppContext) {
    let mut f = Fixture::open(cx, 1100.);
    f.type_text(cx, &["Д", "а", "!"]);
    let held = f.reject(cx);
    f.frame(cx, |window, cx| {
        assert_eq!(
            window.find("rejection-status").label(),
            Some("Заметка достигла ограничения по размеру. В очереди: 3. Повтор начнётся с первой правки и остановится при новом отказе.")
        );
        assert_eq!(window.find("rejection-draft").label(), Some("Да!"));
        for (i, change) in held.changes.iter().enumerate() {
            let row = window.find(("rejection-change", i));
            let label = row.label().unwrap();
            assert!(label.contains(&change.id.to_string()));
            assert!(label.contains(if i == 0 {
                "отклонена"
            } else {
                "зависимая"
            }));
        }
        window.click("local-draft", cx);
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "Да!");
        window.click("rejection-discard", cx);
        window.render_frame(cx);
        assert!(
            window
                .find("rejection-warning")
                .label()
                .unwrap()
                .contains("(3)")
        );
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(window.try_find("rejection-confirm").is_none());
        assert_eq!(f.disk(), held);
        window.click("rejection-retry", cx);
    });
    f.reopen(cx, Role::Member, "Чужая");
    f.runtime.block_on(async {
        for (i, change) in held.changes.iter().enumerate() {
            let frame = timeout(LIMIT, f.socket.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let ClientMessage::Push { change_id, update } =
                serde_json::from_str(frame.to_text().unwrap()).unwrap();
            assert_eq!(change_id, change.id);
            assert_eq!(update, change.update);
            send(
                &mut f.socket,
                ServerMessage::Applied {
                    change_id,
                    update,
                    revision: 3 + i as i64,
                },
            )
            .await
            .unwrap();
        }
    });
    f.wait_for(cx, |host| host.state.ready && host.state.pending == 0);
    f.frame(cx, |window, cx| {
        let text = f.host.read(cx).surface.read(cx).copy_text();
        assert!(text.contains("Да!") && text.contains("Чужая"));
        assert!(window.try_find("rejection-retry").is_none());
        assert!(f.host.update(cx, |host, cx| host.can_leave(cx)));
    });
    assert!(f.disk().changes.is_empty());
}

#[gpui_kit::test]
fn discard_requires_confirmation_keeps_export_and_accepts_new_text(cx: &mut TestAppContext) {
    let mut f = Fixture::open(cx, 780.);
    let long = "🙂я".repeat(130);
    f.type_text(cx, &[&long, "б", "в", "г"]);
    let held = f.reject(cx);
    f.frame(cx, |window, cx| {
        window.click("rejection-next", cx);
        window.render_frame(cx);
        assert!(
            window
                .find(("rejection-change", 3usize))
                .label()
                .unwrap()
                .contains(&held.changes[3].id.to_string())
        );
        window.click("draft-next", cx);
        window.render_frame(cx);
        assert!(
            window
                .find("rejection-draft")
                .label()
                .unwrap()
                .ends_with("бвг")
        );
        window.click("rejection-discard", cx);
        window.render_frame(cx);
        assert_eq!(f.disk(), held);
        window.click("rejection-confirm", cx);
    });
    f.reopen(cx, Role::Member, "Сервер");
    f.frame(cx, |window, cx| {
        assert_eq!(f.host.read(cx).surface.read(cx).copy_text(), "Сервер");
        window.click("local-draft", cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            format!("{long}бвг")
        );
    });
    assert!(f.disk().changes.is_empty());
    f.runtime.block_on(async {
        assert!(
            timeout(Duration::from_millis(30), f.socket.next())
                .await
                .is_err()
        );
    });
    f.type_text(cx, &["Новая"]);
    f.wait_for(cx, |host| {
        host.state.pending == 1 && host.state.draft.is_none()
    });
    f.runtime.block_on(async {
        timeout(LIMIT, f.socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    });
    assert!(f.disk().snapshot.unwrap().draft.is_none());
}

#[gpui_kit::test]
fn stale_disk_confirmation_keeps_review_copy_and_requires_fresh_choice(cx: &mut TestAppContext) {
    let mut f = Fixture::open(cx, 1100.);
    f.type_text(cx, &["а", "б"]);
    let held = f.reject(cx);
    f.frame(cx, |window, cx| {
        window.double_click("rejection-discard", cx);
        window.render_frame(cx);
        assert!(window.try_find("rejection-confirm").is_some());
        assert_eq!(f.disk(), held);
        f.db.reject(&f.scope, held.changes[1].id).unwrap();
        window.click("rejection-confirm", cx);
    });
    f.wait_for(cx, |host| {
        !host.resolution.busy() && host.state.rejection.is_none()
    });
    let latest = f.disk();
    assert_eq!(latest.changes.len(), 2);
    assert!(latest.changes.iter().all(|c| c.rejected));
    f.frame(cx, |window, cx| {
        assert!(window.try_find("rejection-confirm").is_none());
        assert!(window.try_find("rejection-retry").is_none());
        window.click("local-draft", cx);
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "аб");
        window.click("rejection-reopen", cx);
    });
    f.reopen(cx, Role::Member, "");
    f.wait_for(cx, |host| host.state.rejection.is_some());
    f.frame(cx, |window, _| {
        assert!(window.try_find("rejection-confirm").is_none());
        assert!(
            window
                .find(("rejection-change", 1usize))
                .label()
                .unwrap()
                .contains("отклонена")
        );
    });
    assert_eq!(f.disk(), latest);
}

#[gpui_kit::test]
fn unsubmitted_ime_and_access_change_block_decision_even_before_host_event(
    cx: &mut TestAppContext,
) {
    let mut f = Fixture::open(cx, 1100.);
    f.type_text(cx, &["Принято"]);
    let surface = cx.read(|cx| f.host.read(cx).surface.clone());
    f.frame(cx, |window, cx| {
        surface.update(cx, |s, cx| {
            s.replace_and_mark_text_in_range(None, "漢", None, window, cx);
        })
    });
    let held = f.reject(cx);
    f.frame(cx, |window, cx| {
        assert_eq!(window.find("rejection-retry").disabled(), Some(true));
        assert_eq!(window.find("rejection-discard").disabled(), Some(true));
        window.click("copy-ui-draft", cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "Принято漢"
        );
        window.click("local-draft", cx);
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "Принято");
        window.click("reset-ui-draft", cx);
        window.render_frame(cx);
        window.click("rejection-discard", cx);
        window.render_frame(cx);
        surface.update(cx, |s, cx| {
            s.set_writable(false, cx);
            s.set_writable(true, cx);
        });
        assert!(f.host.read(cx).state.rejection.is_some());
        assert!(surface.read(cx).state().rejection.is_none());
        window.render_frame(cx);
        assert!(window.try_find("rejection-confirm").is_none());
        assert!(window.try_find("rejection-retry").is_none());
    });
    assert_eq!(f.disk(), held);
}

#[gpui_kit::test]
fn old_login_cannot_confirm_and_late_role_is_not_applied_to_other_profile(cx: &mut TestAppContext) {
    let mut f = Fixture::open(cx, 1100.);
    f.type_text(cx, &["Очередь"]);
    let held = f.reject(cx);
    let old = cx.read(|cx| f.host.read(cx).surface.clone());
    f.frame(cx, |window, cx| {
        window.click("rejection-discard", cx);
        let client = f.app.update(cx, |app, _| {
            let client = app.client.take().unwrap();
            app.client = Some(client.with_token("synthetic-other-session"));
            client
        });
        window.click("rejection-confirm", cx);
        assert!(old.read(cx).live.state().rejection.is_some());
        assert_eq!(f.disk(), held);
        f.app.update(cx, |app, _| app.client = Some(client));
        window.click("rejection-cancel", cx);
        window.click("rejection-retry", cx);
    });
    f.role(cx, Role::Viewer);
    cx.update(|cx| {
        f.app
            .update(cx, |app, _| app.user.as_mut().unwrap().id = Uuid::now_v7())
    });
    f.wait_for(cx, |host| !host.resolution.busy());
    cx.read(|cx| {
        assert_eq!(f.host.read(cx).surface, old);
        assert_eq!(f.app.read(cx).space.as_ref().unwrap().role, Role::Member);
    });
    assert!(!f.disk().changes[0].rejected);
    f.runtime.block_on(async {
        assert!(
            timeout(Duration::from_millis(30), f.listener.accept())
                .await
                .is_err()
        );
    });
}

#[gpui_kit::test]
fn retry_rechecks_server_role_before_replay(cx: &mut TestAppContext) {
    let mut f = Fixture::open(cx, 1100.);
    f.type_text(cx, &["Очередь"]);
    f.reject(cx);
    f.frame(cx, |window, cx| window.click("rejection-retry", cx));
    f.reopen(cx, Role::Viewer, "Чужая");
    f.frame(cx, |window, cx| {
        assert!(!f.host.read(cx).can_edit());
        assert_eq!(f.host.read(cx).state.held, 1);
        assert!(window.try_find("rejection-retry").is_none());
        assert!(window.try_find("rejection-reopen").is_some());
    });
    f.runtime.block_on(async {
        if let Ok(Some(Ok(frame))) = timeout(Duration::from_millis(30), f.socket.next()).await {
            assert!(!frame.is_text());
        }
    });
    assert_eq!(f.disk().changes.len(), 1);
}

#[gpui_kit::test]
fn failed_snapshot_after_commit_keeps_copy_and_only_offers_reopen(cx: &mut TestAppContext) {
    let mut f = Fixture::open(cx, 1100.);
    f.type_text(cx, &["Моя версия"]);
    f.reject(cx);
    let old = cx.read(|cx| f.host.read(cx).surface.clone());
    f.frame(cx, |window, cx| {
        window.click("rejection-discard", cx);
        window.click("rejection-confirm", cx);
    });
    f.role(cx, Role::Member);
    f.wait_for(cx, |host| host.surface != old);
    f.runtime.block_on(async {
        let (tcp, _) = timeout(LIMIT, f.listener.accept()).await.unwrap().unwrap();
        let mut socket = accept_async(tcp).await.unwrap();
        send(
            &mut socket,
            ServerMessage::Error {
                error: nerveboard_core::ApiError {
                    code: "forbidden".into(),
                    message: "Synthetic access change".into(),
                },
            },
        )
        .await
        .unwrap();
    });
    f.wait_for(cx, |host| host.state.error.is_some());
    let committed = f.disk();
    assert!(committed.changes.is_empty());
    f.frame(cx, |window, cx| {
        assert!(window.try_find("rejection-confirm").is_none());
        assert!(window.try_find("rejection-retry").is_none());
        window.click("local-draft", cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "Моя версия"
        );
        window.click("rejection-reopen", cx);
    });
    f.reopen(cx, Role::Member, "Из сети");
    assert_eq!(f.disk(), committed);
}

#[gpui_kit::test]
fn creation_blocks_resolution_then_survives_reopen_with_original_request(cx: &mut TestAppContext) {
    let mut f = Fixture::open(cx, 1100.);
    f.type_text(cx, &["Задача"]);
    f.frame(cx, |window, cx| {
        let surface = f.host.read(cx).surface.clone();
        surface.update(cx, |s, cx| s.select(0..6, false, window, cx));
        window.click("create-note-issue", cx);
    });
    let held = f.reject(cx);
    f.frame(cx, |window, _| {
        assert_eq!(window.find("rejection-retry").disabled(), Some(true));
        assert_eq!(window.find("rejection-discard").disabled(), Some(true));
    });
    let lose_response = |f: &Fixture| {
        f.runtime.block_on(async {
            let (mut socket, _) = timeout(LIMIT, f.listener.accept()).await.unwrap().unwrap();
            let mut bytes = Vec::new();
            timeout(LIMIT, async {
                loop {
                    assert_ne!(socket.read_buf(&mut bytes).await.unwrap(), 0);
                    if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n")
                        && serde_json::from_slice::<serde_json::Value>(&bytes[end + 4..]).is_ok()
                    {
                        return String::from_utf8(bytes).unwrap();
                    }
                }
            })
            .await
            .unwrap()
        })
    };
    let first = lose_response(&f);
    assert!(first.starts_with("PUT "));
    f.wait_for(cx, |host| !host.links.creation_in_flight());
    assert_eq!(f.disk(), held);
    f.frame(cx, |window, cx| {
        window.click("rejection-discard", cx);
        window.click("rejection-confirm", cx);
    });
    f.reopen(cx, Role::Member, "Сервер");
    f.frame(cx, |window, cx| {
        assert!(f.host.read(cx).links.has_pending_creation());
        assert_eq!(
            window.find("create-note-issue").label(),
            Some("Повторить создание")
        );
        window.click("create-note-issue", cx);
    });
    let second = lose_response(&f);
    assert_eq!(first.lines().next(), second.lines().next());
    assert_eq!(
        first.split_once("\r\n\r\n").unwrap().1,
        second.split_once("\r\n\r\n").unwrap().1
    );
}
