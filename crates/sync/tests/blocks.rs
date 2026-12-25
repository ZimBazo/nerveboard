//! Block layout experiment. Named fixtures use open/apply directly.
//! The candidate wire format is checked by try_open/try_apply in schema.
#[path = "blocks/content.rs"]
mod content;
// Extend the private read model with the prototype's editing operations.
#[path = "../src/blocks/layout.rs"]
mod layout;
#[path = "blocks/layout.rs"]
mod layout_edit;
use content::Kind;
use nerveboard_sync::{
    Error,
    blocks::{Block, format},
};
#[path = "blocks/schema.rs"]
mod schema;
use layout::{Fragment, Layout};

use y_octo::{
    Any, DocOptions, DocSession, SessionReadValue, SessionTxOrigin, SessionValue, StateVector,
    TextDeltaOp, TypeIdentity, TypeTarget, UndoStack, UndoStackId, YTypeKind,
};

#[path = "../src/blocks/selection.rs"]
mod positions;
#[path = "blocks/redo.rs"]
mod redo;
#[path = "blocks/regressions.rs"]
mod regressions;
#[path = "blocks/selection.rs"]
mod selection;
#[path = "blocks/stress.rs"]
mod stress;
use positions::{Bias, Selection};

struct Replica {
    doc: DocSession<(Selection, Selection)>,
    selection: Option<Selection>,
    cached: Option<Layout>,
    verified: Option<schema::Verified>,
    bold_cache: std::collections::HashMap<String, content::Bold>,
    roots: TypeTarget,
    splits: TypeTarget,
    moves: TypeTarget,
    joins: TypeTarget,
    deletions: TypeTarget,
}

impl Replica {
    fn new(client: u64) -> Self {
        let mut doc = DocSession::new(DocOptions::from_identity(client, String::new()), 0);
        let roots = doc.ensure_root("roots", YTypeKind::Array).unwrap().into();
        let splits = doc.ensure_root("splits", YTypeKind::Array).unwrap().into();
        let moves = doc.ensure_root("moves", YTypeKind::Array).unwrap().into();
        let joins = doc.ensure_root("joins", YTypeKind::Array).unwrap().into();
        let deletions = doc
            .ensure_root("deletions", YTypeKind::Array)
            .unwrap()
            .into();
        Self {
            doc,
            selection: None,
            cached: None,
            verified: None,
            bold_cache: Default::default(),
            roots,
            splits,
            moves,
            joins,
            deletions,
        }
    }

    // Client zero gives independent authors the same initial paragraph.
    fn new_note(client: u64) -> Self {
        let mut initial = Self::new(0);
        initial.create("p");
        Self::open(client, &initial.snapshot())
    }

    fn open(client: u64, snapshot: &[u8]) -> Self {
        let mut peer = Self::new(client);
        peer.apply(snapshot);
        peer
    }

    fn apply(&mut self, update: &[u8]) {
        let before = (!self.bold_cache.is_empty()).then(|| self.state());
        let commits = self.doc.apply_update_v1(update).unwrap();
        let Some(mut layout) = self.cached.take() else {
            return;
        };
        for change in commits.into_iter().flat_map(|commit| commit.changed) {
            let TypeIdentity::Root(source) = change.identity else {
                return;
            };
            if let Some(id) = source.strip_prefix(content::BOLD) {
                self.bold_cache.remove(id);
            }
            if content::is_style(&source) {
                continue;
            }
            if !layout.parts.contains_key(&source) {
                return;
            }
            if let Some(state) = &before {
                self.update_remote_bold(&source, state);
            }
            // A split marker may arrive separately from its active break.
            // Reuse the order only if the entire chain of boundaries matches.
            for part in self.fragments(&source) {
                let Some(old) = layout.parts.get_mut(&part.id) else {
                    return;
                };
                if old.end != part.end {
                    return;
                }
                *old = part;
            }
        }
        self.cached = Some(layout);
    }

    fn undo(&mut self) -> Option<Vec<u8>> {
        self.cached = None;
        let commit = self.doc.undo().unwrap()?;
        if let Some((before, after)) = commit.selection_meta {
            self.selection = Some(before.clone());
            self.doc
                .set_stack_selection_meta(UndoStackId(0), UndoStack::Redo, (before, after))
                .unwrap();
        }
        Some(commit.update)
    }

    fn redo(&mut self) -> Option<Vec<u8>> {
        self.cached = None;
        let commit = self.doc.redo().unwrap()?;
        if let Some((before, after)) = commit.selection_meta {
            self.selection = Some(after.clone());
            self.doc.set_undo_selection_meta((before, after)).unwrap();
        }
        Some(commit.update)
    }

