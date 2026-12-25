use super::*;
use nerveboard_live::BlockKind::{self, *};

impl NoteWindow {
    fn choose(&self, cx: &mut TestAppContext, id: &'static str) {
        self.frame(cx, |window, cx| window.click("block-kind", cx));
        self.frame(cx, |window, cx| window.click(id, cx));
    }

    fn check(&self, cx: &mut TestAppContext, kinds: &[BlockKind], text: &str, caret: usize) {
        self.frame(cx, |window, cx| {
            let s = self.surface.read(cx);
            assert!(s.focus.is_focused(window));
            assert!(window.try_find("block-kind-paragraph").is_none());
            assert!(!s.has_unsubmitted_input());
            assert_eq!(s.copy_text(), text);
            assert_eq!(s.input.selected, caret..caret);
            let blocks = &s.state().blocks.as_ref().unwrap().blocks;
            assert_eq!(blocks.iter().map(|b| b.kind).collect::<Vec<_>>(), kinds);
        });
    }
}

#[gpui_kit::test]
fn narrow_menu_supports_mouse_keyboard_cancel_and_reverse_selection(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open("я🚲ёж", BlockAccess::ReadWrite, true);
    let note = NoteWindow::open(cx, &harness, live, true);
    note.keys(cx, "cmd-a right left shift-left shift-left shift-left");
    let selection = |s: &BlockSurface| {
        assert_eq!(s.input.selected, 1..5);
        assert!(s.input.reversed);
        assert_eq!(s.selected_text(), "🚲\nё");
    };
    note.keys(cx, "cmd-shift-k");
    note.frame(cx, |window, cx| {
        let s = note.surface.read(cx);
        selection(s);
        assert!(!s.focus.is_focused(window));
        for id in ["block-kind", "block-kind-paragraph", "block-kind-checked"] {
            let bounds = window.find(id).bounds();
            assert!(
                bounds.left() >= px(0.) && bounds.right() <= px(390.),
                "{id}: {bounds:?}"
            );
        }
    });
    note.keys(cx, "down escape");
    note.frame(cx, |window, cx| {
        let s = note.surface.read(cx);
        assert!(window.try_find("block-kind-checked").is_none());
        assert!(s.focus.is_focused(window));
        selection(s);
        harness.no_push(&s.live);
    });
    note.frame(cx, |window, cx| window.click("block-kind", cx));
    note.frame(cx, |window, cx| window.click("block-kind", cx));
    note.frame(cx, |window, cx| {
        assert!(window.try_find("block-kind-checked").is_none());
        assert!(note.surface.read(cx).focus.is_focused(window));
        selection(note.surface.read(cx));
    });
    note.keys(cx, "cmd-shift-k down down down up enter");
    for (id, kind, label) in [
        (None, Heading, "Заголовок 1"),
        (Some("block-kind-heading2"), Heading2, "Заголовок 2"),
        (
            Some("block-kind-bulleted"),
            BulletedItem,
            "Маркированный пункт",
        ),
        (
            Some("block-kind-numbered"),
            NumberedItem,
            "Нумерованный пункт",
        ),
        (
            Some("block-kind-unchecked"),
            Checkbox(false),
            "Чекбокс: не выполнено",
        ),
        (
            Some("block-kind-checked"),
            Checkbox(true),
            "Чекбокс: выполнено",
        ),
        (Some("block-kind-paragraph"), Paragraph, "Абзац"),
    ] {
        if let Some(id) = id {
            note.choose(cx, id);
        }
        note.frame(cx, |window, cx| {
            assert_eq!(
                window.find("block-kind").label().unwrap(),
                format!("Тип блока: {label}")
            );
            note.surface.update(cx, |s, _| {
                assert!(s.focus.is_focused(window));
                selection(s);
                harness.flush(&s.live, &mut s.input);
                let blocks = harness.peer.note().blocks().unwrap();
                assert_eq!((blocks[0].kind, blocks[1].kind), (kind, Paragraph));
            });
        });
    }
    note.keys(cx, "cmd-z");
    note.frame(cx, |_, cx| {
        let s = note.surface.read(cx);
        selection(s);
        assert_eq!(s.current_block().unwrap().2, Checkbox(true));
        assert!(s.can_redo());
    });
    note.keys(cx, "enter");
    note.check(cx, &[Checkbox(true), Checkbox(false)], "я\nж", 2);
    note.keys(cx, "cmd-z");
    note.frame(cx, |_, cx| selection(note.surface.read(cx)));
}

