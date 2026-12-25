use super::Replica;
use std::collections::HashSet;
use std::hint::black_box;
use std::time::Instant;

fn base() -> Vec<u8> {
    let mut doc = Replica::new(1);
    for i in 0..32 {
        let id = format!("p{i:07}");
        doc.create(&id);
        doc.insert(&id, 0, &"я".repeat(if i == 0 { 3001 } else { 32 }));
    }
    doc.snapshot()
}

pub(super) fn percentiles(mut samples: Vec<u128>) -> (u128, u128) {
    samples.sort_unstable();
    (
        samples[samples.len() / 2],
        samples[(samples.len() * 95).div_ceil(100) - 1],
    )
}

fn measure(peer: &mut Replica, kind: &str, steps: usize) {
    let mut read = Vec::new();
    let mut write = Vec::new();
    let mut typing = Vec::new();
    let mut move_times = Vec::new();
    let mut split_times = Vec::new();
    let mut encode = Vec::new();
    let mut open = Vec::new();
    let bytes = peer.snapshot();
    let expected = peer.ids();
    let mut editor = Replica::open(8, &bytes);
    for i in 0..55 {
        let start = Instant::now();
        black_box(peer.build_layout());
        let t_read = start.elapsed().as_micros();
        let start = Instant::now();
        black_box(peer.snapshot());
        let t_encode = start.elapsed().as_micros();
        let start = Instant::now();
        let mut restored = Replica::open(7, &bytes);
        let t_open = start.elapsed().as_micros();
        if i == 0 {
            assert_eq!(restored.ids(), expected);
        }
        let start = Instant::now();
        black_box(restored.insert("p0000000", 0, "б"));
        let t_write = start.elapsed().as_micros();
        let mut mover = Replica::open(7, &bytes);
        let start = Instant::now();
        black_box(mover.move_before("p0000031", Some("p0000000")));
        let t_move = start.elapsed().as_micros();
        let mut splitter = Replica::open(7, &bytes);
        let start = Instant::now();
        black_box(splitter.split("p0000001", 16, "newsplit"));
        let t_split = start.elapsed().as_micros();
        let start = Instant::now();
        black_box(editor.insert("p0000000", i, "б"));
        let t_typing = start.elapsed().as_nanos();
        if i >= 4 {
            typing.push(t_typing);
            move_times.push(t_move);
            split_times.push(t_split);
            read.push(t_read);
            write.push(t_write);
            encode.push(t_encode);
            open.push(t_open);
        }
    }
    editor.assert_cached_layout();
    alternating_typing(&bytes, kind, steps);
    println!(
        "{kind} n={steps} blocks={} bytes={} us p50/p95 layout={:?} insert={:?} move={:?} split={:?} snapshot={:?} open={:?} typing_ns={:?}",
        expected.len(),
        bytes.len(),
        percentiles(read),
        percentiles(write),
        percentiles(move_times),
        percentiles(split_times),
        percentiles(encode),
        percentiles(open),
        percentiles(typing)
    );
}

fn alternating_typing(bytes: &[u8], kind: &str, steps: usize) {
    let mut editor = Replica::open(9, bytes);
    let mut remote = Replica::open(10, bytes);
    let mut reader = Replica::open(11, bytes);
    let mut read = Vec::new();
    let mut insert = Vec::new();
    let mut cycle = Vec::new();
    let id = "p0000000";
    for i in 0..55 {
        let incoming = remote.insert(id, 2 * i, "в");
        let start = Instant::now();
        reader.apply(&incoming);
        black_box(reader.layout());
        let t_read = start.elapsed().as_nanos();

        let start = Instant::now();
        editor.apply(&incoming);
        let after_apply = Instant::now();
        let outgoing = editor.insert(id, 2 * i + 1, "б");
        let end = Instant::now();
        if i >= 4 {
            read.push(t_read);
            insert.push((end - after_apply).as_nanos());
            cycle.push((end - start).as_nanos());
        }
        reader.apply(&outgoing);
        remote.apply(&outgoing);
        editor.assert_cached_layout();
        assert!(editor.layout() == reader.layout());
        assert!(editor.layout() == remote.layout());
    }
    assert!(editor.layout().parts[id].text.starts_with(&"вб".repeat(55)));
    println!(
        "{kind} n={steps} ns p50/p95 apply_read={:?} insert_after_apply={:?} apply_insert={:?}",
        percentiles(read),
        percentiles(insert),
        percentiles(cycle)
    );
}

