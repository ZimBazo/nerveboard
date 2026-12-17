use super::{Replica, seed, undo_local};
use y_octo::{RelativePosition, TypeIdentity};

#[path = "edit.rs"]
mod edit;

#[derive(Clone, Copy)]
pub(super) enum Bias {
    Before,
    After,
}

#[derive(Clone)]
struct Anchor {
    block: String,
    position: RelativePosition,
}

#[derive(Clone)]
pub(super) struct Selection {
    anchor: Anchor,
    head: Anchor,
}

// Offsets are local to the displayed block, in UTF-16 units.
type Point = (String, u64);

impl Replica {
    fn anchor(&mut self, block: &str, offset: u64, bias: Bias) -> Anchor {
        let (source, index) = self.layout().position(block, offset, bias);
        let target = TypeIdentity::Root(source).into();
        let assoc = match bias {
            Bias::Before => -1,
            Bias::After => 0,
        };
        Anchor {
            block: block.to_owned(),
            position: self
                .doc
                .create_relative_position(&target, index, assoc)
                .unwrap(),
        }
    }

    // A peer's redo inserts new items. After remote undo, bind to the
    // surviving characters so the next insertion respects each end's bias.
    fn apply_with_selection(&mut self, update: &[u8], selection: &mut Selection) {
        self.apply(update);
        for end in [&mut selection.anchor, &mut selection.head] {
            if let Some(pos) = self.doc.resolve_relative_position(&end.position, true) {
                end.position = self
                    .doc
                    .create_relative_position(&pos.r#type.into(), pos.index, pos.assoc)
                    .unwrap();
            }
        }
    }

    // Locate the text first: a split may have changed the fragment ID.
    // Keep hidden fragments in the order until we know which neighbor to use.
    fn resolve(&mut self, anchor: &Anchor) -> Option<Point> {
        let absolute = self.doc.resolve_relative_position(&anchor.position, true)?;
        let TypeIdentity::Root(source) = absolute.r#type else {
            return None;
        };
        let layout = self.layout();
        let order = &layout.order;
        let mut target = None;
        for (index, id) in order.iter().enumerate() {
            let part = &layout.parts[id];
            let start = part.start;
            let end = start + part.len();
            if part.source == source && (start..=end).contains(&absolute.index) {
                target = Some((index, absolute.index - start));
                break;
            }
        }
        let (index, offset) = target.or_else(|| {
            order
                .iter()
                .position(|id| id == &anchor.block)
                .map(|i| (i, 0))
        })?;
        // Prefer the next visible fragment in a tie. None means an empty note.
        let (nearest, part) = order
            .iter()
            .enumerate()
            .filter(|(_, id)| !layout.deleted.contains(*id))
            .min_by_key(|(i, _)| (i.abs_diff(index), *i < index))?;
        let parts = layout.blocks.iter().find(|parts| parts.contains(part))?;
        if nearest > index {
            return Some((parts[0].clone(), 0));
        }
        let mut length = 0;
        for id in parts {
            if id == part && nearest == index {
                return Some((parts[0].clone(), length + offset));
            }
            length += layout.parts[id].len();
        }
        Some((parts[0].clone(), length))
    }

    fn resolve_selection(&mut self, selection: &Selection) -> Option<(Point, Point)> {
        Some((
            self.resolve(&selection.anchor)?,
            self.resolve(&selection.head)?,
        ))
    }
}

fn point(id: &str, offset: u64) -> Point {
    (id.to_owned(), offset)
}

