use super::{Bias, Replica, Selection};
use nerveboard_core::{MAX_SNAPSHOT_BYTES, MAX_UPDATE_BYTES};

#[derive(Clone, Debug, thiserror::Error)]
enum Refused {
    #[error("update too large")]
    UpdateTooLarge,
    #[error("page full")]
    PageFull,
    #[error(transparent)]
    Invalid(std::sync::Arc<nerveboard_sync::Error>),
}

impl From<nerveboard_sync::Error> for Refused {
    fn from(error: nerveboard_sync::Error) -> Self {
        Self::Invalid(error.into())
    }
}

use Refused::{PageFull, UpdateTooLarge};

enum Action {
    Input(Selection, String),
    Split(String, u64),
    Undo,
    Redo,
    Remote(Vec<u8>),
}

use Action::{Input, Redo, Remote, Split, Undo};

impl Action {
    fn apply(&self, peer: &mut Replica) -> Option<Vec<u8>> {
        match self {
            Input(selection, text) => peer.replace_selection(selection.clone(), text),
            Split(block, at) => Some(peer.split_block(block, *at).1),
            Undo => peer.undo(),
            Redo => peer.redo(),
            Remote(update) => {
                peer.apply(update);
                None
            }
        }
    }
}

// A snapshot has no undo stacks. Each direction can be refused independently
// while the other one is still available.
struct Editor {
    peer: Replica,
    undo: Result<Replica, Refused>,
    redo: Result<Replica, Refused>,
    initial: Vec<u8>,
    accepted: Vec<Action>,
}

impl Editor {
    fn open(client: u64, initial: Vec<u8>) -> Result<Self, Refused> {
        if initial.len() > MAX_SNAPSHOT_BYTES {
            return Err(PageFull);
        }
        Ok(Self {
            peer: Replica::try_open(client, &initial)?,
            undo: Ok(Replica::open(client, &initial)),
            redo: Ok(Replica::open(client, &initial)),
            initial,
            accepted: Vec::new(),
        })
    }

    fn run(&mut self, action: Action) -> Result<Option<Vec<u8>>, Refused> {
        match &action {
            Remote(bytes) => {
                if bytes.is_empty() {
                    return Err(nerveboard_sync::Error::InvalidUpdate.into());
                }
                if bytes.len() > MAX_UPDATE_BYTES {
                    return Err(UpdateTooLarge);
                }
                self.peer.verified = Some(match self.peer.checked_merge(bytes) {
                    Err(nerveboard_sync::Error::SnapshotTooLarge { .. }) => return Err(PageFull),
                    result => result?,
                });
            }
            Input(_, text) if text.len() > MAX_UPDATE_BYTES => return Err(UpdateTooLarge),
            Input(..) | Split(..) => {
                // Loading a snapshot with our own edits can rotate the client ID.
                let mut trial = Replica::open(0, &self.peer.snapshot());
                trial.doc.set_client(self.peer.doc.client());
                Self::check(&action, &mut trial)?;
            }
            Undo if !self.peer.doc.can_undo() => return Ok(None),
            Redo if !self.peer.doc.can_redo() => return Ok(None),
            Undo | Redo => {
                let slot = if matches!(action, Undo) {
                    &mut self.undo
                } else {
                    &mut self.redo
                };
                let trial = slot.as_mut().map_err(|reason| reason.clone())?;
                if let Err(reason) = Self::check(&action, trial) {
                    *slot = Err(reason.clone());
                    return Err(reason);
                }
            }
        }

        let result = action.apply(&mut self.peer);
        for (slot, advanced) in [
            (&mut self.undo, matches!(action, Undo)),
            (&mut self.redo, matches!(action, Redo)),
        ] {
            if advanced {
                continue;
            }
            if let Ok(copy) = slot {
                action.apply(copy);
            } else {
                // A failed pop consumed the trial stack. Only a successful
                // change invalidates that refusal and needs a new trial.
                let mut copy = Replica::open(self.peer.doc.client(), &self.initial);
                for prior in &self.accepted {
                    prior.apply(&mut copy);
                }
                action.apply(&mut copy);
                *slot = Ok(copy);
            }
        }
        self.accepted.push(action);
        Ok(result)
    }

