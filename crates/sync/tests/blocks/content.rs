use super::{Any, Bias, Replica, TypeIdentity, TypeTarget, YTypeKind};
use std::ops::Range;
use uuid::Uuid;
use y_octo::{Id, RelativePosition, StateVector, TypePath};

use super::{Block, layout};
pub(super) use nerveboard_sync::blocks::format::{BOLD, KIND, Kind, is_style};

// A clear and a bold span can meet at the same offset. Neither neighbor
// alone tells us which command owns the insertion point.
pub(super) struct Bold {
    text: Vec<bool>,
    gaps: Vec<Option<bool>>,
    anchors: usize,
}

impl Replica {
    fn styles(&self, name: String) -> Vec<Any> {
        let Some(root) = self.doc.resolve_path(&TypePath::root(name)) else {
            return Vec::new();
        };
        self.values(&root.into())
    }

    pub(super) fn style_target(&mut self, name: &str) -> TypeTarget {
        self.doc.ensure_root(name, YTypeKind::Array).unwrap().into()
    }

    pub(super) fn kind(&self, block: &str) -> Kind {
        match self.styles(format!("{KIND}{block}")).last() {
            Some(Any::String(name)) => Kind::decode(name).unwrap(),
            _ => Kind::Paragraph,
        }
    }

    pub(super) fn set_kind(&mut self, block: &str, kind: Kind) -> Option<Vec<u8>> {
        let target = self.style_target(&format!("{KIND}{block}"));
        self.append(target, kind.encode())
    }

    pub(super) fn insert_task(&mut self, block: &str, at: u64, task: Uuid) -> Vec<u8> {
        let (source, offset) = self.layout().position(block, at, Bias::Before);
        let value = super::format::encode_task(task);
        self.cached = None;
        self.doc
            .text_insert_embed(&TypeIdentity::Root(source).into(), offset, value)
            .unwrap()
            .unwrap()
            .update
    }

    pub(super) fn set_bold(
        &mut self,
        block: &str,
        range: Range<u64>,
        enabled: bool,
    ) -> Option<Vec<u8>> {
        let spans = self.layout().bold_ranges(block, range).unwrap();
        if spans.is_empty() {
            return None;
        }
        self.doc.begin_tx(super::SessionTxOrigin::Tracked).unwrap();
        for (source, at, len) in spans {
            self.bold_cache.remove(&source);
            let bold = self.style_target(&format!("{BOLD}{source}"));
            let target = TypeIdentity::Root(source).into();
            let span = super::format::encode_bold(at..at + len, enabled, |i, assoc| {
                self.doc.create_relative_position(&target, i, assoc)
            })
            .unwrap();
            self.append(bold, span);
        }
        self.doc.commit_tx().unwrap().map(|commit| commit.update)
    }

    fn source_bold(&mut self, source: &str) -> &[bool] {
        if !self.bold_cache.contains_key(source) {
            let len = self.doc.read_text_len_root(source).unwrap() as usize;
            let mut text = vec![false; len];
            let mut gaps = vec![Some(false); len + 1];
            let target = TypeIdentity::Root(source.to_owned()).into();
            let positions = layout::apply_bold(
                self.styles(format!("{BOLD}{source}")),
                |anchor| {
                    self.doc
                        .resolve_relative_position(anchor, false)
                        .map(|pos| pos.index)
                },
                |range, enabled| {
                    gaps[range.start..=range.end].fill(Some(enabled));
                    text[range].fill(enabled);
                },
            )
            .unwrap();
            // A deleted anchor can lie on either side of a concurrent insertion.
            // Only that gap needs a fresh resolution when someone types there.
            let anchors = positions.len();
            for (anchor, index) in positions {
                let visible = self
                    .doc
                    .create_relative_position(&target, index as u64, anchor.assoc)
                    .unwrap();
                if visible.item != anchor.item {
                    gaps[index] = None;
                }
            }
            self.bold_cache.insert(
                source.to_owned(),
                Bold {
                    text,
                    gaps,
                    anchors,
                },
            );
        }
        &self.bold_cache[source].text
    }

    pub(super) fn insert_bold(&mut self, source: &str, at: usize, len: usize) {
        let Some(cache) = self.bold_cache.get_mut(source) else {
            return;
        };
        let Some(enabled) = cache.gaps[at] else {
            self.bold_cache.remove(source);
            return;
        };
        cache.text.splice(at..at, std::iter::repeat_n(enabled, len));
        cache
            .gaps
            .splice(at..at, std::iter::repeat_n(Some(enabled), len));
    }

