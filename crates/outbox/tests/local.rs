use std::{env, process};

use anyhow::Result;
use nerveboard_outbox::{IssueCreation, Outbox, Scope};
use rusqlite::Connection;
use tempfile::tempdir;
use uuid::Uuid;

fn scope() -> Scope {
    Scope {
        server: "https://synthetic.example/board".into(),
        user_id: Uuid::from_u128(1),
        page_id: Uuid::from_u128(2),
    }
}

#[test]
fn issue_request_is_scoped_immutable_and_cannot_be_revived_by_a_stale_editor() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("notes.sqlite3");
    let db = Outbox::open(&path)?;
    let scope = scope();
    let request = IssueCreation {
        space_id: Uuid::now_v7(),
        request_id: Uuid::now_v7(),
        payload: "synthetic request".into(),
    };
    db.prepare_issue_creation(&scope, &request, false)?;
    let second = Outbox::open(&path)?;
    for foreign in [
        Scope {
            server: "https://other.example".into(),
            ..scope.clone()
        },
        Scope {
            user_id: Uuid::now_v7(),
            ..scope.clone()
        },
        Scope {
            page_id: Uuid::now_v7(),
            ..scope.clone()
        },
    ] {
        assert!(second.issue_creation(&foreign, request.space_id)?.is_none());
    }
    assert!(second.issue_creation(&scope, Uuid::now_v7())?.is_none());
    assert!(
        Outbox::open(&dir.path().join("other.sqlite3"))?
            .issue_creation(&scope, request.space_id)?
            .is_none()
    );
    for other in [
        IssueCreation {
            request_id: Uuid::now_v7(),
            ..request.clone()
        },
        IssueCreation {
            payload: "changed".into(),
            ..request.clone()
        },
    ] {
        assert!(
            second
                .prepare_issue_creation(&scope, &other, false)
                .is_err()
        );
        assert!(second.prepare_issue_creation(&scope, &other, true).is_err());
        assert!(second.finish_issue_creation(&scope, &other).is_err());
    }
    second.prepare_issue_creation(&scope, &request, true)?;
    second.finish_issue_creation(&scope, &request)?;
    assert!(db.prepare_issue_creation(&scope, &request, true).is_err());
    assert!(db.issue_creation(&scope, request.space_id)?.is_none());
    Ok(())
}

#[test]
fn only_the_exact_link_enqueue_consumes_the_request_and_rolls_back_as_a_unit() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("notes.sqlite3");
    let db = Outbox::open(&path)?;
    let scope = scope();
    let request = IssueCreation {
        space_id: Uuid::now_v7(),
        request_id: Uuid::now_v7(),
        payload: "synthetic".into(),
    };
    db.prepare_issue_creation(&scope, &request, false)?;
    let previous = Uuid::now_v7();
    let version = db.enqueue_with_snapshot(&scope, previous, &[1], &[1], None)?;
    db.ack(&scope, previous)?;
    let before = db.restore_local(&scope)?;
    let link = Uuid::now_v7();
    let enqueue =
        |request| db.enqueue_change(&scope, link, &[2], &[1, 2], Some(version), Some(request));
    let stale = IssueCreation {
        request_id: Uuid::now_v7(),
        ..request.clone()
    };
    assert!(enqueue(&stale).is_err());
    assert_eq!(db.restore_local(&scope)?, before);
    let fault = Connection::open(&path)?;
    fault.execute_batch(
        "CREATE TRIGGER interrupt BEFORE UPDATE ON outbox_local
                         BEGIN SELECT RAISE(ABORT, 'synthetic'); END;",
    )?;
    assert!(enqueue(&request).is_err());
    assert_eq!(db.restore_local(&scope)?, before);
    assert_eq!(
        db.issue_creation(&scope, request.space_id)?.as_ref(),
        Some(&request)
    );
    fault.execute_batch("DROP TRIGGER interrupt")?;
    enqueue(&request)?;
    let reopened = Outbox::open(&path)?;
    assert!(reopened.issue_creation(&scope, request.space_id)?.is_none());
    let after = reopened.restore_local(&scope)?;
    assert_eq!(after.changes.len(), 1);
    assert_eq!(after.changes[0].id, link);
    assert_eq!(after.snapshot.unwrap().bytes, [1, 2]);
    reopened.ack(&scope, link)?;
    assert!(reopened.issue_creation(&scope, request.space_id)?.is_none());
    Ok(())
}