    fn check(action: &Action, trial: &mut Replica) -> Result<(), Refused> {
        let update = action.apply(trial);
        if update.is_some_and(|u| u.len() > MAX_UPDATE_BYTES) {
            return Err(UpdateTooLarge);
        }
        let bytes = trial.snapshot();
        if bytes.len() <= MAX_SNAPSHOT_BYTES {
            return Ok(());
        }
        // Local undo can retain deleted text. Recheck without personal history.
        let doc = y_octo::Doc::try_from_binary_v1(&bytes).map_err(nerveboard_sync::Error::from)?;
        let snapshot = doc
            .encode_update_v1()
            .map_err(nerveboard_sync::Error::from)?;
        if snapshot.len() > MAX_SNAPSHOT_BYTES {
            return Err(PageFull);
        }
        Ok(())
    }

    fn input(&mut self, from: u64, to: u64, text: &str) -> Action {
        Input(
            Selection {
                anchor: self.peer.anchor("p", from, Bias::Before),
                head: self.peer.anchor("p", to, Bias::Before),
            },
            text.to_owned(),
        )
    }

    fn assert_refused(&mut self, action: Action, reason: Refused) {
        let before = self.peer.snapshot();
        let selection = self
            .peer
            .selection
            .clone()
            .and_then(|s| self.peer.resolve_selection(&s));
        let id = self.peer.next_id();
        let steps = self.accepted.len();
        let undo = self.peer.doc.can_undo();
        let redo = self.peer.doc.can_redo();
        let err = self.run(action).unwrap_err();
        assert!(
            matches!(
                (&err, &reason),
                (PageFull, PageFull) | (UpdateTooLarge, UpdateTooLarge)
            ),
            "expected {reason}, got {err}"
        );
        assert_eq!(self.peer.snapshot(), before);
        assert_eq!(self.peer.next_id(), id);
        assert_eq!(self.accepted.len(), steps);
        assert_eq!(self.peer.doc.can_undo(), undo);
        assert_eq!(self.peer.doc.can_redo(), redo);
        assert_eq!(
            self.peer
                .selection
                .clone()
                .and_then(|s| self.peer.resolve_selection(&s)),
            selection
        );
    }
}

fn base(n: usize) -> Vec<u8> {
    let mut author = Replica::new_note(1);
    author.insert("p", 0, &"a".repeat(n));
    author.snapshot()
}

#[test]
fn update_includes_utf8_and_encoding_overhead() {
    let initial = base(1);
    let mut a = Editor::open(2, initial.clone()).unwrap();
    let mut b = Editor::open(3, initial).unwrap();
    let mut text = "я".repeat(MAX_UPDATE_BYTES / 2 - 32) + &"x".repeat(64);
    let probe = a.input(0, 0, &text);
    let size = probe
        .apply(&mut Replica::open(2, &a.initial))
        .unwrap()
        .len();
    let text_len = 2 * MAX_UPDATE_BYTES - size;
    text.truncate(text_len);
    let too_big = a.input(0, 0, &format!("{text}!"));
    a.assert_refused(too_big, UpdateTooLarge);
    let exact = a.input(0, 0, &text);
    let update = a.run(exact).unwrap().unwrap();
    assert_eq!(update.len(), MAX_UPDATE_BYTES);
    b.assert_refused(Remote(vec![0; MAX_UPDATE_BYTES + 1]), UpdateTooLarge);
    b.run(Remote(update)).unwrap();
    assert_eq!(a.peer.snapshot(), b.peer.snapshot());
    b.run(Remote(a.run(Undo).unwrap().unwrap())).unwrap();
    // Re-inserting the same bytes needs a larger client clock on the wire.
    a.assert_refused(Redo, UpdateTooLarge);
    assert!(a.peer.doc.can_redo());
    assert_eq!(a.peer.text("p"), b.peer.text("p"));
}