    // A text diff cannot locate a new letter among identical neighbors.
    // Check that every new clock is part of one contiguous insertion.
    fn remote_insertion(
        &self,
        source: &str,
        before: &StateVector,
        cache: &Bold,
    ) -> Option<(usize, usize)> {
        let len = self.doc.read_text_len_root(source).ok()? as usize;
        let added = len.checked_sub(cache.text.len())?;
        // For large pastes resolving the original anchors is cheaper.
        if added == 0 || added > cache.anchors {
            return None;
        }
        let after = self.state();
        let mut changed = after
            .iter()
            .filter(|(client, end)| **end > before.get(client));
        let (&client, &end) = changed.next()?;
        let clock = before.get(&client);
        if changed.next().is_some() || end - clock != added as u64 {
            return None;
        }
        let target = TypeIdentity::Root(source.to_owned());
        let position = |clock| {
            let anchor = RelativePosition {
                item: Some(Id { client, clock }),
                assoc: 0,
                tname: None,
                r#type: None,
            };
            let pos = self.doc.resolve_relative_position(&anchor, false)?;
            (pos.r#type == target).then_some(pos.index as usize)
        };
        let at = position(clock)?;
        for i in 1..added {
            if position(clock + i as u64)? != at + i {
                return None;
            }
        }
        Some((at, added))
    }

    pub(super) fn update_remote_bold(&mut self, source: &str, before: &StateVector) {
        let Some(cache) = self.bold_cache.get(source) else {
            return;
        };
        if let Some((at, added)) = self.remote_insertion(source, before, cache) {
            self.insert_bold(source, at, added);
        } else {
            self.bold_cache.remove(source);
        }
    }

    pub(super) fn content(&mut self, block: &str) -> Block {
        let kind = self.kind(block);
        let layout = self.layout();
        let sources: Vec<_> = layout
            .block(block)
            .iter()
            .map(|id| layout.parts[id].source.clone())
            .collect();
        for source in sources {
            self.source_bold(&source);
        }
        let layout = self.cached.as_ref().unwrap();
        layout
            .render(layout.block(block), kind, None, |source| {
                Ok(&self.bold_cache[source].text)
            })
            .unwrap()
    }
}

type Expected<'a> = (&'a str, Kind, &'a str, &'a [(u64, Uuid)], &'a [(u64, u64)]);

pub(super) fn check(a: &mut Replica, b: &mut Replica, expected: &[Expected<'_>]) {
    for peer in [a, b] {
        let mut restored = Replica::try_open(8, &peer.snapshot()).unwrap();
        assert_eq!(peer.ids(), expected.iter().map(|e| e.0).collect::<Vec<_>>());
        assert!(peer.layout() == restored.layout());
        let note = nerveboard_sync::blocks::Note::from_snapshot(&peer.snapshot()).unwrap();
        assert_eq!(note.block_ids().unwrap(), peer.ids());
        for &(id, kind, text, tasks, bold) in expected {
            let actual = peer.content(id);
            assert_eq!(actual, restored.content(id));
            assert_eq!(actual, note.block(id).unwrap().unwrap());
            assert_eq!(actual.kind, kind);
            assert_eq!(actual.text, text);
            assert_eq!(actual.tasks, tasks);
            assert!(
                actual
                    .bold
                    .iter()
                    .map(|r| (r.start, r.end))
                    .eq(bold.iter().copied()),
                "{actual:?}"
            );
        }
    }
}

#[test]
fn heading_and_task_at_a_concurrent_split() -> Result<(), nerveboard_sync::Error> {
    use Kind::*;
    let mut a = Replica::new_note(2);
    let mut b = Replica::new_note(3);
    b.try_apply(&a.insert("p", 0, "а🚲бв"))?;
    b.try_apply(&a.set_kind("p", Heading).unwrap())?;
    b.try_apply(&a.set_bold("p", 1..4, true).unwrap())?;
    let task = Uuid::now_v7();
    let (right, split) = a.split_block("p", 3);
    let link = b.insert_task("p", 3, task);
    a.try_apply(&link)?;
    b.try_apply(&split)?;
    a.try_apply(&link)?;
    let separated = [
        ("p", Heading, "а🚲", &[][..], &[(1, 3)][..]),
        (
            right.as_str(),
            Paragraph,
            "\u{fffc}бв",
            &[(0, task)][..],
            &[(0, 2)][..],
        ),
    ];
    check(&mut a, &mut b, &separated);
    b.try_apply(&a.join_previous(&right))?;
    check(
        &mut a,
        &mut b,
        &[("p", Heading, "а🚲\u{fffc}бв", &[(3, task)], &[(1, 5)])],
    );
    b.try_apply(&a.undo().unwrap())?;
    check(&mut a, &mut b, &separated);
    a.try_apply(&b.undo().unwrap())?;
    check(
        &mut a,
        &mut b,
        &[
            ("p", Heading, "а🚲", &[], &[(1, 3)]),
            (&right, Paragraph, "бв", &[], &[(0, 1)]),
        ],
    );
    a.try_apply(&b.redo().unwrap())?;
    check(&mut a, &mut b, &separated);
    Ok(())
}

#[test]
fn checkbox_split_and_join_preserve_peer_edits() -> Result<(), nerveboard_sync::Error> {
    use Kind::Checkbox;
    let mut a = Replica::new_note(2);
    let mut b = Replica::new_note(3);
    b.try_apply(&a.insert("p", 0, "аб"))?;
    b.try_apply(&a.set_kind("p", Checkbox(true)).unwrap())?;
    let (right, split) = a.split_block("p", 1);
    b.try_apply(&split)?;
    check(
        &mut a,
        &mut b,
        &[
            ("p", Checkbox(true), "а", &[], &[]),
            (&right, Checkbox(false), "б", &[], &[]),
        ],
    );
    b.try_apply(&a.undo().unwrap())?;
    check(&mut a, &mut b, &[("p", Checkbox(true), "аб", &[], &[])]);
    b.try_apply(&a.redo().unwrap())?;
    let join = a.join_previous(&right);
    a.try_apply(&b.set_kind(&right, Checkbox(true)).unwrap())?;
    a.try_apply(&b.insert(&right, 1, "!"))?;
    b.try_apply(&join)?;
    check(&mut a, &mut b, &[("p", Checkbox(true), "аб!", &[], &[])]);
    b.try_apply(&a.undo().unwrap())?;
    check(
        &mut a,
        &mut b,
        &[
            ("p", Checkbox(true), "а", &[], &[]),
            (&right, Checkbox(true), "б!", &[], &[]),
        ],
    );
    a.try_apply(&b.undo().unwrap())?;
    a.try_apply(&b.undo().unwrap())?;
    check(
        &mut a,
        &mut b,
        &[
            ("p", Checkbox(true), "а", &[], &[]),
            (&right, Checkbox(false), "б", &[], &[]),
        ],
    );
    Ok(())
}

#[test]
fn bold_on_joined_sources_follows_concurrent_input_and_undo() -> Result<(), nerveboard_sync::Error>
{
    use Kind::Paragraph;
    let mut a = Replica::new_note(2);
    let mut b = Replica::new_note(3);
    b.try_apply(&a.insert("p", 0, "абв"))?;
    let id = a.next_id();
    a.create(&id);
    a.insert(&id, 0, "гд");
    b.try_apply(&a.snapshot())?;
    b.try_apply(&a.join_previous(&id))?;
    let bold = a.set_bold("p", 1..4, true).unwrap();
    let typed = b.insert("p", 2, "!");
    a.try_apply(&typed)?;
    b.try_apply(&bold)?;
    check(
        &mut a,
        &mut b,
        &[("p", Paragraph, "аб!вгд", &[], &[(1, 5)])],
    );
    b.try_apply(&a.undo().unwrap())?;
    check(&mut a, &mut b, &[("p", Paragraph, "аб!вгд", &[], &[])]);
    b.try_apply(&a.redo().unwrap())?;
    a.try_apply(&b.undo().unwrap())?;
    check(&mut a, &mut b, &[("p", Paragraph, "абвгд", &[], &[(1, 4)])]);
    Ok(())
}

#[test]
fn concurrent_typing_at_both_bold_edges() -> Result<(), nerveboard_sync::Error> {
    let mut a = Replica::new_note(2);
    let mut b = Replica::new_note(3);
    b.try_apply(&a.insert("p", 0, "abc"))?;
    let bold = a.set_bold("p", 1..2, true).unwrap();
    a.try_apply(&b.insert("p", 2, ">"))?;
    a.try_apply(&b.insert("p", 1, "<"))?;
    b.try_apply(&bold)?;
    check(
        &mut a,
        &mut b,
        &[("p", Kind::Paragraph, "a<b>c", &[], &[(1, 4)])],
    );
    Ok(())
}

#[test]
fn invalid_task_does_not_change_receiver() {
    let mut sender = Replica::new_note(2);
    let mut receiver = Replica::new_note(3);
    let before = receiver.snapshot();
    let invalid = sender.insert_task("p", 0, Uuid::nil());
    assert!(matches!(
        receiver.try_apply(&invalid),
        Err(nerveboard_sync::Error::InvalidNote)
    ));
    assert_eq!(receiver.snapshot(), before);
    assert!(Replica::try_open(4, &sender.snapshot()).is_err());
}

#[test]
fn clear_middle_across_join_and_restore_in_one_step() -> Result<(), nerveboard_sync::Error> {
    use Kind::Paragraph;
    let mut a = Replica::new_note(2);
    let mut b = Replica::new_note(3);
    b.try_apply(&a.insert("p", 0, "а🚲бвг"))?;
    b.try_apply(&a.set_bold("p", 0..6, true).unwrap())?;
    let (right, split) = a.split_block("p", 3);
    b.try_apply(&split)?;
    b.try_apply(&a.join_previous(&right))?;
    let clear = a.set_bold("p", 1..5, false).unwrap();
    let typed = b.insert("p", 4, "!");
    a.try_apply(&typed)?;
    b.try_apply(&clear)?;
    b.try_apply(&clear)?;
    let partial = [("p", Paragraph, "а🚲б!вг", &[][..], &[(0, 1), (6, 7)][..])];
    check(&mut a, &mut b, &partial);
    assert!(a.set_bold("p", 2..2, false).is_none());
    b.try_apply(&a.undo().unwrap())?;
    check(
        &mut a,
        &mut b,
        &[("p", Paragraph, "а🚲б!вг", &[], &[(0, 7)])],
    );
    b.try_apply(&a.redo().unwrap())?;
    check(&mut a, &mut b, &partial);
    a.try_apply(&b.undo().unwrap())?;
    check(
        &mut a,
        &mut b,
        &[("p", Paragraph, "а🚲бвг", &[], &[(0, 1), (5, 6)])],
    );
    Ok(())
}

#[test]
fn concurrent_bold_and_clear_only_overwrite_the_overlap() -> Result<(), nerveboard_sync::Error> {
    use Kind::Paragraph;
    for (first, second) in [(2, 3), (3, 2)] {
        let mut initial = Replica::new_note(1);
        initial.insert("p", 0, "abcdef");
        initial.set_bold("p", 0..3, true).unwrap();
        let base = initial.snapshot();
        let mut a = Replica::try_open(first, &base)?;
        let mut b = Replica::try_open(second, &base)?;
        let clear = a.set_bold("p", 1..4, false).unwrap();
        let add = b.set_bold("p", 2..5, true).unwrap();
        a.try_apply(&add)?;
        b.try_apply(&clear)?;
        let start = if first < second { 2 } else { 4 };
        let expected = &[(0, 1), (start, 5)];
        check(&mut a, &mut b, &[("p", Paragraph, "abcdef", &[], expected)]);
        b.try_apply(&a.undo().unwrap())?;
        check(
            &mut a,
            &mut b,
            &[("p", Paragraph, "abcdef", &[], &[(0, 5)])],
        );
        a.try_apply(&b.undo().unwrap())?;
        check(
            &mut a,
            &mut b,
            &[("p", Paragraph, "abcdef", &[], &[(0, 3)])],
        );
        b.try_apply(&a.redo().unwrap())?;
        check(
            &mut a,
            &mut b,
            &[("p", Paragraph, "abcdef", &[], &[(0, 1)])],
        );
        a.try_apply(&b.redo().unwrap())?;
        check(&mut a, &mut b, &[("p", Paragraph, "abcdef", &[], expected)]);
    }
    Ok(())
}

#[test]
fn undo_one_of_two_concurrent_clears() -> Result<(), nerveboard_sync::Error> {
    let mut a = Replica::new_note(2);
    let mut b = Replica::new_note(3);
    b.try_apply(&a.insert("p", 0, "abcdef"))?;
    b.try_apply(&a.set_bold("p", 0..6, true).unwrap())?;
    let left = a.set_bold("p", 1..4, false).unwrap();
    let right = b.set_bold("p", 3..5, false).unwrap();
    a.try_apply(&right)?;
    b.try_apply(&left)?;
    a.assert_cached_layout();
    b.assert_cached_layout();
    check(
        &mut a,
        &mut b,
        &[("p", Kind::Paragraph, "abcdef", &[], &[(0, 1), (5, 6)])],
    );
    b.try_apply(&a.undo().unwrap())?;
    check(
        &mut a,
        &mut b,
        &[("p", Kind::Paragraph, "abcdef", &[], &[(0, 3), (5, 6)])],
    );
    b.try_apply(&a.redo().unwrap())?;
    a.try_apply(&b.undo().unwrap())?;
    check(
        &mut a,
        &mut b,
        &[("p", Kind::Paragraph, "abcdef", &[], &[(0, 1), (4, 6)])],
    );
    Ok(())
}

#[test]
fn formatting_cache_follows_sources_across_blocks() -> Result<(), nerveboard_sync::Error> {
    let mut a = Replica::new_note(2);
    a.insert("p", 0, "abcd");
    let other = a.next_id();
    a.create(&other);
    a.insert(&other, 0, "xy");
    a.set_bold("p", 1..3, true).unwrap();
    let (right, _) = a.split_block("p", 2);
    let mut b = Replica::try_open(3, &a.snapshot())?;
    let initial = [
        ("p", Kind::Paragraph, "ab", &[][..], &[(1, 2)][..]),
        (
            right.as_str(),
            Kind::Paragraph,
            "cd",
            &[][..],
            &[(0, 1)][..],
        ),
        (other.as_str(), Kind::Paragraph, "xy", &[][..], &[][..]),
    ];
    check(&mut a, &mut b, &initial);
    b.try_apply(&a.set_bold(&right, 0..1, false).unwrap())?;
    for peer in [&mut a, &mut b] {
        assert!(peer.bold_cache.contains_key(&other));
        assert!(!peer.bold_cache.contains_key("p"));
        assert!(peer.content(&right).bold.is_empty());
    }
    a.try_apply(&b.insert("p", 0, "!"))?;
    check(
        &mut a,
        &mut b,
        &[
            ("p", Kind::Paragraph, "!ab", &[], &[(2, 3)]),
            (&right, Kind::Paragraph, "cd", &[], &[]),
            (&other, Kind::Paragraph, "xy", &[], &[]),
        ],
    );
    a.try_apply(&b.undo().unwrap())?;
    b.try_apply(&a.undo().unwrap())?;
    check(&mut a, &mut b, &initial);
    b.try_apply(&a.redo().unwrap())?;
    assert!(a.content(&right).bold.is_empty());
    assert!(b.content(&right).bold.is_empty());
    Ok(())
}

#[test]
fn typing_uses_the_winning_style_at_each_gap() -> Result<(), nerveboard_sync::Error> {
    let mut seed = Replica::new_note(1);
    seed.insert("p", 0, "яяяяяя");
    seed.set_bold("p", 1..5, true).unwrap();
    seed.set_bold("p", 2..4, false).unwrap();
    let base = seed.snapshot();
    for at in 0..=6 {
        let mut a = Replica::try_open(2, &base)?;
        let mut b = Replica::try_open(3, &base)?;
        assert_eq!(a.content("p"), b.content("p"));
        for text in ["я", "🚲"] {
            b.try_apply(&a.insert("p", at, text))?;
            let mut restored = Replica::try_open(4, &b.snapshot())?;
            for peer in [&mut a, &mut b] {
                assert!(peer.bold_cache.contains_key("p"));
                assert_eq!(peer.content("p"), restored.content("p"));
            }
        }
    }
    Ok(())
}

#[test]
fn separate_insertions_in_one_update_do_not_shift_the_wrong_range()
-> Result<(), nerveboard_sync::Error> {
    let mut a = Replica::new_note(2);
    a.insert("p", 0, "аааа");
    a.set_bold("p", 1..3, true).unwrap();
    let mut b = Replica::try_open(3, &a.snapshot())?;
    b.content("p");
    let before = a.doc.encode_state_vector_v1()?;
    a.insert("p", 0, "а");
    a.insert("p", 5, "а");
    b.try_apply(&a.doc.encode_diff_v1(&before)?)?;
    check(
        &mut a,
        &mut b,
        &[("p", Kind::Paragraph, "аааааа", &[], &[(2, 4)])],
    );
    Ok(())
}
