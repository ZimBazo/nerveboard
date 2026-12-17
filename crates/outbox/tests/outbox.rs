use std::{env, process};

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

#[test]
fn recovers_in_order_after_process_exit() -> Result<()> {
    let scope = scope();
    // Deliberately opposite to UUID sort order.
    let first = Uuid::from_u128(30);
    let second = Uuid::from_u128(20);
    let third = Uuid::from_u128(10);
    if env::var_os("NERVEBOARD_OUTBOX_TEST_WRITER").is_some() {
        let queue = Outbox::at_default_path()?;
        queue.enqueue(&scope, first, &[0, 255])?;
        queue.enqueue(&scope, second, &[2])?;
        // Skip destructors so SQLite cannot checkpoint on connection close.
        process::exit(0);
    }

    let dir = tempdir()?;
    let data = dir.path().join("data");
    let writer = process::Command::new(env::current_exe()?)
        .args(["--exact", "recovers_in_order_after_process_exit"])
        .env("NERVEBOARD_OUTBOX_TEST_WRITER", "1")
        .env("NERVEBOARD_DATA_DIR", &data)
        .output()?;
    assert!(writer.status.success(), "{writer:?}");
    assert!(data.join("outbox.sqlite3-wal").is_file());

    let path = data.join("outbox.sqlite3");
    let queue = Outbox::open(&path)?;
    assert_eq!(
        queue.pending(&scope)?,
        [(first, vec![0, 255]), (second, vec![2])]
    );
    queue.enqueue(&scope, third, &[3])?;
    queue.ack(&scope, second)?;
    drop(queue);
    assert_eq!(
        Outbox::open(&path)?.pending(&scope)?,
        [(first, vec![0, 255]), (third, vec![3])]
    );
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
    queue.enqueue(&scope, first, &[1])?;
    queue.enqueue(&scope, second, &[2])?;

    let expected = [(first, vec![1]), (second, vec![2])];
    assert_eq!(other.pending(&scope)?, expected);
    other.enqueue(&scope, first, &[1])?;
    assert!(other.enqueue(&scope, first, &[9]).is_err());
    assert_eq!(queue.pending(&scope)?, expected);
    assert_eq!(other.pending(&scope)?, expected);

    other.ack(&scope, first)?;
    queue.ack(&scope, first)?;
    assert_eq!(queue.pending(&scope)?, [(second, vec![2])]);
    queue.ack(&scope, second)?;
    assert!(other.pending(&scope)?.is_empty());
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
    queue.enqueue(&original, id, &[1])?;
    for other in &others {
        assert!(queue.pending(other)?.is_empty());
        queue.enqueue(other, id, &[2])?;
    }
    assert_eq!(queue.pending(&original)?, [(id, vec![1])]);
    queue.ack(&original, id)?;
    assert!(queue.pending(&original)?.is_empty());
    for other in &others {
        assert_eq!(queue.pending(other)?, [(id, vec![2])]);
    }
    Ok(())
}

#[test]
fn rejected_change_survives_interrupted_recovery_without_blocking_other_changes() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let scope = scope();
    let rejected = Uuid::now_v7();
    let valid = Uuid::now_v7();
    let queue = Outbox::open(&path)?;
    queue.enqueue(&scope, rejected, &[1])?;
    queue.enqueue(&scope, valid, &[2])?;
    queue.reject(&scope, rejected)?;
    drop(queue);

    let queue = Outbox::open(&path)?;
    queue.ack(&scope, rejected)?;
    let blocked = dir.path().join("drafts");
    std::fs::write(&blocked, "")?;
    assert!(queue.archive(&scope, &[rejected], "локально").is_err());
    assert_eq!(queue.pending(&scope)?, [(valid, vec![2])]);
    let items = queue.restore(&scope)?;
    assert_eq!(items.len(), 2);
    assert!(items[0].rejected);
    assert_eq!(items[0].update, [1]);
    std::fs::remove_file(blocked)?;
    let draft = queue.archive(&scope, &[rejected], "локально")?;
    queue.ack(&scope, valid)?;
    drop(queue);

    let queue = Outbox::open(&path)?;
    assert!(queue.restore(&scope)?.is_empty());
    assert_eq!(queue.latest_draft(&scope)?.as_ref(), Some(&draft));
    assert_eq!(std::fs::read_to_string(draft)?, "локально");
    let other = Scope {
        server: "https://another.example".into(),
        ..scope
    };
    assert!(queue.latest_draft(&other)?.is_none());
    Ok(())
}

#[test]
fn archived_drafts_stay_with_server_and_account_after_restart() -> Result<()> {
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
        assert!(queue.latest_draft(profile)?.is_none());
        queue.enqueue(profile, id, &[1])?;
        queue.reject(profile, id)?;
        queue.archive(profile, &[id], &format!("draft {index}"))?;
    }
    let queue = Outbox::open(&path)?;
    for (index, profile) in profiles.iter().enumerate() {
        let draft = queue.latest_draft(profile)?.unwrap();
        assert_eq!(std::fs::read_to_string(draft)?, format!("draft {index}"));
    }
    Ok(())
}

#[test]
fn profile_summary_excludes_other_accounts_servers_and_duplicate_drafts() -> Result<()> {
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
        for id in ids {
            db.enqueue(&s, id, &[1])?;
        }
        let file = db.archive(&s, &ids, "draft")?;
        db.enqueue(&s, Uuid::now_v7(), &[2])?;
        let status = db.profile_status(&s.server, s.user_id)?;
        assert_eq!(status.pending, 1);
        assert_eq!(status.drafts, [(s.page_id, file)]);
    }
    Ok(())
}
