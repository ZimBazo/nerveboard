use super::*;
use gpui::Modifiers;
use nerveboard_live::BlockKind::*;

pub(super) fn section(access: BlockAccess) -> (Harness, LiveNote) {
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
            let state: serde_json::Value =
                serde_json::from_str(window.find("block-note-state").label().unwrap()).unwrap();
            let expected: Vec<_> = s.state().blocks.as_ref().unwrap().blocks
                [range.clone().unwrap_or_default()]
            .iter()
            .map(|b| &b.id)
            .collect();
            assert_eq!(state["group"], serde_json::json!(expected));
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
fn peer_move_shifts_only_an_explicit_caret_past_the_copies(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for anchored in [false, true] {
        let (mut harness, live) = Harness::open_seeded(BlockAccess::ReadWrite, false, |owner| {
            owner.set_kind("p", Heading)?;
            owner.insert("p", 0, "План🙂")?;
            let second = owner.split("p", 6)?.0;
            owner.insert(&second, 0, "Шаг ")?;
            owner.insert_task(&second, 4, Uuid::now_v7())?;
            owner.paste_before(&owner.note().blocks()?, None)?;
            Ok(())
        });
        let note = NoteWindow::open(cx, &harness, live, true);
        if anchored {
            note.frame(cx, |window, cx| window.click("block-note-surface", cx));
            note.keys(cx, "cmd-a left");
        }
        note.frame(cx, |window, cx| {
            note.surface.update(cx, |s, cx| {
                assert_eq!(s.input.selected, 0..0);
                assert_eq!(
                    s.state().blocks.as_ref().unwrap().selection.is_some(),
                    anchored
                );
                let rows = harness.peer.note().blocks().unwrap();
                let copies = [rows[2].id.as_str(), rows[3].id.as_str()];
                let update = harness
                    .peer
                    .move_blocks_before(&copies, Some("p"))
                    .unwrap()
                    .unwrap();
                harness.apply_remote(&s.live, update);
                s.poll_live(window, cx);
                assert_eq!(s.input.selected, if anchored { 13..13 } else { 0..0 });
                assert!(!s.can_undo() && !s.can_redo());
                harness.no_push(&s.live);
            });
            if anchored {
                window.press("left", cx);
                assert_eq!(note.surface.read(cx).input.selected, 12..12);
            }
        });
    }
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

pub(super) fn sync_once(note: &NoteWindow, cx: &mut TestAppContext, harness: &mut Harness) {
    note.frame(cx, |window, cx| {
        note.surface.update(cx, |s, _| {
            assert!(s.focus.is_focused(window));
            assert_eq!(s.state().pending, 1);
            assert!(s.group_error.is_none() && !s.has_unsubmitted_input());
            harness.flush(&s.live, &mut s.input);
            assert_eq!(
                s.state().blocks.as_ref().unwrap().blocks.as_ref(),
                harness.peer.note().blocks().unwrap()
            );
        });
    });
}

#[gpui_kit::test]
fn section_moves_by_button_and_key_then_undo_keeps_a_peer_edit(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = section(BlockAccess::ReadWrite);
    let note = NoteWindow::open(cx, &harness, live, true);
    let mut rows = harness.peer.note().blocks().unwrap();
    note.keys(cx, "cmd-shift-l");
    note.frame(cx, |window, cx| {
        window.click("group-section", cx);
        let s = note.surface.read(cx);
        assert_eq!(s.group_range(), Some(0..5));
        assert!(s.can_move(true) && !s.can_move(false));
        window.press("alt-up", cx);
        harness.no_push(&note.surface.read(cx).live);
        window.click("block-down", cx);
    });
    sync_once(&note, cx, &mut harness);
    rows.rotate_right(1);
    assert_eq!(harness.peer.note().blocks().unwrap(), rows);
    note.frame(cx, |window, cx| {
        note.surface.update(cx, |s, cx| {
            assert_eq!(s.group_range(), Some(1..6));
            assert!(s.can_move(false) && !s.can_move(true));
            let update = harness.peer.insert(&rows[2].id, 0, "чужой").unwrap();
            harness.apply_remote(&s.live, update);
            s.poll_live(window, cx);
        });
    });
    rows[2].text.push_str("чужой");
    for key in ["alt-up", "cmd-z", "cmd-z", "cmd-shift-z"] {
        note.keys(cx, key);
        sync_once(&note, cx, &mut harness);
        if rows[0].id == "p" {
            rows.rotate_right(1);
        } else {
            rows.rotate_left(1);
        }
        assert_eq!(harness.peer.note().blocks().unwrap(), rows);
    }
}

#[gpui_kit::test]
fn rich_copy_paste_and_duplicate_preserve_links_and_do_not_reuse_ids(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let task = Uuid::now_v7();
    let (mut harness, live) = Harness::open_seeded(BlockAccess::ReadWrite, true, |peer| {
        peer.insert("p", 0, "🚲\u{fffc}")?;
        peer.insert_task("p", 3, task)?;
        peer.set_bold("p", 0..4, true)?;
        peer.set_kind("p", NumberedItem)?;
        let second = peer.split("p", 4)?.0;
        let last = peer.split(&second, 0)?.0;
        peer.set_kind(&second, NumberedItem)?;
        peer.insert(&last, 0, "хвост")?;
        Ok(())
    });
    let note = NoteWindow::open(cx, &harness, live, true);
    let source = harness.peer.note().blocks().unwrap();
    for command in ["group-paste", "cmd-d", "group-duplicate"] {
        note.keys(cx, "cmd-shift-l down shift-up");
        note.frame(cx, |window, cx| {
            assert_eq!(note.surface.read(cx).group_range(), Some(0..2));
            window.click("group-copy", cx);
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().unwrap(),
                format!("🚲\u{fffc}[task:{task}]\n")
            );
            harness.no_push(&note.surface.read(cx).live);
            if command == "cmd-d" {
                window.press(command, cx);
            } else {
                window.click(command, cx);
            }
        });
        sync_once(&note, cx, &mut harness);
        let rows = harness.peer.note().blocks().unwrap();
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[..2], source[..2]);
        assert_eq!(
            rows[4],
            nerveboard_live::Block {
                number: Some(5),
                ..source[2].clone()
            }
        );
        for (i, copy) in rows[2..4].iter().enumerate() {
            assert!(source.iter().all(|b| b.id != copy.id));
            assert_eq!(copy.number, Some(i + 3));
            assert_eq!(copy.text, source[i].text);
            assert_eq!(copy.kind, source[i].kind);
            assert_eq!(copy.tasks, source[i].tasks);
            assert_eq!(copy.bold, source[i].bold);
        }
        note.keys(cx, "cmd-z");
        sync_once(&note, cx, &mut harness);
        assert_eq!(harness.peer.note().blocks().unwrap(), source);
    }
}

