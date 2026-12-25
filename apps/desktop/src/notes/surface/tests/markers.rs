use super::*;
use gpui::{Modifiers, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point};
use nerveboard_live::BlockKind::{self, *};
use paint::Marker;

fn note(rows: &[(BlockKind, &str)]) -> (Harness, LiveNote) {
    Harness::open_seeded(BlockAccess::ReadWrite, false, |peer| {
        let mut id = "p".to_owned();
        for (index, &(kind, text)) in rows.iter().enumerate() {
            if index > 0 {
                id = peer
                    .split(&id, rows[index - 1].1.encode_utf16().count() as u64)?
                    .0;
            }
            peer.set_kind(&id, kind)?;
            if !text.is_empty() {
                peer.insert(&id, 0, text)?;
            }
        }
        Ok(())
    })
}

#[gpui_kit::test]
fn observation_reports_v1_kinds_and_visible_number_runs(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let rows = [
        (Heading, "А"),
        (Heading2, "Б"),
        (BulletedItem, "В"),
        (NumberedItem, ""),
        (NumberedItem, "Г"),
        (Checkbox(false), ""),
        (Checkbox(true), "Д"),
        (NumberedItem, "Е"),
        (Paragraph, ""),
    ];
    let (_harness, live) = note(&rows);
    let handle = cx.open_window(size(px(500.), px(600.)), |window, cx| {
        BlockSurface::new(live, true, window, cx)
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state: serde_json::Value =
            serde_json::from_str(window.find("block-note-state").label().unwrap()).unwrap();
        let blocks = state["blocks"].as_array().unwrap();
        assert_eq!(blocks.len(), rows.len());
        let numbers = serde_json::json!([null, null, null, 1, 2, null, null, 1, null]);
        for (index, (block, (kind, text))) in blocks.iter().zip(rows).enumerate() {
            assert_eq!(block["text"], text);
            assert_eq!(block["kind"], kind.encode());
            assert_eq!(block.get("number"), Some(&numbers[index]));
        }
    })
    .unwrap();
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn numbered_labels_and_continuations_share_a_measured_column(_: &mut TestAppContext) {
    let cx = &mut apple_text();
    let mut rows = vec![(NumberedItem, "а"); 11];
    rows[8].1 = "";
    rows[9].1 = "🚲 проверка переноса\n\nя\n";
    rows.push((BulletedItem, "\nбуллет"));
    let (mut harness, live) = note(&rows);
    let handle = cx.open_window(size(px(145.), px(800.)), |window, cx| {
        BlockSurface::new(live, true, window, cx)
    });
    cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    handle
        .update(cx, |s, window, cx| {
            let text = rows.iter().map(|r| r.1).collect::<Vec<_>>().join("\n");
            assert_eq!(s.copy_text(), text);
            let lines = &s.layout;
            let left = lines[0].bounds.left();
            for (i, expected) in [(8, "9."), (9, "10."), (13, "11.")] {
                let Marker::Number(label) = lines[i].marker.as_ref().unwrap() else {
                    panic!()
                };
                assert_eq!(label.text.as_str(), expected);
                assert!(label.width < left);
                assert_eq!(lines[i].bounds.left(), left);
            }
            assert!(!lines[9].shaped.wrap_boundaries.is_empty());
            for line in &lines[10..13] {
                assert!(line.marker.is_none());
                assert_eq!(line.bounds.left(), left);
            }
            assert!(matches!(lines[14].marker, Some(Marker::Bullet)));
            assert!(lines[15].marker.is_none());
            for i in [8, 10, 12, 14] {
                let line = &lines[i];
                let at = line.start;
                assert_eq!(s.index_at(point(px(1.), line.bounds.center().y)), Some(at));
                assert_eq!(
                    paint::rectangles(lines, at..at)[0].origin,
                    line.bounds.origin
                );
                assert_eq!(
                    paint::rectangles(lines, at..at + 1)[0].origin,
                    line.bounds.origin
                );
            }
            let start = lines[9].start;
            assert!(paint::rectangles(lines, start + 1..start + 1).is_empty());
            for boundary in &lines[9].shaped.wrap_boundaries {
                let line = &lines[9];
                let byte = line.shaped.runs()[boundary.run_ix].glyphs[boundary.glyph_ix].index;
                let offset = start + line.shaped.text[..byte].encode_utf16().count();
                let caret = paint::rectangles(lines, offset..offset)[0];
                assert_eq!(caret.left(), left);
                assert_eq!(s.index_at(caret.center()), Some(offset));
                assert_eq!(
                    paint::rectangles(lines, offset..offset + 1)[0].origin,
                    caret.origin
                );
            }
            // Inject an atypical displayed number independently of row order. A UI
            // counter would print 11 here and miss the wider label entirely.
            let mut displayed = harness.peer.note().blocks().unwrap();
            displayed[10].number = Some(12345);
            s.input.state.blocks.as_mut().unwrap().blocks = displayed.into();
            s.changed(window, cx);
        })
        .unwrap();
    cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    handle
        .update(cx, |s, _, _| {
            let line = &s.layout[13];
            let Marker::Number(label) = line.marker.as_ref().unwrap() else {
                panic!()
            };
            assert_eq!(label.text.as_str(), "12345.");
            assert!(line.bounds.left() >= label.width + px(8.));
            assert_eq!(s.layout[8].bounds.left(), line.bounds.left());
            assert!(line.bounds.right() <= px(145.));
            harness.no_push(&s.live);
        })
        .unwrap();
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn mixed_headings_navigation_ime_and_scroll_use_the_painted_rows(_: &mut TestAppContext) {
    let cx = &mut apple_text();
    let title = "Моя 🚲 строка";
    let body = "узкая колонка с переносами ".repeat(18);
    let (mut harness, live) = note(&[
        (Heading, title),
        (BulletedItem, ""),
        (Heading, title),
        (Heading2, &body),
        (Checkbox(false), ""),
        (Heading, &body),
    ]);
    let (handle, host) = host_window(cx, &harness, live, true);
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    cx.update_window(handle.into(), |_, window, cx| {
        window.focus(&host.focus_handle(cx), cx);
        window.render_frame(cx);
        surface.update(cx, |s, cx| {
            let lines = &s.layout;
            assert!(lines[0].height > lines[3].height && lines[3].height > lines[1].height);
            assert!(lines[0].shaped.font_size() > lines[3].shaped.font_size());
            assert!(lines[3].shaped.font_size() > lines[1].shaped.font_size());
            for line in [&lines[3], &lines[5]] {
                assert!(!line.shaped.wrap_boundaries.is_empty());
                let at = line.start;
                let first = paint::rectangles(lines, at..at + 1)[0];
                assert_eq!(first.size.height, line.height);
                assert_eq!(first.origin, line.bounds.origin);
                assert_eq!(
                    s.index_at(point(first.left(), first.bottom() - px(1.))),
                    Some(at)
                );
            }
            let next = lines[2].start;
            s.select(6..6, false, window, cx);
            s.move_vertical(true, false, window, cx);
            assert_eq!(s.head(), next - 1);
            s.move_vertical(true, false, window, cx);
            assert_eq!(s.head(), next + 6);
            s.move_vertical(false, true, window, cx);
            assert_eq!(s.input.selected, next - 1..next + 6);
            assert!(s.input.reversed);
            let end = s.input.projection.len();
            s.select(end..end, false, window, cx);
            s.replace_and_mark_text_in_range(None, "漢🙂", Some(3..3), window, cx);
        });
        for _ in 0..3 {
            window.render_frame(cx);
        }
        surface.update(cx, |s, cx| {
            assert!(s.scroll.offset().y < px(0.));
            let marked = s.input.marked().unwrap();
            let end = marked.end;
            assert_eq!(
                s.text_for_range(marked.clone(), &mut None, window, cx)
                    .unwrap(),
                "漢🙂"
            );
            let caret = s
                .bounds_for_range(end..end, Bounds::default(), window, cx)
                .unwrap();
            assert_eq!(caret.size.height, s.layout[0].height);
            assert!(caret.bottom() <= s.scroll.bounds().bottom() + px(1.));
            assert!(caret.top() >= s.scroll.bounds().top());
            assert_eq!(
                s.character_index_for_point(caret.center(), window, cx),
                Some(end)
            );
            let selection = s.selection_bounds_for_range(marked, Bounds::default(), window, cx);
            assert!(selection.iter().all(|r| r.size.height == caret.size.height));
            assert!(s.focus.is_focused(window));
            harness.no_push(&s.live);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn checkbox_click_is_one_undoable_command_and_drag_or_shift_only_selects(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = note(&[(Checkbox(false), "🚲я\nещё"), (Checkbox(true), "текст")]);
    let (handle, host) = host_window(cx, &harness, live, true);
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    cx.update_window(handle.into(), |_, window, cx| {
        surface.update(cx, |s, cx| s.select(8..10, true, window, cx));
        window.render_frame(cx);
        let id = ("block-checkbox", 0usize);
        assert_eq!(window.find(id).label(), Some("Не выполнено"));
        let bounds = window.find(id).bounds();
        let s = surface.read(cx);
        assert_eq!(s.layout[0].checkbox().unwrap().2, bounds);
        assert!(s.layout[1].checkbox().is_none());
        assert_eq!(s.checkbox_at(bounds.origin), Some(("p", false)));
        for outside in [
            point(bounds.right(), bounds.top()),
            point(bounds.left(), bounds.bottom()),
        ] {
            assert_eq!(s.checkbox_at(outside), None);
        }
        window.click(id, cx);
        window.render_frame(cx);
        assert_eq!(window.find(id).label(), Some("Выполнено"));
        surface.update(cx, |s, _| {
            assert!(s.focus.is_focused(window));
            assert_eq!(s.selected_text(), "те");
            assert!(s.input.reversed);
            harness.flush(&s.live, &mut s.input);
            assert_eq!(
                harness.peer.note().blocks().unwrap()[0].kind,
                Checkbox(true)
            );
        });
        for (key, checked) in [("cmd-z", false), ("cmd-shift-z", true)] {
            window.press(key, cx);
            window.render_frame(cx);
            surface.update(cx, |s, _| {
                assert_eq!(s.layout[0].checkbox().unwrap().1, checked);
                harness.flush(&s.live, &mut s.input);
            });
        }
        window.click(id, cx);
        window.render_frame(cx);
        surface.update(cx, |s, _| {
            assert!(!s.layout[0].checkbox().unwrap().1);
            harness.flush(&s.live, &mut s.input);
        });
        window.click_with_modifiers(
            id,
            Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        assert_eq!(surface.read(cx).input.selected, 0..10);
        let end = paint::rectangles(&surface.read(cx).layout, 3..3)[0].center();
        window.drag(bounds.center(), end, cx);
        surface.update(cx, |s, cx| {
            assert_eq!(s.selected_text(), "🚲я");
            // Drag back onto the original box: release there must not activate it.
            let position = bounds.center();
            s.mouse_down(
                &MouseDownEvent {
                    position,
                    click_count: 1,
                    ..Default::default()
                },
                window,
                cx,
            );
            s.mouse_move(
                &MouseMoveEvent {
                    position: end,
                    ..Default::default()
                },
                window,
                cx,
            );
            s.mouse_up(
                &MouseUpEvent {
                    position,
                    ..Default::default()
                },
                window,
                cx,
            );
            assert_eq!(s.copy_text(), "🚲я\nещё\nтекст");
            harness.no_push(&s.live);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn ack_during_checkbox_press_keeps_target_and_scroll_away_from_caret(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (mut harness, live) = note(&[(Heading, &"строка\n".repeat(40)), (Checkbox(false), "")]);
    let (handle, host) = host_window(cx, &harness, live, true);
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    cx.update_window(handle.into(), |_, window, cx| {
        window.focus(&host.focus_handle(cx), cx);
        window.render_frame(cx);
        let scroll = &surface.read(cx).scroll;
        scroll.set_offset(point(px(0.), -scroll.max_offset().y));
        window.render_frame(cx);
        assert!(window.find("block-note-state").visible());
        let checkbox = |s: &BlockSurface| s.layout.last().unwrap().checkbox().unwrap().2.center();
        let position = checkbox(surface.read(cx));
        assert!(surface.read(cx).scroll.bounds().contains(&position));
        window.drag(position, position, cx);
        window.render_frame(cx);
        surface.update(cx, |s, cx| {
            assert_eq!(s.head(), 0);
            assert_eq!(checkbox(s), position);
            assert!(s.layout.last().unwrap().checkbox().unwrap().1);
            s.mouse_down(
                &MouseDownEvent {
                    position,
                    click_count: 1,
                    ..Default::default()
                },
                window,
                cx,
            );
            harness.acknowledge(&s.live);
            s.poll_live(window, cx);
            assert_eq!(s.state().pending, 0);
        });
        window.render_frame(cx);
        surface.update(cx, |s, cx| {
            assert_eq!(checkbox(s), position);
            s.mouse_up(
                &MouseUpEvent {
                    position,
                    ..Default::default()
                },
                window,
                cx,
            );
            harness.flush(&s.live, &mut s.input);
        });
        window.render_frame(cx);
        let s = surface.read(cx);
        assert_eq!(checkbox(s), position);
        assert!(!s.layout.last().unwrap().checkbox().unwrap().1);
        assert!(s.layout[0].bounds.top() < s.scroll.bounds().top());
    })
    .unwrap();
}

#[gpui_kit::test]
fn checkbox_never_retargets_or_overrides_unsubmitted_input(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for mode in ["reader", "ime", "refused", "deleted", "polled"] {
        let (mut harness, live) = note(&[(Checkbox(false), "а"), (Checkbox(false), "б")]);
        let handle = cx.open_window(size(px(220.), px(400.)), |window, cx| {
            BlockSurface::new(live, true, window, cx)
        });
        handle
            .update(cx, |s, window, cx| {
                window.focus(&s.focus, cx);
                match mode {
                    "reader" => s.set_writable(false, cx),
                    "ime" => s.replace_and_mark_text_in_range(None, "漢🙂", None, window, cx),
                    "refused" => {
                        harness.remote(&s.live, false);
                        s.replace_text_in_range(None, "мой", window, cx);
                    }
                    _ => {}
                }
            })
            .unwrap();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            if !matches!(mode, "deleted" | "polled") {
                window.click(("block-checkbox", 0usize), cx);
            }
        })
        .unwrap();
        handle
            .update(cx, |s, window, cx| match mode {
                "ime" => {
                    assert_eq!(s.input.marked(), Some(0..3));
                    assert_eq!(s.input.selected, 3..3);
                    assert_eq!(s.copy_text(), "漢🙂а\nб");
                }
                "refused" => {
                    assert!(s.input.warning.is_some());
                    assert_eq!(s.copy_text(), "мойа\nб");
                }
                "deleted" | "polled" => {
                    let position = s.layout[0].checkbox().unwrap().2.center();
                    s.mouse_down(
                        &MouseDownEvent {
                            position,
                            click_count: 1,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    harness.remote(&s.live, true);
                    if mode == "polled" {
                        s.poll_live(window, cx);
                    }
                }
                _ => assert_eq!(s.copy_text(), "а\nб"),
            })
            .unwrap();
        cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx))
            .unwrap();
        handle
            .update(cx, |s, window, cx| {
                if matches!(mode, "deleted" | "polled") {
                    let position = s.layout[0].checkbox().unwrap().2.center();
                    s.mouse_up(
                        &MouseUpEvent {
                            position,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                    assert_eq!(s.copy_text(), "б");
                    assert_eq!(s.kind_refused, mode == "deleted");
                }
                assert!(
                    s.state()
                        .blocks
                        .as_ref()
                        .unwrap()
                        .blocks
                        .iter()
                        .all(|b| b.kind == Checkbox(false))
                );
                harness.no_push(&s.live);
            })
            .unwrap();
    }
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn task_at_start_is_distinct_from_checkbox_and_heading_caret(_: &mut TestAppContext) {
    let cx = &mut apple_text();
    let mock = IssueMock::new(false);
    let (mut harness, live) = Harness::open_seeded(BlockAccess::ReadWrite, false, |peer| {
        peer.set_kind("p", Checkbox(false))?;
        peer.insert_task("p", 0, mock.issue.id)?;
        peer.insert("p", 1, "🚲")?;
        Ok(())
    });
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
        window.render_frame(cx);
        let s = surface.read(cx);
        let checkbox = s.layout[0].checkbox().unwrap().2;
        let task = window.find(("inline-task", 0usize)).bounds();
        assert_eq!(task.origin, s.layout[0].bounds.origin);
        assert!(checkbox.right() < task.left());
        assert_eq!(s.task_at(checkbox.center()), None);
        assert_eq!(s.checkbox_at(task.center()), None);
        assert_eq!(s.task_at(task.origin), Some(mock.issue.id));
        assert_eq!(s.task_at(point(task.right(), task.top())), None);
        let gap = point(task.left() - px(1.), task.center().y);
        window.drag(gap, gap, cx);
        window.click(("block-checkbox", 0usize), cx);
        window.render_frame(cx);
        surface.update(cx, |s, _| {
            harness.flush(&s.live, &mut s.input);
            assert_eq!(s.copy_text(), "\u{fffc}🚲");
            assert!(s.layout[0].checkbox().unwrap().1);
            assert_eq!(paint::rectangles(&s.layout, 0..1), [task]);
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert!(opened.borrow().is_empty());
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("inline-task", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(&*opened.borrow(), &[mock.issue.id]);
    cx.update_window(handle.into(), |_, window, cx| {
        surface.update(cx, |s, cx| {
            let (displayed, block, _) = s.current_block().unwrap();
            s.set_kind(displayed, block, Heading, window, cx).unwrap();
        });
        window.render_frame(cx);
        let s = surface.read(cx);
        let task = window.find(("inline-task", 0usize)).bounds();
        let selection = paint::rectangles(&s.layout, 0..1)[0];
        assert_eq!(task.center(), selection.center());
        assert!(task.size.height < selection.size.height);
        assert_eq!(s.task_at(selection.origin), None);
        assert_eq!(s.task_at(task.center()), Some(mock.issue.id));
        assert_eq!(paint::rectangles(&s.layout, 1..1)[0].left(), task.right());
    })
    .unwrap();
}
