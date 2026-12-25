use anyhow::Result;
use nerveboard_outbox::{LocalState, Outbox, RejectionDecision, Scope};
use rusqlite::Connection;
use tempfile::tempdir;
use uuid::Uuid;

use RejectionDecision::{DiscardQueue, RetryHead};

const HEAD: Uuid = Uuid::from_u128(30);
const MIDDLE: Uuid = Uuid::from_u128(20);
const LAST: Uuid = Uuid::from_u128(10);

fn scope() -> Scope {
    Scope {
        server: "https://synthetic.example/board".into(),
        user_id: Uuid::from_u128(1),
        page_id: Uuid::from_u128(2),
    }
}

fn enqueue(db: &Outbox, scope: &Scope) -> Result<Uuid> {
    let first = db.enqueue_with_snapshot(scope, HEAD, &[0, 255], &[1], None)?;
    let second = db.enqueue_with_snapshot(scope, MIDDLE, &[2], &[1, 2], Some(first))?;
    db.enqueue_with_snapshot(scope, LAST, &[3], &[1, 2, 3], Some(second))
}

fn held(db: &Outbox, scope: &Scope) -> Result<LocalState> {
    let version = enqueue(db, scope)?;
    db.reject(scope, HEAD)?;
    db.save_draft(scope, version, "Да!")?;
    db.restore_local(scope)
}

fn neither_decision_applies(db: &Outbox, scope: &Scope, expected: &LocalState) -> Result<()> {
    let before = db.restore_local(scope)?;
    for decision in [RetryHead, DiscardQueue] {
        assert!(db.resolve_rejection(scope, expected, decision).is_err());
        assert_eq!(db.restore_local(scope)?, before);
    }
    Ok(())
}

#[test]
fn retry_only_releases_head_and_a_new_refusal_requires_new_consent() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let db = Outbox::open(&path)?;
    let scope = scope();
    held(&db, &scope)?;
    db.reject(&scope, LAST)?;
    let reviewed = db.restore_local(&scope)?;
    let old = reviewed.snapshot.as_ref().unwrap().version;
    db.resolve_rejection(&scope, &reviewed, RetryHead)?;
    drop(db);

    let db = Outbox::open(&path)?;
    let mut after = db.restore_local(&scope)?;
    assert!(!after.changes[0].rejected);
    assert!(db.save_draft(&scope, old, "stale").is_err());
    db.ack(&scope, LAST)?; // The second barrier still protects this packet.
    db.reject(&scope, HEAD)?;
    after.changes[0].rejected = true;
    let current = db.restore_local(&scope)?;
    assert_eq!(current, after);
    let snapshot = after.snapshot.as_mut().unwrap();
    assert_ne!(snapshot.version, old);
    snapshot.version = old;
    assert_eq!(after, reviewed);
    neither_decision_applies(&db, &scope, &reviewed)?;
    db.resolve_rejection(&scope, &current, RetryHead)?;
    db.ack(&scope, HEAD)?;
    assert_eq!(db.restore_local(&scope)?.changes, reviewed.changes[1..]);
    Ok(())
}

#[test]
fn discard_keeps_export_on_reopen_and_only_a_fresh_writer_can_resume() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let db = Outbox::open(&path)?;
    let scope = scope();
    held(&db, &scope)?;
    db.reject(&scope, MIDDLE)?;
    let reviewed = db.restore_local(&scope)?;
    let old = reviewed.snapshot.as_ref().unwrap().version;
    db.resolve_rejection(&scope, &reviewed, DiscardQueue)?;
    drop(db);

    let db = Outbox::open(&path)?;
    neither_decision_applies(&db, &scope, &reviewed)?;
    assert!(db.save_draft(&scope, old, "stale").is_err());
    let id = Uuid::now_v7();
    assert!(
        db.enqueue_with_snapshot(&scope, id, &[4], &[5], Some(old))
            .is_err()
    );
    let after = db.restore_local(&scope)?;
    assert!(after.changes.is_empty());
    let snapshot = after.snapshot.unwrap();
    assert_ne!(snapshot.version, old);
    assert_eq!(snapshot.bytes, [1, 2, 3]);
    assert_eq!(snapshot.draft.as_deref(), Some("Да!"));
    let status = db.block_profile_status(&scope.server, scope.user_id)?;
    assert_eq!(status.pending, 0);
    assert_eq!(status.drafts, [(scope.page_id, "Да!".into())]);

    // A reused SQLite seq must not inherit a discarded refusal.
    db.enqueue_with_snapshot(&scope, id, &[4], &[5], Some(snapshot.version))?;
    let fresh = db.restore_local(&scope)?;
    assert_eq!(fresh.changes.len(), 1);
    assert!(!fresh.changes[0].rejected);
    assert!(fresh.snapshot.unwrap().draft.is_none());
    Ok(())
}

