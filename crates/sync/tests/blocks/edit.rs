use super::super::assert_replicas;
use super::{Bias, Point, Replica, Selection, point, seed, undo_local};
use y_octo::SessionTxOrigin;

#[path = "limits.rs"]
mod limits;

impl Replica {
    // Empty replacement deletes the selection. Preserve source fragments so
    // concurrent insertions into a fully selected paragraph stay visible.
    fn replace_selection(&mut self, selection: Selection, text: &str) -> Option<Vec<u8>> {
        let (anchor, head) = self.resolve_selection(&selection)?;
        let inserted = text.encode_utf16().count() as u64;
        if anchor == head {
            if text.is_empty() {
                return None;
            }
            let (block, at) = anchor;
            let update = self.insert(&block, at, text);
            self.finish_edit(selection, &block, at + inserted);
            return Some(update);
        }
        let layout = self.layout();
        let edit = layout.replacement(anchor, head).unwrap();
        let (target, at) = edit.target;
        let (block, start) = edit.start;
        self.cached = None;
        self.doc.begin_tx(SessionTxOrigin::Tracked).unwrap();
        // Insert against the original boundary before deleting its neighbors.
        if !text.is_empty() {
            self.doc.text_insert_root(&target, at, text).unwrap();
        }
        for (source, mut offset, len) in edit.cuts {
            if source == target && offset >= at {
                offset += inserted;
            }
            self.doc.text_remove_root(&source, offset, len).unwrap();
        }
        for join in edit.joins {
            self.append(self.joins.clone(), join);
        }
        let update = self.doc.commit_tx().unwrap()?.update;
        self.finish_edit(selection, &block, start + inserted);
        Some(update)
    }

    fn finish_edit(&mut self, selection: Selection, block: &str, offset: u64) {
        let caret = self.anchor(block, offset, Bias::Before);
        let after = Selection {
            anchor: caret.clone(),
            head: caret,
        };
        self.doc
            .set_undo_selection_meta((selection, after.clone()))
            .unwrap();
        self.selection = Some(after);
    }

    fn assert_selection(&mut self, anchor: Point, head: Point) {
        let selection = self.selection.clone().unwrap();
        assert_eq!(self.resolve_selection(&selection), Some((anchor, head)));
    }

    fn assert_cursor(&mut self, id: &str, offset: u64) {
        self.assert_selection(point(id, offset), point(id, offset));
    }
}

#[test]
fn replace_backwards_inside_one_block() {
    for replacement in ["", "Я🚲"] {
        let base = seed(&["abcd"]);
        let mut a = Replica::open(2, &base);
        let mut b = Replica::open(3, &base);
        let range = Selection {
            anchor: a.anchor("abcd", 3, Bias::Before),
            head: a.anchor("abcd", 1, Bias::After),
        };
        let typed = b.insert("abcd", 2, "!");
        let edit = a.replace_selection(range, replacement).unwrap();
        let offset = 1 + replacement.encode_utf16().count() as u64;
        a.assert_cursor("abcd", offset);
        a.apply(&typed);
        b.apply(&edit);
        for peer in [&mut a, &mut b] {
            peer.assert_blocks(&[("abcd", &format!("a{replacement}!d"))]);
        }
        a.assert_cursor("abcd", offset);
        undo_local(&mut a, &mut b);
        a.assert_blocks(&[("abcd", "ab!cd")]);
        a.assert_selection(point("abcd", 4), point("abcd", 1));
        b.apply(&a.redo().unwrap());
        a.assert_cursor("abcd", offset);
    }
}

#[test]
fn edit_three_blocks_keeps_concurrent_input_in_every_source() {
    for replacement in ["", "🚲"] {
        let base = seed(&["abc", "def", "ghi", "z"]);
        let mut a = Replica::open(2, &base);
        let mut b = Replica::open(3, &base);
        let range = Selection {
            anchor: a.anchor("abc", 1, Bias::After),
            head: a.anchor("ghi", 2, Bias::Before),
        };
        let edit = a.replace_selection(range, replacement).unwrap();
        a.apply(&b.insert("abc", 2, "1"));
        a.apply(&b.insert("def", 1, "2"));
        a.apply(&b.insert("ghi", 1, "3"));
        b.apply(&edit);
        b.apply(&edit);
        let merged = format!("a{replacement}123i");
        let caret = 1 + replacement.encode_utf16().count() as u64;
        for _ in 0..2 {
            assert_replicas(&mut a, &mut b, &[("abc", &merged), ("z", "z")]);
            a.assert_cursor("abc", caret);
            undo_local(&mut a, &mut b);
            assert_replicas(
                &mut a,
                &mut b,
                &[
                    ("abc", "ab1c"),
                    ("def", "d2ef"),
                    ("ghi", "g3hi"),
                    ("z", "z"),
                ],
            );
            a.assert_selection(point("abc", 1), point("ghi", 3));
            b.apply(&a.redo().unwrap());
        }
        a.assert_cursor("abc", caret);
        undo_local(&mut b, &mut a);
        a.assert_blocks(&[("abc", &format!("a{replacement}12i")), ("z", "z")]);
        a.apply(&b.redo().unwrap());
        a.assert_blocks(&[("abc", &merged), ("z", "z")]);
        a.assert_cursor("abc", caret);
    }
}

