use super::{Replica, assert_replicas, seed, undo_local};

fn redo_local(author: &mut Replica, peer: &mut Replica) {
    let update = author.redo().unwrap();
    peer.apply(&update);
    peer.apply(&update);
}

#[test]
fn repeat_structural_history_with_concurrent_typing() {
    let base = seed(&["abcd", "ef", "x"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    let typed = b.insert("abcd", 3, "🚲");
    b.apply(&a.split("abcd", 2, "right"));
    b.apply(&a.join_previous("ef"));
    b.apply(&a.move_before("right", Some("abcd")));
    b.apply(&a.delete(&["right", "x"]));
    a.apply(&typed);

    let states: &[&[(&str, &str)]] = &[
        &[("abcd", "abc🚲d"), ("ef", "ef"), ("x", "x")],
        &[("abcd", "ab"), ("right", "c🚲d"), ("ef", "ef"), ("x", "x")],
        &[("abcd", "ab"), ("right", "c🚲def"), ("x", "x")],
        &[("right", "c🚲def"), ("abcd", "ab"), ("x", "x")],
        &[("abcd", "ab")],
    ];
    assert_replicas(&mut a, &mut b, states[4]);
    for _ in 0..2 {
        for expected in states[..4].iter().rev() {
            undo_local(&mut a, &mut b);
            assert_replicas(&mut a, &mut b, expected);
        }
        assert!(a.undo().is_none());
        for expected in &states[1..] {
            redo_local(&mut a, &mut b);
            assert_replicas(&mut a, &mut b, expected);
        }
        assert!(a.redo().is_none());
    }
    undo_local(&mut a, &mut b);
    undo_local(&mut b, &mut a);
    assert_replicas(
        &mut a,
        &mut b,
        &[("right", "cdef"), ("abcd", "ab"), ("x", "x")],
    );
    redo_local(&mut b, &mut a);
    assert_replicas(&mut a, &mut b, states[3]);
    redo_local(&mut a, &mut b);
    assert_replicas(&mut a, &mut b, states[4]);
}

#[test]
fn redo_first_input_and_preserve_later_peer_text() {
    let mut a = Replica::new(2);
    let mut b = Replica::new(3);
    b.apply(&a.type_in_empty_note("p", "Я"));
    a.apply(&b.insert("p", 1, "!"));
    undo_local(&mut a, &mut b);
    assert_replicas(&mut a, &mut b, &[]);
    redo_local(&mut a, &mut b);
    assert_replicas(&mut a, &mut b, &[("p", "Я!")]);
}

#[test]
fn restored_peer_receives_redone_splits_after_typing_while_undone() {
    let base = seed(&["ab", "cd", "ef"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    b.apply(&a.join_previous("cd"));
    b.apply(&a.join_previous("ef"));
    b.apply(&a.split("ab", 2, "second"));
    b.apply(&a.split("second", 1, "third"));
    undo_local(&mut a, &mut b);
    undo_local(&mut a, &mut b);
    let mut restored = Replica::open(4, &b.snapshot());
    assert!(restored.redo().is_none());
    let typed = b.insert("ab", 5, "!");
    a.apply(&typed);
    restored.apply(&typed);
    for expected in [
        &[("ab", "ab"), ("second", "cde!f")][..],
        &[("ab", "ab"), ("second", "c"), ("third", "de!f")],
    ] {
        let update = a.redo().unwrap();
        for peer in [&mut b, &mut restored] {
            peer.apply(&update);
            peer.apply(&update);
            peer.assert_blocks(expected);
        }
        a.assert_blocks(expected);
    }
}

#[test]
fn remote_input_keeps_redo_but_local_edit_starts_new_history() {
    let base = seed(&["ab", "cd"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    b.apply(&a.delete(&["ab"]));
    undo_local(&mut a, &mut b);
    a.apply(&b.insert("ab", 1, "!"));
    redo_local(&mut a, &mut b);
    assert_replicas(&mut a, &mut b, &[("cd", "cd")]);
    undo_local(&mut a, &mut b);
    b.apply(&a.insert("cd", 2, "?"));
    assert!(a.redo().is_none());
    assert_replicas(&mut a, &mut b, &[("ab", "a!b"), ("cd", "cd?")]);
}

#[test]
fn redo_move_does_not_displace_a_newer_peer_move() {
    let base = seed(&["a", "b", "c"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    b.apply(&a.move_before("b", None));
    undo_local(&mut a, &mut b);
    a.apply(&b.move_before("b", Some("a")));
    a.apply(&b.insert("b", 1, "!"));
    if let Some(update) = a.redo() {
        b.apply(&update);
    }
    assert_replicas(&mut a, &mut b, &[("b", "b!"), ("a", "a"), ("c", "c")]);
}

#[test]
fn redo_concurrent_cuts_in_reverse_order() {
    let (mut a, mut b) = super::concurrent_cuts();
    undo_local(&mut a, &mut b);
    undo_local(&mut b, &mut a);
    assert_replicas(&mut a, &mut b, &[("abcd", "abcd"), ("x", "x")]);
    redo_local(&mut b, &mut a);
    redo_local(&mut a, &mut b);
    assert_replicas(
        &mut a,
        &mut b,
        &[("abcd", "a"), ("middle", "bc"), ("end", "d"), ("x", "x")],
    );
}

#[test]
fn redo_deletion_concurrently_with_split_and_input() {
    let base = seed(&["abcd", "x"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    b.apply(&a.delete(&["abcd"]));
    undo_local(&mut a, &mut b);
    let deleted = a.redo().unwrap();
    let split = b.split("abcd", 2, "right");
    let typed = b.insert("right", 1, "!");
    b.apply(&deleted);
    a.apply(&split);
    a.apply(&typed);
    assert_replicas(&mut a, &mut b, &[("x", "x")]);
    undo_local(&mut a, &mut b);
    assert_replicas(
        &mut a,
        &mut b,
        &[("abcd", "ab"), ("right", "c!d"), ("x", "x")],
    );
    redo_local(&mut a, &mut b);
    assert_replicas(&mut a, &mut b, &[("x", "x")]);
}

#[test]
fn simultaneous_redos_of_the_same_join_are_independent() {
    let base = seed(&["a", "b"]);
    let mut a = Replica::open(2, &base);
    let mut b = Replica::open(3, &base);
    let first = a.join_previous("b");
    let second = b.join_previous("b");
    a.apply(&second);
    b.apply(&first);
    undo_local(&mut a, &mut b);
    undo_local(&mut b, &mut a);
    let first = a.redo().unwrap();
    let second = b.redo().unwrap();
    a.apply(&second);
    b.apply(&first);
    assert_replicas(&mut a, &mut b, &[("a", "ab")]);
    undo_local(&mut b, &mut a);
    assert_replicas(&mut a, &mut b, &[("a", "ab")]);
    undo_local(&mut a, &mut b);
    assert_replicas(&mut a, &mut b, &[("a", "a"), ("b", "b")]);
}
