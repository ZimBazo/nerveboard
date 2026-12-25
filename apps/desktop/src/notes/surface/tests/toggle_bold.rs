use super::*;
use gpui::{Modifiers, MouseButton::Left, Pixels, Window, point};
use gpui_kit::test::TestEventExt;
use nerveboard_live::BlockKind;

const BUTTON: &str = "block-bold";

fn button(window: &Window, s: &BlockSurface, active: bool) -> Bounds<Pixels> {
    let button = window.find(BUTTON);
    assert!(s.focus.is_focused(window));
    assert!(button.visible());
    assert_eq!(button.label(), Some("Жирное начертание"));
    assert!(button.description().unwrap().contains("⌘B"));
    assert_eq!(button.checked(), Some(active));
    let bounds = button.bounds();
    assert_eq!(bounds.size, size(px(28.), px(28.)));
    assert_eq!(s.scroll.bounds().intersect(&bounds), bounds);
    assert!(bounds.left() >= px(0.) && bounds.right() <= window.viewport_size().width);
    assert!(
        paint::rectangles(&s.layout, s.input.selected.clone())
            .iter()
            .all(|r| !r.intersects(&bounds))
    );
    bounds
}

#[gpui_kit::test]
fn mixed_selection_is_one_change_with_direction_task_and_peer_history(_: &mut TestAppContext) {
    let cx = &mut apple_text();
    for reversed in [false, true] {
        let task = Uuid::now_v7();
        let (mut harness, live) = Harness::open_seeded(BlockAccess::ReadWrite, true, |peer| {
            peer.insert("p", 0, "я🚲")?;
            peer.set_kind("p", BlockKind::Heading)?;
            let middle = peer.split("p", 3)?.0;
            let last = peer.split(&middle, 0)?.0;
            peer.insert(&last, 0, "ёж")?;
            peer.insert_task(&last, 1, task)?;
            peer.set_bold("p", 1..3, true)?;
            peer.set_bold(&last, 1..2, true)?;
            Ok(())
        });
        let note = NoteWindow::open(cx, &harness, live, true);
        note.keys(
            cx,
            if reversed {
                "cmd-a right left shift-left shift-left shift-left shift-left shift-left"
            } else {
                "right shift-right shift-right shift-right shift-right shift-right"
            },
        );
        note.frame(cx, |window, cx| {
            let s = note.surface.read(cx);
            assert_eq!(s.input.selected, 1..7);
            assert_eq!(s.selected_text(), "🚲\n\nё\u{fffc}");
            button(window, s, false);
            let version = s.state().version;
            if reversed {
                window.click(BUTTON, cx);
            } else {
                window.press("cmd-b", cx);
            }
            let s = note.surface.read(cx);
            assert_eq!(s.state().version, version + 1);
            assert_eq!(s.state().pending, 1);
            assert_eq!(s.input.selected, 1..7);
            assert_eq!(s.input.reversed, reversed);
            button(window, s, true);
            let state: serde_json::Value =
                serde_json::from_str(window.find("block-note-state").label().unwrap()).unwrap();
            let blocks = &state["blocks"];
            assert_eq!(blocks[0]["bold"], serde_json::json!([{"start":1,"end":3}]));
            assert_eq!(blocks[1]["bold"], serde_json::json!([]));
            assert_eq!(blocks[2]["bold"], serde_json::json!([{"start":0,"end":2}]));
            note.surface.update(cx, |s, cx| {
                harness.flush(&s.live, &mut s.input);
                harness.remote(&s.live, false);
                s.poll_live(window, cx);
            });
        });
        for (action, active) in [
            ("cmd-z", false),
            ("cmd-shift-z", true),
            ("click", false),
            ("cmd-b", true),
        ] {
            note.frame(cx, |window, cx| {
                if action == "click" {
                    window.click(BUTTON, cx)
                } else {
                    window.press(action, cx)
                }
                let s = note.surface.read(cx);
                button(window, s, active);
                assert_eq!(s.copy_text(), "чужой я🚲\n\nё\u{fffc}ж");
                assert_eq!(s.input.selected, 7..13);
                assert_eq!(s.input.reversed, reversed);
                assert_eq!(s.can_undo(), action != "cmd-z");
                assert_eq!(s.can_redo(), action == "cmd-z");
                note.surface
                    .update(cx, |s, _| harness.flush(&s.live, &mut s.input));
                let blocks = harness.peer.note().blocks().unwrap();
                assert!(blocks[1].bold.is_empty());
                assert_eq!(blocks[2].tasks, [(1, task)]);
                if action == "click" {
                    assert!(blocks[0].bold.is_empty() && blocks[2].bold.is_empty());
                } else {
                    assert_eq!(blocks[0].bold.as_slice(), std::slice::from_ref(&(7..9)));
                    assert_eq!(
                        blocks[2].bold.as_slice(),
                        std::slice::from_ref(&(u64::from(!active)..2))
                    );
                }
            });
        }
    }
}

