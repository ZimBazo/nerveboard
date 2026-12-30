#[cfg(target_os = "macos")]
mod bold;
mod creation;
mod groups;
mod handles;
mod kind;
mod markers;
mod rejection;
#[cfg(target_os = "macos")]
mod toggle_bold;

use super::{BlockSurface, Copy, Input, model, paint};
use anyhow::Result;
use futures_util::{SinkExt, StreamExt};
use gpui::{AppContext, Bounds, EntityInputHandler, Focusable, TestAppContext, px, size};
use gpui_kit::test::TestWindowExt;
use nerveboard_client::Client;
use nerveboard_core::{ClientMessage, Page, ServerMessage, Snapshot};
use nerveboard_live::{BlockAccess, BlockCommand, LiveNote, LiveState};
use nerveboard_sync::blocks::{Editor, Note};
use std::time::Duration;
use tokio::{
    net::{TcpListener, TcpStream},
    runtime::Runtime,
    time::timeout,
};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};
use uuid::Uuid;

type Socket = WebSocketStream<TcpStream>;
const LIMIT: Duration = Duration::from_secs(5);

struct Harness {
    runtime: Runtime,
    listener: TcpListener,
    socket: Socket,
    peer: Editor,
    profile: Option<tempfile::TempDir>,
    scope: nerveboard_outbox::Scope,
    path: std::path::PathBuf,
}

impl Harness {
    fn open(text: &str, access: BlockAccess, two_blocks: bool) -> (Self, LiveNote) {
        Self::open_profile(text, access, two_blocks, false)
    }

    fn open_profile(
        text: &str,
        access: BlockAccess,
        two_blocks: bool,
        persistent: bool,
    ) -> (Self, LiveNote) {
        Self::open_seeded(access, persistent, |peer| {
            if !text.is_empty() {
                peer.insert("p", 0, text)?;
            }
            if two_blocks {
                peer.split(
                    "p",
                    text.chars().take(2).map(|ch| ch.len_utf16() as u64).sum(),
                )?;
            }
            Ok(())
        })
    }

    fn open_seeded(
        access: BlockAccess,
        persistent: bool,
        seed: impl FnOnce(&mut Editor) -> Result<()>,
    ) -> (Self, LiveNote) {
        let profile = persistent.then(|| tempfile::tempdir().unwrap());
        let runtime = Runtime::new().unwrap();
        let (listener, socket, peer, live, scope, path) = runtime
            .block_on(async {
                let mut peer = Editor::new(Note::new()?, 42)?;
                seed(&mut peer)?;
                let listener = TcpListener::bind("127.0.0.1:0").await?;
                let page = Page {
                    id: Uuid::now_v7(),
                    space_id: Uuid::nil(),
                    title: "Synthetic surface".into(),
                    revision: 0,
                    archived: false,
                };
                let server = format!("http://{}", listener.local_addr()?);
                let client = Client::new(&server)?;
                let scope = nerveboard_outbox::Scope {
                    server,
                    user_id: Uuid::now_v7(),
                    page_id: page.id,
                };
                let path = profile
                    .as_ref()
                    .map(|dir| {
                        crate::profile::Profile::new(&scope.server, scope.user_id)
                            .note_outbox_under(dir.path())
                    })
                    .unwrap_or_default();
                let live = if persistent {
                    LiveNote::open_blocks_persistent(
                        client,
                        &tokio::runtime::Handle::current(),
                        access,
                        scope.clone(),
                        path.clone(),
                    )
                } else {
                    LiveNote::open_blocks(
                        client,
                        page.id,
                        &tokio::runtime::Handle::current(),
                        access,
                    )
                };
                let (tcp, _) = timeout(LIMIT, listener.accept()).await??;
                let mut socket = accept_async(tcp).await?;
                send(
                    &mut socket,
                    ServerMessage::Snapshot {
                        snapshot: Snapshot {
                            page,
                            update: peer.note().snapshot()?,
                        },
                    },
                )
                .await?;
                wait(&live, |state| state.ready).await;
                anyhow::Ok((listener, socket, peer, live, scope, path))
            })
            .unwrap();
        (
            Self {
                runtime,
                listener,
                socket,
                peer,
                profile,
                scope,
                path,
            },
            live,
        )
    }

    fn no_push(&mut self, live: &LiveNote) {
        assert_eq!(live.state().pending, 0);
        self.runtime.block_on(async {
            assert!(
                timeout(Duration::from_millis(25), self.socket.next())
                    .await
                    .is_err()
            );
        });
    }

