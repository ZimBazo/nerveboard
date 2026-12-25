use super::*;
use gpui::{FontId, FontWeight, Window, point};
use nerveboard_live::BlockKind;
use paint::{LINE_HEIGHT, TASK_WIDTH, rectangles, task_bounds};

fn font(window: &Window, weight: FontWeight) -> FontId {
    let mut font = window.text_style().font();
    font.weight = weight;
    window.text_system().resolve_font(&font)
}

fn at(line: &paint::Line, byte: usize) -> FontId {
    line.shaped
        .unwrapped_layout
        .font_id_for_index(byte)
        .unwrap()
}

#[test]
fn ime_and_weight_boundaries_use_different_utf16_origins_but_runs_count_bytes() {
    let font = gpui::font(".SystemUIFont");
    let runs = paint::text_runs("а🙂бв\nг", font, &[1..3, 3..4, 5..7], 9, Some(&(12..14)));
    let summary: Vec<_> = runs
        .iter()
        .map(|run| (run.len, run.font.weight, run.underline.is_some()))
        .collect();
    assert_eq!(
        summary,
        [
            ("а".len(), FontWeight::NORMAL, false),
            ("🙂".len(), FontWeight::BOLD, false),
            ("б".len(), FontWeight::BOLD, true),
            ("в".len(), FontWeight::NORMAL, true),
            ("\nг".len(), FontWeight::BOLD, false),
        ]
    );
}

#[gpui_kit::test]
fn block_local_weights_cross_empty_lines_and_preserve_headings_and_numbers(_: &mut TestAppContext) {
    let cx = &mut apple_text();
    let text = "а🙂б\n\nвгд";
    let (_harness, live) = Harness::open_seeded(BlockAccess::ReadOnly, false, |peer| {
        let mut id = "p".to_string();
        for kind in [
            BlockKind::Heading,
            BlockKind::Heading2,
            BlockKind::NumberedItem,
            BlockKind::Paragraph,
        ] {
            if kind != BlockKind::Heading {
                id = peer.split(&id, 9)?.0;
            }
            peer.set_kind(&id, kind)?;
            peer.insert(&id, 0, text)?;
        }
        for block in peer.note().blocks()? {
            peer.set_bold(&block.id, 3..7, true)?;
            peer.set_bold(&block.id, 8..9, true)?;
        }
        Ok(())
    });
    let handle = cx.open_window(size(px(320.), px(600.)), |window, cx| {
        BlockSurface::new(live, false, window, cx)
    });
    cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    handle
        .update(cx, |s, window, _| {
            let normal = font(window, FontWeight::NORMAL);
            let semi = font(window, FontWeight::SEMIBOLD);
            let bold = font(window, FontWeight::BOLD);
            assert_ne!(normal, bold);
            assert_ne!(semi, bold);
            for (i, (base, size, height)) in [
                (bold, 26., 36.),
                (semi, 21., 31.),
                (normal, 16., 26.),
                (normal, 16., 26.),
            ]
            .into_iter()
            .enumerate()
            {
                let [first, empty, last] = &s.layout[i * 3..i * 3 + 3] else {
                    panic!()
                };
                assert_eq!(
                    [first.start, empty.start, last.start],
                    [i * 10, i * 10 + 5, i * 10 + 6]
                );
                assert!(empty.shaped.text.is_empty());
                assert_eq!(at(first, 0), base, "block {i}");
                assert_eq!(at(first, "а🙂".len()), bold);
                assert_eq!(at(last, 0), bold);
                assert_eq!(at(last, "в".len()), base);
                assert_eq!(at(last, "вг".len()), bold);
                assert_eq!(last.shaped.font_size(), px(size));
                assert_eq!(last.height, px(height));
                let pos = first.start + 3;
                assert!(rectangles(&s.layout, pos - 1..pos - 1).is_empty());
                let caret = rectangles(&s.layout, pos..pos)[0];
                assert_eq!(s.index_at(caret.center()), Some(pos));
                assert_eq!(rectangles(&s.layout, pos..pos + 1)[0].origin, caret.origin);
            }
            let Some(paint::Marker::Number(label)) = &s.layout[6].marker else {
                panic!()
            };
            assert_eq!(label.font_id_for_index(0), Some(normal));
            assert_eq!(s.layout[6].bounds.left(), s.layout[8].bounds.left());
        })
        .unwrap();
}