#[test]
fn cursor_bias_at_concurrent_input_and_split() {
    let base = seed(&["abcd"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    let before = a.anchor("abcd", 2, Bias::Before);
    let after = a.anchor("abcd", 2, Bias::After);
    a.apply(&b.insert("abcd", 2, "🚲"));
    assert_eq!(a.resolve(&before), Some(point("abcd", 2)));
    assert_eq!(a.resolve(&after), Some(point("abcd", 4)));
    undo_local(&mut b, &mut a);
    assert_eq!(a.resolve(&after), Some(point("abcd", 2)));
    a.apply(&b.split("abcd", 2, "right"));
    assert_eq!(a.resolve(&before), Some(point("abcd", 2)));
    assert_eq!(a.resolve(&after), Some(point("right", 0)));
    undo_local(&mut b, &mut a);
    assert_eq!(a.resolve(&after), Some(point("abcd", 2)));
    a.apply(&b.redo().unwrap());
    assert_eq!(a.resolve(&after), Some(point("right", 0)));
}

#[test]
fn directed_selection_follows_split_move_join_and_history() {
    let base = seed(&["abcd", "ef"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    let mut selection = Selection {
        anchor: a.anchor("ef", 1, Bias::Before),
        head: a.anchor("abcd", 3, Bias::After),
    };
    let input = a.insert("abcd", 2, "Я");
    a.apply_with_selection(&b.split("abcd", 2, "right"), &mut selection);
    b.apply(&input);
    let split = (point("ef", 1), point("right", 1));
    assert_eq!(a.resolve_selection(&selection), Some(split.clone()));
    a.apply_with_selection(&b.move_before("ef", Some("right")), &mut selection);
    assert_eq!(a.resolve_selection(&selection), Some(split.clone()));
    a.apply_with_selection(&b.join_previous("right"), &mut selection);
    let joined = (point("ef", 1), point("ef", 3));
    assert_eq!(a.resolve_selection(&selection), Some(joined.clone()));
    let original = (point("ef", 1), point("abcd", 4));
    for expected in [&split, &split, &original] {
        a.apply_with_selection(&b.undo().unwrap(), &mut selection);
        assert_eq!(a.resolve_selection(&selection).as_ref(), Some(expected));
    }
    for expected in [&split, &split, &joined] {
        a.apply_with_selection(&b.redo().unwrap(), &mut selection);
        assert_eq!(a.resolve_selection(&selection).as_ref(), Some(expected));
    }
    let mut restored = Replica::open(4, &a.snapshot());
    assert_eq!(restored.resolve_selection(&selection), Some(joined));
}

#[test]
fn deletion_uses_nearest_survivor_until_undo() {
    let base = seed(&["a", "bc", "d", "e", "fg"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    let selection = Selection {
        anchor: a.anchor("bc", 1, Bias::After),
        head: a.anchor("fg", 1, Bias::Before),
    };
    a.apply(&b.delete(&["bc", "d", "fg"]));
    let neighbors = (point("a", 1), point("e", 1));
    assert_eq!(a.resolve_selection(&selection), Some(neighbors.clone()));
    undo_local(&mut b, &mut a);
    assert_eq!(
        a.resolve_selection(&selection),
        Some((point("bc", 1), point("fg", 1)))
    );
    a.apply(&b.redo().unwrap());
    assert_eq!(a.resolve_selection(&selection), Some(neighbors));
    a.apply(&b.delete(&["a", "e"]));
    assert_eq!(a.resolve_selection(&selection), None);
    a.apply(&b.type_in_empty_note("fresh", "Я"));
    assert_eq!(
        a.resolve_selection(&selection),
        Some((point("fresh", 0), point("fresh", 0)))
    );
}

#[test]
fn anchors_inside_joined_text_return_to_their_sources() {
    let base = seed(&["ab", "cd"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    a.apply(&b.join_previous("cd"));
    let selection = Selection {
        anchor: a.anchor("ab", 1, Bias::After),
        head: a.anchor("ab", 3, Bias::Before),
    };
    undo_local(&mut b, &mut a);
    assert_eq!(
        a.resolve_selection(&selection),
        Some((point("ab", 1), point("cd", 1)))
    );
    a.apply(&b.redo().unwrap());
    assert_eq!(
        a.resolve_selection(&selection),
        Some((point("ab", 1), point("ab", 3)))
    );
}

#[test]
fn joined_seam_tracks_both_sides_and_deleted_fragment() {
    let base = seed(&["ab", "cd", "ef"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    a.apply(&b.join_previous("cd"));
    let seam = Selection {
        anchor: a.anchor("ab", 2, Bias::Before),
        head: a.anchor("ab", 2, Bias::After),
    };
    undo_local(&mut b, &mut a);
    assert_eq!(
        a.resolve_selection(&seam),
        Some((point("ab", 2), point("cd", 0)))
    );
    a.apply(&b.delete(&["cd"]));
    assert_eq!(
        a.resolve_selection(&seam),
        Some((point("ab", 2), point("ef", 0)))
    );
    undo_local(&mut b, &mut a);
    assert_eq!(
        a.resolve_selection(&seam),
        Some((point("ab", 2), point("cd", 0)))
    );
}

#[test]
fn cursor_created_after_split_survives_undo_and_redo() {
    let base = seed(&["abcd"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    a.apply(&b.split("abcd", 1, "right"));
    let caret = a.anchor("right", 2, Bias::After);
    undo_local(&mut b, &mut a);
    assert_eq!(a.resolve(&caret), Some(point("abcd", 3)));
    a.apply(&b.redo().unwrap());
    assert_eq!(a.resolve(&caret), Some(point("right", 2)));
}

#[test]
fn concurrent_input_at_both_ends_keeps_the_selected_text() {
    let base = seed(&["abcd"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    let range = Selection {
        anchor: a.anchor("abcd", 1, Bias::After),
        head: a.anchor("abcd", 3, Bias::Before),
    };
    let left = a.insert("abcd", 1, "🚲");
    let right = b.insert("abcd", 3, "Я");
    a.apply(&right);
    b.apply(&left);
    for peer in [&mut a, &mut b] {
        peer.assert_blocks(&[("abcd", "a🚲bcЯd")]);
        assert_eq!(
            peer.resolve_selection(&range),
            Some((point("abcd", 3), point("abcd", 5)))
        );
    }
    undo_local(&mut a, &mut b);
    assert_eq!(
        b.resolve_selection(&range),
        Some((point("abcd", 1), point("abcd", 3)))
    );
    b.apply(&a.redo().unwrap());
    assert_eq!(
        b.resolve_selection(&range),
        Some((point("abcd", 3), point("abcd", 5)))
    );
}

#[test]
fn local_cursor_follows_text_restored_by_redo() {
    let mut a = Replica::open(2, &seed(&["ab"]));
    a.insert("ab", 1, "🚲Я");
    let cursor = a.anchor("ab", 3, Bias::After);
    a.undo().unwrap();
    assert_eq!(a.resolve(&cursor), Some(point("ab", 1)));
    a.redo().unwrap();
    assert_eq!(a.resolve(&cursor), Some(point("ab", 3)));
}

#[test]
fn remote_cursor_inside_undone_input() {
    let base = seed(&["ab"]);
    for (bias, after_redo) in [(Bias::Before, 1), (Bias::After, 4)] {
        let mut a = Replica::open(2, &base);
        let mut b = Replica::open(3, &base);
        a.apply(&b.insert("ab", 1, "🚲Я"));
        let mut cursor = Selection {
            anchor: a.anchor("ab", 3, bias),
            head: a.anchor("ab", 3, bias),
        };
        a.apply_with_selection(&b.undo().unwrap(), &mut cursor);
        assert_eq!(
            a.resolve_selection(&cursor),
            Some((point("ab", 1), point("ab", 1)))
        );
        a.apply_with_selection(&b.redo().unwrap(), &mut cursor);
        assert_eq!(
            a.resolve_selection(&cursor),
            Some((point("ab", after_redo), point("ab", after_redo)))
        );
    }
}