#[gpui_kit::test]
fn cursor_and_separators_skip_but_heading_newline_and_literal_object_toggle(
    _: &mut TestAppContext,
) {
    let cx = &mut apple_text();
    let (mut harness, live) = Harness::open_seeded(BlockAccess::ReadWrite, false, |peer| {
        peer.set_kind("p", BlockKind::Heading)?;
        peer.insert("p", 0, "я\n\u{fffc}")?;
        let empty = peer.split("p", 3)?.0;
        peer.split(&empty, 0)?;
        Ok(())
    });
    let note = NoteWindow::open(cx, &harness, live, true);
    note.frame(cx, |window, cx| {
        for range in [0..0, 3..5] {
            note.surface
                .update(cx, |s, cx| s.select(range, false, window, cx));
            let before = note.surface.read(cx).live.state();
            window.press("cmd-b", cx);
            assert!(window.try_find(BUTTON).is_none());
            assert_eq!(note.surface.read(cx).live.state(), before);
            harness.no_push(&note.surface.read(cx).live);
        }
        for start in 0..3 {
            note.surface
                .update(cx, |s, cx| s.select(start..start + 1, false, window, cx));
            window.render_frame(cx);
            button(window, note.surface.read(cx), false);
            window.click(BUTTON, cx);
            button(window, note.surface.read(cx), true);
            note.surface
                .update(cx, |s, _| harness.flush(&s.live, &mut s.input));
        }
        window.press("cmd-a", cx);
        button(window, note.surface.read(cx), true);
        window.press("cmd-b", cx);
        note.surface
            .update(cx, |s, _| harness.flush(&s.live, &mut s.input));
        assert!(harness.peer.note().blocks().unwrap()[0].bold.is_empty());
    });
}

#[gpui_kit::test]
fn press_survives_ack_but_never_changes_a_new_target(_: &mut TestAppContext) {
    let cx = &mut apple_text();
    for mode in [
        "ack",
        "remote",
        "polled",
        "selection",
        "access",
        "archive",
        "session",
        "blur",
        "ime",
    ] {
        let (mut harness, live) = Harness::open("абвг", BlockAccess::ReadWrite, true);
        let note = NoteWindow::open(cx, &harness, live, true);
        note.keys(cx, "cmd-a");
        if mode == "ack" {
            note.keys(cx, "cmd-b");
        }
        note.frame(cx, |window, cx| {
            let down = button(window, note.surface.read(cx), mode == "ack").center();
            let before = note.surface.read(cx).live.state();
            window.pointer_down(down, Left, cx);
            assert_eq!(note.surface.read(cx).live.state(), before);
            assert!(note.surface.read(cx).focus.is_focused(window));
            let mut replacement = None;
            note.surface.update(cx, |s, cx| match mode {
                "ack" => {
                    harness.acknowledge(&s.live);
                    s.poll_live(window, cx);
                    assert_eq!(s.state().pending, 0);
                }
                "remote" | "polled" => {
                    let update = harness.peer.set_bold("p", 0..1, true).unwrap().unwrap();
                    harness.apply_remote(&s.live, update);
                    if mode == "polled" {
                        s.poll_live(window, cx);
                    }
                }
                "selection" => s.select(0..5, true, window, cx),
                "access" => {
                    s.set_writable(false, cx);
                    s.set_writable(true, cx);
                }
                "archive" => harness.archive(&s.live),
                "session" => {
                    let (other, live) = Harness::open("абвг", BlockAccess::ReadWrite, true);
                    let mut input = Input::new(live.state(), true);
                    input.select(0..5, false, &live).unwrap();
                    s.live = live;
                    replacement = Some(other);
                }
                "blur" => window.blur(cx),
                "ime" => s.replace_and_mark_text_in_range(None, "漢🙂", Some(0..3), window, cx),
                _ => unreachable!(),
            });
            window.render_frame(cx);
            if matches!(mode, "blur" | "ime") {
                assert!(window.try_find(BUTTON).is_none());
                window.focus(&note.surface.focus_handle(cx), cx);
            }
            window.pointer_up(down, Left, cx);
            note.surface.update(cx, |s, _| {
                assert_eq!(s.has_unsubmitted_input(), mode == "ime", "{mode}");
                assert_eq!(
                    s.bold_refused,
                    matches!(mode, "archive" | "remote" | "session"),
                    "{mode}"
                );
                assert_eq!(s.input.reversed, mode == "selection");
                if mode == "ack" {
                    assert_eq!(s.state().pending, 1);
                    harness.flush(&s.live, &mut s.input);
                    assert!(
                        harness
                            .peer
                            .note()
                            .blocks()
                            .unwrap()
                            .iter()
                            .all(|b| b.bold.is_empty())
                    );
                } else {
                    replacement
                        .as_mut()
                        .unwrap_or(&mut harness)
                        .no_push(&s.live);
                    assert!(!s.can_undo());
                }
            });
        });
    }
}