#[gpui_kit::test]
fn reader_reflows_only_the_formatted_prefix_and_its_task(_: &mut TestAppContext) {
    let cx = &mut apple_text();
    let prefix = format!("{} ", "i".repeat(32));
    let at = prefix.encode_utf16().count();
    let second = at + 2;
    let ids = [Uuid::now_v7(), Uuid::now_v7()];
    let (mut harness, live) = Harness::open_seeded(BlockAccess::ReadOnly, false, |peer| {
        peer.insert("p", 0, &format!("{prefix}\n{prefix}"))?;
        peer.insert_task("p", at as u64, ids[0])?;
        peer.insert_task("p", (second + at) as u64, ids[1])?;
        Ok(())
    });
    let handle = cx.open_window(size(px(800.), px(300.)), |window, cx| {
        BlockSurface::new(live, false, window, cx)
    });
    cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    let regular = handle
        .update(cx, |s, window, cx| {
            let x = task_bounds(&s.layout[0])[0].1.left();
            assert_eq!(task_bounds(&s.layout[1])[0].1.left(), x);
            let advance = x - s.layout[0].bounds.left();
            let update = harness
                .peer
                .set_bold("p", second as u64..(second + at - 1) as u64, true)
                .unwrap()
                .unwrap();
            harness.apply_remote(&s.live, update);
            s.poll_live(window, cx);
            assert!(s.layout.is_empty());
            advance
        })
        .unwrap();
    cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    let bold = handle
        .update(cx, |s, _, _| {
            assert_eq!(s.layout[0].shaped.text, s.layout[1].shaped.text);
            task_bounds(&s.layout[1])[0].1.left() - s.layout[1].bounds.left()
        })
        .unwrap();
    let fit = bold + TASK_WIDTH;
    let lower = bold.max(regular + TASK_WIDTH);
    let narrow = ((lower + fit) / 2.).floor();
    assert!(lower < narrow && narrow < fit);
    for (width, wrap) in [(narrow, true), (fit.ceil(), false)] {
        cx.simulate_window_resize(handle.into(), size(paint::HANDLE + width, px(300.)));
        cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx))
            .unwrap();
        handle
            .update(cx, |s, window, cx| {
                for (i, (id, x)) in ids.into_iter().zip([regular, bold]).enumerate() {
                    let line = &s.layout[i];
                    assert_eq!(line.bounds.size.width, width);
                    let wrapped = wrap && i == 1;
                    let origin = line.bounds.origin
                        + if wrapped {
                            point(px(0.), LINE_HEIGHT)
                        } else {
                            point(x, px(0.))
                        };
                    let bounds = Bounds::new(origin, size(TASK_WIDTH, LINE_HEIGHT));
                    assert_eq!(task_bounds(line), [(id, bounds)], "width={width:?}");
                    assert_eq!(line.shaped.wrap_boundaries.len(), usize::from(wrapped));
                    let pos = line.start + at;
                    assert_eq!(rectangles(&s.layout, pos..pos + 1), [bounds]);
                    for (index, edge) in [(pos, bounds.left()), (pos + 1, bounds.right())] {
                        let caret = rectangles(&s.layout, index..index)[0];
                        assert_eq!(caret.origin, point(edge, bounds.top()));
                        assert_eq!(s.index_at(caret.center()), Some(index));
                    }
                    assert_eq!(s.task_at(bounds.center()), Some(id));
                    assert_eq!(s.task_at(point(bounds.right(), bounds.center().y)), None);
                    if wrapped {
                        assert_eq!(
                            s.task_at(line.bounds.origin + point(x, LINE_HEIGHT / 2.)),
                            None
                        );
                        s.select(pos + 1..pos + 1, false, window, cx);
                        s.move_edge(false, false, window, cx);
                        assert_eq!(s.head(), pos);
                        s.move_vertical(false, false, window, cx);
                        assert_eq!(s.head(), second);
                        s.move_vertical(true, true, window, cx);
                        assert_eq!(s.input.selected, second..pos);
                    }
                }
                harness.no_push(&s.live);
            })
            .unwrap();
    }
}