#[test]
fn independent_ack_reject_or_draft_write_invalidates_review_without_version_change() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let db = Outbox::open(&path)?;
    let other = Outbox::open(&path)?;
    let scope = scope();
    let reviewed = held(&db, &scope)?;
    let version = reviewed.snapshot.as_ref().unwrap().version;
    other.ack(&scope, MIDDLE)?;
    neither_decision_applies(&db, &scope, &reviewed)?;
    let reviewed = db.restore_local(&scope)?;
    other.reject(&scope, LAST)?;
    neither_decision_applies(&db, &scope, &reviewed)?;
    let reviewed = db.restore_local(&scope)?;
    other.save_draft(&scope, version, "другой текст")?;
    neither_decision_applies(&db, &scope, &reviewed)?;
    let current = db.restore_local(&scope)?.snapshot.unwrap();
    assert_eq!(current.version, version);
    assert_eq!(current.draft.as_deref(), Some("другой текст"));
    Ok(())
}

#[test]
fn matching_version_and_count_do_not_substitute_for_exact_review() -> Result<()> {
    let dir = tempdir()?;
    let db = Outbox::open(&dir.path().join("outbox.db"))?;
    let scope = scope();
    let mut reviewed = held(&db, &scope)?;
    reviewed.changes.swap(1, 2);
    neither_decision_applies(&db, &scope, &reviewed)?;
    let mut reviewed = db.restore_local(&scope)?;
    reviewed.changes[2].id = Uuid::now_v7();
    neither_decision_applies(&db, &scope, &reviewed)?;
    let mut reviewed = db.restore_local(&scope)?;
    reviewed.changes[1].update[0] ^= 1;
    neither_decision_applies(&db, &scope, &reviewed)?;
    let mut reviewed = db.restore_local(&scope)?;
    reviewed.snapshot.as_mut().unwrap().bytes[0] ^= 1;
    neither_decision_applies(&db, &scope, &reviewed)
}

#[test]
fn only_rejected_head_with_snapshot_is_eligible_and_discard_also_requires_export() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let db = Outbox::open(&path)?;
    let scope = scope();
    let version = enqueue(&db, &scope)?;
    db.reject(&scope, MIDDLE)?;
    db.save_draft(&scope, version, "text")?;
    neither_decision_applies(&db, &scope, &db.restore_local(&scope)?)?;
    db.ack(&scope, HEAD)?;
    let sql = Connection::open(&path)?;
    sql.execute("UPDATE outbox_local SET draft=NULL", [])?;
    let no_draft = db.restore_local(&scope)?;
    assert!(
        db.resolve_rejection(&scope, &no_draft, DiscardQueue)
            .is_err()
    );
    assert_eq!(db.restore_local(&scope)?, no_draft);
    db.resolve_rejection(&scope, &no_draft, RetryHead)?;
    db.reject(&scope, MIDDLE)?;
    sql.execute("DELETE FROM outbox_local", [])?;
    neither_decision_applies(&db, &scope, &db.restore_local(&scope)?)
}

#[test]
fn scope_is_bound_even_for_identical_versions_packets_and_drafts() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let db = Outbox::open(&path)?;
    let original = scope();
    let reviewed = held(&db, &original)?;
    let others = [
        Scope {
            server: "https://other.example".into(),
            ..original.clone()
        },
        Scope {
            user_id: Uuid::from_u128(3),
            ..original.clone()
        },
        Scope {
            page_id: Uuid::from_u128(4),
            ..original.clone()
        },
    ];
    for other in &others {
        held(&db, other)?;
    }
    Connection::open(&path)?.execute(
        "UPDATE outbox_local SET version=?1",
        [reviewed.snapshot.as_ref().unwrap().version],
    )?;
    for other in &others {
        neither_decision_applies(&db, other, &reviewed)?;
    }
    db.resolve_rejection(&original, &reviewed, RetryHead)?;
    db.reject(&original, HEAD)?;
    db.resolve_rejection(&original, &db.restore_local(&original)?, DiscardQueue)?;
    for other in &others {
        let state = db.restore_local(other)?;
        assert_eq!(state.changes, reviewed.changes);
        assert_eq!(state.snapshot, reviewed.snapshot);
    }
    Ok(())
}

#[test]
fn failure_advancing_version_rolls_back_packets_and_barriers() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let db = Outbox::open(&path)?;
    let scope = scope();
    let reviewed = held(&db, &scope)?;
    Connection::open(&path)?.execute_batch(
        "CREATE TRIGGER fault AFTER UPDATE ON outbox_local
         BEGIN SELECT RAISE(FAIL, 'injected version failure'); END;",
    )?;
    neither_decision_applies(&db, &scope, &reviewed)?;
    drop(db);
    assert_eq!(Outbox::open(&path)?.restore_local(&scope)?, reviewed);
    Ok(())
}