#[gpui_kit::test]
fn modified_dragged_or_missed_click_does_not_collapse_selection(_: &mut TestAppContext) {
    let cx = &mut apple_text();
    let (mut harness, live) = Harness::open("абвг", BlockAccess::ReadWrite, false);
    let note = NoteWindow::open(cx, &harness, live, true);
    note.keys(cx, "cmd-a");
    note.frame(cx, |window, cx| {
        let before = note.surface.read(cx).live.state();
        let bounds = button(window, note.surface.read(cx), false);
        let down = bounds.center();
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        window.click_with_modifiers(BUTTON, shift, cx);
        window.pointer_down(down, Left, cx);
        window.change_modifiers(shift, cx);
        window.pointer_up(down, Left, cx);
        window.change_modifiers(Modifiers::default(), cx);
        window.pointer_down(down, Left, cx);
        window.pointer_move(point(px(0.), px(0.)), Some(Left), cx);
        window.pointer_move(down, Some(Left), cx);
        window.pointer_up(down, Left, cx);
        window.pointer_down(bounds.origin + point(px(1.), px(1.)), Left, cx);
        window.pointer_up(bounds.origin - point(px(1.), px(1.)), Left, cx);
        window.pointer_up(down, Left, cx);
        let s = note.surface.read(cx);
        assert_eq!(before, s.live.state());
        button(window, s, false);
        harness.no_push(&s.live);
    });
}

#[gpui_kit::test]
fn formatting_gates_and_keyboard_refusal_leave_no_new_input(_: &mut TestAppContext) {
    let cx = &mut apple_text();
    for mode in [
        "reader", "archive", "stopped", "ime", "draft", "stale", "revoked",
    ] {
        let writable = mode != "reader";
        let access = if writable {
            BlockAccess::ReadWrite
        } else {
            BlockAccess::ReadOnly
        };
        let (mut harness, live) = Harness::open("абвг", access, true);
        let note = NoteWindow::open(cx, &harness, live, writable);
        note.keys(cx, "cmd-a");
        note.frame(cx, |window, cx| {
            note.surface.update(cx, |s, cx| match mode {
                "archive" => {
                    harness.archive(&s.live);
                    s.poll_live(window, cx);
                }
                "stopped" => s.input.state.ready = false,
                "ime" => s.replace_and_mark_text_in_range(None, "漢🙂", Some(0..3), window, cx),
                "draft" => {
                    harness.remote(&s.live, false);
                    s.replace_text_in_range(None, "мой", window, cx);
                    assert!(s.input.warning.is_some());
                    s.select(0..3, false, window, cx);
                }
                "stale" => harness.remote(&s.live, false),
                "revoked" => s.live.set_access(BlockAccess::ReadOnly),
                _ => {}
            });
            window.render_frame(cx);
            let stale = matches!(mode, "stale" | "revoked");
            assert_eq!(window.try_find(BUTTON).is_some(), stale, "{mode}");
            let before = note.surface.read(cx).live.state();
            window.press("cmd-b", cx);
            let s = note.surface.read(cx);
            assert_eq!(s.live.state(), before, "{mode}");
            assert_eq!(s.bold_refused, stale, "{mode}");
            assert_eq!(s.has_unsubmitted_input(), matches!(mode, "ime" | "draft"));
            if mode == "stale" {
                assert_eq!(s.copy_text(), "чужой аб\nвг");
            }
            harness.no_push(&s.live);
        });
    }
}

