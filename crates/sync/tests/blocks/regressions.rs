use super::{Replica, assert_replicas, seed, undo_local};

#[test]
fn undo_winning_move_reveals_the_other_move() {
    for (left, right) in [(2, 3), (3, 2)] {
        let base = seed(&["a", "b", "c"]);
        let mut a = Replica::open(left, &base);
        let mut b = Replica::open(right, &base);
        let mut writer = Replica::open(5, &base);
        let front = a.move_before("b", Some("a"));
        let back = b.move_before("b", None);
        let typed = writer.insert("b", 1, "!");
        a.apply(&back);
        a.apply(&typed);
        b.apply(&typed);
        b.apply(&front);
        writer.apply(&back);
        writer.apply(&front);
        let first = [("b", "b!"), ("a", "a"), ("c", "c")];
        let last = [("a", "a"), ("c", "c"), ("b", "b!")];
        let (winner, other, current, previous) = if a.ids()[0] == "b" {
            (&mut a, &mut b, first, last)
        } else {
            (&mut b, &mut a, last, first)
        };
        assert_replicas(winner, other, &current);
        let undo = winner.undo().unwrap();
        other.apply(&undo);
        writer.apply(&undo);
        writer.apply(&undo);
        assert_replicas(winner, other, &previous);
        writer.assert_blocks(&previous);
        let redo = winner.redo().unwrap();
        other.apply(&redo);
        writer.apply(&redo);
        writer.assert_blocks(&current);
        assert_replicas(winner, other, &current);
    }
}

#[test]
fn undo_split_preserves_the_other_authors_deletion_scope() {
    for deleted in ["abcd", "right"] {
        let mut a = Replica::open(2, &seed(&["abcd", "x"]));
        let mut b = Replica::open(3, &a.snapshot());
        b.apply(&a.split("abcd", 2, "right"));
        a.apply(&b.insert("right", 1, "!"));
        a.apply(&b.delete(&[deleted]));
        let remaining = if deleted == "abcd" {
            ("right", "c!d")
        } else {
            ("abcd", "ab")
        };
        assert_replicas(&mut a, &mut b, &[remaining, ("x", "x")]);
        undo_local(&mut a, &mut b);
        assert_replicas(&mut a, &mut b, &[remaining, ("x", "x")]);
        undo_local(&mut b, &mut a);
        assert_replicas(&mut a, &mut b, &[("abcd", "abc!d"), ("x", "x")]);
        b.apply(&a.redo().unwrap());
        assert_replicas(
            &mut a,
            &mut b,
            &[("abcd", "ab"), ("right", "c!d"), ("x", "x")],
        );
        a.apply(&b.redo().unwrap());
        assert_replicas(&mut a, &mut b, &[remaining, ("x", "x")]);
    }
}

#[test]
fn nested_concurrent_splits_keep_source_order() {
    for (left, right) in [(3, 2), (2, 3)] {
        let base = seed(&["abcdef"]);
        let mut a = Replica::open(left, &base);
        let mut b = Replica::open(right, &base);
        let first = a.split("abcdef", 1, "bc");
        let nested = a.split("bc", 2, "de");
        let last = b.split("abcdef", 5, "f");
        a.apply(&last);
        b.apply(&first);
        b.apply(&nested);
        b.apply(&first);
        let expected = [("abcdef", "a"), ("bc", "bc"), ("de", "de"), ("f", "f")];
        assert_replicas(&mut a, &mut b, &expected);
        undo_local(&mut a, &mut b);
        assert_replicas(
            &mut a,
            &mut b,
            &[("abcdef", "a"), ("bc", "bcde"), ("f", "f")],
        );
        b.apply(&a.redo().unwrap());
        assert_replicas(&mut a, &mut b, &expected);
    }
}

#[test]
fn move_keeps_the_join_on_the_right_half_of_a_split() {
    let mut a = Replica::open(2, &seed(&["ab", "cd", "x"]));
    let mut b = Replica::open(3, &a.snapshot());
    b.apply(&a.join_previous("cd"));
    b.apply(&a.split("ab", 1, "b"));
    let before = [("ab", "a"), ("b", "bcd"), ("x", "x")];
    let after = [("ab", "a"), ("x", "x"), ("b", "bcd")];
    assert_replicas(&mut a, &mut b, &before);
    b.apply(&a.move_before("b", None));
    assert_replicas(&mut a, &mut b, &after);
    undo_local(&mut a, &mut b);
    assert_replicas(&mut a, &mut b, &before);
    b.apply(&a.redo().unwrap());
    assert_replicas(&mut a, &mut b, &after);
}

#[test]
fn typing_updates_cached_text_and_offsets_across_moved_fragments() {
    let mut a = Replica::open(2, &seed(&["abcdef", "xy"]));
    a.split("abcdef", 2, "middle");
    a.split("middle", 2, "end");
    a.move_before("middle", None);
    a.join_previous("middle");
    let mut b = Replica::open(3, &a.snapshot());
    b.layout();
    for (id, offset, text) in [
        ("abcdef", 1, "🚲"),
        ("abcdef", 3, "Я"),
        ("xy", 3, "!"),
        ("end", 0, "🚲"),
        ("end", 2, "z"),
    ] {
        let update = a.insert(id, offset, text);
        a.assert_cached_layout();
        b.apply(&update);
        b.assert_cached_layout();
        b.apply(&update);
        b.assert_cached_layout();
    }
    assert_replicas(
        &mut a,
        &mut b,
        &[("abcdef", "a🚲Яb"), ("end", "🚲zef"), ("xy", "xyc!d")],
    );
    b.apply(&a.undo().unwrap());
    b.assert_cached_layout();
    b.apply(&a.redo().unwrap());
    b.assert_cached_layout();
    a.apply(&b.move_before("end", Some("abcdef")));
    assert!(a.cached.is_none());
    assert_replicas(
        &mut a,
        &mut b,
        &[("end", "🚲zef"), ("abcdef", "a🚲Яb"), ("xy", "xyc!d")],
    );
}