#[test]
fn block_profile_overview_exports_sqlite_drafts_without_hiding_held_tail() -> Result<()> {
    let dir = tempdir()?;
    let db = Outbox::open(&dir.path().join("notes-v1.sqlite3"))?;
    let scope = scope();
    let id = Uuid::now_v7();
    let version = db.enqueue_with_snapshot(&scope, id, &[1], &[2], None)?;
    db.reject(&scope, id)?;
    db.save_draft(&scope, version, "я🚲\n[task:synthetic]")?;
    let before = db.restore_local(&scope)?;
    let status = db.block_profile_status(&scope.server, scope.user_id)?;
    assert_eq!(status.pending, 1);
    assert_eq!(
        status.drafts,
        vec![(scope.page_id, "я🚲\n[task:synthetic]".into())]
    );
    assert_eq!(db.restore_local(&scope)?, before);
    for foreign in [
        Scope {
            server: "https://other.example".into(),
            ..scope.clone()
        },
        Scope {
            user_id: Uuid::now_v7(),
            ..scope.clone()
        },
    ] {
        let status = db.block_profile_status(&foreign.server, foreign.user_id)?;
        assert_eq!(status.pending, 0);
        assert!(status.drafts.is_empty());
    }
    Ok(())
}

#[test]
fn atomic_pair_survives_process_exit_without_checkpoint() -> Result<()> {
    let scope = scope();
    let id = Uuid::from_u128(30);
    if env::var_os("NERVEBOARD_LOCAL_TEST_WRITER").is_some() {
        let queue = Outbox::open(&std::path::PathBuf::from(
            env::var_os("NERVEBOARD_LOCAL_TEST_PATH").unwrap(),
        ))?;
        queue.enqueue_with_snapshot(&scope, id, &[0, 255], &[1, 0, 254], None)?;
        // Leave WAL uncheckpointed, without running connection destructors.
        process::exit(0);
    }
    let dir = tempdir()?;
    let output = process::Command::new(env::current_exe()?)
        .args([
            "--exact",
            "atomic_pair_survives_process_exit_without_checkpoint",
        ])
        .env("NERVEBOARD_LOCAL_TEST_WRITER", "1")
        .env(
            "NERVEBOARD_LOCAL_TEST_PATH",
            dir.path().join("outbox.sqlite3"),
        )
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert!(dir.path().join("outbox.sqlite3-wal").is_file());
    let state = Outbox::open(&dir.path().join("outbox.sqlite3"))?.restore_local(&scope)?;
    assert_eq!(state.changes.len(), 1);
    assert_eq!(state.changes[0].id, id);
    assert_eq!(state.changes[0].update, [0, 255]);
    assert!(!state.changes[0].rejected);
    assert_eq!(state.snapshot.unwrap().bytes, [1, 0, 254]);
    assert!(!dir.path().join("drafts").exists());
    Ok(())
}

#[test]
fn draft_rejection_tail_and_targeted_ack_survive_reopen() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let scope = scope();
    let ids = [
        Uuid::from_u128(30),
        Uuid::from_u128(20),
        Uuid::from_u128(10),
    ];
    let db = Outbox::open(&path)?;
    let mut version = None;
    for (index, id) in ids.into_iter().enumerate() {
        version = Some(db.enqueue_with_snapshot(
            &scope,
            id,
            &[index as u8, 255],
            &[index as u8],
            version,
        )?);
    }
    db.reject(&scope, ids[1])?;
    let before = db.restore_local(&scope)?.changes;
    db.save_draft(&scope, version.unwrap(), "я🚲\n[task:synthetic]")?;
    assert_eq!(db.restore_local(&scope)?.changes, before);
    drop(db);

    let db = Outbox::open(&path)?;
    assert_eq!(db.restore_local(&scope)?.changes, before);
    db.ack(&scope, ids[0])?;
    db.ack(&scope, ids[0])?;
    db.ack(&scope, ids[1])?; // A refusal is not acknowledgeable.
    let saved = db.restore_local(&scope)?;
    assert_eq!(saved.changes, before[1..]);
    let snapshot = saved.snapshot.unwrap();
    assert_eq!(snapshot.bytes, [2]); // Includes the entire accepted tail.
    assert_eq!(snapshot.draft.as_deref(), Some("я🚲\n[task:synthetic]"));
    assert_eq!(Some(snapshot.version), version);
    assert!(!dir.path().join("drafts").exists());
    drop(db);
    assert_eq!(
        Outbox::open(&path)?.restore_local(&scope)?.changes,
        before[1..]
    );
    Ok(())
}

#[test]
fn stale_snapshot_and_stale_export_cannot_replace_newer_state() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let a = Outbox::open(&path)?;
    let b = Outbox::open(&path)?;
    let scope = scope();
    let first = Uuid::now_v7();
    let v1 = a.enqueue_with_snapshot(&scope, first, &[1], &[11], None)?;
    a.save_draft(&scope, v1, "old draft")?;
    assert_eq!(
        b.enqueue_with_snapshot(&scope, first, &[1], &[11], Some(v1))?,
        v1
    );
    let v2 = b.enqueue_with_snapshot(&scope, Uuid::now_v7(), &[2], &[22], Some(v1))?;
    assert_ne!(v1, v2);
    let before = b.restore_local(&scope)?;
    assert!(before.snapshot.as_ref().unwrap().draft.is_none());
    for expected in [None, Some(v1)] {
        let error = a
            .enqueue_with_snapshot(&scope, Uuid::now_v7(), &[3], &[33], expected)
            .unwrap_err();
        assert!(error.to_string().contains("Stale local snapshot"));
    }
    assert!(a.save_draft(&scope, v1, "stale export").is_err());
    assert!(
        a.enqueue_with_snapshot(&scope, first, &[9], &[22], Some(v2))
            .is_err()
    );
    assert!(
        a.enqueue_with_snapshot(&scope, first, &[1], &[11], Some(v2))
            .is_err()
    );
    assert_eq!(a.restore_local(&scope)?, before);
    Ok(())
}