    fn snapshot(&self) -> Vec<u8> {
        self.doc.encode_update_v1().unwrap()
    }

    fn text(&mut self, block: &str) -> String {
        let target = self.doc.ensure_root(block, YTypeKind::Text).unwrap();
        self.doc.read_text_string(&target.into()).unwrap()
    }

    fn values(&self, target: &TypeTarget) -> Vec<Any> {
        self.doc
            .read_array(target)
            .unwrap()
            .into_iter()
            .map(|item| {
                let SessionReadValue::Any(value) = item else {
                    panic!("expected a value")
                };
                value
            })
            .collect()
    }

    fn strings(&self, target: &TypeTarget) -> Vec<String> {
        self.values(target)
            .into_iter()
            .map(|v| String::try_from(v).unwrap())
            .collect()
    }

    fn state(&self) -> StateVector {
        StateVector::decode_v1(self.doc.encode_state_vector_v1().unwrap()).unwrap()
    }

    fn next_id(&self) -> String {
        let client = self.doc.client();
        schema::id(client, self.state().get(&client))
    }

    // y-octo treats an outer array as a batch. Keep each record atomic.
    fn record(value: Any) -> SessionValue {
        SessionValue::Any(Any::Array(vec![value]))
    }

    fn append(&mut self, array: TypeTarget, value: impl Into<Any>) -> Option<Vec<u8>> {
        if !matches!(&array, TypeTarget::Identity(TypeIdentity::Root(name)) if content::is_style(name))
        {
            self.cached = None;
        }
        self.doc
            .array_push(&array, vec![Self::record(value.into())])
            .unwrap()
            .map(|c| c.update)
    }

    // A source must outlive the undo history of its first author.
    fn create(&mut self, id: &str) {
        self.doc.begin_tx(SessionTxOrigin::Untracked).unwrap();
        self.append(self.roots.clone(), id);
        self.doc.commit_tx().unwrap();
    }

    fn type_after_deletion(&mut self, text: &str) -> (String, Vec<u8>) {
        assert!(self.layout().blocks.is_empty());
        let id = self.next_id();
        // Only the text belongs to the author's undo stack. Send both
        // transactions together, just like the marker and break in split.
        let before = self.doc.encode_state_vector_v1().unwrap();
        self.create(&id);
        self.insert(&id, 0, text);
        (id, self.doc.encode_diff_v1(&before).unwrap())
    }

    fn layout(&mut self) -> &Layout {
        if self.cached.is_none() {
            self.bold_cache.clear();
            self.cached = Some(self.build_layout());
        }
        self.cached.as_ref().unwrap()
    }

    // The text owns the order of all its boundaries, including nested cuts.
    // Reading the source once also gives the offsets for editing and selection.
    fn fragments(&mut self, source: &str) -> Vec<Fragment> {
        let target = self
            .doc
            .ensure_root(source, YTypeKind::Text)
            .unwrap()
            .into();
        let delta = self.doc.read_text_delta(&target).unwrap();
        Fragment::read(
            source,
            delta.into_iter().map(|op| {
                let TextDeltaOp::Insert { insert, .. } = op else {
                    panic!("expected insert")
                };
                insert
            }),
        )
        .unwrap()
    }

    fn build_layout(&mut self) -> Layout {
        let fragments = self
            .strings(&self.roots)
            .into_iter()
            .flat_map(|source| self.fragments(&source))
            .collect();
        Layout::build(
            fragments,
            self.strings(&self.splits),
            self.values(&self.moves),
            self.values(&self.deletions),
            self.values(&self.joins),
        )
    }

    fn ids(&mut self) -> Vec<String> {
        self.layout()
            .blocks
            .iter()
            .map(|parts| parts[0].clone())
            .collect()
    }

    fn move_before(&mut self, block: &str, before: Option<&str>) -> Vec<u8> {
        let movement = self.layout().movement(block, before).unwrap();
        self.append(self.moves.clone(), movement).unwrap()
    }

    fn delete(&mut self, ids: &[&str]) -> Vec<u8> {
        let ranges = self
            .layout()
            .deletions(ids)
            .unwrap()
            .into_iter()
            .map(Self::record)
            .collect();
        self.cached = None;
        self.doc
            .array_push(&self.deletions, ranges)
            .unwrap()
            .unwrap()
            .update
    }

    fn split_block(&mut self, block: &str, at: u64) -> (String, Vec<u8>) {
        let right = self.next_id();
        let update = self.split(block, at, &right);
        (right, update)
    }

