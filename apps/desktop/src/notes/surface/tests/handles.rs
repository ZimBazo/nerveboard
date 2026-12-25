use super::super::handles::gap;
use super::*;
use gpui::{MouseButton::Left, point};
use gpui_kit::{component::tooltip::Tooltip, test::TestEventExt};
use std::{cell::Cell, rc::Rc};

#[gpui_kit::test]
fn dropping_a_group_on_a_handle_does_not_show_its_delayed_tooltip(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (harness, live) = groups::section(BlockAccess::ReadWrite);
    let note = NoteWindow::open(cx, &harness, live, true);
    cx.simulate_window_resize(note.window.into(), size(px(700.), px(800.)));
    note.keys(cx, "cmd-shift-l down down shift-down");
    let shown = Rc::new(Cell::new(0));
    let _observer = cx.update(|cx| {
        let shown = shown.clone();
        cx.observe_new::<Tooltip>(move |_, _, _| shown.set(shown.get() + 1))
    });
    let wait_for_tooltip = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(600));
        cx.run_until_parked();
    };

    let handle = |row: usize| ("block-handle", row);
    note.frame(cx, |window, cx| {
        let down = window.find(handle(2)).bounds().center();
        let first = window.find(handle(0)).bounds();
        let drop_at = point(first.center().x, first.top() + first.size.height / 4.);
        window.drag(down, drop_at, cx);
        let s = note.surface.read(cx);
        assert_eq!(s.group_range(), Some(0..2));
        assert_eq!(s.handle_at(window.mouse_position()), Some(0));
    });
    wait_for_tooltip(cx);
    assert_eq!(shown.get(), 0);

    note.frame(cx, |window, cx| {
        let grip = window.find(handle(0));
        assert_eq!(grip.label(), Some("Выделить блок 1"));
        let away = note.surface.read(cx).layout[0].bounds.center();
        window.pointer_move(away, None, cx);
        window.pointer_move(grip.bounds().center(), None, cx);
    });
    wait_for_tooltip(cx);
    assert_eq!(shown.get(), 1);

    note.frame(cx, |window, cx| {
        let down = window.find(handle(0)).bounds().center();
        window.pointer_down(down, Left, cx);
        window.pointer_move(down + point(px(1.), px(0.)), Some(Left), cx);
    });
    wait_for_tooltip(cx);
    assert_eq!(shown.get(), 1);
    note.frame(cx, |window, cx| {
        window.pointer_up(window.mouse_position(), Left, cx)
    });
}

#[gpui_kit::test]
fn drag_previews_whole_section_then_moves_once_and_undo_restores_order(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = groups::section(BlockAccess::ReadWrite);
    let note = NoteWindow::open(cx, &harness, live, true);
    cx.simulate_window_resize(note.window.into(), size(px(700.), px(800.)));
    note.keys(cx, "cmd-shift-j");
    let original = harness.peer.note().blocks().unwrap();
    note.frame(cx, |window, cx| {
        let s = note.surface.read(cx);
        let before = s.live.state();
        let down = s.layout[4].handle.unwrap().center();
        let last = s.layout.last().unwrap().bounds;
        let end = point(last.center().x, last.bottom() - px(2.));
        window.pointer_down(down, Left, cx);
        window.pointer_move(end, Some(Left), cx);
        let s = note.surface.read(cx);
        let (range, pointer) = s.drag_preview().unwrap();
        assert_eq!(range, 0..5);
        assert_eq!(
            gap(&s.layout, &range, pointer, s.scroll.bounds()),
            Some((6, last.bottom() + px(2.)))
        );
        assert_eq!(s.live.state(), before);
        window.pointer_up(end, Left, cx);
        let s = note.surface.read(cx);
        assert_eq!(s.group_range(), Some(1..6));
        assert!(s.drag_preview().is_none());
    });
    groups::sync_once(&note, cx, &mut harness);
    let moved = harness.peer.note().blocks().unwrap();
    assert_eq!(moved[0], original[5]);
    assert_eq!(moved[1..], original[..5]);
    note.keys(cx, "cmd-z");
    groups::sync_once(&note, cx, &mut harness);
    assert_eq!(harness.peer.note().blocks().unwrap(), original);
}