#[gpui_kit::test]
fn backspace_resets_first_block_and_no_ops_keep_redo(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (harness, live) = Harness::open("🚲я", BlockAccess::ReadWrite, false);
    let note = NoteWindow::open(cx, &harness, live, true);
    note.choose(cx, "block-kind-heading");
    note.keys(cx, "backspace");
    note.check(cx, &[Paragraph], "🚲я", 0);
    note.keys(cx, "cmd-z");
    note.check(cx, &[Heading], "🚲я", 0);
    note.keys(cx, "cmd-z");
    note.check(cx, &[Paragraph], "🚲я", 0);
    let before = cx.read(|cx| note.surface.read(cx).live.state());
    assert_eq!(before.pending, 4);
    note.choose(cx, "block-kind-paragraph");
    note.keys(cx, "backspace");
    note.frame(cx, |_, cx| {
        let s = note.surface.read(cx);
        assert_eq!(s.live.state(), before);
        assert!(s.can_redo());
    });
    note.keys(cx, "cmd-shift-z right backspace");
    note.check(cx, &[Heading], "я", 0);
    note.keys(cx, "shift-right backspace");
    note.check(cx, &[Heading], "", 0);
    note.keys(cx, "enter");
    note.check(cx, &[Heading, Paragraph], "\n", 1);
}

#[gpui_kit::test]
fn list_continuation_exit_and_backspace_merge_follow_the_model(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (harness, live) = Harness::open("я🚲", BlockAccess::ReadWrite, false);
    let note = NoteWindow::open(cx, &harness, live, true);
    note.keys(cx, "end");
    note.choose(cx, "block-kind-numbered");
    note.keys(cx, "shift-enter");
    note.check(cx, &[NumberedItem], "я🚲\n", 4);
    note.keys(cx, "cmd-z enter");
    note.check(cx, &[NumberedItem, NumberedItem], "я🚲\n", 4);
    let second = cx.read(|cx| note.surface.read(cx).current_block().unwrap().1);
    note.keys(cx, "enter");
    note.check(cx, &[NumberedItem, Paragraph], "я🚲\n", 4);
    note.frame(cx, |_, cx| {
        assert_eq!(note.surface.read(cx).current_block().unwrap().1, second)
    });
    note.keys(cx, "cmd-z");
    note.check(cx, &[NumberedItem, NumberedItem], "я🚲\n", 4);
    note.frame(cx, |window, cx| window.input("ёж", cx));
    note.keys(cx, "home backspace");
    note.check(cx, &[NumberedItem, Paragraph], "я🚲\nёж", 4);
    note.keys(cx, "backspace");
    note.check(cx, &[NumberedItem], "я🚲ёж", 3);
    note.keys(cx, "cmd-z");
    note.check(cx, &[NumberedItem, Paragraph], "я🚲\nёж", 4);
    note.keys(cx, "cmd-shift-z");
    note.check(cx, &[NumberedItem], "я🚲ёж", 3);
}