    // Named cuts also let tests construct invalid or colliding updates.
    fn split(&mut self, block: &str, at: u64, right: &str) -> Vec<u8> {
        let layout = self.layout();
        assert!(!layout.parts.contains_key(right));
        let (source, offset) = layout.position(block, at, Bias::Before);
        let target = TypeIdentity::Root(source).into();
        let checkbox = matches!(self.kind(block), Kind::Checkbox(_));
        // Keep the address even after undo: another peer may already have
        // used it to delimit a deletion. Only the displayed break is undoable.
        let before = self.doc.encode_state_vector_v1().unwrap();
        self.doc.begin_tx(SessionTxOrigin::Untracked).unwrap();
        self.doc
            .text_insert_embed(&target, offset, right.into())
            .unwrap();
        self.doc.commit_tx().unwrap();
        self.doc.begin_tx(SessionTxOrigin::Tracked).unwrap();
        self.append(self.splits.clone(), right);
        if checkbox {
            self.set_kind(right, Kind::Checkbox(false));
        }
        self.doc.commit_tx().unwrap();
        self.doc.encode_diff_v1(&before).unwrap()
    }

    fn join_previous(&mut self, right: &str) -> Vec<u8> {
        let join = self.layout().join_previous(right).unwrap();
        self.append(self.joins.clone(), join).unwrap()
    }

    fn assert_cached_layout(&mut self) {
        let rebuilt = self.build_layout();
        assert!(
            self.cached.as_ref() == Some(&rebuilt),
            "cached layout differs from document"
        );
    }

    fn assert_blocks(&mut self, expected: &[(&str, &str)]) {
        let layout = self.layout();
        assert_eq!(layout.blocks.len(), expected.len());
        for (parts, &(expected_id, expected_text)) in layout.blocks.iter().zip(expected) {
            assert_eq!(parts[0], expected_id);
            let text: String = parts
                .iter()
                .map(|id| layout.parts[id].text.as_str())
                .collect();
            assert_eq!(text, expected_text);
        }
    }

    fn insert(&mut self, block: &str, at: u64, text: &str) -> Vec<u8> {
        let (source, offset) = self.layout().position(block, at, Bias::Before);
        let commit = self
            .doc
            .text_insert_root(&source, offset, text)
            .unwrap()
            .unwrap();
        self.insert_bold(&source, offset as usize, text.encode_utf16().count());
        self.cached
            .as_mut()
            .unwrap()
            .insert_text(&source, offset, text);
        commit.update
    }
}

fn seed(blocks: &[&str]) -> Vec<u8> {
    let mut peer = Replica::new(1);
    for &block in blocks {
        peer.create(block);
        peer.insert(block, 0, block);
    }
    peer.snapshot()
}