#[test]
fn refused_undo_keeps_large_deletion_and_remote_input() {
    let n = MAX_UPDATE_BYTES as u64;
    let initial = base(n as usize);
    let mut a = Editor::open(2, initial.clone()).unwrap();
    let mut b = Replica::open(3, &initial);
    let delete = a.input(0, n, "");
    b.try_apply(&a.run(delete).unwrap().unwrap()).unwrap();
    a.run(Remote(b.insert("p", 0, "!"))).unwrap();
    for _ in 0..2 {
        a.assert_refused(Undo, UpdateTooLarge);
        assert!(a.peer.doc.can_undo());
        assert!(!a.peer.doc.can_redo());
        assert_eq!(a.peer.text("p"), "!");
    }
}

#[test]
fn split_checks_the_entire_commit_before_publishing() {
    let split = || Split("p".into(), 1);
    let mut probe = Replica::open(2, &base(MAX_SNAPSHOT_BYTES));
    split().apply(&mut probe);
    let n = 2 * MAX_SNAPSHOT_BYTES - probe.snapshot().len();
    let mut exact = Editor::open(2, base(n)).unwrap();
    let mut reader = Editor::open(3, exact.initial.clone()).unwrap();
    reader
        .run(Remote(exact.run(split()).unwrap().unwrap()))
        .unwrap();
    assert_eq!(exact.peer.snapshot().len(), MAX_SNAPSHOT_BYTES);
    assert_eq!(exact.peer.snapshot(), reader.peer.snapshot());
    let snapshot = exact.peer.snapshot();
    Editor::open(4, snapshot).unwrap();
    let mut over = Editor::open(2, base(n + 1)).unwrap();
    let mut writer = Replica::open(4, &over.initial);
    let packet = split().apply(&mut writer).unwrap();
    let big = writer.snapshot();
    assert_eq!(big.len(), MAX_SNAPSHOT_BYTES + 1);
    assert!(matches!(Editor::open(5, big), Err(PageFull)));
    over.assert_refused(Remote(packet), PageFull);
    over.assert_refused(split(), PageFull);
    assert!(!over.peer.doc.can_undo());
    assert_eq!(over.peer.ids(), ["p"]);
}

#[test]
fn full_page_preserves_redo_and_cursor() {
    let n = MAX_SNAPSHOT_BYTES - 1024;
    let mut a = Editor::open(2, base(n)).unwrap();
    let insert = a.input(0, 0, &"x".repeat(512));
    a.run(insert).unwrap();
    a.run(Undo).unwrap();
    let mut b = Replica::open(3, &a.peer.snapshot());
    let remote = b.insert("p", 0, &"b".repeat(800));
    a.run(Remote(remote)).unwrap();
    let extra = a.input(0, 0, &"c".repeat(512));
    a.assert_refused(extra, PageFull);
    for _ in 0..2 {
        a.assert_refused(Redo, PageFull);
        assert!(a.peer.doc.can_redo());
    }
    let remove = b.doc.text_remove_root("p", 0, 800).unwrap().unwrap();
    a.run(Remote(remove.update)).unwrap();
    b.try_apply(&a.run(Redo).unwrap().unwrap()).unwrap();
    assert_eq!(a.peer.text("p"), b.text("p"));
    assert_eq!(a.peer.state(), b.state());
    a.peer.assert_cursor("p", 512);
}

#[test]
fn undo_can_retry_after_a_peer_frees_space() {
    let mut a = Editor::open(2, base(MAX_SNAPSHOT_BYTES - 256)).unwrap();
    let mut b = Replica::open(3, &a.initial);
    let delete = a.input(0, 512, "");
    b.try_apply(&a.run(delete).unwrap().unwrap()).unwrap();
    a.run(Remote(b.insert("p", 0, &"b".repeat(400)))).unwrap();
    a.assert_refused(Undo, PageFull);
    let remove = b.doc.text_remove_root("p", 0, 400).unwrap().unwrap();
    a.run(Remote(remove.update)).unwrap();
    b.try_apply(&a.run(Undo).unwrap().unwrap()).unwrap();
    assert_eq!(a.peer.text("p"), b.text("p"));
    a.peer
        .assert_selection(super::point("p", 0), super::point("p", 512));
    b.try_apply(&a.run(Redo).unwrap().unwrap()).unwrap();
    assert_eq!(a.peer.text("p"), b.text("p"));
    a.peer.assert_cursor("p", 0);
}

