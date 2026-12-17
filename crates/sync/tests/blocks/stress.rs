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

fn percentiles(mut samples: Vec<u128>) -> (u128, u128) {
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
            peer.split(&id, at, &format!("s{step}"))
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
            let mut copy = Replica::open(100, &peer.snapshot());
            assert!(&state == copy.layout(), "snapshot {i}, round {round}");
        }
    }
}

fn simulate(seed: u64, clients: usize, rounds: usize) {
    println!("seed={seed} clients={clients} rounds={rounds}");
    let mut rng = Random(seed);
    let bytes = base();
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