#[test]
#[ignore = "release timing, run alone with --nocapture"]
fn long_history() {
    let initial = base();
    measure(&mut Replica::open(2, &initial), "base", 0);
    let mut moves = Vec::new();
    for kind in ["move", "split", "undo_split"] {
        let mut peer = Replica::open(if kind == "move" { 3 } else { 2 }, &initial);
        for step in 1..=3000 {
            match kind {
                "move" => {
                    peer.move_before("p0000031", (step % 2 == 1).then_some("p0000000"));
                }
                "split" => {
                    peer.split("p0000000", 3001 - step as u64, &format!("s{step:07}"));
                }
                _ => {
                    peer.split("p0000000", 1500, &format!("s{step:07}"));
                    peer.undo().unwrap();
                }
            }
            if matches!(step, 100 | 1000 | 3000) {
                measure(&mut peer, kind, step);
                if kind == "move" {
                    moves.push(peer.snapshot());
                } else if kind == "split" {
                    let mut mixed = Replica::open(4, &peer.snapshot());
                    mixed.apply(&moves.remove(0));
                    assert_eq!(mixed.ids(), peer.ids());
                    measure(&mut mixed, "mixed", step);
                }
            }
        }
    }
}

// A fixed seed and no external RNG dependency. Test data only.
struct Random(u64);

impl Random {
    fn pick(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as usize % n
    }
}

// An independent ledger tracks every inserted character, including hidden text.
#[derive(Default)]
struct History {
    undo: Vec<Option<char>>,
    redo: Vec<Option<char>>,
}

#[derive(Debug, Default)]
struct Counts {
    insert: usize,
    split: usize,
    join: usize,
    moved: usize,
    delete: usize,
    undo: usize,
    redo: usize,
}

fn edit(
    peer: &mut Replica,
    history: &mut History,
    rng: &mut Random,
    step: usize,
    counts: &mut Counts,
) -> Vec<u8> {
    let choice = rng.pick(100);
    if choice < 25 && !history.redo.is_empty() {
        counts.redo += 1;
        history.undo.push(history.redo.pop().unwrap());
        return peer.redo().unwrap();
    }
    if choice < 20 && !history.undo.is_empty() {
        counts.undo += 1;
        history.redo.push(history.undo.pop().unwrap());
        return peer.undo().unwrap();
    }

    let layout = peer.layout();
    let n = layout.blocks.len();
    let i = rng.pick(n);
    let block = &layout.blocks[i];
    let id = block[0].clone();
    let len: u64 = block.iter().map(|part| layout.parts[part].len()).sum();
    let at = rng.pick(len as usize + 1) as u64;
    let mut inserted = None;
    let update = match choice {
        25..=43 => {
            counts.split += 1;
            peer.split_block(&id, at).1
        }
        44..=54 if n > 8 => {
            counts.join += 1;
            let right = layout.blocks[1 + rng.pick(n - 1)][0].clone();
            peer.join_previous(&right)
        }
        55..=74 if n > 1 => {
            counts.moved += 1;
            let destination = (i + 1 + rng.pick(n - 1)) % n;
            let before = layout.blocks.get(if destination > i {
                destination + 1
            } else {
                destination
            });
            let before = before.map(|parts| parts[0].clone());
            peer.move_before(&id, before.as_deref())
        }
        75..=79 if n > 8 => {
            counts.delete += 1;
            peer.delete(&[&id])
        }
        _ => {
            counts.insert += 1;
            // One UTF-16 unit, unique for each operation across all authors.
            let ch = char::from_u32(0xe000 + step as u32).unwrap();
            inserted = Some(ch);
            peer.insert(&id, at, &ch.to_string())
        }
    };
    history.undo.push(inserted);
    history.redo.clear();
    update
}

fn check(peers: &mut [Replica], histories: &[History], round: usize) {
    let state = peers[0].build_layout();
    let visible: HashSet<_> = state.blocks.iter().flatten().collect();
    assert_eq!(
        visible.len(),
        state.blocks.iter().flatten().count(),
        "duplicate at round {round}"
    );
    assert!(
        state
            .parts
            .keys()
            .all(|id| visible.contains(id) != state.deleted.contains(id)),
        "missing fragment at round {round}"
    );
    assert_eq!(
        state
            .parts
            .values()
            .map(|p| p.text.matches('я').count())
            .sum::<usize>(),
        3001 + 31 * 32
    );
    let mut expected: Vec<_> = histories
        .iter()
        .flat_map(|h| h.undo.iter().flatten().copied())
        .collect();
    let mut actual: Vec<_> = state
        .parts
        .values()
        .flat_map(|p| p.text.chars())
        .filter(|&c| c != 'я')
        .collect();
    expected.sort_unstable();
    actual.sort_unstable();
    assert_eq!(actual, expected, "text at round {round}");
    for (i, peer) in peers.iter_mut().enumerate() {
        assert!(&state == peer.layout(), "peer {i}, round {round}");
        if round.is_multiple_of(10) {
            let mut copy = Replica::try_open(100, &peer.snapshot()).unwrap();
            let note = copy.verified.as_ref().unwrap();
            let blocks = note.blocks().unwrap();
            assert_eq!(blocks.len(), state.blocks.len());
            for (block, parts) in blocks.iter().zip(&state.blocks) {
                assert_eq!(*block, peer.content(&parts[0]), "peer {i}, round {round}");
            }
            assert!(&state == copy.layout(), "snapshot {i}, round {round}");
        }
    }
}