#[test]
fn undo_move_preserves_concurrent_typing() {
    let base = seed(&["план", "итог"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    let moved = a.move_before("итог", Some("план"));
    let typed = b.insert("итог", 4, " 🚲");
    for _ in 0..2 {
        a.apply(&typed);
        b.apply(&moved);
    }
    for peer in [&mut a, &mut b] {
        assert_eq!(peer.ids(), ["итог", "план"]);
        assert_eq!(peer.text("итог"), "итог 🚲");
    }
    let undo = a.undo().unwrap();
    b.apply(&undo);
    b.apply(&undo);
    b.apply(&moved);
    for peer in [&mut a, &mut b] {
        assert_eq!(peer.ids(), ["план", "итог"]);
        assert_eq!(peer.text("итог"), "итог 🚲");
    }
}

#[test]
fn concurrent_moves_leave_one_winner_after_restart() {
    let base = seed(&["a", "b", "c", "d"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    let first = a.move_before("b", Some("a"));
    let last = b.move_before("b", None);
    a.apply(&last);
    b.apply(&first);
    let winner = a.ids();
    assert_eq!(winner, b.ids());
    let mut loser = if winner == ["b", "a", "c", "d"] {
        b
    } else {
        assert_eq!(winner, ["a", "c", "d", "b"]);
        a
    };
    let mut restored = Replica::open(4, &loser.snapshot());
    restored.apply(&first);
    restored.apply(&last);
    assert_eq!(restored.ids(), winner);
    if let Some(undo) = loser.undo() {
        restored.apply(&undo);
    }
    assert_eq!(loser.ids(), winner);
    assert_eq!(restored.ids(), winner);
}

#[test]
fn snapshot_growth_after_moves() {
    let mut peer = Replica::open(2, &seed(&["a", "b"]));
    let initial = peer.snapshot().len();
    println!("0 moves: {initial} bytes");
    for id in 1..=1000 {
        peer.move_before("b", (id % 2 == 1).then_some("a"));
        if matches!(id, 10 | 100 | 1000) {
            let snapshot = peer.snapshot();
            println!("{id} moves: {} bytes", snapshot.len());
            assert_eq!(Replica::open(3, &snapshot).ids(), ["a", "b"]);
        }
    }
}

#[test]
fn copying_the_suffix_strands_concurrent_input_in_the_left_block() {
    let base = seed(&["abcd"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    let typed = b.insert("abcd", 3, "!");
    let text = a.text("abcd");
    a.doc.ensure_root("right", YTypeKind::Text).unwrap();
    a.doc.begin_tx(SessionTxOrigin::Tracked).unwrap();
    a.doc.text_remove_root("abcd", 2, 2).unwrap();
    a.doc.text_insert_root("right", 0, &text[2..]).unwrap();
    let split = a.doc.commit_tx().unwrap().unwrap().update;
    a.apply(&typed);
    b.apply(&split);
    for peer in [&mut a, &mut b] {
        assert_eq!(peer.text("abcd"), "ab!");
        assert_eq!(peer.text("right"), "cd");
    }
}

#[test]
fn split_move_and_undo_preserve_concurrent_typing() {
    let mut initial = Replica::new(1);
    initial.create("left");
    initial.insert("left", 0, "abcd");
    let base = initial.snapshot();

    for (author, writer, at, moving, left, right, joined) in [
        (2, 3, 1, "left", "a🚲b", "cd", "a🚲bcd"),
        (2, 3, 3, "right", "ab", "c🚲d", "abc🚲d"),
        // At the same offset the lower client ID sorts first.
        (2, 3, 2, "right", "ab", "🚲cd", "ab🚲cd"),
        (3, 2, 2, "left", "ab🚲", "cd", "ab🚲cd"),
    ] {
        let mut a = Replica::open(author, &base);
        let mut b = Replica::open(writer, &base);
        let split = a.split("left", 2, "right");
        let before = (moving == "right").then_some("left");
        let moved = a.move_before(moving, before);
        let typed = b.insert("left", at, "🚲");
        for _ in 0..2 {
            a.apply(&typed);
            b.apply(&split);
            b.apply(&moved);
        }
        let mut restored = Replica::open(4, &a.snapshot());
        for peer in [&mut a, &mut b, &mut restored] {
            peer.assert_blocks(&[("right", right), ("left", left)]);
        }

        let undo_move = a.undo().unwrap();
        b.apply(&undo_move);
        for peer in [&mut a, &mut b] {
            peer.assert_blocks(&[("left", left), ("right", right)]);
        }

        let undo_split = a.undo().unwrap();
        b.apply(&undo_split);
        for peer in [&mut a, &mut b] {
            peer.assert_blocks(&[("left", joined)]);
        }
        assert!(a.undo().is_none());

        let undo_input = b.undo().unwrap();
        a.apply(&undo_input);
        for peer in [&mut a, &mut b] {
            peer.assert_blocks(&[("left", "abcd")]);
        }
    }
}

#[test]
fn split_moved_fragment_again_while_typing_in_it() {
    let mut a = Replica::new(2);
    a.create("first");
    a.insert("first", 0, "🚲abcd");
    let mut b = Replica::open(3, &a.snapshot());
    b.apply(&a.split("first", 2, "second"));
    b.apply(&a.move_before("second", Some("first")));

    let split = a.split("second", 2, "third");
    let typed = b.insert("second", 3, "!");
    a.apply(&typed);
    b.apply(&split);
    let mut restored = Replica::open(4, &b.snapshot());
    for peer in [&mut a, &mut b, &mut restored] {
        peer.assert_blocks(&[("second", "ab"), ("third", "c!d"), ("first", "🚲")]);
    }

    for expected in [
        &[("second", "abc!d"), ("first", "🚲")][..],
        &[("first", "🚲"), ("second", "abc!d")],
        &[("first", "🚲abc!d")],
    ] {
        b.apply(&a.undo().unwrap());
        a.assert_blocks(expected);
        b.assert_blocks(expected);
    }
    a.apply(&b.undo().unwrap());
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("first", "🚲abcd")]);
    }
}

#[test]
fn join_different_sources_preserves_typing_on_both_sides_of_the_seam() {
    let base = seed(&["ab", "cd"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    let joined = a.join_previous("cd");
    let left = b.insert("ab", 2, "!");
    let right = b.insert("cd", 0, "🚲");
    for _ in 0..2 {
        a.apply(&left);
        a.apply(&right);
        b.apply(&joined);
    }
    let mut restored = Replica::open(4, &a.snapshot());
    for peer in [&mut a, &mut b, &mut restored] {
        peer.assert_blocks(&[("ab", "ab!🚲cd")]);
    }
    b.apply(&a.undo().unwrap());
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("ab", "ab!"), ("cd", "🚲cd")]);
    }
    for text in ["ab!", "ab"] {
        a.apply(&b.undo().unwrap());
        for peer in [&mut a, &mut b] {
            peer.assert_blocks(&[("ab", text), ("cd", "cd")]);
        }
    }
}

#[test]
fn undo_join_returns_later_input_to_the_moved_fragment() {
    let mut a = Replica::open(2, &seed(&["abcde", "xy"]));
    a.split("abcde", 1, "middle");
    a.move_before("middle", None);
    a.split("middle", 2, "end");
    let mut b = Replica::open(3, &a.snapshot());
    b.apply(&a.join_previous("middle"));
    a.apply(&b.insert("xy", 3, "!"));
    a.apply(&b.insert("xy", 2, "+"));
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("abcde", "a"), ("xy", "xy+b!c"), ("end", "de")]);
    }

    b.apply(&a.undo().unwrap());
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[
            ("abcde", "a"),
            ("xy", "xy+"),
            ("middle", "b!c"),
            ("end", "de"),
        ]);
    }
}