    fn push(&mut self) {
        self.runtime.block_on(async {
            let frame = timeout(LIMIT, self.socket.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let ClientMessage::Push { update, .. } =
                serde_json::from_str(frame.to_text().unwrap()).unwrap();
            self.peer.apply(&update).unwrap();
        });
    }

    fn flush(&mut self, live: &LiveNote, input: &mut Input) {
        self.acknowledge(live);
        self.runtime
            .block_on(wait(live, |state| state.pending == 0));
        input.poll(live);
        self.no_push(live); // One action must not hide a second queued packet.
    }

    /// Queue the ACK without updating the native input's displayed projection.
    fn acknowledge(&mut self, live: &LiveNote) {
        self.runtime.block_on(async {
            let frame = timeout(LIMIT, self.socket.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let ClientMessage::Push { change_id, update } =
                serde_json::from_str(frame.to_text().unwrap()).unwrap();
            self.peer.apply(&update).unwrap();
            let before = live.version();
            send(
                &mut self.socket,
                ServerMessage::Applied {
                    change_id,
                    revision: live.state().revision + 1,
                    update,
                },
            )
            .await
            .unwrap();
            timeout(LIMIT, async {
                while live.version() == before {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
        });
    }

    fn remote(&mut self, live: &LiveNote, delete: bool) {
        let update = if delete {
            self.peer.delete(&["p"])
        } else {
            self.peer.insert("p", 0, "чужой ")
        }
        .unwrap();
        self.apply_remote(live, update);
    }

    fn apply_remote(&mut self, live: &LiveNote, update: Vec<u8>) {
        let before = live.version();
        self.runtime.block_on(async {
            send(
                &mut self.socket,
                ServerMessage::Applied {
                    change_id: Uuid::now_v7(),
                    revision: live.state().revision + 1,
                    update,
                },
            )
            .await
            .unwrap();
            timeout(LIMIT, async {
                while live.version() == before {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
        });
    }

    fn archive(&mut self, live: &LiveNote) {
        let mut page = live.state().page.unwrap();
        page.archived = true;
        self.runtime.block_on(async {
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
            wait(live, |state| state.page.as_ref().unwrap().archived).await;
        });
    }
}

async fn send(socket: &mut Socket, message: ServerMessage) -> Result<()> {
    socket
        .send(Message::text(serde_json::to_string(&message)?))
        .await?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn apple_text() -> TestAppContext {
    let cx = TestAppContext::build_with_text_system(
        gpui::TestDispatcher::new(0),
        Some("block-geometry"),
        std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new()),
    );
    cx.update(gpui_kit::init);
    cx
}

struct NoteWindow {
    window: gpui::WindowHandle<crate::notes::Editor>,
    surface: gpui::Entity<BlockSurface>,
}

impl NoteWindow {
    fn open(cx: &mut TestAppContext, harness: &Harness, live: LiveNote, editable: bool) -> Self {
        let page = live.state().page.unwrap();
        let client = Client::new(&harness.scope.server).unwrap();
        let runtime = harness.runtime.handle().clone();
        let mut surface = None;
        let window = cx.open_window(size(px(390.), px(600.)), |window, cx| {
            let host = crate::notes::Editor::new(page, editable, live, client, runtime, window, cx);
            surface = Some(host.surface.clone());
            window.focus(&host.focus_handle(cx), cx);
            host
        });
        Self {
            window,
            surface: surface.unwrap(),
        }
    }

    fn frame(&self, cx: &mut TestAppContext, f: impl FnOnce(&mut gpui::Window, &mut gpui::App)) {
        cx.update_window(self.window.into(), |_, window, cx| {
            window.render_frame(cx);
            f(window, cx);
        })
        .unwrap();
    }

    fn keys(&self, cx: &mut TestAppContext, keys: &str) {
        for key in keys.split_whitespace() {
            self.frame(cx, |window, cx| window.press(key, cx));
        }
    }
}

fn host_window(
    cx: &mut TestAppContext,
    harness: &Harness,
    live: LiveNote,
    editable: bool,
) -> (
    gpui::WindowHandle<crate::notes::Editor>,
    gpui::Entity<crate::notes::Editor>,
) {
    host_with_client(
        cx,
        live,
        editable,
        Client::new(&harness.scope.server).unwrap(),
        harness.runtime.handle().clone(),
    )
}

fn host_with_client(
    cx: &mut TestAppContext,
    live: LiveNote,
    editable: bool,
    client: Client,
    runtime: tokio::runtime::Handle,
) -> (
    gpui::WindowHandle<crate::notes::Editor>,
    gpui::Entity<crate::notes::Editor>,
) {
    let page = live.state().page.unwrap();
    let mut entity = None;
    let handle = cx.open_window(size(px(1100.), px(650.)), |window, cx| {
        entity = Some(cx.entity());
        crate::notes::Editor::new(page, editable, live, client, runtime, window, cx)
    });
    (handle, entity.unwrap())
}

/// A synthetic loopback HTTP peer, not the application API/server or a database.
struct IssueMock {
    runtime: Runtime,
    client: Client,
    issue: nerveboard_core::Issue,
    requests: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for IssueMock {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl IssueMock {
    fn new(lose_first_response: bool) -> Self {
        Self::with_archive(lose_first_response, false)
    }

    fn with_archive(lose_first_response: bool, archived: bool) -> Self {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let issue = nerveboard_core::Issue {
            id: Uuid::now_v7(),
            space_id: Uuid::nil(),
            key: "SYN-1".into(),
            title: "Решение 🙂".into(),
            status: nerveboard_core::IssueStatus::Todo,
            start_date: None,
            due_date: None,
            assignee: None,
            version: 1,
            archived,
        };
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        // GPUI's deterministic scheduler must only be woken on its test thread.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (client, task) = runtime.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let client = Client::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
            let seen = requests.clone();
            let returned = issue.clone();
            let task = tokio::spawn(async move {
                let mut lost = false;
                loop {
                    let (mut socket, _) = listener.accept().await.unwrap();
                    let mut bytes = Vec::new();
                    loop {
                        let mut chunk = [0; 4096];
                        let len = socket.read(&mut chunk).await.unwrap();
                        if len == 0 { break; }
                        bytes.extend_from_slice(&chunk[..len]);
                        if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                            let headers = String::from_utf8_lossy(&bytes[..end]).to_lowercase();
                            let length = headers.lines().find_map(|line| line.strip_prefix("content-length: ").and_then(|value| value.parse::<usize>().ok())).unwrap_or(0);
                            if bytes.len() >= end + 4 + length { break; }
                        }
                    }
                    let request = String::from_utf8(bytes).unwrap();
                    let put = request.starts_with("PUT ");
                    seen.lock().unwrap().push(request);
                    if put && lose_first_response && !lost { lost = true; continue; }
                    let body = if put { serde_json::to_string(&returned).unwrap() } else { serde_json::to_string(&vec![returned.clone()]).unwrap() };
                    let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    socket.write_all(response.as_bytes()).await.unwrap();
                }
            });
            (client, task)
        });
        Self {
            runtime,
            client,
            issue,
            requests,
            task,
        }
    }
}

fn wait_host(
    cx: &mut TestAppContext,
    host: &gpui::Entity<crate::notes::Editor>,
    runtime: &Runtime,
    predicate: impl Fn(&crate::notes::Editor) -> bool,
) {
    let start = std::time::Instant::now();
    loop {
        cx.run_until_parked();
        if cx.read(|cx| predicate(host.read(cx))) {
            return;
        }
        assert!(start.elapsed() < LIMIT, "host did not observe mock result");
        runtime.block_on(async { tokio::time::sleep(Duration::from_millis(1)).await });
    }
}

#[gpui_kit::test]
fn host_creation_retries_same_request_and_embeds_one_uuid_without_replacing_source(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (mut harness, live) =
        Harness::open_profile("Решение 🙂", BlockAccess::ReadWrite, false, true);
    let mock = IssueMock::new(true);
    let (handle, host) = host_with_client(
        cx,
        live,
        true,
        mock.client.clone(),
        mock.runtime.handle().clone(),
    );
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    cx.update_window(handle.into(), |_, window, cx| {
        surface.update(cx, |s, cx| s.select(0..10, false, window, cx));
        window.render_frame(cx);
        window.click("create-note-issue", cx);
    })
    .unwrap();
    wait_host(cx, &host, &mock.runtime, |host| {
        host.issue_creation_message()
            .is_some_and(|message| message.contains("Повторить создание"))
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("create-note-issue").label(),
            Some("Повторить создание")
        );
        window.click("create-note-issue", cx);
    })
    .unwrap();
    wait_host(cx, &host, &mock.runtime, |host| {
        host.task_ids().contains(&mock.issue.id)
    });
    cx.update_window(handle.into(), |_, window, cx| {
        surface.update(cx, |s, cx| {
            assert_eq!(s.copy_text(), "Решение 🙂\u{fffc}");
            assert_eq!(s.state().pending, 1);
            harness.flush(&s.live, &mut s.input);
            s.changed(window, cx);
        });
    })
    .unwrap();
    wait_host(cx, &host, &mock.runtime, |host| {
        !host.links.has_pending_creation()
    });
    let requests = mock.requests.lock().unwrap();
    let puts: Vec<_> = requests
        .iter()
        .filter(|request| request.starts_with("PUT "))
        .collect();
    assert_eq!(puts.len(), 2);
    assert_eq!(puts[0].lines().next(), puts[1].lines().next());
    assert_eq!(
        puts[0].split("\r\n\r\n").nth(1),
        puts[1].split("\r\n\r\n").nth(1)
    );
    assert!(puts[0].contains("Решение 🙂"));
    assert_eq!(
        harness.peer.note().blocks().unwrap()[0].tasks,
        vec![(10, mock.issue.id)]
    );
    drop(requests);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("undo", cx);
        surface.update(cx, |s, _| {
            assert_eq!(s.copy_text(), "Решение 🙂");
            harness.flush(&s.live, &mut s.input);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
#[cfg(target_os = "macos")]
fn host_task_only_blank_pointer_does_not_open_issue(_: &mut TestAppContext) {
    let mut native = TestAppContext::build_with_text_system(
        gpui::TestDispatcher::new(0),
        Some("task-marker-geometry"),
        std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new()),
    );
    let cx = &mut native;
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open_profile("", BlockAccess::ReadWrite, false, true);
    let mock = IssueMock::new(false);
    let (handle, host) = host_with_client(
        cx,
        live,
        true,
        mock.client.clone(),
        mock.runtime.handle().clone(),
    );
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    cx.update_window(handle.into(), |_, window, cx| {
        let seen = opened.clone();
        cx.subscribe(&host, move |_, event: &crate::shell::OpenIssue, _| {
            seen.borrow_mut().push(event.0);
        })
        .detach();
        surface.update(cx, |s, cx| {
            let target = s.task_target().unwrap();
            s.insert_task(target, mock.issue.id, window, cx).unwrap();
            harness.flush(&s.live, &mut s.input);
            s.changed(window, cx);
        });
        window.render_frame(cx);
        let raw = window.text_system().shape_line(
            "\u{fffc}".into(),
            px(16.),
            &[gpui::TextRun {
                len: 3,
                font: window.text_style().font(),
                color: gpui::rgb(crate::ui::INK).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        );
        assert_eq!(raw.width, px(0.));
        let bounds = window.find("block-note-surface").bounds();
        let far_blank = gpui::point(bounds.right() - px(2.), bounds.bottom() - px(4.));
        surface.update(cx, |s, cx| {
            s.mouse_down(
                &gpui::MouseDownEvent {
                    button: gpui::MouseButton::Left,
                    position: far_blank,
                    ..Default::default()
                },
                window,
                cx,
            )
        });
        surface.update(cx, |s, cx| {
            s.mouse_up(
                &gpui::MouseUpEvent {
                    button: gpui::MouseButton::Left,
                    position: far_blank,
                    ..Default::default()
                },
                window,
                cx,
            )
        });
        surface.update(cx, |s, _| {
            assert!(s.focus.is_focused(window));
            assert!(s.input.selected.is_empty());
            harness.no_push(&s.live);
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        opened.borrow().is_empty(),
        "blank surface opened {:?}",
        opened.borrow()
    );
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn host_task_marker_bounded_geometry_drag_and_roles_preserve_native_text(cx: &mut TestAppContext) {
    let _ = cx;
    for writable in [true, false] {
        for (prefix, suffix) in [
            (String::new(), String::new()),
            ("аб🚲 ".into(), " подпись после ссылки".into()),
            (
                "длинная строка с переносом ".repeat(12),
                "\nподпись\nконец".into(),
            ),
        ] {
            let mut native = TestAppContext::build_with_text_system(
                gpui::TestDispatcher::new(0),
                Some("task-marker-matrix"),
                std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new()),
            );
            let cx = &mut native;
            cx.update(gpui_kit::init);
            let text = format!("{prefix}{suffix}");
            let at = prefix.encode_utf16().count();
            let (mut harness, live) =
                Harness::open_profile(&text, BlockAccess::ReadWrite, false, true);
            let mock = IssueMock::new(false);
            let (handle, host) = host_with_client(
                cx,
                live,
                true,
                mock.client.clone(),
                mock.runtime.handle().clone(),
            );
            let surface = cx.read(|cx| host.read(cx).surface.clone());
            let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            cx.update_window(handle.into(), |_, window, cx| {
                let seen = opened.clone();
                cx.subscribe(&host, move |_, event: &crate::shell::OpenIssue, _| {
                    seen.borrow_mut().push(event.0);
                })
                .detach();
                surface.update(cx, |s, cx| {
                    s.select(at..at, false, window, cx);
                    let target = s.task_target().unwrap();
                    s.insert_task(target, mock.issue.id, window, cx).unwrap();
                    harness.flush(&s.live, &mut s.input);
                    s.set_writable(writable, cx);
                    s.changed(window, cx);
                });
                window.render_frame(cx);
                let marker = window.find(("inline-task", 0usize));
                assert_eq!(
                    marker.label(),
                    Some(format!("Открыть задачу {}", mock.issue.id).as_str())
                );
                surface.update(cx, |s, cx| {
                    let expected = format!("{prefix}\u{fffc}{suffix}");
                    assert_eq!(s.copy_text(), expected);
                    assert_eq!(
                        s.text_length_utf16(window, cx),
                        Some(text.encode_utf16().count() + 1)
                    );
                    assert_eq!(
                        s.text_for_range(at..at + 1, &mut None, window, cx)
                            .as_deref(),
                        Some("\u{fffc}")
                    );
                    let bounds = s
                        .layout
                        .iter()
                        .flat_map(paint::task_bounds)
                        .next()
                        .unwrap()
                        .1;
                    assert_eq!(bounds.size, size(paint::TASK_WIDTH, paint::LINE_HEIGHT));
                    assert_eq!(s.task_at(bounds.center()), Some(mock.issue.id));
                    let before = s
                        .bounds_for_range(at..at, Bounds::default(), window, cx)
                        .unwrap();
                    let after = s
                        .bounds_for_range(at + 1..at + 1, Bounds::default(), window, cx)
                        .unwrap();
                    assert_ne!(before.origin, after.origin);
                    if prefix.len() > 100 {
                        assert!(bounds.top() > s.layout[0].bounds.top());
                    }
                    for blank in [
                        gpui::point(bounds.left() - px(1.), bounds.center().y),
                        gpui::point(bounds.right() + px(1.), bounds.center().y),
                        gpui::point(
                            s.layout[0].bounds.right() - px(2.),
                            bounds.bottom() + px(1.),
                        ),
                        gpui::point(s.layout[0].bounds.left(), s.layout[0].bounds.top() - px(1.)),
                        gpui::point(
                            s.layout.last().unwrap().bounds.right(),
                            s.layout.last().unwrap().bounds.bottom() + px(8.),
                        ),
                    ] {
                        assert_eq!(s.task_at(blank), None, "blank {blank:?}, marker {bounds:?}");
                        let caret = s.index_at(blank).unwrap();
                        s.mouse_down(
                            &gpui::MouseDownEvent {
                                position: blank,
                                button: gpui::MouseButton::Left,
                                click_count: 1,
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                        s.mouse_up(
                            &gpui::MouseUpEvent {
                                position: blank,
                                button: gpui::MouseButton::Left,
                                ..Default::default()
                            },
                            window,
                            cx,
                        );
                        assert_eq!(s.input.selected, caret..caret);
                    }
                    // Shift extends selection even when the pointer is over the object.
                    s.select(0..0, false, window, cx);
                    let shift = gpui::Modifiers {
                        shift: true,
                        ..Default::default()
                    };
                    s.mouse_down(
                        &gpui::MouseDownEvent {
                            position: bounds.center(),
                            button: gpui::MouseButton::Left,
                            click_count: 1,
                            modifiers: shift,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    s.mouse_up(
                        &gpui::MouseUpEvent {
                            position: bounds.center(),
                            button: gpui::MouseButton::Left,
                            modifiers: shift,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    // A drag started on the marker must select, not navigate.
                    s.select(at..at, false, window, cx);
                    let from = bounds.origin + gpui::point(px(2.), px(10.));
                    let to = bounds.origin + gpui::point(paint::TASK_WIDTH - px(2.), px(10.));
                    s.mouse_down(
                        &gpui::MouseDownEvent {
                            position: from,
                            button: gpui::MouseButton::Left,
                            click_count: 1,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    s.mouse_move(
                        &gpui::MouseMoveEvent {
                            position: to,
                            pressed_button: Some(gpui::MouseButton::Left),
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    s.mouse_up(
                        &gpui::MouseUpEvent {
                            position: to,
                            button: gpui::MouseButton::Left,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    assert_eq!(s.input.selected, at..at + 1);
                    // Clicking an object to collapse an existing selection is not activation.
                    s.mouse_down(
                        &gpui::MouseDownEvent {
                            position: to,
                            button: gpui::MouseButton::Left,
                            click_count: 1,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    s.mouse_up(
                        &gpui::MouseUpEvent {
                            position: to,
                            button: gpui::MouseButton::Left,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    if !writable {
                        s.select(at..at + 1, false, window, cx);
                        s.replace_text_in_range(None, "NO", window, cx);
                        s.replace_and_mark_text_in_range(None, "NO", None, window, cx);
                        s.unmark_text(window, cx);
                        assert_eq!(s.copy_text(), expected);
                        assert!(!s.accepts_text_input(window, cx));
                    }
                    harness.no_push(&s.live);
                });
            })
            .unwrap();
            cx.run_until_parked();
            assert!(opened.borrow().is_empty());
            cx.update_window(handle.into(), |_, window, cx| {
                surface.update(cx, |s, cx| s.select(at..at, false, window, cx));
                window.render_frame(cx);
                let center = surface
                    .read(cx)
                    .layout
                    .iter()
                    .flat_map(paint::task_bounds)
                    .next()
                    .unwrap()
                    .1
                    .center();
                window.drag(center, center, cx);
            })
            .unwrap();
            cx.run_until_parked();
            assert_eq!(&*opened.borrow(), &[mock.issue.id]);
            cx.update_window(handle.into(), |_, window, cx| {
                window.render_frame(cx);
                window.click(("note-task", 0usize), cx);
                surface.update(cx, |s, _| harness.no_push(&s.live));
            })
            .unwrap();
            cx.run_until_parked();
            assert_eq!(&*opened.borrow(), &[mock.issue.id, mock.issue.id]);
        }
    }
}

#[gpui_kit::test]
fn host_existing_task_picker_and_native_embed_emit_the_same_uuid(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open("аб🚲", BlockAccess::ReadWrite, false);
    let mock = IssueMock::new(false);
    let (handle, host) = host_with_client(
        cx,
        live,
        true,
        mock.client.clone(),
        mock.runtime.handle().clone(),
    );
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    let opened = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    cx.update_window(handle.into(), |_, window, cx| {
        let seen = opened.clone();
        cx.subscribe(&host, move |_, event: &crate::shell::OpenIssue, _| {
            seen.borrow_mut().push(event.0)
        })
        .detach();
        surface.update(cx, |s, cx| s.select(2..2, false, window, cx));
        window.render_frame(cx);
        window.click("link-issue", cx);
    })
    .unwrap();
    wait_host(cx, &host, &mock.runtime, |host| {
        host.links.picking
            && host.issue_creation_message().is_none()
            && !mock.requests.lock().unwrap().is_empty()
    });
    // HTTP completion and the GPUI future are separate; wait for the actual option.
    let start = std::time::Instant::now();
    loop {
        cx.run_until_parked();
        let found = cx
            .update_window(handle.into(), |_, window, cx| {
                window.render_frame(cx);
                window.try_find(("link-choice", 0usize)).is_some()
            })
            .unwrap();
        if found {
            break;
        }
        assert!(start.elapsed() < LIMIT);
        mock.runtime
            .block_on(async { tokio::time::sleep(Duration::from_millis(1)).await });
    }
    cx.update_window(handle.into(), |_, window, cx| {
        window.click(("link-choice", 0usize), cx);
        surface.update(cx, |s, cx| {
            assert_eq!(s.copy_text(), "аб\u{fffc}🚲");
            harness.flush(&s.live, &mut s.input);
            s.changed(window, cx);
        });
    })
    .unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("note-task", 0usize), cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let caret = surface.update(cx, |s, cx| {
            s.bounds_for_range(2..3, Bounds::default(), window, cx)
                .unwrap()
        });
        window.drag(
            caret.origin + gpui::point(px(0.1), px(10.)),
            caret.origin + gpui::point(px(0.1), px(10.)),
            cx,
        );
    })
    .unwrap();
    assert_eq!(&*opened.borrow(), &[mock.issue.id, mock.issue.id]);
}

#[gpui_kit::test]
fn host_created_task_survives_deleted_source_without_recreating_it_or_retrying_at_neighbor(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open("Решение 🙂", BlockAccess::ReadWrite, false);
    let mock = IssueMock::new(true);
    let (handle, host) = host_with_client(
        cx,
        live,
        true,
        mock.client.clone(),
        mock.runtime.handle().clone(),
    );
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    cx.update_window(handle.into(), |_, window, cx| {
        surface.update(cx, |s, cx| s.select(0..10, false, window, cx));
        window.render_frame(cx);
        window.click("create-note-issue", cx);
    })
    .unwrap();
    wait_host(cx, &host, &mock.runtime, |host| {
        host.issue_creation_message().is_some()
    });
    cx.update_window(handle.into(), |_, window, cx| {
        surface.update(cx, |s, cx| {
            harness.remote(&s.live, true);
            s.input.poll(&s.live);
            s.changed(window, cx);
        });
        window.render_frame(cx);
        window.click("create-note-issue", cx);
    })
    .unwrap();
    wait_host(cx, &host, &mock.runtime, |host| {
        host.issue_creation_message()
            .is_some_and(|msg| msg.contains("создана"))
    });
    cx.update_window(handle.into(), |_, window, cx| {
        surface.update(cx, |s, _| {
            assert!(s.state().blocks.as_ref().unwrap().blocks.is_empty());
            assert_eq!(s.state().pending, 0);
            harness.no_push(&s.live);
        });
        assert!(host.read(cx).task_ids().is_empty());
        assert!(host.update(cx, |host, cx| host.can_leave(cx)));
        window.render_frame(cx);
        window.click("copy-created-issue", cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some(mock.issue.id.to_string().as_str())
        );
        surface.update(cx, |s, cx| {
            s.replace_text_in_range(None, "новый блок", window, cx);
            harness.flush(&s.live, &mut s.input);
            s.changed(window, cx);
        });
        window.render_frame(cx);
        window.click("create-note-issue", cx);
        surface.update(cx, |s, _| {
            assert_eq!(s.copy_text(), "новый блок\u{fffc}");
            harness.flush(&s.live, &mut s.input);
            assert_ne!(s.state().blocks.as_ref().unwrap().blocks[0].id, "p");
            assert_eq!(
                s.state().blocks.as_ref().unwrap().blocks[0].tasks,
                vec![(10, mock.issue.id)]
            );
        });
    })
    .unwrap();
    assert_eq!(
        mock.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|request| request.starts_with("PUT "))
            .count(),
        2
    );
}

#[gpui_kit::test]
fn production_host_owns_persistent_v1_toolbar_and_addressed_links(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open_profile("я🚲ёж", BlockAccess::ReadWrite, true, true);
    let (handle, host) = host_window(cx, &harness, live, true);
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    cx.update_window(handle.into(), |_, window, cx| {
        window.focus(&host.focus_handle(cx), cx);
        surface.update(cx, |s, cx| {
            assert!(s.state().blocks.is_some());
            assert!(s.state().blocks.is_some());
            assert!(!s.can_undo() && !s.can_redo());
            s.select(1..1, false, window, cx);
            s.replace_text_in_range(None, "Ж", window, cx);
            assert!(s.can_undo() && !s.can_redo());
            assert_eq!(s.state().pending, 1);
            harness.flush(&s.live, &mut s.input);
            s.changed(window, cx);
        });
        window.render_frame(cx);
        window.click("undo", cx);
        surface.update(cx, |s, _| {
            assert_eq!(s.copy_text(), "я🚲\nёж");
            assert!(s.can_redo() && !s.can_undo());
            harness.flush(&s.live, &mut s.input);
        });
        window.render_frame(cx);
        window.click("redo", cx);
        surface.update(cx, |s, _| {
            assert_eq!(s.copy_text(), "яЖ🚲\nёж");
            harness.flush(&s.live, &mut s.input);
        });
        window.render_frame(cx);
        window.click("block-down", cx);
        surface.update(cx, |s, _| {
            assert_eq!(s.copy_text(), "ёж\nяЖ🚲");
            assert!(s.can_move(false) && !s.can_move(true));
            harness.flush(&s.live, &mut s.input);
        });
        window.render_frame(cx);
        window.click("block-up", cx);
        surface.update(cx, |s, _| {
            assert_eq!(s.copy_text(), "яЖ🚲\nёж");
            harness.flush(&s.live, &mut s.input);
        });
        let task = Uuid::now_v7();
        surface.update(cx, |s, cx| {
            s.select(0..2, false, window, cx);
            let target = s.task_target().unwrap();
            s.insert_task(target, task, window, cx).unwrap();
            assert_eq!(s.copy_text(), "яЖ\u{fffc}🚲\nёж");
            harness.flush(&s.live, &mut s.input);
            let blocks = s.state().blocks.as_ref().unwrap();
            assert_eq!(blocks.blocks[0].tasks, vec![(2, task)]);
        });
        window.render_frame(cx);
        let observed: serde_json::Value =
            serde_json::from_str(window.find("block-note-state").label().unwrap()).unwrap();
        assert_eq!(
            observed["blocks"][0]["tasks"],
            serde_json::json!([[2, task]])
        );
        assert_eq!(observed["blocks"][0]["text"], "яЖ\u{fffc}🚲");
        assert!(host.update(cx, |host, cx| host.can_leave(cx)));
    })
    .unwrap();
    assert!(
        harness
            .profile
            .as_ref()
            .unwrap()
            .path()
            .join("notes-v1")
            .is_dir()
    );
    assert!(
        !harness
            .profile
            .as_ref()
            .unwrap()
            .path()
            .join("outbox.sqlite3")
            .exists()
    );
    let disk = nerveboard_outbox::Outbox::open(&harness.path)
        .unwrap()
        .restore_local(&harness.scope)
        .unwrap();
    assert!(disk.snapshot.is_some());
}

#[gpui_kit::test]
fn host_guard_distinguishes_preedit_refusal_pending_and_live_durable_draft(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (mut harness, live) =
        Harness::open_profile("исходный", BlockAccess::ReadWrite, false, true);
    let (handle, host) = host_window(cx, &harness, live, true);
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    cx.update_window(handle.into(), |_, window, cx| {
        surface.update(cx, |s, cx| {
            s.replace_and_mark_text_in_range(None, "漢🙂", None, window, cx);
            assert!(s.has_unsubmitted_input());
            assert!(s.state().draft.is_none() && !s.state().draft_durable);
            harness.no_push(&s.live);
        });
        assert!(!host.update(cx, |host, cx| host.can_leave(cx)));
        window.render_frame(cx);
        assert!(
            window
                .find("note-sync-status")
                .label()
                .unwrap()
                .contains("не сохранён")
        );
        window.click("copy-ui-draft", cx);
        assert!(
            cx.read_from_clipboard()
                .unwrap()
                .text()
                .unwrap()
                .contains("漢🙂")
        );
        assert!(
            window
                .find("note-live-state")
                .label()
                .unwrap()
                .contains("черновик: нет")
        );
        window.click("reset-ui-draft", cx);
        assert!(host.update(cx, |host, cx| host.can_leave(cx)));
        surface.update(cx, |s, cx| {
            s.replace_text_in_range(None, "accepted", window, cx);
        });
        assert!(!host.update(cx, |host, cx| host.can_leave(cx)));
        surface.update(cx, |s, cx| {
            harness.flush(&s.live, &mut s.input);
            s.changed(window, cx);
            harness.remote(&s.live, false);
            s.replace_text_in_range(None, "refused UI draft", window, cx);
            assert!(s.has_unsubmitted_input());
            assert_eq!(s.state().pending, 0);
            assert!(s.state().draft.is_none());
            harness.no_push(&s.live);
        });
        assert!(!host.update(cx, |host, cx| host.can_leave(cx)));
        window.render_frame(cx);
        assert!(
            window
                .find("note-sync-status")
                .label()
                .unwrap()
                .contains("не сохранён")
        );
        window.click("reset-block-draft", cx);
        assert!(host.update(cx, |host, cx| host.can_leave(cx)));
        window.render_frame(cx);
        assert_eq!(
            window.find("note-sync-status").label(),
            Some("Синхронизировано")
        );
        surface.update(cx, |s, cx| {
            assert!(s.focus.is_focused(window));
            let (displayed, block, _) = s.current_block().unwrap();
            s.set_kind(
                displayed,
                block,
                nerveboard_live::BlockKind::Checkbox(false),
                window,
                cx,
            )
            .unwrap();
            harness.flush(&s.live, &mut s.input);
            s.replace_text_in_range(None, " held", window, cx);
            harness.runtime.block_on(async {
                let frame = timeout(LIMIT, harness.socket.next())
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap();
                let ClientMessage::Push { .. } =
                    serde_json::from_str(frame.to_text().unwrap()).unwrap();
                send(
                    &mut harness.socket,
                    ServerMessage::Error {
                        error: nerveboard_core::ApiError {
                            code: "page_full".into(),
                            message: "Synthetic refusal".into(),
                        },
                    },
                )
                .await
                .unwrap();
                wait(&s.live, |state| state.held > 0 && state.draft_durable).await;
            });
            s.input.poll(&s.live);
            s.changed(window, cx);
            assert_eq!(s.state().pending, s.state().held);
            assert!(!s.has_unsubmitted_input());
            assert!(s.state().draft.is_some() && s.state().draft_durable);
        });
    })
    .unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(!host.update(cx, |host, cx| host.can_leave(cx)));
        assert!(host.read(cx).state.draft_durable);
        assert_eq!(window.find("block-kind").disabled(), Some(true));
        window.focus(&host.focus_handle(cx), cx);
        let held = surface.read(cx).live.state();
        window.click(("block-checkbox", 0usize), cx);
        for key in [
            "home",
            "cmd-shift-k",
            "enter",
            "backspace",
            "cmd-a",
            "cmd-b",
        ] {
            window.press(key, cx);
        }
        assert!(window.try_find("block-bold").is_none());
        assert!(window.try_find("block-kind-heading").is_none());
        assert_eq!(surface.read(cx).live.state(), held);
        assert!(!surface.read(cx).has_unsubmitted_input());
        assert!(
            window
                .find("note-live-state")
                .label()
                .unwrap()
                .contains("черновик: на диске")
        );
        window.click("local-draft", cx);
        assert!(
            cx.read_from_clipboard()
                .unwrap()
                .text()
                .unwrap()
                .contains("held")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn host_metadata_archive_and_readonly_gate_native_callbacks(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open("текст", BlockAccess::ReadWrite, false);
    let (handle, host) = host_window(cx, &harness, live, true);
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    let changed = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let actions = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    cx.update_window(handle.into(), |_, window, cx| {
        let seen = changed.clone();
        cx.subscribe(&host, move |_, event: &crate::notes::PageChanged, _| {
            seen.borrow_mut().push(event.0.clone())
        })
        .detach();
        let seen = actions.clone();
        cx.subscribe(&host, move |_, event: &crate::notes::PageAction, _| {
            seen.borrow_mut().push(*event)
        })
        .detach();
        window.render_frame(cx);
        window.click("note-rename", cx);
        window.click("note-archive", cx);
        surface.update(cx, |s, cx| {
            let mut page = s.state().page.clone().unwrap();
            page.title = "Новый заголовок".into();
            harness.runtime.block_on(async {
                send(
                    &mut harness.socket,
                    ServerMessage::Snapshot {
                        snapshot: Snapshot {
                            page,
                            update: harness.peer.note().snapshot().unwrap(),
                        },
                    },
                )
                .await
                .unwrap();
                wait(&s.live, |state| {
                    state.page.as_ref().unwrap().title == "Новый заголовок"
                })
                .await;
            });
            s.input.poll(&s.live);
            s.changed(window, cx);
        });
    })
    .unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("note-title").label(), Some("Новый заголовок"));
        assert_eq!(host.read(cx).page.title, "Новый заголовок");
        host.update(cx, |host, cx| {
            let mut page = host.page.clone();
            page.archived = true;
            host.set_metadata(&page, cx);
        });
        surface.update(cx, |s, cx| {
            assert!(!s.mutation_ready());
            s.replace_text_in_range(None, "NO", window, cx);
            s.replace_and_mark_text_in_range(None, "NO", None, window, cx);
            s.undo(window, cx);
            assert_eq!(s.copy_text(), "текст");
            harness.no_push(&s.live);
        });
        host.update(cx, |host, cx| {
            host.surface_changed(cx);
            assert!(
                host.page.archived,
                "local metadata must not be overwritten by unchanged WS state"
            );
        });
        window.render_frame(cx);
        assert!(window.try_find("note-archive").is_none());
        assert!(window.try_find("create-note-issue").is_none());
    })
    .unwrap();
    assert!(changed.borrow().iter().any(|page| page.archived));
    assert!(matches!(
        actions.borrow().as_slice(),
        [
            crate::notes::PageAction::Rename,
            crate::notes::PageAction::Archive
        ]
    ));
    let (mut reader, live) = Harness::open("читать", BlockAccess::ReadOnly, false);
    let (handle, host) = host_window(cx, &reader, live, false);
    cx.update_window(handle.into(), |_, window, cx| {
        let surface = host.read(cx).surface.clone();
        surface.update(cx, |s, cx| {
            s.replace_text_in_range(None, "NO", window, cx);
            assert!(s.task_target().is_err());
            assert!(!s.can_move(true) && !s.can_undo());
            s.select(0..6, false, window, cx);
            assert_eq!(s.selected_text(), "читать");
            reader.no_push(&s.live);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn host_long_document_scroll_reveal_geometry_and_preferred_vertical_column(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let text = format!(
        "длинная строка для проверки колонки\nx\nдлинная строка для проверки колонки\n{}",
        "аб🚲 длинный текст ".repeat(300)
    );
    let (mut harness, live) = Harness::open(&text, BlockAccess::ReadWrite, false);
    let (handle, host) = host_window(cx, &harness, live, true);
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    cx.update_window(handle.into(), |_, window, cx| {
        window.focus(&host.focus_handle(cx), cx);
        window.render_frame(cx);
        surface.update(cx, |s, cx| {
            s.select(12..12, false, window, cx);
            s.move_vertical(true, false, window, cx);
            let column = s.preferred_x.unwrap();
            s.move_vertical(true, false, window, cx);
            assert_eq!(s.preferred_x, Some(column));
            assert_eq!(
                s.head(),
                "длинная строка для проверки колонки\nx\n"
                    .encode_utf16()
                    .count()
                    + 12
            );
            let end = s.copy_text().encode_utf16().count();
            s.select(end..end, false, window, cx);
        });
        for _ in 0..3 {
            window.render_frame(cx);
        }
        surface.update(cx, |s, cx| {
            assert!(s.scroll.offset().y < px(0.));
            let head = s.head();
            let caret = s
                .bounds_for_range(head..head, Bounds::default(), window, cx)
                .unwrap();
            let viewport = s.scroll.bounds();
            assert!(
                caret.top() >= viewport.top() && caret.bottom() <= viewport.bottom() + px(1.),
                "{caret:?} outside {viewport:?}"
            );
            assert_eq!(
                s.character_index_for_point(caret.center(), window, cx),
                Some(head)
            );
            s.select(0..0, false, window, cx);
        });
        for _ in 0..3 {
            window.render_frame(cx);
        }
        surface.update(cx, |s, _| {
            assert!(s.scroll.offset().y.abs() < px(1.));
            harness.no_push(&s.live);
        });
    })
    .unwrap();
}

async fn wait(live: &LiveNote, predicate: impl Fn(&LiveState) -> bool) -> LiveState {
    timeout(LIMIT, async {
        loop {
            let state = live.state();
            if predicate(&state) {
                return state;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap()
}

#[test]
fn utf16_projection_is_exact_across_blocks_and_surrogates() {
    let projection = model::Projection {
        rows: vec![("a".into(), "я🚲".into()), ("b".into(), "ёж".into())],
    };
    assert_eq!(projection.len(), 6);
    assert_eq!(projection.point(1), Some(("a".into(), 1)));
    assert_eq!(projection.point(2), None);
    assert_eq!(projection.point(3), Some(("a".into(), 3)));
    assert_eq!(projection.point(4), Some(("b".into(), 0)));
    assert_eq!(projection.point(6), Some(("b".into(), 2)));
    assert_eq!(projection.point(7), None);
    assert_eq!(projection.offset(&("b".into(), 1)), Some(5));
    assert_eq!(projection.slice(1..5).as_deref(), Some("🚲\nё"));
    assert!(projection.slice(2..5).is_none());
}

#[test]
fn typing_and_replacement_target_blocks_without_recreating_structure() {
    let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, true);
    let ids = live
        .state()
        .blocks
        .unwrap()
        .blocks
        .iter()
        .map(|block| block.id.clone())
        .collect::<Vec<_>>();
    let mut input = Input::new(live.state(), true);
    input.select(3..5, false, &live).unwrap();
    input.replace(None, "ёж", &live);
    assert!(input.warning.is_none());
    assert_eq!(input.projection.text(), "аб\nёжв");
    assert_eq!(live.state().pending, 1);
    harness.push();
    assert_eq!(
        harness.peer.note().block_ids().unwrap(),
        ids.iter().map(String::as_str).collect::<Vec<_>>()
    );
    assert_eq!(harness.peer.note().blocks().unwrap()[1].text, "ёжв");
    input.replace(None, "🙂", &live);
    assert_eq!(input.selected, 7..7);
    assert_eq!(live.state().pending, 2);
}

#[test]
fn forward_reverse_and_cross_block_selection_preserve_relative_direction() {
    let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, true);
    let mut input = Input::new(live.state(), true);
    for reversed in [false, true] {
        input.select(1..5, reversed, &live).unwrap();
        let state = live.state().blocks.unwrap();
        let (a, h) = state.selection_points.unwrap();
        assert_eq!(
            (input.projection.offset(&a), input.projection.offset(&h)),
            if reversed {
                (Some(5), Some(1))
            } else {
                (Some(1), Some(5))
            }
        );
        assert!(state.selection.is_some());
        input.poll(&live);
        assert_eq!(input.selected, 1..5);
        assert_eq!(input.reversed, reversed);
    }
    harness.no_push(&live);
    input.replace(None, "я", &live);
    assert_eq!(input.projection.text(), "аяв");
    assert_eq!(live.state().pending, 1);
    harness.push();
    assert_eq!(harness.peer.note().blocks().unwrap()[0].text, "аяв");
}

#[test]
fn ime_updates_enqueue_nothing_and_commit_one_original_anchored_replacement() {
    let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, false);
    let mut input = Input::new(live.state(), true);
    input.select(2..4, false, &live).unwrap();
    input.mark(None, "к", Some(1..1), &live);
    input.mark(None, "漢🙂", Some(1..3), &live);
    assert_eq!(input.projection.text(), "аб漢🙂в");
    assert_eq!(input.marked(), Some(2..5));
    assert_eq!(input.selected, 3..5);
    assert_eq!(live.state().blocks.unwrap().blocks[0].text, "аб🚲в");
    harness.no_push(&live);
    input.replace(None, "漢🙂", &live);
    assert!(input.warning.is_none());
    assert!(input.marked().is_none());
    assert_eq!(live.state().pending, 1);
    harness.push();
    assert_eq!(harness.peer.note().blocks().unwrap()[0].text, "аб漢🙂в");
}

#[test]
fn ack_during_ime_preserves_original_anchored_intent_with_or_without_poll() {
    for poll in [false, true] {
        let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, false);
        let mut input = Input::new(live.state(), true);
        input.replace(None, "я", &live);
        input.select(3..5, false, &live).unwrap();
        input.mark(None, "漢🙂", Some(1..3), &live);
        let displayed = input.state.blocks.as_ref().unwrap().displayed;
        harness.acknowledge(&live);
        if poll {
            input.poll(&live);
        }
        assert_eq!(input.state.blocks.as_ref().unwrap().displayed, displayed);
        assert!(input.warning.is_none());
        assert_eq!(input.marked(), Some(3..6));
        input.commit_marked(&live);
        input.commit_marked(&live); // Native duplicate unmark is not another command.
        assert!(input.warning.is_none());
        assert_eq!(input.projection.text(), "яаб漢🙂в");
        assert_eq!(live.state().pending, 1);
        harness.flush(&live, &mut input);
        assert_eq!(harness.peer.note().blocks().unwrap()[0].text, "яаб漢🙂в");
    }
}

#[test]
fn selection_or_permission_changes_during_ime_still_refuse_original_commit() {
    for access in [false, true] {
        for poll in [false, true] {
            let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, false);
            let mut input = Input::new(live.state(), true);
            input.select(2..4, false, &live).unwrap();
            input.mark(None, "漢🙂", None, &live);
            if access {
                live.set_access(BlockAccess::ReadOnly);
                live.set_access(BlockAccess::ReadWrite);
            } else {
                let displayed = live.state().blocks.unwrap().displayed;
                let selected = live
                    .block_selection(displayed, ("p".into(), 0), ("p".into(), 0))
                    .unwrap();
                live.command(displayed, BlockCommand::Select(Some(selected)))
                    .unwrap();
            }
            if poll {
                input.poll(&live);
            }
            input.commit_marked(&live);
            assert!(input.warning.is_some());
            assert_eq!(input.projection.text(), "аб漢🙂в");
            assert_eq!(live.state().blocks.unwrap().blocks[0].text, "аб🚲в");
            harness.no_push(&live);
        }
    }
}

#[test]
fn native_unmark_commits_once_and_cancel_restores_base_without_push() {
    let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, false);
    let mut input = Input::new(live.state(), true);
    input.select(2..4, false, &live).unwrap();
    input.mark(None, "临时", None, &live);
    input.cancel_marked();
    assert_eq!(input.projection.text(), "аб🚲в");
    assert_eq!(input.selected, 2..4);
    harness.no_push(&live);
    input.mark(None, "前", None, &live);
    input.mark(None, "", None, &live);
    assert_eq!(input.projection.text(), "аб🚲в");
    harness.no_push(&live);
    input.mark(None, "漢", None, &live);
    input.commit_marked(&live);
    input.commit_marked(&live);
    assert_eq!(live.state().pending, 1);
    harness.push();
    assert_eq!(harness.peer.note().blocks().unwrap()[0].text, "аб漢в");
}

#[test]
fn unseen_remote_input_refuses_typing_without_retry_and_retains_draft() {
    let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, false);
    let mut input = Input::new(live.state(), true);
    input.select(2..4, false, &live).unwrap();
    harness.remote(&live, false);
    input.replace(None, "мой", &live);
    assert!(input.warning.is_some());
    assert_eq!(input.projection.text(), "абмойв");
    input.poll(&live);
    input.replace(None, "!", &live);
    assert_eq!(input.projection.text(), "абмой!в");
    harness.no_push(&live);
    input.reset(&live);
    assert_eq!(input.projection.text(), "чужой аб🚲в");
}

#[test]
fn first_preedit_on_unseen_revision_is_retained_but_never_sent() {
    let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, false);
    let mut input = Input::new(live.state(), true);
    input.select(2..4, false, &live).unwrap();
    harness.remote(&live, false);
    input.mark(None, "漢🙂", None, &live);
    assert!(input.warning.is_some());
    assert_eq!(input.projection.text(), "аб漢🙂в");
    harness.no_push(&live);
}

#[test]
fn remote_input_or_deletion_during_ime_never_retargets_commit() {
    for delete in [false, true] {
        for poll in [false, true] {
            let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, true);
            let mut input = Input::new(live.state(), true);
            input.select(0..1, false, &live).unwrap();
            input.mark(None, "漢🙂", None, &live);
            harness.remote(&live, delete);
            if poll {
                input.poll(&live);
            }
            input.replace(None, "漢🙂", &live);
            assert!(input.warning.is_some());
            assert_eq!(input.projection.text(), "漢🙂б\n🚲в");
            assert!(
                live.state()
                    .blocks
                    .unwrap()
                    .blocks
                    .iter()
                    .all(|block| !block.text.contains('漢'))
            );
            harness.no_push(&live);
        }
    }
}

#[test]
fn overlimit_input_stays_copyable_without_enqueue() {
    let text = "я".repeat(nerveboard_core::MAX_UPDATE_BYTES);
    let (mut harness, live) = Harness::open("аб", BlockAccess::ReadWrite, false);
    let mut input = Input::new(live.state(), true);
    input.replace(None, &text, &live);
    assert!(input.warning.is_some());
    assert!(input.projection.text().starts_with(&text));
    input.poll(&live);
    assert!(input.projection.text().starts_with(&text));
    harness.no_push(&live);
}

#[test]
fn readonly_selection_and_copy_do_not_write_even_via_direct_native_callbacks() {
    let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadOnly, true);
    let mut input = Input::new(live.state(), false);
    input.select(1..5, true, &live).unwrap();
    let selected = input.projection.slice(input.selected.clone());
    input.replace(None, "NO", &live);
    input.mark(None, "NO", None, &live);
    assert_eq!(selected.as_deref(), Some("б\n🚲"));
    assert_eq!(input.projection.text(), "аб\n🚲в");
    assert!(input.marked().is_none());
    harness.no_push(&live);
}

#[test]
fn stopped_view_keeps_copy_selection_without_writing() {
    let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, false);
    let mut state = live.state();
    state.ready = false;
    let mut input = Input::new(state, true);
    assert!(!input.can_write());
    input.select(2..4, true, &live).unwrap();
    input.replace(None, "NO", &live);
    input.mark(None, "NO", None, &live);
    assert_eq!(
        input.projection.slice(input.selected.clone()).as_deref(),
        Some("🚲")
    );
    assert_eq!(input.projection.text(), "аб🚲в");
    harness.no_push(&live);
}

#[test]
fn surrogate_half_is_not_rounded_into_an_edit() {
    let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, false);
    let mut input = Input::new(live.state(), true);
    assert!(input.select(3..4, false, &live).is_err());
    input.replace(Some(3..4), "NO", &live);
    assert!(input.warning.is_some());
    assert_eq!(input.projection.text(), "аб🚲в");
    harness.no_push(&live);
}

#[test]
fn empty_common_paragraph_accepts_first_cyrillic_and_emoji_insert() {
    let (mut harness, live) = Harness::open("", BlockAccess::ReadWrite, false);
    let mut input = Input::new(live.state(), true);
    assert_eq!(input.projection.point(0), Some(("p".into(), 0)));
    input.replace(None, "Привет 🙂", &live);
    assert_eq!(input.projection.text(), "Привет 🙂");
    assert_eq!(input.selected, 9..9);
    assert_eq!(live.state().pending, 1);
    harness.push();
    assert_eq!(harness.peer.note().blocks().unwrap()[0].id, "p");
}

#[gpui_kit::test]
fn native_burst_keeps_current_anchors_when_ack_arrives_between_callbacks(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open_profile("", BlockAccess::ReadWrite, false, true);
    let (handle, host) = host_window(cx, &harness, live, true);
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    let text = "Встреча команды в пятницу";
    cx.update_window(handle.into(), |_, window, cx| {
        surface.update(cx, |s, cx| {
            s.replace_text_in_range(None, "В", window, cx);
            let displayed = s.state().blocks.as_ref().unwrap().displayed;
            harness.acknowledge(&s.live);
            // No surface poll/paint/ACK wait between the remaining scalar callbacks.
            for ch in text.chars().skip(1) {
                s.replace_text_in_range(None, &ch.to_string(), window, cx);
                assert!(!s.has_unsubmitted_input(), "{:?}", s.input.warning);
            }
            assert_ne!(s.state().blocks.as_ref().unwrap().displayed, displayed);
            assert_eq!(s.copy_text(), text);
            assert_eq!(s.input.selected, text.chars().count()..text.chars().count());
            for _ in text.chars().skip(1) {
                harness.acknowledge(&s.live);
            }
            s.input.poll(&s.live);
            assert_eq!(s.state().pending, 0);
            assert_eq!(s.state().held, 0);
            assert!(s.state().error.is_none());
            assert_eq!(harness.peer.note().blocks().unwrap()[0].text, text);
            assert_eq!(harness.peer.note().block_ids().unwrap(), ["p"]);
            harness.no_push(&s.live);
        });
    })
    .unwrap();
    let disk = nerveboard_outbox::Outbox::open(&harness.path)
        .unwrap()
        .restore_local(&harness.scope)
        .unwrap();
    assert!(disk.changes.is_empty());
    assert_eq!(
        Note::from_snapshot(&disk.snapshot.unwrap().bytes)
            .unwrap()
            .blocks()
            .unwrap()[0]
            .text,
        text
    );
}

#[gpui_kit::test]
fn native_driver_observation_reads_painted_blocks_without_input_value(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open_profile("аб🙂в", BlockAccess::ReadWrite, true, true);
    let (handle, host) = host_window(cx, &harness, live, true);
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let observe = |window: &gpui::Window| -> serde_json::Value {
            let element = window.find("block-note-state");
            assert!(element.visible());
            assert_eq!(element.value(), None);
            serde_json::from_str(element.label().unwrap()).unwrap()
        };
        let initial = observe(window);
        assert_eq!(initial["protocol"], "block-surface-v1");
        assert_eq!(initial["ready"], true);
        assert_eq!(initial["can_undo"], false);
        assert_eq!(window.find("undo").disabled(), Some(true));
        assert_eq!(
            window.find("block-note-surface").label(),
            Some("Текст заметки")
        );
        assert_eq!(window.find("block-note-surface").value(), None);
        assert_eq!(initial["blocks"][0]["text"], "аб");
        assert_eq!(initial["blocks"][1]["text"], "🙂в");
        assert_ne!(initial["blocks"][0]["id"], initial["blocks"][1]["id"]);
        surface.update(cx, |s, _| harness.no_push(&s.live));

        window.click("block-note-surface", cx);
        window.press("cmd-a", cx);
        window.press("left", cx);
        window.press("end", cx);
        window.input("Ж", cx);
        surface.update(cx, |s, cx| {
            harness.flush(&s.live, &mut s.input);
            s.changed(window, cx);
        });
        window.render_frame(cx);
        let inserted = observe(window);
        assert_eq!(inserted["blocks"][0]["id"], initial["blocks"][0]["id"]);
        assert_eq!(inserted["blocks"][0]["text"], "абЖ");
        assert_eq!(
            inserted["selection"],
            serde_json::json!({"start":3,"end":3,"reversed":false})
        );
        assert_eq!(inserted["can_undo"], true);
        assert_eq!(inserted["unsubmitted"], false);

        window.press("enter", cx);
        surface.update(cx, |s, cx| {
            harness.flush(&s.live, &mut s.input);
            s.changed(window, cx);
        });
        window.render_frame(cx);
        let split = observe(window);
        assert_eq!(split["blocks"].as_array().unwrap().len(), 3);
        assert_eq!(split["blocks"][0]["id"], initial["blocks"][0]["id"]);
        assert_eq!(split["blocks"][1]["text"], "");
        assert_eq!(split["blocks"][2]["id"], initial["blocks"][1]["id"]);
        window.press("alt-up", cx);
        surface.update(cx, |s, cx| {
            harness.flush(&s.live, &mut s.input);
            s.changed(window, cx);
        });
        window.render_frame(cx);
        let moved = observe(window);
        assert_eq!(moved["blocks"][0]["id"], split["blocks"][1]["id"]);
        assert_eq!(moved["blocks"][1]["id"], initial["blocks"][0]["id"]);

        surface.update(cx, |s, cx| {
            s.replace_and_mark_text_in_range(None, "漢🙂", Some(1..3), window, cx);
            harness.no_push(&s.live);
        });
        window.render_frame(cx);
        let preedit = observe(window);
        assert_eq!(preedit["unsubmitted"], true);
        assert_eq!(preedit["blocks"][0]["text"], "漢🙂");
        assert_eq!(
            preedit["selection"],
            serde_json::json!({"start":1,"end":3,"reversed":false})
        );
        surface.update(cx, |s, _| harness.no_push(&s.live));
    })
    .unwrap();
}

#[gpui_kit::test]
fn native_entity_renders_wrapped_blocks_geometry_focus_and_ime(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    // TestAppContext uses the test platform, no real application/profile/Keychain.
    let (mut harness, live) = Harness::open(
        "аб🚲в длинный абзац для переноса строк в узком окне",
        BlockAccess::ReadWrite,
        true,
    );
    let mut entity = None;
    let handle = cx.open_window(size(px(170.), px(500.)), |window, cx| {
        entity = Some(cx.entity());
        BlockSurface::new(live, true, window, cx)
    });
    let entity = entity.unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.focus(&entity.focus_handle(cx), cx);
        window.render_frame(cx);
        entity.update(cx, |surface, cx| {
            assert!(surface.focus.is_focused(window));
            assert_eq!(surface.layout.len(), 2);
            assert!(surface.layout[1].bounds.size.height > paint::LINE_HEIGHT);
            assert!(surface.layout[1].bounds.top() > surface.layout[0].bounds.bottom());
            let full = surface.copy_text();
            assert_eq!(
                surface.text_length_utf16(window, cx),
                Some(full.encode_utf16().count())
            );
            let caret = surface
                .bounds_for_range(3..3, Bounds::default(), window, cx)
                .unwrap();
            assert_eq!(
                surface.character_index_for_point(caret.center(), window, cx),
                Some(3)
            );
            assert!(
                !surface
                    .selection_bounds_for_range(3..9, Bounds::default(), window, cx)
                    .is_empty()
            );
            surface.set_selected_text_range(3..5, window, cx);
            surface.replace_and_mark_text_in_range(None, "漢🙂", Some(1..3), window, cx);
            assert_eq!(surface.marked_text_range(window, cx), Some(3..6));
            let selection = surface.selected_text_range(false, window, cx).unwrap();
            assert_eq!(selection.range, 4..6);
            assert!(!selection.reversed);
            harness.no_push(&surface.live);
            assert!(surface.has_unsubmitted_input());
            surface.unmark_text(window, cx);
            assert!(!surface.has_unsubmitted_input());
            assert_eq!(surface.state().pending, 1);
        });
        window.render_frame(cx);
        entity.update(cx, |surface, cx| {
            assert!(
                surface
                    .bounds_for_range(6..6, Bounds::default(), window, cx)
                    .is_some()
            );
            assert!(surface.copy_text().contains("漢🙂"));
        });
    })
    .unwrap();
    harness.push();
}

#[gpui_kit::test]
fn native_remote_ime_warning_renders_copyable_draft_instead_of_new_neighbors(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, true);
    let handle = cx.open_window(size(px(800.), px(400.)), |window, cx| {
        BlockSurface::new(live, true, window, cx)
    });
    handle
        .update(cx, |surface, window, cx| {
            surface.select(0..1, false, window, cx);
            surface.replace_and_mark_text_in_range(None, "漢🙂", None, window, cx);
            harness.remote(&surface.live, true);
            surface.input.poll(&surface.live);
            surface.changed(window, cx);
            assert!(surface.has_unsubmitted_input());
            harness.no_push(&surface.live);
        })
        .unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("copy-block-draft", cx);
    })
    .unwrap();
    assert_eq!(
        cx.read_from_clipboard().unwrap().text().as_deref(),
        Some("漢🙂б\n🚲в")
    );
}

#[gpui_kit::test]
fn native_readonly_copy_select_and_reverse_drag_share_one_focus(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadOnly, true);
    let handle = cx.open_window(size(px(300.), px(200.)), |window, cx| {
        BlockSurface::new(live, false, window, cx)
    });
    handle
        .update(cx, |surface, window, cx| {
            window.focus(&surface.focus, cx);
            surface.select(1..5, true, window, cx);
            let selection = surface.selected_text_range(false, window, cx).unwrap();
            assert!(selection.reversed);
            surface.replace_text_in_range(None, "NO", window, cx);
            surface.replace_and_mark_text_in_range(None, "NO", None, window, cx);
            assert!(!surface.accepts_text_input(window, cx));
            assert_eq!(surface.copy_text(), "аб\n🚲в");
            harness.no_push(&surface.live);
        })
        .unwrap();
    let entity = handle.root(cx).unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let (from, to) = entity.update(cx, |surface, cx| {
            (
                surface
                    .bounds_for_range(5..5, Bounds::default(), window, cx)
                    .unwrap()
                    .center(),
                surface
                    .bounds_for_range(1..1, Bounds::default(), window, cx)
                    .unwrap()
                    .center(),
            )
        });
        window.drag(from, to, cx);
        entity.update(cx, |surface, cx| {
            let selection = surface.selected_text_range(false, window, cx).unwrap();
            assert!(selection.reversed);
            assert_eq!(selection.range, 1..5);
            assert!(surface.focus.is_focused(window));
        });
        window.dispatch_action(Box::new(Copy), cx);
    })
    .unwrap();
    assert_eq!(
        cx.read_from_clipboard().unwrap().text().as_deref(),
        Some("б\n🚲")
    );
}

#[gpui_kit::test]
fn native_backspace_keeps_surrogate_whole_and_joins_at_boundary(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, true);
    let handle = cx.open_window(size(px(300.), px(200.)), |window, cx| {
        BlockSurface::new(live, true, window, cx)
    });
    handle
        .update(cx, |surface, window, cx| {
            surface.select(5..5, false, window, cx);
            surface.delete_text(false, window, cx);
            assert_eq!(surface.copy_text(), "аб\nв");
            assert_eq!(surface.state().pending, 1);
            harness.flush(&surface.live, &mut surface.input);
            surface.select(3..3, false, window, cx);
            surface.delete_text(false, window, cx);
            assert_eq!(surface.copy_text(), "абв");
            assert_eq!(surface.input.selected, 2..2);
            assert_eq!(surface.state().pending, 1);
        })
        .unwrap();
    harness.push();
    assert_eq!(harness.peer.note().blocks().unwrap().len(), 1);
}

#[test]
fn collapsed_enter_unicode_and_history_keep_foreign_input() {
    let (mut harness, live) = Harness::open("я🚲ёж", BlockAccess::ReadWrite, false);
    let mut input = Input::new(live.state(), true);
    input.select(3..3, false, &live).unwrap();
    input.enter(&live);
    assert!(input.warning.is_none());
    assert_eq!(input.projection.text(), "я🚲\nёж");
    assert_eq!(input.selected, 4..4);
    let right = input.projection.rows[1].0.clone();
    harness.flush(&live, &mut input);
    harness.remote(&live, false);
    input.poll(&live);
    input.history(false, &live);
    assert_eq!(input.projection.text(), "чужой я🚲ёж");
    assert_eq!(input.selected, 9..9);
    harness.flush(&live, &mut input);
    assert!(!input.state.blocks.as_ref().unwrap().can_undo);
    input.history(true, &live);
    assert_eq!(input.projection.text(), "чужой я🚲\nёж");
    assert_eq!(input.selected, 10..10);
    assert_eq!(input.projection.rows[1].0, right);
    harness.flush(&live, &mut input);
}

#[test]
fn boundary_join_after_emoji_sets_seam_and_undo_keeps_peer_text() {
    let (mut harness, live) = Harness::open("я🚲ёж", BlockAccess::ReadWrite, false);
    let mut input = Input::new(live.state(), true);
    input.select(3..3, false, &live).unwrap();
    input.enter(&live);
    harness.flush(&live, &mut input);
    assert!(input.backspace_at_start(&live));
    assert_eq!(input.projection.text(), "я🚲ёж");
    assert_eq!(input.selected, 3..3);
    harness.flush(&live, &mut input);
    harness.remote(&live, false);
    input.poll(&live);
    input.history(false, &live);
    assert_eq!(input.projection.text(), "чужой я🚲\nёж");
    assert_eq!(input.selected, 10..10);
    harness.flush(&live, &mut input);
    input.history(true, &live);
    assert_eq!(input.projection.text(), "чужой я🚲ёж");
    assert_eq!(input.selected, 9..9);
    harness.flush(&live, &mut input);
}

#[test]
fn enter_reverse_selection_is_one_packet_one_undo_and_redo_caret() {
    for cross_block in [false, true] {
        let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, cross_block);
        let mut input = Input::new(live.state(), true);
        let original = input.projection.text();
        let end = if cross_block { 5 } else { 4 };
        input.select(1..end, true, &live).unwrap();
        input.enter(&live);
        assert!(input.warning.is_none());
        assert_eq!(input.projection.text(), "а\nв");
        assert_eq!(input.selected, 2..2);
        harness.flush(&live, &mut input);
        input.history(false, &live);
        assert_eq!(input.projection.text(), original);
        assert_eq!(input.selected, 1..end);
        assert!(input.reversed);
        assert!(!input.state.blocks.as_ref().unwrap().can_undo);
        harness.flush(&live, &mut input);
        input.history(true, &live);
        assert_eq!(input.projection.text(), "а\nв");
        assert_eq!(input.selected, 2..2);
        assert!(!input.reversed);
        harness.flush(&live, &mut input);
    }
}

#[test]
fn block_move_follows_reverse_selection_and_undo_preserves_peer() {
    let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, true);
    let mut input = Input::new(live.state(), true);
    let right = input.projection.rows[1].0.clone();
    input.select(3..5, true, &live).unwrap();
    input.move_current(false, &live);
    assert_eq!(input.projection.text(), "🚲в\nаб");
    assert_eq!(input.selected, 0..2);
    assert!(input.reversed);
    assert_eq!(input.projection.rows[0].0, right);
    harness.flush(&live, &mut input);
    harness.remote(&live, false);
    input.poll(&live);
    input.history(false, &live);
    assert_eq!(input.projection.text(), "чужой аб\n🚲в");
    assert_eq!(input.selected, 9..11);
    assert!(input.reversed);
    harness.flush(&live, &mut input);
    input.history(true, &live);
    harness.flush(&live, &mut input);
    input.move_current(true, &live);
    assert_eq!(input.projection.text(), "чужой аб\n🚲в");
    assert_eq!(input.selected, 9..11);
    assert!(input.reversed);
    harness.flush(&live, &mut input);
}

#[test]
fn all_blocks_deleted_then_input_and_ime_create_one_fresh_paragraph() {
    for ime in [false, true] {
        let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, true);
        let blocks = live.state().blocks.unwrap();
        live.command(
            blocks.displayed,
            BlockCommand::Delete {
                blocks: blocks.blocks.iter().map(|b| b.id.clone()).collect(),
            },
        )
        .unwrap();
        let mut input = Input::new(live.state(), true);
        harness.flush(&live, &mut input);
        assert!(input.projection.rows.is_empty());
        input.select(0..0, false, &live).unwrap();
        if ime {
            input.mark(None, "漢🙂", None, &live);
            harness.no_push(&live);
            input.commit_marked(&live);
        } else {
            input.replace(None, "Новый🙂", &live);
        }
        assert!(input.warning.is_none());
        assert_eq!(input.projection.rows.len(), 1);
        assert_ne!(input.projection.rows[0].0, "p");
        assert!(!input.projection.rows[0].0.is_empty());
        harness.flush(&live, &mut input);
        input.history(false, &live);
        // Source addresses outlive undo: the new paragraph remains empty.
        assert_eq!(input.projection.rows.len(), 1);
        assert_eq!(input.projection.text(), "");
        harness.flush(&live, &mut input);
    }
}

#[test]
fn structural_stale_readonly_archived_and_ime_never_push_or_retarget() {
    for mode in ["stale", "readonly", "archived", "ime"] {
        let (mut harness, live) = Harness::open(
            "аб🚲в",
            if mode == "readonly" {
                BlockAccess::ReadOnly
            } else {
                BlockAccess::ReadWrite
            },
            true,
        );
        if mode == "archived" {
            harness.archive(&live);
        }
        let mut input = Input::new(live.state(), mode != "readonly");
        input.select(3..3, false, &live).unwrap();
        if mode == "stale" {
            harness.remote(&live, false);
        }
        if mode == "ime" {
            input.mark(None, "漢", None, &live);
        }
        input.enter(&live);
        input.backspace_at_start(&live);
        input.move_current(false, &live);
        input.history(false, &live);
        input.history(true, &live);
        harness.no_push(&live);
        if mode == "stale" {
            assert!(input.warning.is_some());
            assert_eq!(input.projection.text(), "аб\n\n🚲в");
        } else if mode == "ime" {
            assert_eq!(input.marked(), Some(3..4));
            assert_eq!(input.projection.text(), "аб\n漢🚲в");
        } else {
            assert_eq!(input.projection.text(), "аб\n🚲в");
        }
    }
    // Check each refusal independently: a failed Enter's warning must not be
    // what prevents a stale join/move/history command from being sent.
    for action in ["join", "move", "undo", "redo"] {
        let (mut harness, live) = Harness::open("аб🚲в", BlockAccess::ReadWrite, true);
        let mut input = Input::new(live.state(), true);
        input.select(3..3, false, &live).unwrap();
        harness.remote(&live, true);
        let current = live.state();
        match action {
            "join" => {
                assert!(input.backspace_at_start(&live));
            }
            "move" => input.move_current(false, &live),
            "undo" => input.history(false, &live),
            "redo" => input.history(true, &live),
            _ => unreachable!(),
        }
        assert!(input.warning.is_some(), "stale {action} was not refused");
        assert_eq!(input.projection.text(), "аб\n🚲в");
        assert_eq!(input.selected, 3..3);
        assert_eq!(live.state(), current);
        harness.no_push(&live);
    }
}

#[gpui_kit::test]
fn native_enter_shift_enter_paste_and_toolbar_history(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open("я🚲ёж", BlockAccess::ReadWrite, false);
    let handle = cx.open_window(size(px(300.), px(200.)), |window, cx| {
        BlockSurface::new(live, true, window, cx)
    });
    handle
        .update(cx, |surface, window, cx| {
            window.focus(&surface.focus, cx);
            surface.select(3..3, false, window, cx);
        })
        .unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.dispatch_action(Box::new(super::Enter), cx)
    })
    .unwrap();
    handle
        .update(cx, |surface, window, cx| {
            assert_eq!(surface.copy_text(), "я🚲\nёж");
            harness.flush(&surface.live, &mut surface.input);
            assert!(surface.can_undo() && !surface.can_redo());
            surface.undo(window, cx);
            harness.flush(&surface.live, &mut surface.input);
            assert!(surface.can_redo());
            surface.redo(window, cx);
            harness.flush(&surface.live, &mut surface.input);
        })
        .unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        window.dispatch_action(Box::new(super::Newline), cx)
    })
    .unwrap();
    handle
        .update(cx, |surface, window, cx| {
            assert_eq!(surface.copy_text(), "я🚲\n\nёж");
            assert_eq!(surface.input.projection.rows.len(), 2);
            harness.flush(&surface.live, &mut surface.input);
            surface.replace_text_in_range(None, "один\nдва\r\nтри", window, cx);
            assert!(!surface.has_unsubmitted_input());
            assert_eq!(surface.input.projection.rows.len(), 2);
            assert_eq!(surface.input.projection.rows[1].1, "\nодин\nдва\r\nтриёж");
            harness.flush(&surface.live, &mut surface.input);
            surface.undo(window, cx);
            assert_eq!(surface.copy_text(), "я🚲\n\nёж");
            harness.flush(&surface.live, &mut surface.input);
        })
        .unwrap();
}

#[gpui_kit::test]
fn native_navigation_wrapped_lines_and_empty_document_geometry(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open(
        "аб🚲в длинный абзац для переноса строк",
        BlockAccess::ReadWrite,
        true,
    );
    let handle = cx.open_window(size(px(170.), px(400.)), |window, cx| {
        BlockSurface::new(live, true, window, cx)
    });
    handle
        .update(cx, |surface, window, cx| {
            window.focus(&surface.focus, cx);
            surface.select(3..3, false, window, cx);
        })
        .unwrap();
    cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    handle
        .update(cx, |surface, window, cx| {
            surface.move_vertical(true, false, window, cx);
            let second_line = surface.head();
            assert!(second_line > 3);
            surface.move_edge(false, false, window, cx);
            assert_eq!(surface.head(), second_line);
            surface.move_edge(true, true, window, cx);
            assert!(surface.input.selected.end > second_line);
            assert!(!surface.input.reversed);
            surface.move_vertical(false, false, window, cx);
            assert!(surface.head() < second_line);
            harness.no_push(&surface.live);
            let blocks = surface.state().blocks.as_ref().unwrap();
            surface
                .live
                .command(
                    blocks.displayed,
                    BlockCommand::Delete {
                        blocks: blocks.blocks.iter().map(|b| b.id.clone()).collect(),
                    },
                )
                .unwrap();
            surface.input.poll(&surface.live);
            harness.flush(&surface.live, &mut surface.input);
            surface.changed(window, cx);
        })
        .unwrap();
    cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    handle
        .update(cx, |surface, window, cx| {
            assert!(surface.input.projection.rows.is_empty());
            let caret = surface
                .bounds_for_range(0..0, Bounds::default(), window, cx)
                .unwrap();
            assert_eq!(
                surface.character_index_for_point(caret.center(), window, cx),
                Some(0)
            );
            surface.replace_text_in_range(None, "🙂", window, cx);
            assert_eq!(surface.copy_text(), "🙂");
            harness.flush(&surface.live, &mut surface.input);
        })
        .unwrap();
}

#[gpui_kit::test]
fn native_keybindings_history_and_ime_candidate_keys_do_not_edit(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open("я🚲ёж", BlockAccess::ReadWrite, false);
    let handle = cx.open_window(size(px(300.), px(200.)), |window, cx| {
        BlockSurface::new(live, true, window, cx)
    });
    handle
        .update(cx, |surface, window, cx| {
            window.focus(&surface.focus, cx);
            surface.select(3..3, false, window, cx);
        })
        .unwrap();
    cx.simulate_keystrokes(handle.into(), "enter");
    handle
        .update(cx, |surface, _, _| {
            assert_eq!(surface.copy_text(), "я🚲\nёж");
            harness.flush(&surface.live, &mut surface.input);
        })
        .unwrap();
    cx.simulate_keystrokes(handle.into(), "cmd-z");
    handle
        .update(cx, |surface, _, _| {
            assert_eq!(surface.copy_text(), "я🚲ёж");
            harness.flush(&surface.live, &mut surface.input);
        })
        .unwrap();
    cx.simulate_keystrokes(handle.into(), "cmd-shift-z");
    handle
        .update(cx, |surface, _, _| {
            assert_eq!(surface.copy_text(), "я🚲\nёж");
            harness.flush(&surface.live, &mut surface.input);
        })
        .unwrap();
    cx.simulate_keystrokes(handle.into(), "shift-enter");
    handle
        .update(cx, |surface, window, cx| {
            assert_eq!(surface.input.projection.rows.len(), 2);
            assert_eq!(surface.input.projection.rows[1].1, "\nёж");
            harness.flush(&surface.live, &mut surface.input);
            surface.replace_and_mark_text_in_range(None, "漢🙂", None, window, cx);
        })
        .unwrap();
    cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    // These must be available to OS IME, not structural/editor shortcuts.
    cx.update_window(handle.into(), |_, window, cx| {
        for key in [
            "enter",
            "up",
            "down",
            "left",
            "right",
            "backspace",
            "cmd-z",
            "cmd-shift-z",
            "alt-up",
            "alt-down",
            "cmd-shift-k",
            "cmd-b",
        ] {
            // Raw keydown, without TestAppContext's synthesized IME insertText/
            // unmark fallback. A real candidate window owns those callbacks.
            let result = window.dispatch_event(
                gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke::parse(key).unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                }),
                cx,
            );
            assert!(result.propagate, "IME key consumed: {key}");
        }
    })
    .unwrap();
    handle
        .update(cx, |surface, _, _| {
            assert_eq!(surface.input.marked(), Some(5..8));
            assert_eq!(surface.copy_text(), "я🚲\n\n漢🙂ёж");
            assert!(surface.input.warning.is_none());
            harness.no_push(&surface.live);
        })
        .unwrap();
}