fn simulate(seed: u64, clients: usize, rounds: usize) {
    println!("seed={seed} clients={clients} rounds={rounds}");
    let mut rng = Random(seed);
    let mut initial = Replica::new_note(1);
    initial.insert("p", 0, &"я".repeat(3001));
    for _ in 1..32 {
        let id = initial.next_id();
        initial.create(&id);
        initial.insert(&id, 0, &"я".repeat(32));
    }
    let bytes = initial.snapshot();
    let mut peers: Vec<_> = (0..clients)
        .map(|i| Replica::open(2 + i as u64, &bytes))
        .collect();
    let mut histories: Vec<_> = (0..clients).map(|_| History::default()).collect();
    let mut counts = Counts::default();
    let mut step = 0;
    let mut duplicates = 0;
    for round in 1..=rounds {
        let mut updates = Vec::new();
        for (i, peer) in peers.iter_mut().enumerate() {
            for _ in 0..6 {
                let update = edit(peer, &mut histories[i], &mut rng, step, &mut counts);
                updates.push((i, update));
                step += 1;
            }
        }
        for (i, peer) in peers.iter_mut().enumerate() {
            if peer.cached.is_some() {
                peer.assert_cached_layout();
            }
            for j in (1..updates.len()).rev() {
                updates.swap(j, rng.pick(j + 1));
            }
            for (author, update) in &updates {
                if *author != i {
                    peer.apply(update);
                    if rng.pick(5) == 0 {
                        duplicates += 1;
                        peer.apply(update);
                    }
                }
            }
        }
        check(&mut peers, &histories, round);
    }
    println!("ops={step} duplicates={duplicates} {counts:?}");
}

#[test]
fn concurrent_edits_with_retries() {
    simulate(77, 3, 10);
}

#[test]
#[ignore = "thousands of concurrent operations, run in release mode"]
fn randomized_histories() {
    simulate(77, 3, 120);
    simulate(2026, 4, 100);
    simulate(431, 5, 100);
}

#[test]
#[ignore = "release timing, run alone with --nocapture"]
fn formatting_history() {
    let mut author = Replica::new_note(1);
    author.insert("p", 0, &"я".repeat(1024));
    println!("plain bytes={}", author.snapshot().len());
    author.set_bold("p", 0..1024, true).unwrap();
    for step in 0..=10_000 {
        if step > 0 {
            author.set_bold("p", 256..768, step % 2 == 0).unwrap();
        }
        if !matches!(step, 0 | 100 | 1000 | 3000 | 10_000) {
            continue;
        }
        let bytes = author.snapshot();
        let mut reader = Replica::try_open(2, &bytes).unwrap();
        assert_eq!(
            reader.content("p").bold.as_slice(),
            std::slice::from_ref(&(0..1024))
        );
        let mut read = Vec::new();
        let mut clear = Vec::new();
        let mut apply = Vec::new();
        for i in 0..55 {
            let mut writer = Replica::open(3, &bytes);
            let mut receiver = Replica::open(4, &bytes);
            writer.layout();
            receiver.layout();
            let start = Instant::now();
            black_box(reader.content("p"));
            let t_read = start.elapsed().as_nanos();
            let start = Instant::now();
            let update = writer.set_bold("p", 256..768, false).unwrap();
            let t_clear = start.elapsed().as_nanos();
            let start = Instant::now();
            receiver.try_apply(&update).unwrap();
            let t_apply = start.elapsed().as_nanos();
            assert_eq!(receiver.content("p").bold, [0..256, 768..1024]);
            if i >= 4 {
                read.push(t_read);
                clear.push(t_clear);
                apply.push(t_apply);
            }
        }
        println!(
            "format n={step} bytes={} ns p50/p95 read={:?} clear={:?} checked_apply={:?}",
            bytes.len(),
            percentiles(read),
            percentiles(clear),
            percentiles(apply)
        );
    }
}