#[test]
fn snapshots_exports_versions_and_ack_are_isolated_in_every_scope_dimension() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let original = scope();
    let scopes = [
        original.clone(),
        Scope {
            server: "https://other.synthetic.example".into(),
            ..original.clone()
        },
        Scope {
            user_id: Uuid::from_u128(3),
            ..original.clone()
        },
        Scope {
            page_id: Uuid::from_u128(4),
            ..original
        },
    ];
    let id = Uuid::now_v7();
    let db = Outbox::open(&path)?;
    let mut versions = Vec::new();
    for (i, scope) in scopes.iter().enumerate() {
        assert!(db.restore_local(scope)?.snapshot.is_none());
        let version = db.enqueue_with_snapshot(scope, id, &[i as u8], &[i as u8, 255], None)?;
        db.save_draft(scope, version, &format!("draft {i}"))?;
        versions.push(version);
    }
    db.ack(&scopes[0], id)?;
    assert!(
        db.save_draft(&scopes[1], versions[0], "wrong scope")
            .is_err()
    );
    drop(db);
    let db = Outbox::open(&path)?;
    for (i, scope) in scopes.iter().enumerate() {
        let state = db.restore_local(scope)?;
        assert_eq!(state.changes.len(), usize::from(i != 0));
        let snapshot = state.snapshot.unwrap();
        assert_eq!(snapshot.bytes, [i as u8, 255]);
        assert_eq!(snapshot.draft, Some(format!("draft {i}")));
        assert_eq!(snapshot.version, versions[i]);
    }
    Ok(())
}

#[test]
fn write_faults_roll_back_both_halves_and_preserve_previous_draft() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let db = Outbox::open(&path)?;
    let sql = Connection::open(&path)?;
    let scope = scope();
    // Fault injection at both write stages, including AFTER snapshot mutation.
    for (table, operation) in [("outbox", "INSERT"), ("outbox_local", "INSERT")] {
        sql.execute_batch(&format!("CREATE TRIGGER fault AFTER {operation} ON {table} BEGIN SELECT RAISE(FAIL, 'injected write failure'); END;"))?;
        assert!(
            db.enqueue_with_snapshot(&scope, Uuid::now_v7(), &[1], &[11], None)
                .is_err()
        );
        let state = db.restore_local(&scope)?;
        assert!(state.changes.is_empty() && state.snapshot.is_none());
        sql.execute_batch("DROP TRIGGER fault")?;
    }
    let version = db.enqueue_with_snapshot(&scope, Uuid::now_v7(), &[1], &[11], None)?;
    db.save_draft(&scope, version, "keep draft")?;
    let before = db.restore_local(&scope)?;
    sql.execute_batch("CREATE TRIGGER fault AFTER UPDATE ON outbox_local BEGIN SELECT RAISE(FAIL, 'injected write failure'); END;")?;
    assert!(
        db.enqueue_with_snapshot(&scope, Uuid::now_v7(), &[2], &[22], Some(version))
            .is_err()
    );
    assert!(db.save_draft(&scope, version, "failed draft").is_err());
    drop(db);
    assert_eq!(Outbox::open(&path)?.restore_local(&scope)?, before);
    Ok(())
}

#[test]
fn existing_legacy_queue_is_not_silently_given_a_snapshot() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("outbox.db");
    let db = Outbox::open(&path)?;
    let scope = scope();
    // Malformed disk fixture: a queue without its required snapshot. Production
    // has no packet-only writer; recovery must still fail closed on these bytes.
    Connection::open(&path)?.execute(
        "INSERT INTO outbox(server,user_id,page_id,change_id,update_data) VALUES (?1,?2,?3,?4,?5)",
        (
            &scope.server,
            scope.user_id,
            scope.page_id,
            Uuid::now_v7(),
            &[1u8][..],
        ),
    )?;
    let before = db.restore_local(&scope)?;
    let error = db
        .enqueue_with_snapshot(&scope, Uuid::now_v7(), &[2], &[22], None)
        .unwrap_err();
    assert!(error.to_string().contains("no matching local snapshot"));
    assert_eq!(db.restore_local(&scope)?, before);
    Ok(())
}