#[test]
fn refused_input_keeps_both_stacks_and_a_split() {
    let mut a = Editor::open(2, base(4)).unwrap();
    let split = a.run(Split("p".into(), 2)).unwrap().unwrap();
    let mut b = Replica::open(3, &a.initial);
    b.try_apply(&split).unwrap();
    let input = a.input(0, 0, "x");
    b.try_apply(&a.run(input).unwrap().unwrap()).unwrap();
    b.try_apply(&a.run(Undo).unwrap().unwrap()).unwrap();
    let oversized = a.input(0, 0, &"x".repeat(MAX_UPDATE_BYTES));
    a.assert_refused(oversized, UpdateTooLarge);
    for action in [Redo, Undo, Undo, Redo, Redo] {
        let packet = a.run(action).unwrap().unwrap();
        b.try_apply(&packet).unwrap();
        b.try_apply(&packet).unwrap();
        assert!(a.peer.layout() == b.layout());
    }
    a.peer.assert_cursor("p", 1);
    assert_eq!(a.peer.ids().len(), 2);
}

#[test]
#[ignore = "release benchmark"]
fn refusal_after_long_history() {
    use std::time::Instant;

    for (cycles, chunks) in [(25, 0), (250, 0), (1250, 0), (1250, 16)] {
        let steps = cycles * 4 + chunks;
        let mut editor = Editor::open(2, base(64)).unwrap();
        let mut writer = Replica::open(3, &editor.initial);
        let mut undo_times = Vec::new();
        let mut redo_times = Vec::new();
        for i in 0..cycles {
            let input = editor.input(0, 0, "я");
            editor.run(input).unwrap();
            editor.run(Remote(writer.insert("p", 0, "!"))).unwrap();
            let start = Instant::now();
            editor.run(Undo).unwrap();
            let undo = start.elapsed().as_nanos();
            let start = Instant::now();
            editor.run(Redo).unwrap();
            let redo = start.elapsed().as_nanos();
            if i + 21 >= cycles {
                undo_times.push(undo);
                redo_times.push(redo);
            }
        }
        println!(
            "cycles={cycles} ns p50/p95 undo={:?} redo={:?}",
            crate::stress::percentiles(undo_times),
            crate::stress::percentiles(redo_times)
        );
        drop(writer);
        for _ in 0..chunks {
            let chunk = editor.input(0, 0, &"a".repeat(259_000));
            editor.run(chunk).unwrap();
        }
        assert_eq!(editor.accepted.len(), steps);
        let before = editor.peer.snapshot();
        let mut samples = Vec::new();
        // With a small document only the packet exceeds its limit.
        let full = chunks > 0;
        let len = if full { 100_000 } else { MAX_UPDATE_BYTES };
        for i in 0..22 {
            let input = editor.input(0, 0, &"x".repeat(len));
            let start = Instant::now();
            let result = editor.run(input);
            let elapsed = start.elapsed().as_nanos();
            assert!(matches!(
                (full, result),
                (true, Err(PageFull)) | (false, Err(UpdateTooLarge))
            ));
            assert!(editor.peer.snapshot() == before);
            if i > 0 {
                samples.push(elapsed);
            }
        }
        println!(
            "refusal steps={steps} snapshot={} ns p50/p95={:?}",
            before.len(),
            crate::stress::percentiles(samples)
        );
        let mut reader = Replica::try_open(4, &before).unwrap();
        for (name, action) in [("undo", Undo), ("redo", Redo)] {
            let start = Instant::now();
            let packet = editor.run(action).unwrap().unwrap();
            println!("steps={steps} {name} after refusal={:?}", start.elapsed());
            reader.try_apply(&packet).unwrap();
            assert_eq!(reader.text("p"), editor.peer.text("p"));
        }
        assert_eq!(reader.text("p").matches('!').count(), cycles);

        if chunks > 0 {
            let delete = editor.input(0, MAX_UPDATE_BYTES as u64, "");
            reader
                .try_apply(&editor.run(delete).unwrap().unwrap())
                .unwrap();
            let start = Instant::now();
            assert!(matches!(editor.run(Undo), Err(UpdateTooLarge)));
            let refused = start.elapsed();
            editor.assert_refused(Undo, UpdateTooLarge);
            let next = editor.input(0, 0, "z");
            let start = Instant::now();
            let packet = editor.run(next).unwrap().unwrap();
            println!(
                "oversize undo={refused:?} following input={:?}",
                start.elapsed()
            );
            reader.try_apply(&packet).unwrap();
            reader
                .try_apply(&editor.run(Undo).unwrap().unwrap())
                .unwrap();
            editor.assert_refused(Undo, UpdateTooLarge);
            reader
                .try_apply(&editor.run(Redo).unwrap().unwrap())
                .unwrap();
            assert!(reader.text("p") == editor.peer.text("p"));
        }
    }
}