#[gpui_kit::test]
fn single_handle_can_drop_before_or_after_a_multiline_block(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for after in [false, true] {
        let (mut harness, live) = groups::section(BlockAccess::ReadWrite);
        let note = NoteWindow::open(cx, &harness, live, true);
        cx.simulate_window_resize(note.window.into(), size(px(700.), px(800.)));
        let mut expected = harness.peer.note().blocks().unwrap();
        note.frame(cx, |window, cx| {
            let s = note.surface.read(cx);
            let down = s.layout[6].handle.unwrap().center();
            let at = s.layout[if after { 3 } else { 2 }].bounds.center();
            let index = if after { 3 } else { 2 };
            assert_eq!(
                gap(&s.layout, &(5..6), at, s.scroll.bounds()).unwrap().0,
                index
            );
            window.drag(down, at, cx);
            let s = note.surface.read(cx);
            assert_eq!(s.group_range(), Some(index..index + 1));
            expected[index..].rotate_right(1);
        });
        groups::sync_once(&note, cx, &mut harness);
        assert_eq!(harness.peer.note().blocks().unwrap(), expected);
    }
}

#[gpui_kit::test]
fn cancel_outside_access_and_foreign_revision_never_commit_a_drag(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for mode in [
        "escape", "reader", "inside", "outside", "blur", "access", "stale", "polled",
    ] {
        let writable = mode != "reader";
        let (mut harness, live) = groups::section(if writable {
            BlockAccess::ReadWrite
        } else {
            BlockAccess::ReadOnly
        });
        let note = NoteWindow::open(cx, &harness, live, writable);
        cx.simulate_window_resize(note.window.into(), size(px(700.), px(800.)));
        note.keys(cx, "cmd-shift-l down shift-down");
        note.frame(cx, |window, cx| {
            let s = note.surface.read(cx);
            let down = s.layout[1].handle.unwrap().center();
            let to = s.layout[if mode == "inside" { 3 } else { 5 }]
                .bounds
                .center();
            window.pointer_down(down, Left, cx);
            window.pointer_move(to, Some(Left), cx);
            match mode {
                "escape" => window.press("escape", cx),
                "blur" => window.blur(cx),
                "access" => note.surface.update(cx, |s, cx| {
                    s.set_writable(false, cx);
                    s.set_writable(true, cx);
                }),
                "stale" | "polled" => note.surface.update(cx, |s, cx| {
                    harness.remote(&s.live, false);
                    if mode == "polled" {
                        s.poll_live(window, cx);
                    }
                }),
                _ => {}
            }
            let release = if mode == "outside" {
                point(px(1.), px(1.))
            } else {
                to
            };
            window.pointer_up(release, Left, cx);
            let s = note.surface.read(cx);
            assert!(s.drag_preview().is_none() && !s.dragging, "{mode}");
            assert_eq!(s.group_range(), Some(1..3), "{mode}");
            assert!(!s.can_undo() && !s.has_unsubmitted_input(), "{mode}");
            assert_eq!(
                s.live.state().blocks.unwrap().blocks.as_ref(),
                harness.peer.note().blocks().unwrap(),
                "{mode}"
            );
            harness.no_push(&s.live);
        });
    }
}

#[gpui_kit::test]
fn dragging_near_the_viewport_edge_scrolls_and_escape_keeps_the_original_order(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open_seeded(BlockAccess::ReadWrite, false, |peer| {
        let mut id = "p".to_owned();
        for _ in 0..25 {
            id = peer.split(&id, 0)?.0;
        }
        Ok(())
    });
    let note = NoteWindow::open(cx, &harness, live, true);
    note.frame(cx, |window, cx| {
        let s = note.surface.read(cx);
        let before = s.live.state();
        let down = s.layout[0].handle.unwrap().center();
        let viewport = s.scroll.bounds();
        let bottom = point(viewport.center().x, viewport.bottom() - px(3.));
        window.pointer_down(down, Left, cx);
        window.pointer_move(bottom, Some(Left), cx);
        for _ in 0..4 {
            window.render_frame(cx);
        }
        let offset = note.surface.read(cx).scroll.offset().y;
        assert!(offset < px(-20.));
        let top = point(bottom.x, viewport.top() + px(6.));
        window.pointer_move(top, Some(Left), cx);
        window.render_frame(cx);
        assert!(note.surface.read(cx).scroll.offset().y > offset);
        window.press("escape", cx);
        window.pointer_up(top, Left, cx);
        let s = note.surface.read(cx);
        assert_eq!(s.live.state(), before);
        assert!(s.group.is_none() && s.drag_preview().is_none());
        harness.no_push(&s.live);
    });
}