fn undo_local(author: &mut Replica, peer: &mut Replica) {
    peer.apply(&author.undo().unwrap());
}

#[test]
fn split_joined_chains_at_seams_and_inside_fragments() {
    let mut a = Replica::open(2, &seed(&["ab", "cd", "ef", "gh", "x"]));
    a.join_previous("cd");
    a.join_previous("gh");
    a.join_previous("ef");
    a.move_before("ab", None);
    let mut b = Replica::open(3, &a.snapshot());
    for (at, left, right) in [
        (0, "", "abcdefgh"),
        (2, "ab", "cdefgh"),
        (3, "abc", "defgh"),
        (6, "abcdef", "gh"),
        (8, "abcdefgh", ""),
    ] {
        let new = format!("new{at}");
        b.apply(&a.split("ab", at, &new));
        for peer in [&mut a, &mut b] {
            peer.assert_blocks(&[("x", "x"), ("ab", left), (new.as_str(), right)]);
        }
        undo_local(&mut a, &mut b);
        for peer in [&mut a, &mut b] {
            peer.assert_blocks(&[("x", "x"), ("ab", "abcdefgh")]);
        }
    }
    for expected in [
        &[("ab", "abcdefgh"), ("x", "x")][..],
        &[("ab", "abcd"), ("ef", "efgh"), ("x", "x")],
        &[("ab", "abcd"), ("ef", "ef"), ("gh", "gh"), ("x", "x")],
    ] {
        undo_local(&mut a, &mut b);
        a.assert_blocks(expected);
        b.assert_blocks(expected);
    }
}

#[test]
fn concurrent_joins_are_independently_undoable() {
    let base = seed(&["ab", "cd", "ef"]);
    for right in ["cd", "ef"] {
        let mut a = Replica::open(2, &base);
        let mut b = Replica::open(3, &base);
        let first = a.join_previous("cd");
        let typed = b.insert("cd", 1, "!");
        let second = b.join_previous(right);
        for _ in 0..2 {
            a.apply(&typed);
            a.apply(&second);
            b.apply(&first);
        }
        for peer in [&mut a, &mut b] {
            if right == "cd" {
                peer.assert_blocks(&[("ab", "abc!d"), ("ef", "ef")]);
            } else {
                peer.assert_blocks(&[("ab", "abc!def")]);
            }
        }
        undo_local(&mut a, &mut b);
        for peer in [&mut a, &mut b] {
            if right == "cd" {
                peer.assert_blocks(&[("ab", "abc!d"), ("ef", "ef")]);
            } else {
                peer.assert_blocks(&[("ab", "ab"), ("cd", "c!def")]);
            }
        }
        undo_local(&mut b, &mut a);
        for peer in [&mut a, &mut b] {
            peer.assert_blocks(&[("ab", "ab"), ("cd", "c!d"), ("ef", "ef")]);
        }
        undo_local(&mut b, &mut a);
        assert_eq!(a.text("cd"), "cd");
        assert_eq!(b.text("cd"), "cd");
    }
}