#[test]
fn replace_across_reordered_parts_of_one_source() {
    let mut a = Replica::open(2, &seed(&["abcdef"]));
    a.split("abcdef", 3, "right");
    a.move_before("right", Some("abcdef"));
    let mut b = Replica::open(3, &a.snapshot());
    let range = Selection {
        anchor: a.anchor("abcdef", 2, Bias::Before),
        head: a.anchor("right", 1, Bias::After),
    };
    let edit = a.replace_selection(range, "!").unwrap();
    a.apply(&b.insert("abcdef", 1, "Я"));
    b.apply(&edit);
    assert_replicas(&mut a, &mut b, &[("right", "d!Яc")]);
    a.assert_cursor("right", 2);
    undo_local(&mut a, &mut b);
    a.assert_selection(point("abcdef", 3), point("right", 1));
    a.assert_blocks(&[("right", "def"), ("abcdef", "aЯbc")]);
    b.apply(&a.redo().unwrap());
    assert_replicas(&mut a, &mut b, &[("right", "d!Яc")]);
    a.assert_cursor("right", 2);
}

#[test]
fn delete_only_a_block_boundary_and_then_all_text() {
    let mut a = Replica::open(2, &seed(&["ab", "cd"]));
    let boundary = Selection {
        anchor: a.anchor("ab", 2, Bias::After),
        head: a.anchor("cd", 0, Bias::Before),
    };
    a.replace_selection(boundary, "").unwrap();
    a.assert_blocks(&[("ab", "abcd")]);
    a.assert_cursor("ab", 2);
    let all = Selection {
        anchor: a.anchor("ab", 0, Bias::After),
        head: a.anchor("ab", 4, Bias::Before),
    };
    a.replace_selection(all, "").unwrap();
    a.assert_blocks(&[("ab", "")]);
    a.assert_cursor("ab", 0);
    let empty = a.selection.clone().unwrap();
    assert!(a.replace_selection(empty, "").is_none());
    a.undo().unwrap();
    a.assert_blocks(&[("ab", "abcd")]);
    a.assert_selection(point("ab", 0), point("ab", 4));
    a.undo().unwrap();
    a.assert_selection(point("ab", 2), point("cd", 0));
    a.redo().unwrap();
    a.assert_cursor("ab", 2);
    a.redo().unwrap();
    a.assert_blocks(&[("ab", "")]);
    a.assert_cursor("ab", 0);
}

#[test]
fn caret_stays_after_replacement_when_peers_type_at_both_edges() {
    for (author, writer) in [(2, 3), (3, 2)] {
        let base = seed(&["abcd"]);
        let mut a = Replica::open(author, &base);
        let mut b = Replica::open(writer, &base);
        let range = Selection {
            anchor: a.anchor("abcd", 1, Bias::After),
            head: a.anchor("abcd", 3, Bias::Before),
        };
        let edit = a.replace_selection(range, "Я").unwrap();
        a.apply(&b.insert("abcd", 3, ">"));
        a.apply(&b.insert("abcd", 1, "<"));
        b.apply(&edit);
        let text = a.text("abcd");
        assert!(matches!(text.as_str(), "a<Я>d" | "aЯ<>d"), "{text}");
        let caret = text.split_once('Я').unwrap().0.encode_utf16().count() as u64 + 1;
        a.assert_cursor("abcd", caret);
        assert_eq!(b.text("abcd"), text);
        undo_local(&mut a, &mut b);
        a.assert_blocks(&[("abcd", "a<bc>d")]);
        a.assert_selection(point("abcd", 2), point("abcd", 4));
        b.apply(&a.redo().unwrap());
        a.assert_blocks(&[("abcd", &text)]);
        a.assert_cursor("abcd", caret);
    }
}

