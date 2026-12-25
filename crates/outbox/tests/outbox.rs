use std::{env, path::PathBuf, process};

use anyhow::Result;
use nerveboard_outbox::{Outbox, Scope};
use tempfile::tempdir;
use uuid::Uuid;

fn scope() -> Scope {
    Scope {
        server: "https://example.org/team".into(),
        user_id: Uuid::from_u128(1),
        page_id: Uuid::from_u128(2),
    }
}

fn packets(queue: &Outbox, scope: &Scope) -> Result<Vec<(Uuid, Vec<u8>)>> {
    Ok(queue
        .restore_local(scope)?
        .changes
        .into_iter()
        .map(|c| (c.id, c.update))
        .collect())
}

#[test]
fn recovers_in_order_after_process_exit() -> Result<()> {
    let scope = scope();
    // Deliberately opposite to UUID sort order.
    let first = Uuid::from_u128(30);
    let second = Uuid::from_u128(20);
    let third = Uuid::from_u128(10);
    if let Some(path) = env::var_os("NERVEBOARD_OUTBOX_TEST_PATH") {
        let queue = Outbox::open(&PathBuf::from(path))?;
        let version = queue.enqueue_with_snapshot(&scope, first, &[0, 255], &[11], None)?;
        queue.enqueue_with_snapshot(&scope, second, &[2], &[22], Some(version))?;
        // Skip destructors so SQLite cannot checkpoint on connection close.
        process::exit(0);
    }
    let dir = tempdir()?;
    let path = dir.path().join("outbox.sqlite3");
    let writer = process::Command::new(env::current_exe()?)
        .args(["--exact", "recovers_in_order_after_process_exit"])
        .env("NERVEBOARD_OUTBOX_TEST_PATH", &path)
        .output()?;
    assert!(writer.status.success(), "{writer:?}");
    assert!(dir.path().join("outbox.sqlite3-wal").is_file());
    let queue = Outbox::open(&path)?;
    assert_eq!(
        packets(&queue, &scope)?,
        [(first, vec![0, 255]), (second, vec![2])]
    );
    let snapshot = queue.restore_local(&scope)?.snapshot.unwrap();
    assert_eq!(snapshot.bytes, [22]);
    queue.enqueue_with_snapshot(&scope, third, &[3], &[33], Some(snapshot.version))?;
    queue.ack(&scope, second)?;
    drop(queue);
    let queue = Outbox::open(&path)?;
    assert_eq!(
        packets(&queue, &scope)?,
        [(first, vec![0, 255]), (third, vec![3])]
    );
    assert_eq!(queue.restore_local(&scope)?.snapshot.unwrap().bytes, [33]);
    Ok(())
}

#[test]
fn independent_readers_can_retry_until_ack() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let queue = Outbox::open(&path)?;
    let other = Outbox::open(&path)?;
    let scope = scope();
    let first = Uuid::now_v7();
    let second = Uuid::now_v7();
    let v1 = queue.enqueue_with_snapshot(&scope, first, &[1], &[11], None)?;
    // An exact retry cannot add a second packet or move it in FIFO.
    assert_eq!(
        other.enqueue_with_snapshot(&scope, first, &[1], &[11], Some(v1))?,
        v1
    );
    assert!(
        other
            .enqueue_with_snapshot(&scope, first, &[9], &[11], Some(v1))
            .is_err()
    );
    let v2 = queue.enqueue_with_snapshot(&scope, second, &[2], &[22], Some(v1))?;
    let expected = [(first, vec![1]), (second, vec![2])];
    assert_eq!(packets(&queue, &scope)?, expected);
    assert_eq!(packets(&other, &scope)?, expected);
    // Retry current state without reverting to an older snapshot.
    assert_eq!(
        other.enqueue_with_snapshot(&scope, second, &[2], &[22], Some(v2))?,
        v2
    );
    other.ack(&scope, first)?;
    queue.ack(&scope, first)?;
    assert_eq!(packets(&queue, &scope)?, [(second, vec![2])]);
    queue.ack(&scope, second)?;
    assert!(packets(&other, &scope)?.is_empty());
    assert_eq!(other.restore_local(&scope)?.snapshot.unwrap().version, v2);
    Ok(())
}