#[test]
fn concurrent_splits_in_different_fragments_keep_typing_and_order() {
    let mut a = Replica::open(3, &seed(&["ab", "cd", "ef"]));
    a.join_previous("cd");
    a.join_previous("ef");
    let mut b = Replica::open(2, &a.snapshot());
    let first = a.split("ab", 1, "middle");
    let typed = b.insert("ab", 3, "🚲");
    let second = b.split("ab", 7, "end");
    a.apply(&typed);
    a.apply(&second);
    b.apply(&first);
    let mut restored = Replica::open(4, &a.snapshot());
    for peer in [&mut a, &mut b, &mut restored] {
        peer.assert_blocks(&[("ab", "a"), ("middle", "bc🚲de"), ("end", "f")]);
    }
    undo_local(&mut a, &mut b);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("ab", "abc🚲de"), ("end", "f")]);
    }
    undo_local(&mut b, &mut a);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("ab", "abc🚲def")]);
    }
    undo_local(&mut b, &mut a);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("ab", "abcdef")]);
    }
}

#[test]
fn concurrent_splits_in_one_fragment_follow_text_order() {
    let mut a = Replica::open(3, &seed(&["abcd", "ef"]));
    a.join_previous("ef");
    let mut b = Replica::open(2, &a.snapshot());
    let first = a.split("abcd", 1, "middle");
    let second = b.split("abcd", 3, "end");
    a.apply(&second);
    b.apply(&first);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("abcd", "a"), ("middle", "bc"), ("end", "def")]);
    }
    undo_local(&mut a, &mut b);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("abcd", "abc"), ("end", "def")]);
    }
}

#[test]
fn concurrent_join_follows_the_right_half_of_a_split() {
    let mut a = Replica::open(2, &seed(&["ab", "cd", "ef"]));
    a.join_previous("cd");
    let mut b = Replica::open(3, &a.snapshot());
    let split = a.split("ab", 2, "new");
    let typed = b.insert("ab", 3, "!");
    let join = b.join_previous("ef");
    a.apply(&typed);
    a.apply(&join);
    b.apply(&split);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("ab", "ab"), ("new", "c!def")]);
    }

    undo_local(&mut b, &mut a);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("ab", "ab"), ("new", "c!d"), ("ef", "ef")]);
    }
    undo_local(&mut a, &mut b);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("ab", "abc!d"), ("ef", "ef")]);
    }
}

#[test]
fn move_cannot_join_an_unrelated_neighbor() {
    let base = seed(&["a", "b", "c"]);
    for moving in ["a", "b", "c"] {
        let mut a = Replica::open(2, &base);
        let mut b = Replica::open(3, &base);
        let typed = a.insert("b", 1, "!");
        let joined = a.join_previous("b");
        let moved = b.move_before(moving, (moving == "c").then_some("b"));
        a.apply(&moved);
        b.apply(&typed);
        b.apply(&joined);
        let expected = if moving == "a" {
            [("b", "b!"), ("c", "c"), ("a", "a")]
        } else {
            [("a", "a"), ("c", "c"), ("b", "b!")]
        };
        for peer in [&mut a, &mut b] {
            peer.assert_blocks(&expected);
        }
        undo_local(&mut b, &mut a);
        for peer in [&mut a, &mut b] {
            peer.assert_blocks(&[("a", "ab!"), ("c", "c")]);
        }
        undo_local(&mut a, &mut b);
        for peer in [&mut a, &mut b] {
            peer.assert_blocks(&[("a", "a"), ("b", "b!"), ("c", "c")]);
        }
    }
}

fn concurrent_cuts() -> (Replica, Replica) {
    let base = seed(&["abcd", "x"]);
    let mut a = Replica::open(3, &base);
    let mut b = Replica::open(2, &base);
    let first = a.split("abcd", 1, "middle");
    let second = b.split("abcd", 3, "end");
    a.apply(&second);
    b.apply(&first);
    (a, b)
}

#[test]
fn edit_between_concurrent_cuts_then_undo() {
    let (mut a, mut b) = concurrent_cuts();
    let moved = a.move_before("x", Some("end"));
    let typed = b.insert("middle", 1, "🚲");
    a.apply(&typed);
    b.apply(&moved);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("abcd", "a"), ("middle", "b🚲c"), ("x", "x"), ("end", "d")]);
    }
    b.apply(&a.split("middle", 3, "tail"));
    b.apply(&a.join_previous("x"));
    let mut restored = Replica::open(4, &b.snapshot());
    for peer in [&mut a, &mut b, &mut restored] {
        peer.assert_blocks(&[
            ("abcd", "a"),
            ("middle", "b🚲"),
            ("tail", "cx"),
            ("end", "d"),
        ]);
    }
    for expected in [
        &[
            ("abcd", "a"),
            ("middle", "b🚲"),
            ("tail", "c"),
            ("x", "x"),
            ("end", "d"),
        ][..],
        &[("abcd", "a"), ("middle", "b🚲c"), ("x", "x"), ("end", "d")],
        &[("abcd", "a"), ("middle", "b🚲c"), ("end", "d"), ("x", "x")],
        &[("abcd", "ab🚲c"), ("end", "d"), ("x", "x")],
    ] {
        undo_local(&mut a, &mut b);
        a.assert_blocks(expected);
        b.assert_blocks(expected);
    }
    undo_local(&mut b, &mut a);
    undo_local(&mut b, &mut a);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("abcd", "abcd"), ("x", "x")]);
    }
}