#[test]
fn competing_for_the_last_bytes_preserves_pending_input() {
    for (first, second) in [(2, 3), (3, 2)] {
        let initial = base(MAX_SNAPSHOT_BYTES - 1024);
        let mut server = Editor::open(4, initial.clone()).unwrap();
        let mut a = Editor::open(first, initial.clone()).unwrap();
        let mut b = Editor::open(second, initial.clone()).unwrap();
        let left = "x".repeat(720);
        let right = "y".repeat(720);
        let x = a.input(0, 0, &left);
        let y = b.input(0, 0, &right);
        let accepted = a.run(x).unwrap().unwrap();
        let pending = b.run(y).unwrap().unwrap();
        server.run(Remote(accepted.clone())).unwrap();
        for _ in 0..2 {
            server.assert_refused(Remote(pending.clone()), PageFull);
            b.assert_refused(Remote(accepted.clone()), PageFull);
        }
        b.peer.assert_cursor("p", 720);
        assert!(b.peer.text("p").starts_with(&right));
        assert!(server.peer.text("p").starts_with(&left));

        // Another author frees space. Catch up in one diff so the
        // rejected intermediate state never has to fit on the second peer.
        let mut c = Editor::open(5, initial).unwrap();
        c.run(Remote(accepted)).unwrap();
        let deletion = c.input(820, 2868, "");
        let remove = c.run(deletion).unwrap().unwrap();
        server.run(Remote(remove.clone())).unwrap();
        a.run(Remote(remove)).unwrap();
        let state = b.peer.doc.encode_state_vector_v1().unwrap();
        let catch_up = server.peer.doc.encode_diff_v1(&state).unwrap();
        b.run(Remote(catch_up)).unwrap();
        for _ in 0..2 {
            server.run(Remote(pending.clone())).unwrap();
            a.run(Remote(pending.clone())).unwrap();
        }
        c.run(Remote(pending)).unwrap();
        let both = if first < second {
            format!("{left}{right}")
        } else {
            format!("{right}{left}")
        };
        let rest = "a".repeat(MAX_SNAPSHOT_BYTES - 1024 - 2048);
        let check = |peers: [&mut Editor; 4], prefix: &str| {
            let expected = format!("{prefix}{rest}");
            let clocks = peers[0].peer.state();
            for editor in peers {
                assert!(editor.peer.text("p") == expected);
                assert_eq!(editor.peer.state(), clocks);
            }
        };
        check([&mut server, &mut a, &mut b, &mut c], &both);
        for other in [&right, &left] {
            for (action, expected) in [(Undo, other), (Redo, &both)] {
                let update = a.run(action).unwrap().unwrap();
                b.run(Remote(update.clone())).unwrap();
                c.run(Remote(update.clone())).unwrap();
                server.run(Remote(update)).unwrap();
                check([&mut server, &mut a, &mut b, &mut c], expected);
            }
            std::mem::swap(&mut a, &mut b);
        }
    }
}