#[gpui_kit::test]
fn cut_all_paste_into_empty_note_and_delete_empty_row_are_separate_steps(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open("аб", BlockAccess::ReadWrite, true);
    let note = NoteWindow::open(cx, &harness, live, true);
    let original = harness.peer.note().blocks().unwrap();
    note.keys(cx, "cmd-shift-l shift-down cmd-x");
    sync_once(&note, cx, &mut harness);
    assert!(harness.peer.note().blocks().unwrap().is_empty());
    note.keys(cx, "cmd-v");
    sync_once(&note, cx, &mut harness);
    let pasted = harness.peer.note().blocks().unwrap();
    assert_eq!(pasted.len(), 2);
    assert_eq!(pasted[0].text, "аб");
    assert_eq!(pasted[1].text, "");
    assert_ne!(pasted[0].id, original[0].id);
    assert_ne!(pasted[1].id, original[1].id);
    note.keys(cx, "cmd-shift-l cmd-c backspace");
    sync_once(&note, cx, &mut harness);
    assert_eq!(harness.peer.note().blocks().unwrap(), pasted[..1]);
    note.keys(cx, "cmd-v");
    sync_once(&note, cx, &mut harness);
    assert_eq!(harness.peer.note().blocks().unwrap()[1].text, "");
    for count in [1, 2, 0, 2] {
        note.keys(cx, "cmd-z");
        sync_once(&note, cx, &mut harness);
        assert_eq!(harness.peer.note().blocks().unwrap().len(), count);
    }
    assert_eq!(harness.peer.note().blocks().unwrap(), original);
}