#[test]
fn edit_inside_joined_block_with_utf16_offsets() {
    let mut a = Replica::open(2, &seed(&["🚲а", "бв", "гд"]));
    a.join_previous("бв");
    a.join_previous("гд");
    let mut b = Replica::open(3, &a.snapshot());
    let range = Selection {
        anchor: a.anchor("🚲а", 2, Bias::After),
        head: a.anchor("🚲а", 6, Bias::Before),
    };
    let edit = a.replace_selection(range, "Я").unwrap();
    a.apply(&b.insert("🚲а", 4, "!"));
    b.apply(&edit);
    assert_replicas(&mut a, &mut b, &[("🚲а", "🚲Я!д")]);
    a.assert_cursor("🚲а", 3);
    undo_local(&mut a, &mut b);
    assert_replicas(&mut a, &mut b, &[("🚲а", "🚲аб!вгд")]);
    a.assert_selection(point("🚲а", 2), point("🚲а", 7));
    b.apply(&a.redo().unwrap());
    assert_replicas(&mut a, &mut b, &[("🚲а", "🚲Я!д")]);
    a.assert_cursor("🚲а", 3);
}

#[test]
fn typing_at_a_caret_reuses_the_layout_and_preserves_history() {
    let mut a = Replica::open(2, &seed(&["ab", "cd"]));
    let caret = a.anchor("ab", 1, Bias::Before);
    let range = Selection {
        anchor: caret.clone(),
        head: caret,
    };
    a.replace_selection(range, "🚲").unwrap();
    a.assert_cached_layout();
    a.assert_cursor("ab", 3);
    a.undo().unwrap();
    a.assert_cursor("ab", 1);
    a.redo().unwrap();
    a.assert_cursor("ab", 3);
    a.assert_blocks(&[("ab", "a🚲b"), ("cd", "cd")]);
}

#[test]
fn task_link_is_one_unit_and_survives_personal_undo() -> Result<(), nerveboard_sync::Error> {
    let mut a = Replica::new_note(2);
    let mut b = Replica::new_note(3);
    b.try_apply(&a.insert("p", 0, "🚲б"))?;
    let task = uuid::Uuid::now_v7();
    b.try_apply(&a.insert_task("p", 2, task))?;
    let range = Selection {
        anchor: a.anchor("p", 2, Bias::After),
        head: a.anchor("p", 3, Bias::Before),
    };
    let edit = a.replace_selection(range, "").unwrap();
    let typed = b.insert("p", 0, "а");
    b.assert_cached_layout();
    a.try_apply(&typed)?;
    b.try_apply(&edit)?;
    assert_replicas(&mut a, &mut b, &[("p", "а🚲б")]);
    b.try_apply(&a.undo().unwrap())?;
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("p", "а🚲\u{fffc}б")]);
        assert_eq!(peer.layout().parts["p"].tasks, [(3, task)]);
        let mut copy = Replica::try_open(5, &peer.snapshot())?;
        assert_eq!(copy.layout().parts["p"].tasks, [(3, task)]);
    }
    b.try_apply(&a.redo().unwrap())?;
    assert_replicas(&mut a, &mut b, &[("p", "а🚲б")]);
    Ok(())
}

#[test]
fn undo_removing_bold_text() -> Result<(), nerveboard_sync::Error> {
    use super::super::{Kind, content::check};
    let mut a = Replica::new_note(2);
    let mut b = Replica::new_note(3);
    b.try_apply(&a.insert("p", 0, "abc"))?;
    b.try_apply(&a.set_bold("p", 1..2, true).unwrap())?;
    let range = Selection {
        anchor: a.anchor("p", 1, Bias::After),
        head: a.anchor("p", 2, Bias::Before),
    };
    b.try_apply(&a.replace_selection(range, "").unwrap())?;
    check(&mut a, &mut b, &[("p", Kind::Paragraph, "ac", &[], &[])]);
    b.try_apply(&a.undo().unwrap())?;
    check(
        &mut a,
        &mut b,
        &[("p", Kind::Paragraph, "abc", &[], &[(1, 2)])],
    );
    b.try_apply(&a.redo().unwrap())?;
    a.try_apply(&b.insert("p", 1, "я"))?;
    check(
        &mut a,
        &mut b,
        &[("p", Kind::Paragraph, "aяc", &[], &[(1, 2)])],
    );
    Ok(())
}

#[test]
fn typing_at_a_deleted_format_anchor_matches_a_fresh_snapshot() -> Result<(), nerveboard_sync::Error>
{
    let mut a = Replica::new_note(2);
    a.insert("p", 0, "abcd");
    a.set_bold("p", 2..3, true).unwrap();
    let mut b = Replica::try_open(3, &a.snapshot())?;
    let range = Selection {
        anchor: a.anchor("p", 1, Bias::After),
        head: a.anchor("p", 2, Bias::Before),
    };
    b.try_apply(&a.replace_selection(range, "").unwrap())?;
    assert_eq!(a.content("p"), b.content("p"));
    let left = a.insert("p", 1, "я");
    let right = b.insert("p", 1, "🚲");
    a.try_apply(&right)?;
    b.try_apply(&left)?;
    let expected = Replica::try_open(4, &a.snapshot())?.content("p");
    assert_eq!(a.content("p"), expected);
    assert_eq!(b.content("p"), expected);
    Ok(())
}