#[test]
fn undo_separated_join_before_move_does_not_revive_it() {
    let base = seed(&["a", "b", "c"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    let joined = a.join_previous("b");
    let typed = b.insert("b", 0, "!");
    let moved = b.move_before("a", None);
    for _ in 0..2 {
        a.apply(&typed);
        a.apply(&moved);
        b.apply(&joined);
    }
    undo_local(&mut a, &mut b);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("b", "!b"), ("c", "c"), ("a", "a")]);
    }
    undo_local(&mut b, &mut a);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("a", "a"), ("b", "!b"), ("c", "c")]);
    }
}

#[test]
fn splitting_a_moved_origin_keeps_earlier_cuts_in_place() {
    let mut a = Replica::open(2, &seed(&["abcd", "x"]));
    a.split("abcd", 2, "end");
    a.move_before("abcd", None);
    a.split("abcd", 1, "middle");
    a.assert_blocks(&[("end", "cd"), ("x", "x"), ("abcd", "a"), ("middle", "b")]);
}

#[test]
fn undo_cut_after_peer_moves_its_result_keeps_the_text_once() {
    let (mut a, mut b) = concurrent_cuts();
    a.apply(&b.insert("middle", 1, "!"));
    a.apply(&b.move_before("middle", None));
    undo_local(&mut a, &mut b);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("abcd", "ab!c"), ("end", "d"), ("x", "x")]);
    }
    let mut restored = Replica::open(4, &a.snapshot());
    restored.assert_blocks(&[("abcd", "ab!c"), ("end", "d"), ("x", "x")]);
    undo_local(&mut b, &mut a);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("abcd", "ab!c"), ("end", "d"), ("x", "x")]);
    }
    undo_local(&mut b, &mut a);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("abcd", "abc"), ("end", "d"), ("x", "x")]);
    }
}

fn assert_replicas(a: &mut Replica, b: &mut Replica, expected: &[(&str, &str)]) {
    for peer in [a, b] {
        peer.assert_blocks(expected);
        let mut restored = Replica::open(4, &peer.snapshot());
        restored.assert_blocks(expected);
        assert!(restored.undo().is_none());
        assert!(restored.redo().is_none());
    }
}

#[test]
fn deletion_hides_concurrent_move_and_input_until_undo() {
    let base = seed(&["ab", "cd", "ef"]);
    for delete_first in [true, false] {
        let mut a = Replica::open(2, &base);
        let mut b = Replica::open(3, &base);
        let deleted = a.delete(&["cd"]);
        let typed = b.insert("cd", 1, "🚲");
        let moved = b.move_before("cd", None);
        for _ in 0..2 {
            a.apply(&typed);
            a.apply(&moved);
            b.apply(&deleted);
        }
        assert_replicas(&mut a, &mut b, &[("ab", "ab"), ("ef", "ef")]);
        assert_eq!(Replica::open(4, &a.snapshot()).text("cd"), "c🚲d");
        if delete_first {
            undo_local(&mut a, &mut b);
            assert_replicas(
                &mut a,
                &mut b,
                &[("ab", "ab"), ("ef", "ef"), ("cd", "c🚲d")],
            );
            undo_local(&mut b, &mut a);
        } else {
            undo_local(&mut b, &mut a);
            assert_replicas(&mut a, &mut b, &[("ab", "ab"), ("ef", "ef")]);
            undo_local(&mut a, &mut b);
        }
        assert_replicas(
            &mut a,
            &mut b,
            &[("ab", "ab"), ("cd", "c🚲d"), ("ef", "ef")],
        );
        undo_local(&mut b, &mut a);
        assert_replicas(&mut a, &mut b, &[("ab", "ab"), ("cd", "cd"), ("ef", "ef")]);
    }
}