#[gpui_kit::test]
fn refused_group_commands_never_retry_at_a_new_location(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for mode in ["reader", "archive", "stale", "revoked", "held", "ime"] {
        let writable = mode != "reader";
        let access = if writable {
            BlockAccess::ReadWrite
        } else {
            BlockAccess::ReadOnly
        };
        let (mut harness, live) = section(access);
        let note = NoteWindow::open(cx, &harness, live, writable);
        if mode != "ime" {
            note.keys(cx, "cmd-shift-j");
        }
        note.frame(cx, |window, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("буфер".into()));
            note.surface.update(cx, |s, cx| match mode {
                "stale" => harness.remote(&s.live, false),
                "archive" => {
                    harness.archive(&s.live);
                    s.poll_live(window, cx);
                }
                "revoked" => s.live.set_access(BlockAccess::ReadOnly),
                "held" => {
                    s.input.state.held = 1;
                    s.input.state.ready = false;
                    s.changed(window, cx);
                }
                "ime" => s.replace_and_mark_text_in_range(None, "漢", Some(1..1), window, cx),
                _ => {}
            });
            window.render_frame(cx);
            let before = note.surface.read(cx).live.state();
            if matches!(mode, "stale" | "revoked") {
                window.press("cmd-d", cx);
                assert!(window.try_find("group-refused").is_some(), "{mode}");
            } else {
                for key in [
                    "cmd-shift-l",
                    "cmd-d",
                    "cmd-x",
                    "cmd-v",
                    "delete",
                    "alt-down",
                ] {
                    window.press(key, cx);
                }
                assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "буфер");
                if matches!(mode, "ime" | "held") {
                    assert!(note.surface.read(cx).group.is_none());
                } else {
                    assert!(window.try_find("group-delete").is_none());
                    assert!(window.try_find("group-copy").is_some(), "{mode}");
                }
            }
            let s = note.surface.read(cx);
            assert_eq!(
                s.live.state().blocks.as_ref().unwrap().blocks,
                before.blocks.unwrap().blocks,
                "{mode}"
            );
            assert!(!s.can_undo() && !s.can_redo());
            harness.no_push(&s.live);
        });
    }
}

#[gpui_kit::test]
fn unrecognized_clipboard_is_literal_and_a_rejected_paste_keeps_the_group(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = Harness::open("А", BlockAccess::ReadWrite, false);
    let note = NoteWindow::open(cx, &harness, live, true);
    let text = format!("строка\n[task:{}]", Uuid::now_v7());
    note.frame(cx, |window, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string_with_metadata(
            text.clone(),
            "invalid".into(),
        ));
        window.press("right", cx);
        window.press("cmd-v", cx);
    });
    sync_once(&note, cx, &mut harness);
    let rows = harness.peer.note().blocks().unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].tasks.is_empty());
    assert_eq!(rows[0].text, format!("А{text}"));
    note.keys(cx, "cmd-shift-l cmd-v");
    sync_once(&note, cx, &mut harness);
    let expected = harness.peer.note().blocks().unwrap();
    assert_eq!(expected.len(), 2);
    assert_eq!(expected[1].text, text);
    assert!(expected[1].tasks.is_empty());
    note.keys(cx, "cmd-shift-l shift-up");
    note.frame(cx, |window, cx| {
        let before = note.surface.read(cx).live.state();
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
            "x".repeat(nerveboard_core::MAX_UPDATE_BYTES + 1),
        ));
        window.press("cmd-v", cx);
        let s = note.surface.read(cx);
        assert_eq!(s.live.state(), before);
        assert_eq!(s.group_range(), Some(0..2));
        assert!(window.try_find("group-refused").is_some());
        harness.no_push(&s.live);
    });
}
