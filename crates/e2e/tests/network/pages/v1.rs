use anyhow::{Context, Result};
use nerveboard_core::{AddMember, MAX_SNAPSHOT_BYTES, MAX_UPDATE_BYTES};
use sqlx::PgPool;

use super::*;

pub(super) async fn no_message(socket: &mut PageSocket) {
    assert!(
        timeout(Duration::from_millis(100), socket.recv())
            .await
            .is_err()
    );
}

async fn change_count(pool: &PgPool, page: Uuid) -> Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM page_changes WHERE page_id = $1")
            .bind(page)
            .fetch_one(pool)
            .await?,
    )
}

fn near_full_snapshot() -> Result<Vec<u8>> {
    let mut seed = Editor::new(Note::new()?, 1)?;
    let target = MAX_SNAPSHOT_BYTES - 1024;
    loop {
        let snapshot = seed.note().snapshot()?;
        let gap = target - snapshot.len();
        if gap <= 128 {
            return Ok(snapshot);
        }
        let n = (gap - 64).min(MAX_UPDATE_BYTES / 2);
        seed.insert("p", 0, &"a".repeat(n))?;
    }
}

#[test]
fn competing_v1_fixture_fits_each_author_but_not_the_union() -> Result<()> {
    let snapshot = near_full_snapshot()?;
    let mut left = Editor::new(Note::from_snapshot(&snapshot)?, 2)?;
    let mut right = Editor::new(Note::from_snapshot(&snapshot)?, 3)?;
    let accepted = left.insert("p", 0, &"x".repeat(800))?;
    let refused = right.insert("p", 0, &"y".repeat(800))?;
    let saved = nerveboard_sync::blocks::merge_snapshot(&snapshot, &accepted)?;
    assert!(matches!(
        nerveboard_sync::blocks::merge_snapshot(&saved, &refused),
        Err(nerveboard_sync::Error::SnapshotTooLarge { .. })
    ));
    left.insert("p", 0, "!")?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn refusals_do_not_write_or_broadcast_and_dedup_keeps_original_revision() -> Result<()> {
    with_server(async |server| {
        let (alice, bob, space) = shared_space(&server.start().await?).await?;
        let pool = PgPool::connect_with(server.options.clone()).await?;
        let page = alice.create_page(space.id, "V1 validation").await?;
        let (mut a, initial) = open(&alice, page.id).await?;
        let (mut b, _) = open(&bob, page.id).await?;
        let mut left = Editor::new(Note::from_snapshot(&initial.update)?, 1)?;
        let mut missing = Editor::new(Note::new()?, 2)?;
        missing.insert("p", 0, "dependency")?;
        let incomplete = missing.insert("p", 1, "dependent")?;
        for bytes in [
            vec![],
            vec![0xff],
            // Valid Yjs V1 Y.Text "default", not the block schema.
            b"\x01\x01\x7e\x00\x04\x01\x07default\x01x\x00".to_vec(),
            incomplete,
        ] {
            a.send(&push(bytes)).await?;
            expect_socket_error(&mut a, "invalid_update").await?;
            assert_eq!(alice.page(page.id).await?, initial);
            assert_eq!(change_count(&pool, page.id).await?, 0);
            no_message(&mut b).await;
        }
        // PageSocket rejects oversized bytes locally; server exact/+1 limits
        // are exercised by the non-DB server validation tests.
        super::super::expect_error(
            a.send(&push(vec![0; MAX_UPDATE_BYTES + 1])).await,
            "invalid_update",
        );
        assert_eq!(alice.page(page.id).await?, initial);
        assert_eq!(change_count(&pool, page.id).await?, 0);
        no_message(&mut b).await;

        let first = push(left.insert("p", 0, "Я🚲")?);
        a.send(&first).await?;
        assert_eq!(applied(&mut a, 1).await?, first);
        assert_eq!(applied(&mut b, 1).await?, first);
        // A real structural packet, not a full-text fixture or legacy adapter.
        let (_, split) = left.split("p", 1)?;
        let second = push(split);
        a.send(&second).await?;
        assert_eq!(applied(&mut a, 2).await?, second);
        assert_eq!(applied(&mut b, 2).await?, second);
        let saved = alice.page(page.id).await?;
        assert_eq!(
            Note::from_snapshot(&saved.update)?.blocks()?,
            left.note().blocks()?
        );
        a.send(&first).await?;
        assert_eq!(applied(&mut a, 1).await?, first);
        no_message(&mut b).await;
        let ClientMessage::Push { change_id, .. } = first;
        let conflicting = ClientMessage::Push {
            change_id,
            update: Editor::new(Note::new()?, 3)?.insert("p", 0, "different")?,
        };
        a.send(&conflicting).await?;
        expect_socket_error(&mut a, "change_conflict").await?;
        assert_eq!(alice.page(page.id).await?, saved);
        assert_eq!(change_count(&pool, page.id).await?, 2);
        no_message(&mut b).await;
        // The observer's next event is exactly the next committed change.
        let marker = push(left.insert("p", 0, "!")?);
        a.send(&marker).await?;
        assert_eq!(applied(&mut a, 3).await?, marker);
        assert_eq!(applied(&mut b, 3).await?, marker);
        Ok(())
    })
    .await
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn competing_v1_updates_refuse_page_full_without_write_or_broadcast() -> Result<()> {
    with_server(async |server| {
        let (alice, bob, space) = shared_space(&server.start().await?).await?;
        let pool = PgPool::connect_with(server.options.clone()).await?;
        let page = alice.create_page(space.id, "Full v1 page").await?;
        // Seed only this test page with a validated v1 snapshot at revision zero.
        sqlx::query("UPDATE pages SET snapshot = $2 WHERE id = $1")
            .bind(page.id)
            .bind(near_full_snapshot()?)
            .execute(&pool)
            .await?;
        let (mut a, initial) = open(&alice, page.id).await?;
        let (mut b, _) = open(&bob, page.id).await?;
        let mut left = Editor::new(Note::from_snapshot(&initial.update)?, 2)?;
        let mut right = Editor::new(Note::from_snapshot(&initial.update)?, 3)?;
        // Both fit locally; after the first commit their union does not.
        let accepted = push(left.insert("p", 0, &"x".repeat(800))?);
        let refused = push(right.insert("p", 0, &"y".repeat(800))?);
        a.send(&accepted).await?;
        assert_eq!(applied(&mut a, 1).await?, accepted);
        assert_eq!(applied(&mut b, 1).await?, accepted);
        let saved = alice.page(page.id).await?;
        for _ in 0..2 {
            b.send(&refused).await?;
            expect_socket_error(&mut b, "page_full").await?;
            assert_eq!(alice.page(page.id).await?, saved);
            assert_eq!(change_count(&pool, page.id).await?, 1);
            no_message(&mut a).await;
        }
        let marker = push(left.insert("p", 0, "!")?);
        a.send(&marker).await?;
        assert_eq!(applied(&mut a, 2).await?, marker);
        assert_eq!(applied(&mut b, 2).await?, marker);
        Ok(())
    })
    .await
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn push_and_duplicate_ack_recheck_grants_and_session_after_page_lock_wait() -> Result<()> {
    with_server(async |server| {
        let client = server.start().await?;
        let (alice, _, space) = shared_space(&client).await?;
        let pool = PgPool::connect_with(server.options.clone()).await?;
        for (index, (revocation, duplicate)) in [
            ("space_role", true),
            ("workspace_role", true),
            ("membership", true),
            ("session", true),
            ("space_role", false),
            ("workspace_role", false),
            ("membership", false),
            ("session", false),
        ]
        .into_iter()
        .enumerate()
        {
            let session = register(&client, &format!("Race{index}")).await?;
            let bob = client.with_token(&session.token);
            let grant = AddMember {
                email: session.user.email.clone(),
                role: Role::Member,
            };
            alice
                .add_workspace_member(space.workspace_id, &grant)
                .await?;
            alice.add_space_member(space.id, &grant).await?;
            let page = alice.create_page(space.id, "Authorization race").await?;
            let (mut socket, initial) = open(&bob, page.id).await?;
            let (mut observer, _) = open(&alice, page.id).await?;
            let mut writer = Editor::new(Note::from_snapshot(&initial.update)?, 1)?;
            let first = push(writer.insert("p", 0, "accepted")?);
            socket.send(&first).await?;
            assert_eq!(applied(&mut socket, 1).await?, first);
            assert_eq!(applied(&mut observer, 1).await?, first);
            let saved = alice.page(page.id).await?;

            let mut lock = pool.begin().await?;
            let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                .fetch_one(&mut *lock)
                .await?;
            sqlx::query("SELECT id FROM pages WHERE id = $1 FOR NO KEY UPDATE")
                .bind(page.id)
                .execute(&mut *lock)
                .await?;
            let pending = if duplicate {
                first
            } else {
                push(writer.insert("p", 0, "unsaved")?)
            };
            socket.send(&pending).await?;
            // Wait for the actual lock wait, not a timing guess. At this point
            // the initial session/role checks have succeeded on this push.
            timeout(Duration::from_secs(5), async {
                loop {
                    let waiting: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                         WHERE $1 = ANY(pg_blocking_pids(pid))
                           AND query LIKE 'SELECT snapshot, archived FROM pages%')",
                    )
                    .bind(pid)
                    .fetch_one(&pool)
                    .await?;
                    if waiting {
                        return Ok::<_, sqlx::Error>(());
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .context("push never reached the page lock")??;
            match revocation {
                "space_role" => {
                    alice
                        .change_space_role(space.id, session.user.id, Role::Viewer)
                        .await?;
                }
                "workspace_role" => {
                    alice
                        .change_workspace_role(space.workspace_id, session.user.id, Role::Viewer)
                        .await?;
                }
                "membership" => {
                    alice.remove_space_member(space.id, session.user.id).await?;
                }
                "session" => {
                    bob.logout().await?;
                }
                _ => unreachable!(),
            }
            lock.commit().await?;
            expect_socket_error(
                &mut socket,
                if revocation == "session" {
                    "unauthorized"
                } else {
                    "forbidden"
                },
            )
            .await?;
            assert_eq!(alice.page(page.id).await?, saved);
            assert_eq!(change_count(&pool, page.id).await?, 1);
            no_message(&mut observer).await;
        }
        Ok(())
    })
    .await
}
