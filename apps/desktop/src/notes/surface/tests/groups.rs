use super::*;
use gpui::Modifiers;
use nerveboard_live::BlockKind::*;

fn section(access: BlockAccess) -> (Harness, LiveNote) {
    Harness::open_seeded(access, true, |peer| {
        let mut id = "p".to_owned();
        for (kind, text) in [
            (Heading, "А"),
            (Paragraph, ""),
            (Heading2, "🚲\nБ"),
            (Checkbox(true), "В"),
            (Heading2, "Г"),
            (Heading, "Д"),
        ] {
            peer.set_kind(&id, kind)?;
            if !text.is_empty() {
                peer.insert(&id, 0, text)?;
            }
            if text != "Д" {
                id = peer.split(&id, text.encode_utf16().count() as u64)?.0;
            }
        }
        Ok(())
    })
}

#[gpui_kit::test]
fn keyboard_selects_sections_by_level_and_extends_through_empty_rows(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = section(BlockAccess::ReadWrite);
    let note = NoteWindow::open(cx, &harness, live, true);
    for (keys, range) in [
        ("cmd-shift-j", Some(0..5)),
        ("escape", None),
        ("cmd-shift-l up up", Some(2..3)),
        ("cmd-shift-j", Some(2..4)),
        ("shift-up", Some(2..3)),
        ("shift-up", Some(1..3)),
        ("shift-up", Some(0..3)),
        ("shift-down", Some(1..3)),
        ("down", Some(2..3)),
        ("up", Some(1..2)),
        ("cmd-b shift-enter", Some(1..2)),
        ("enter", None),
    ] {
        note.keys(cx, keys);
        note.frame(cx, |window, cx| {
            let s = note.surface.read(cx);
            assert_eq!(s.group_range(), range, "{keys}");
            assert!(s.focus.is_focused(window));
            assert!(s.input.selected.is_empty());
            assert!(window.try_find("block-bold").is_none());
            assert!(!s.can_undo() && !s.can_redo() && !s.has_unsubmitted_input());
            if range == Some(1..2) {
                assert_eq!(s.head(), 2);
            }
        });
    }
    note.frame(cx, |_, cx| harness.no_push(&note.surface.read(cx).live));
}

#[gpui_kit::test]
fn reader_shift_click_selects_in_display_order_and_copies_without_a_push(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = section(BlockAccess::ReadOnly);
    let note = NoteWindow::open(cx, &harness, live, false);
    note.frame(cx, |window, cx| {
        let handle = |index: usize| ("block-handle", index);
        let s = note.surface.read(cx);
        assert_eq!(s.layout[3].handle, None);
        let grip = window.find(handle(3));
        assert_eq!(grip.label(), Some("Выделить блок 4"));
        assert!(grip.bounds().right() < s.layout[4].checkbox().unwrap().2.left());
        window.click(handle(3), cx);
        window.click_with_modifiers(
            handle(1),
            Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        assert_eq!(note.surface.read(cx).group_range(), Some(1..4));
        window.press("cmd-c", cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "\n🚲\nБ\nВ"
        );
        window.press("shift-down", cx);
        assert_eq!(note.surface.read(cx).group_range(), Some(2..4));
        window.press("cmd-a", cx);
        let s = note.surface.read(cx);
        assert!(s.group_range().is_none());
        assert_eq!(s.selected_text(), s.copy_text());
        harness.no_push(&s.live);
    });
}

#[gpui_kit::test]
fn group_tracks_ids_but_never_adopts_intervening_or_deleted_rows(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for delete in [false, true] {
        let (mut harness, live) = section(BlockAccess::ReadWrite);
        let note = NoteWindow::open(cx, &harness, live, true);
        note.keys(cx, "cmd-shift-l down shift-down shift-down");
        note.frame(cx, |window, cx| {
            note.surface.update(cx, |s, cx| {
                assert_eq!(s.group_range(), Some(1..4));
                let rows = harness.peer.note().blocks().unwrap();
                let update = harness.peer.move_before("p", None).unwrap();
                harness.apply_remote(&s.live, update);
                s.poll_live(window, cx);
                assert_eq!(s.group_range(), Some(0..3));
                let update = harness.peer.insert(&rows[2].id, 0, "чужой ").unwrap();
                harness.apply_remote(&s.live, update);
                s.poll_live(window, cx);
                assert_eq!(s.group_range(), Some(0..3));
                let update = if delete {
                    harness.peer.delete(&[&rows[2].id]).unwrap()
                } else {
                    harness.peer.move_before("p", Some(&rows[2].id)).unwrap()
                };
                harness.apply_remote(&s.live, update);
                s.poll_live(window, cx);
                assert!(s.group.is_none());
                assert!(s.input.selected.is_empty());
                assert!(!s.can_undo() && !s.can_redo());
                harness.no_push(&s.live);
            });
        });
    }
}