#[gpui_kit::test]
fn narrow_drag_resize_and_scroll_use_current_visible_selection_without_reveal(
    _: &mut TestAppContext,
) {
    let cx = &mut apple_text();
    let (mut harness, live) =
        Harness::open(&"строка 🚲\n".repeat(45), BlockAccess::ReadWrite, false);
    let note = NoteWindow::open(cx, &harness, live, true);
    note.frame(cx, |window, cx| {
        let s = note.surface.read(cx);
        let from = paint::rectangles(&s.layout, 25..25)[0].center();
        let to = paint::rectangles(&s.layout, 10..10)[0].center();
        let document = window.find("block-note-surface").bounds();
        window.pointer_down(from, Left, cx);
        window.pointer_move(to, Some(Left), cx);
        assert!(window.try_find(BUTTON).is_none());
        window.press("cmd-b", cx);
        window.pointer_up(to, Left, cx);
        let s = note.surface.read(cx);
        assert!(s.input.reversed);
        assert_eq!(s.input.selected, 10..25);
        button(window, s, false);
        assert_eq!(window.find("block-note-surface").bounds(), document);
        s.scroll.set_offset(point(px(0.), px(-300.)));
        window.render_frame(cx);
        assert!(window.try_find(BUTTON).is_none());
        note.surface
            .update(cx, |s, cx| s.select(0..400, true, window, cx));
        window.render_frame(cx);
        note.surface
            .read(cx)
            .scroll
            .set_offset(point(px(0.), px(-300.)));
        window.render_frame(cx);
        let s = note.surface.read(cx);
        let b = button(window, s, false);
        assert!(b.top() - s.scroll.bounds().top() < paint::LINE_HEIGHT);
        let offset = s.scroll.offset();
        window.click(BUTTON, cx);
        let s = note.surface.read(cx);
        button(window, s, true);
        assert_eq!(s.scroll.offset(), offset);
        assert_eq!(s.input.selected, 0..400);
        assert!(s.input.reversed);
        note.surface
            .update(cx, |s, _| harness.flush(&s.live, &mut s.input));
    });
    cx.simulate_window_resize(note.window.into(), size(px(580.), px(680.)));
    note.frame(cx, |window, cx| {
        let s = note.surface.read(cx);
        let b = button(window, s, true);
        assert!(b.top() - s.scroll.bounds().top() < paint::LINE_HEIGHT);
        let offset = s.scroll.offset();
        window.press("cmd-b", cx);
        let s = note.surface.read(cx);
        assert_eq!(s.scroll.offset(), offset);
        assert_eq!(s.input.selected, 0..400);
        button(window, s, false);
        note.surface
            .update(cx, |s, _| harness.flush(&s.live, &mut s.input));
    });
}

#[gpui_kit::test]
fn offline_pending_toggle_keeps_selection_and_records_both_changes(_: &mut TestAppContext) {
    let cx = &mut apple_text();
    let (mut harness, live) = Harness::open_profile("абвг", BlockAccess::ReadWrite, true, true);
    harness.runtime.block_on(async {
        harness.socket.close(None).await.unwrap();
        wait(&live, |state| !state.connected).await;
    });
    let note = NoteWindow::open(cx, &harness, live, true);
    note.keys(cx, "cmd-a cmd-b");
    note.frame(cx, |window, cx| {
        button(window, note.surface.read(cx), true);
        window.click(BUTTON, cx);
        let s = note.surface.read(cx);
        button(window, s, false);
        assert_eq!(s.input.selected, 0..5);
        assert_eq!(s.state().pending, 2);
        assert!(!s.state().connected);
    });
}