#[test]
fn deletion_covers_concurrent_splits_but_spares_existing_neighbors() {
    for delete_first in [true, false] {
        let mut a = Replica::open(2, &seed(&["abcdef"]));
        a.split("abcdef", 4, "old");
        let mut b = Replica::open(3, &a.snapshot());
        let deleted = a.delete(&["abcdef"]);
        a.apply(&b.split("abcdef", 1, "middle"));
        a.apply(&b.split("middle", 2, "end"));
        a.apply(&b.insert("end", 0, "!"));
        b.apply(&deleted);
        assert_replicas(&mut a, &mut b, &[("old", "ef")]);
        if delete_first {
            undo_local(&mut a, &mut b);
            assert_replicas(
                &mut a,
                &mut b,
                &[
                    ("abcdef", "a"),
                    ("middle", "bc"),
                    ("end", "!d"),
                    ("old", "ef"),
                ],
            );
        }
        for _ in 0..3 {
            undo_local(&mut b, &mut a);
            if !delete_first {
                assert_replicas(&mut a, &mut b, &[("old", "ef")]);
            }
        }
        if !delete_first {
            undo_local(&mut a, &mut b);
        }
        assert_replicas(&mut a, &mut b, &[("abcdef", "abcd"), ("old", "ef")]);
    }
}

#[test]
fn concurrent_join_does_not_delete_the_other_side() {
    let base = seed(&["a", "b", "c"]);
    for (id, remaining) in [
        ("a", [("b", "b!"), ("c", "c")]),
        ("b", [("a", "a"), ("c", "c")]),
    ] {
        for delete_first in [true, false] {
            let mut a = Replica::open(2, &base);
            let mut b = Replica::open(3, &base);
            let deleted = a.delete(&[id]);
            a.apply(&b.insert("b", 1, "!"));
            a.apply(&b.join_previous("b"));
            b.apply(&deleted);
            assert_replicas(&mut a, &mut b, &remaining);
            if delete_first {
                undo_local(&mut a, &mut b);
                assert_replicas(&mut a, &mut b, &[("a", "ab!"), ("c", "c")]);
                undo_local(&mut b, &mut a);
            } else {
                undo_local(&mut b, &mut a);
                assert_replicas(&mut a, &mut b, &remaining);
                undo_local(&mut a, &mut b);
            }
            assert_replicas(&mut a, &mut b, &[("a", "a"), ("b", "b!"), ("c", "c")]);
        }
    }
}

#[test]
fn delete_joined_group_and_type_after_deletion() {
    let mut a = Replica::open(2, &seed(&["a", "b", "c"]));
    a.join_previous("b");
    let mut b = Replica::open(3, &a.snapshot());
    let deleted = a.delete(&["a", "c"]);
    let other = b.delete(&["c"]);
    a.apply(&other);
    b.apply(&deleted);
    assert_replicas(&mut a, &mut b, &[]);
    let (fresh, input) = b.type_after_deletion("Я");
    a.apply(&input);
    assert_replicas(&mut a, &mut b, &[(&fresh, "Я")]);
    undo_local(&mut a, &mut b);
    assert_replicas(&mut a, &mut b, &[("a", "ab"), (&fresh, "Я")]);
    undo_local(&mut b, &mut a);
    assert_replicas(&mut a, &mut b, &[("a", "ab"), (&fresh, "")]);
    undo_local(&mut b, &mut a);
    assert_replicas(&mut a, &mut b, &[("a", "ab"), ("c", "c"), (&fresh, "")]);
}

#[test]
fn restored_deletion_accepts_late_typing_and_personal_undo() {
    let base = seed(&["ab", "cd"]);
    for undo_delete_first in [true, false] {
        let mut a = Replica::open(2, &base);
        let mut b = Replica::open(3, &base);
        let deleted = a.delete(&["ab"]);
        let mut restored = Replica::open(4, &a.snapshot());
        let input = b.insert("ab", 1, "Я");
        b.apply(&deleted);
        a.apply(&input);
        restored.apply(&input);
        restored.apply(&deleted);
        restored.assert_blocks(&[("cd", "cd")]);
        assert_eq!(restored.text("ab"), "aЯb");
        let (first, second) = if undo_delete_first {
            (&mut a, &mut b)
        } else {
            (&mut b, &mut a)
        };
        let undo = first.undo().unwrap();
        second.apply(&undo);
        restored.apply(&undo);
        for peer in [&mut *first, &mut *second, &mut restored] {
            if undo_delete_first {
                peer.assert_blocks(&[("ab", "aЯb"), ("cd", "cd")]);
            } else {
                peer.assert_blocks(&[("cd", "cd")]);
                assert_eq!(peer.text("ab"), "ab");
            }
        }
        let undo = second.undo().unwrap();
        first.apply(&undo);
        restored.apply(&undo);
        for peer in [first, second, &mut restored] {
            peer.assert_blocks(&[("ab", "ab"), ("cd", "cd")]);
        }
    }
}