#[test]
fn same_change_id_is_isolated_by_server_user_and_page() -> Result<()> {
    let dir = tempdir()?;
    let queue = Outbox::open(&dir.path().join("outbox.db"))?;
    let original = scope();
    let others = [
        Scope {
            server: "https://example.org/other".into(),
            ..original.clone()
        },
        Scope {
            user_id: Uuid::now_v7(),
            ..original.clone()
        },
        Scope {
            page_id: Uuid::now_v7(),
            ..original.clone()
        },
    ];
    let id = Uuid::now_v7();
    queue.enqueue_with_snapshot(&original, id, &[1], &[11], None)?;
    for other in &others {
        assert!(packets(&queue, other)?.is_empty());
        queue.enqueue_with_snapshot(other, id, &[2], &[22], None)?;
    }
    assert_eq!(packets(&queue, &original)?, [(id, vec![1])]);
    queue.ack(&original, id)?;
    assert!(packets(&queue, &original)?.is_empty());
    for other in &others {
        assert_eq!(packets(&queue, other)?, [(id, vec![2])]);
    }
    Ok(())
}

#[test]
fn rejected_change_survives_interrupted_draft_export_without_retiring_tail() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let scope = scope();
    let rejected = Uuid::now_v7();
    let tail = Uuid::now_v7();
    let queue = Outbox::open(&path)?;
    let v1 = queue.enqueue_with_snapshot(&scope, rejected, &[1], &[11], None)?;
    let v2 = queue.enqueue_with_snapshot(&scope, tail, &[2], &[22], Some(v1))?;
    queue.reject(&scope, rejected)?;
    drop(queue);
    let queue = Outbox::open(&path)?;
    queue.ack(&scope, rejected)?;
    let before = queue.restore_local(&scope)?;
    assert!(queue.save_draft(&scope, v1, "stale").is_err());
    assert_eq!(queue.restore_local(&scope)?, before);
    assert!(before.changes[0].rejected);
    assert_eq!(
        packets(&queue, &scope)?,
        [(rejected, vec![1]), (tail, vec![2])]
    );
    queue.save_draft(&scope, v2, "локально")?;
    assert_eq!(queue.restore_local(&scope)?.changes, before.changes);
    drop(queue);
    let saved = Outbox::open(&path)?.restore_local(&scope)?;
    assert_eq!(saved.changes, before.changes);
    assert_eq!(saved.snapshot.unwrap().draft.as_deref(), Some("локально"));
    Ok(())
}

#[test]
fn sqlite_drafts_stay_with_server_and_account_after_restart() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let original = scope();
    let profiles = [
        original.clone(),
        Scope {
            server: "https://example.org/other".into(),
            ..original.clone()
        },
        Scope {
            user_id: Uuid::now_v7(),
            ..original
        },
    ];
    let id = Uuid::now_v7();
    for (index, profile) in profiles.iter().enumerate() {
        let queue = Outbox::open(&path)?;
        assert!(queue.restore_local(profile)?.snapshot.is_none());
        let version = queue.enqueue_with_snapshot(profile, id, &[1], &[11], None)?;
        queue.reject(profile, id)?;
        queue.save_draft(profile, version, &format!("draft {index}"))?;
    }
    let queue = Outbox::open(&path)?;
    for (index, profile) in profiles.iter().enumerate() {
        let snapshot = queue.restore_local(profile)?.snapshot.unwrap();
        assert_eq!(snapshot.draft, Some(format!("draft {index}")));
    }
    assert!(!dir.path().join("drafts").exists());
    Ok(())
}

#[test]
fn profile_summary_includes_held_tail_and_excludes_other_accounts_servers() -> Result<()> {
    let dir = tempdir()?;
    let db = Outbox::open(&dir.path().join("outbox.db"))?;
    let owner = scope();
    for s in [
        Scope {
            server: "https://other.example".into(),
            ..owner.clone()
        },
        Scope {
            user_id: Uuid::now_v7(),
            ..owner.clone()
        },
        owner.clone(),
    ] {
        let ids = [Uuid::now_v7(), Uuid::now_v7()];
        let v1 = db.enqueue_with_snapshot(&s, ids[0], &[1], &[11], None)?;
        let v2 = db.enqueue_with_snapshot(&s, ids[1], &[2], &[22], Some(v1))?;
        db.reject(&s, ids[0])?;
        db.save_draft(&s, v2, "draft")?;
        let status = db.block_profile_status(&s.server, s.user_id)?;
        assert_eq!(status.pending, 2);
        assert_eq!(status.drafts, [(s.page_id, "draft".into())]);
    }
    Ok(())
}
