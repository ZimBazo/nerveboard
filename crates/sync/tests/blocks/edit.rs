use super::super::assert_replicas;
use super::{Bias, Point, Replica, Selection, point, seed, undo_local};
use y_octo::SessionTxOrigin;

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
        let blocks = &layout.blocks;
        let locate = |(id, offset): Point| {
            (
                blocks.iter().position(|parts| parts[0] == id).unwrap(),
                offset,
            )
        };
        let mut ends = [locate(anchor), locate(head)];
        ends.sort();
        let [(first, start), (last, end)] = ends;

        let selected = &blocks[first..=last];
        let cuts = layout.selected_ranges(selected, start, end);
        let block = blocks[first][0].clone();
        let (target, at) = layout.position(&block, start, Bias::Before);
        let joins: Vec<_> = selected
            .windows(2)
            .map(|pair| layout.join(&pair[0], &pair[1][0]))
            .collect();
        self.cached = None;
        self.doc.begin_tx(SessionTxOrigin::Tracked).unwrap();
        // Insert against the original boundary before deleting its neighbors.
        if !text.is_empty() {
            self.doc.text_insert_root(&target, at, text).unwrap();
        }
        for (source, mut offset, len) in cuts {
            if source == target && offset >= at {
                offset += inserted;
            }
            self.doc.text_remove_root(&source, offset, len).unwrap();
        }
        for join in joins {
            self.append(self.joins.clone(), &join);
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

impl super::super::Layout {
    fn selected_ranges(
        &self,
        selected: &[Vec<String>],
        start: u64,
        end: u64,
    ) -> Vec<(String, u64, u64)> {
        let mut cuts = Vec::new();
        for (i, parts) in selected.iter().enumerate() {
            let mut base = 0;
            for id in parts {
                let part = &self.parts[id];
                let len = part.len();
                let from = if i == 0 {
                    start.saturating_sub(base)
                } else {
                    0
                };
                let to = if i + 1 == selected.len() {
                    end.saturating_sub(base).min(len)
                } else {
                    len
                };
                if from < to {
                    cuts.push((part.source.clone(), part.start + from, to - from));
                }
                base += len;
            }
        }

        // Two moved fragments can share a source in reverse display order.
        cuts.sort_by_key(|(_, offset, _)| std::cmp::Reverse(*offset));
        cuts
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