#[test]
#[ignore = "release timing, run alone with --nocapture"]
fn formatting_many_blocks() {
    for (n, split) in [(100, false), (1000, false), (3000, false), (1000, true)] {
        let mut author = Replica::new_note(1);
        let mut ids = vec!["p".to_owned()];
        if split {
            author.insert("p", 0, &"я".repeat(128 * n));
            for _ in 1..n {
                let (right, _) = author.split_block(ids.last().unwrap(), 128);
                ids.push(right);
            }
        } else {
            for _ in 1..n {
                let id = author.next_id();
                author.create(&id);
                ids.push(id);
            }
            for id in &ids {
                author.insert(id, 0, &"я".repeat(128));
            }
        }
        let target = ids.last().unwrap();
        author.set_kind(target, super::Kind::Heading).unwrap();
        author.set_bold(target, 32..96, true).unwrap();
        for round in 0..=10 {
            if round > 0 {
                for id in &ids[..n - 1] {
                    if round == 1 {
                        author.set_kind(id, super::Kind::Checkbox(false)).unwrap();
                    }
                    author.set_bold(id, 32..96, round % 2 == 1).unwrap();
                }
            }
            if !matches!(round, 0 | 1 | 10) {
                continue;
            }
            let bytes = author.snapshot();
            if round != 1 {
                checked_typing(&bytes, target, n, split, round, false);
                if round == 10 && n >= 1000 {
                    checked_typing(&bytes, target, n, split, round, true);
                }
            }
            if n == 1000 {
                typing_with_formatting(&bytes, target, split, round);
            }
            let mut reader = Replica::try_open(2, &bytes).unwrap();
            let expected = author.content(target);
            let mut cold = Vec::new();
            let mut warm = Vec::new();
            for i in 0..55 {
                let mut opened = Replica::open(3, &bytes);
                let start = Instant::now();
                let first = opened.content(target);
                let t_first = start.elapsed().as_nanos();
                let start = Instant::now();
                let repeated = reader.content(target);
                let t_read = start.elapsed().as_nanos();
                assert_eq!(first, expected);
                assert_eq!(repeated, expected);
                if i >= 4 {
                    cold.push(t_first);
                    warm.push(t_read);
                }
            }
            println!(
                "many blocks={n} split={split} rounds={round} bytes={} ns p50/p95 first={:?} warm={:?}",
                bytes.len(),
                percentiles(cold),
                percentiles(warm)
            );
        }
    }
}

fn typing_with_formatting(bytes: &[u8], target: &str, split: bool, round: usize) {
    let mut a = Replica::open(5, bytes);
    let mut b = Replica::open(6, bytes);
    assert_eq!(a.content(target), b.content(target));
    let mut local = Vec::new();
    let mut remote = Vec::new();
    for i in 0..55 {
        let start = Instant::now();
        let update = a.insert(target, 32 + i, "б");
        let written = a.content(target);
        let t_local = start.elapsed().as_nanos();
        let start = Instant::now();
        b.apply(&update);
        let received = b.content(target);
        let t_remote = start.elapsed().as_nanos();
        assert_eq!(written, received);
        assert_eq!(written.bold.as_slice(), std::slice::from_ref(&(32..97 + i)));
        if i >= 4 {
            local.push(t_local);
            remote.push(t_remote);
        }
    }
    assert_eq!(
        a.content(target),
        Replica::open(7, &b.snapshot()).content(target)
    );
    println!(
        "typing split={split} rounds={round} ns p50/p95 local={:?} remote={:?}",
        percentiles(local),
        percentiles(remote)
    );
}

fn checked_typing(
    bytes: &[u8],
    target: &str,
    n: usize,
    split: bool,
    round: usize,
    alternating: bool,
) {
    let mut writer = Replica::open(5, bytes);
    let mut receiver = Replica::try_open(6, bytes).unwrap();
    assert_eq!(writer.content(target), receiver.content(target));
    let mut samples = Vec::new();
    for i in 0..55 {
        if alternating {
            writer.apply(&receiver.insert(target, 0, "!"));
        }
        let update = writer.insert(target, 32 + i, "б");
        let start = Instant::now();
        receiver.try_apply(&update).unwrap();
        let elapsed = start.elapsed().as_nanos();
        assert_eq!(writer.content(target), receiver.content(target));
        if i >= 4 {
            samples.push(elapsed);
        }
    }
    let mut copy = Replica::try_open(7, &receiver.snapshot()).unwrap();
    assert!(copy.layout() == writer.layout());
    assert_eq!(copy.content(target), writer.content(target));
    println!(
        "checked n={n} split={split} rounds={round} alternating={alternating} bytes={} ns p50/p95={:?}",
        bytes.len(),
        percentiles(samples)
    );
}