#[gpui_kit::test]
fn reader_scroll_follows_the_same_caret_after_a_style_only_update(_: &mut TestAppContext) {
    let cx = &mut apple_text();
    let text = "iiiiiiiiii ".repeat(200);
    let end = text.len();
    let (mut harness, live) = Harness::open(&text, BlockAccess::ReadOnly, false);
    let (handle, host) = host_window(cx, &harness, live, false);
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    cx.simulate_window_resize(handle.into(), size(px(520.), px(600.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.focus(&host.focus_handle(cx), cx);
        surface.update(cx, |s, cx| s.select(end..end, false, window, cx));
        for _ in 0..3 {
            window.render_frame(cx);
        }
        let (rows, offset) = surface.update(cx, |s, cx| {
            let before = (
                s.layout[0].shaped.wrap_boundaries.len(),
                s.scroll.offset().y,
            );
            let update = harness
                .peer
                .set_bold("p", 0..end as u64, true)
                .unwrap()
                .unwrap();
            harness.apply_remote(&s.live, update);
            s.poll_live(window, cx);
            before
        });
        for _ in 0..3 {
            window.render_frame(cx);
        }
        let s = surface.read(cx);
        assert!(s.layout[0].shaped.wrap_boundaries.len() > rows);
        assert!(s.scroll.offset().y < offset);
        assert_eq!(s.copy_text(), text);
        assert_eq!(s.input.selected, end..end);
        let caret = rectangles(&s.layout, end..end)[0];
        assert!(caret.bottom() <= s.scroll.bounds().bottom() + px(1.));
        assert!(caret.top() >= s.scroll.bounds().top());
        harness.no_push(&s.live);
    })
    .unwrap();
}

#[gpui_kit::test]
fn adjacent_tasks_fit_exactly_and_literal_object_stays_text(_: &mut TestAppContext) {
    let cx = &mut apple_text();
    let ids = [Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7()];
    let (_harness, live) = Harness::open_seeded(BlockAccess::ReadOnly, false, |peer| {
        peer.insert("p", 0, "🙂\n\n\u{fffc}\n\u{fffc}x")?;
        for (i, id) in ids.into_iter().enumerate() {
            peer.insert_task("p", 4 + i as u64, id)?;
        }
        peer.set_bold("p", 4..6, true)?;
        Ok(())
    });
    let handle = cx.open_window(
        size(paint::HANDLE + TASK_WIDTH * 2., px(400.)),
        |window, cx| BlockSurface::new(live, false, window, cx),
    );
    cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    handle
        .update(cx, |s, _, _| {
            let line = &s.layout[2];
            assert_eq!(line.start, 4);
            assert_eq!(
                line.shaped.text.as_str(),
                "\u{fffc}\u{fffc}\u{fffc}\u{fffc}"
            );
            assert_eq!(line.shaped.unwrapped_layout.width, TASK_WIDTH * 3.);
            assert_eq!(line.shaped.wrap_boundaries.len(), 1);
            let bounds = task_bounds(line);
            assert_eq!(bounds.len(), 3);
            for (i, (id, bounds)) in bounds.into_iter().enumerate() {
                assert_eq!(id, ids[i]);
                assert_eq!(
                    bounds.origin,
                    line.bounds.origin + point(TASK_WIDTH * (i % 2), LINE_HEIGHT * (i / 2))
                );
                assert_eq!(s.task_at(bounds.center()), Some(id));
                assert_eq!(rectangles(&s.layout, 4 + i..5 + i), [bounds]);
            }
            let literal = &s.layout[3];
            assert_eq!(literal.shaped.text.as_str(), "\u{fffc}x");
            assert!(task_bounds(literal).is_empty());
            assert_eq!(s.task_at(literal.bounds.center()), None);
        })
        .unwrap();
}

#[gpui_kit::test]
fn word_break_keeps_a_task_with_its_suffix_and_fallback_respects_clusters(_: &mut TestAppContext) {
    let cx = &mut apple_text();
    let id = Uuid::now_v7();
    let prefix = "Первая ";
    let suffix = "abc";
    let clusters = ["👩‍💻", "e\u{301}", "🙂", "o", "f", "f", "i", "c", "e"];
    let tail = clusters.concat().repeat(5);
    let before = prefix.encode_utf16().count();
    let next = before + 1 + suffix.len() + 1;
    let (_harness, live) = Harness::open_seeded(BlockAccess::ReadOnly, false, |peer| {
        peer.insert("p", 0, &format!("{prefix}{suffix}\n{tail}\n\u{fffc}{tail}"))?;
        peer.insert_task("p", before as u64, id)?;
        peer.insert_task("p", next as u64, Uuid::now_v7())?;
        peer.set_bold("p", 0..next as u64, true)?;
        Ok(())
    });
    let handle = cx.open_window(size(px(800.), px(900.)), |window, cx| {
        BlockSurface::new(live, false, window, cx)
    });
    cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    let width = handle
        .update(cx, |s, _, _| {
            let line = &s.layout[0];
            let task = task_bounds(line)[0].1;
            let width = (task.right() - line.bounds.left()).ceil();
            let full = line.shaped.unwrapped_layout.width;
            assert!(width < full && full - (task.left() - line.bounds.left()) < width);
            width
        })
        .unwrap();
    cx.simulate_window_resize(handle.into(), size(paint::HANDLE + width, px(900.)));
    cx.update_window(handle.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    handle
        .update(cx, |s, _, _| {
            let first = &s.layout[0];
            let marker = task_bounds(first)[0].1;
            assert_eq!(
                marker.origin,
                first.bounds.origin + point(px(0.), LINE_HEIGHT)
            );
            assert_eq!(first.shaped.wrap_boundaries.len(), 1);
            assert_eq!(
                rectangles(&s.layout, before + 1..before + 2)[0].left(),
                marker.right()
            );
            let line = &s.layout[1];
            let literal = &s.layout[2];
            assert_eq!(line.shaped.text, literal.shaped.text);
            assert!(task_bounds(literal).is_empty());
            assert_eq!(
                line.shaped.unwrapped_layout.width - literal.shaped.unwrapped_layout.width,
                TASK_WIDTH
            );
            assert!(line.shaped.wrap_boundaries.len() > 2);
            let mut left = px(0.);
            let mut byte = "\u{fffc}".len();
            let mut starts = Vec::new();
            for cluster in clusters.iter().cycle().take(clusters.len() * 5) {
                starts.push(byte);
                byte += cluster.len();
            }
            for boundary in &line.shaped.wrap_boundaries {
                let glyph = &line.shaped.runs()[boundary.run_ix].glyphs[boundary.glyph_ix];
                assert!(starts.contains(&glyph.index));
                assert!(glyph.position.x > left && glyph.position.x - left <= width);
                left = glyph.position.x;
            }
            assert!(line.shaped.unwrapped_layout.width - left <= width);
        })
        .unwrap();
}

#[gpui_kit::test]
fn preedit_and_refusal_drop_stale_ranges_until_cancel_commit_or_reset(_: &mut TestAppContext) {
    let cx = &mut apple_text();
    let (mut harness, live) = Harness::open_seeded(BlockAccess::ReadWrite, false, |peer| {
        peer.insert("p", 0, "я🙂")?;
        let next = peer.split("p", 3)?.0;
        peer.insert(&next, 0, "abc")?;
        peer.set_bold("p", 0..1, true)?;
        peer.set_bold(&next, 1..2, true)?;
        Ok(())
    });
    let (handle, host) = host_window(cx, &harness, live, true);
    let surface = cx.read(|cx| host.read(cx).surface.clone());
    cx.update_window(handle.into(), |_, window, cx| {
        window.focus(&host.focus_handle(cx), cx);
        window.render_frame(cx);
        let normal = font(window, FontWeight::NORMAL);
        let bold = font(window, FontWeight::BOLD);
        for commit in [false, true] {
            surface.update(cx, |s, cx| {
                assert_eq!(at(&s.layout[1], 1), bold);
                s.select(4..4, false, window, cx);
                s.replace_and_mark_text_in_range(None, "Ж🙂", None, window, cx);
            });
            window.render_frame(cx);
            surface.update(cx, |s, cx| {
                assert_eq!(s.input.marked(), Some(4..7));
                assert_eq!(at(&s.layout[0], 0), bold);
                assert_eq!(at(&s.layout[1], "Ж🙂".len()), normal);
                assert_eq!(at(&s.layout[1], "Ж🙂a".len()), normal);
                harness.no_push(&s.live);
                if commit {
                    s.unmark_text(window, cx);
                    harness.flush(&s.live, &mut s.input);
                } else {
                    s.replace_and_mark_text_in_range(None, "", None, window, cx);
                }
            });
            window.render_frame(cx);
        }
        surface.update(cx, |s, cx| {
            assert_eq!(at(&s.layout[1], "Ж🙂a".len()), bold);
            harness.remote(&s.live, false);
            s.replace_text_in_range(Some(4..4), "z", window, cx);
            assert!(s.input.warning.is_some());
        });
        window.render_frame(cx);
        surface.update(cx, |s, cx| {
            assert_eq!(at(&s.layout[1], "zЖ🙂".len()), normal);
            s.reset_input(window, cx);
        });
        window.render_frame(cx);
        let s = surface.read(cx);
        assert_eq!(s.copy_text(), "чужой я🙂\nЖ🙂abc");
        assert_eq!(at(&s.layout[1], "Ж🙂a".len()), bold);
        harness.no_push(&s.live);
    })
    .unwrap();
}