#[gpui_kit::test]
fn open_menu_keeps_original_intent_across_ack_and_refuses_stale_targets(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for poll in [false, true] {
        let (mut harness, live) = Harness::open("абвг", BlockAccess::ReadWrite, true);
        let note = NoteWindow::open(cx, &harness, live, true);
        note.choose(cx, "block-kind-heading");
        note.keys(cx, "cmd-shift-k");
        note.frame(cx, |window, cx| {
            harness.acknowledge(&note.surface.read(cx).live);
            window.click("block-kind-numbered", cx);
        });
        note.check(cx, &[NumberedItem, Paragraph], "аб\nвг", 0);
        note.frame(cx, |_, cx| {
            note.surface
                .update(cx, |s, _| harness.flush(&s.live, &mut s.input));
        });
        // Both IDs still exist, but a native selection change invalidates the displayed intent.
        note.keys(cx, "cmd-shift-k");
        note.frame(cx, |window, cx| {
            note.surface
                .update(cx, |s, cx| s.set_selected_text_range(3..3, window, cx));
        });
        note.frame(cx, |window, cx| window.click("block-kind-heading2", cx));
        note.check(cx, &[NumberedItem, Paragraph], "аб\nвг", 3);
        note.frame(cx, |window, cx| {
            assert!(window.try_find("block-kind-refused").is_some());
            harness.no_push(&note.surface.read(cx).live);
        });
        note.keys(cx, "cmd-a left");
        note.keys(cx, "cmd-shift-k");
        note.frame(cx, |window, cx| {
            note.surface.update(cx, |s, cx| {
                harness.remote(&s.live, true);
                if poll {
                    s.input.poll(&s.live);
                    s.changed(window, cx);
                    assert_ne!(s.current_block().unwrap().1, "p");
                }
            });
        });
        note.frame(cx, |window, cx| window.click("block-kind-checked", cx));
        note.check(cx, &[Paragraph], "вг", 0);
        note.frame(cx, |_, cx| harness.no_push(&note.surface.read(cx).live));
        note.choose(cx, "block-kind-checked");
        note.check(cx, &[Checkbox(true)], "вг", 0);
        note.frame(cx, |window, _| {
            assert!(window.try_find("block-kind-refused").is_none())
        });
    }
}

#[gpui_kit::test]
fn type_and_structure_are_blocked_for_viewer_archive_ime_and_refused_input(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    for mode in ["reader", "archive", "ime", "refused"] {
        let access = if mode == "reader" {
            BlockAccess::ReadOnly
        } else {
            BlockAccess::ReadWrite
        };
        let (mut harness, live) = Harness::open("абвг", access, true);
        let note = NoteWindow::open(cx, &harness, live, mode != "reader");
        note.keys(cx, "end right");
        if mode == "archive" {
            note.keys(cx, "cmd-shift-k");
        }
        note.frame(cx, |window, cx| {
            note.surface.update(cx, |s, cx| {
                assert_eq!(s.head(), 3);
                match mode {
                    "archive" => {
                        assert!(window.try_find("block-kind-checked").is_some());
                        harness.archive(&s.live);
                        s.input.poll(&s.live);
                        s.changed(window, cx);
                    }
                    "ime" => s.replace_and_mark_text_in_range(None, "漢", None, window, cx),
                    "refused" => {
                        harness.remote(&s.live, false);
                        s.replace_text_in_range(None, "мой", window, cx);
                        assert!(s.input.warning.is_some());
                    }
                    _ => {}
                }
                let (displayed, block, _) = s.current_block().unwrap();
                assert!(s.set_kind(displayed, block, Heading2, window, cx).is_err());
            });
        });
        let before = cx.read(|cx| note.surface.read(cx).copy_text());
        note.frame(cx, |window, cx| {
            assert_eq!(window.find("block-kind").disabled(), Some(true));
            assert!(window.try_find("block-kind-checked").is_none());
            assert!(note.surface.read(cx).focus.is_focused(window));
        });
        note.keys(cx, "cmd-shift-k enter backspace shift-enter");
        note.frame(cx, |window, cx| {
            assert!(window.try_find("block-kind-checked").is_none());
            let s = note.surface.read(cx);
            assert_eq!(s.copy_text(), before);
            assert_eq!(s.input.marked().is_some(), mode == "ime");
            harness.no_push(&s.live);
        });
    }
}

#[gpui_kit::test]
fn deleted_note_has_no_type_target_until_enter_creates_a_paragraph(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open("текст", BlockAccess::ReadWrite, false);
    harness.remote(&live, true);
    let note = NoteWindow::open(cx, &harness, live, true);
    note.keys(cx, "cmd-shift-k backspace");
    note.check(cx, &[], "", 0);
    note.frame(cx, |window, cx| {
        assert_eq!(window.find("block-kind").disabled(), Some(true));
        harness.no_push(&note.surface.read(cx).live);
    });
    note.keys(cx, "enter");
    note.check(cx, &[Paragraph], "\n", 1);
    note.choose(cx, "block-kind-bulleted");
    note.check(cx, &[BulletedItem], "\n", 1);
}
