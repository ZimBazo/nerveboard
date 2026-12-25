use std::{env, net::SocketAddr, path::Path, process, time::Duration};

use anyhow::{Context, Result, ensure};
use nerveboard_client::Client;
use nerveboard_core::ClientMessage;
use nerveboard_live::{BlockAccess, BlockCommand, LiveNote, LiveState};
use nerveboard_outbox::{Outbox, Scope};
use nerveboard_sync::blocks::{Editor, Note};
use sqlx::PgPool;
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
    process::Command,
    task::JoinSet,
    time::{sleep, timeout},
};
use uuid::Uuid;

use super::{
    live::{self, assert_blocks, command, insert, wait_for},
    login, pages, shared_space, with_server,
};

mod ack;

async fn wait_held(note: &LiveNote, count: usize) -> Result<LiveState> {
    timeout(Duration::from_secs(5), async {
        loop {
            let state = note.state();
            if !state.ready && state.held == count && state.draft_durable {
                return state;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .context("refusal did not become a durable held draft")
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn refusal_preserves_exact_tail_draft_and_other_scopes_after_reopen() -> Result<()> {
    with_server(async |server| {
        let (alice, bob, space) = shared_space(&server.start().await?).await?;
        let page = alice.create_page(space.id, "Held").await?;
        let other = alice.create_page(space.id, "Other scope").await?;
        let scope = live::scope(&bob, page.id).await?;
        alice
            .change_space_role(space.id, scope.user_id, nerveboard_core::Role::Viewer)
            .await?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("outbox.sqlite3");
        let db = Outbox::open(&path)?;
        let task = Uuid::now_v7();
        let mut version = None;
        let mut author = Editor::new(Note::new()?, 17)?;
        for index in 0..3 {
            let update = match index {
                0 => author.insert_task("p", 0, task)?,
                1 => author.insert("p", 1, " tail")?,
                _ => {
                    // A valid independent tail packet must not bypass rejection.
                    let mut independent = Editor::new(Note::new()?, 18)?;
                    let bytes = independent.insert("p", 0, "independent ")?;
                    author.apply(&bytes)?;
                    bytes
                }
            };
            version = Some(db.enqueue_with_snapshot(
                &scope,
                Uuid::now_v7(),
                &update,
                &author.note().snapshot()?,
                version,
            )?);
        }
        let original = db.restore_local(&scope)?;
        assert_eq!(original.changes.len(), 3);
        let decoys = [
            Scope {
                server: "http://127.0.0.1:9".into(),
                ..scope.clone()
            },
            Scope {
                user_id: alice.me().await?.id,
                ..scope.clone()
            },
            Scope {
                page_id: other.id,
                ..scope.clone()
            },
        ];
        let mut untouched = Vec::new();
        for (index, decoy) in decoys.iter().enumerate() {
            let mut editor = Editor::new(Note::new()?, 100 + index as u64)?;
            let update = editor.insert("p", 0, &format!("private scope {index}"))?;
            db.enqueue_with_snapshot(
                decoy,
                Uuid::now_v7(),
                &update,
                &editor.note().snapshot()?,
                None,
            )?;
            untouched.push(db.restore_local(decoy)?);
        }
        let before = alice.page(page.id).await?;
        let note = live::open(bob.clone(), &scope, &path, BlockAccess::ReadWrite);
        let held = wait_held(&note, 3).await?;
        assert!(!held.connected && held.error.is_some());
        assert_eq!((held.pending, held.held, held.revision), (3, 3, 0));
        assert_eq!(
            held.blocks.as_ref().unwrap().blocks.as_ref(),
            author.note().blocks()?
        );
        assert!(!held.blocks.as_ref().unwrap().can_undo); // Restored edits are not history.
        assert!(command(&note, BlockCommand::Undo).is_err());
        let Some(text) = held.draft else {
            panic!("missing readable draft")
        };
        assert!(
            text.contains(&format!("[task:{task}]"))
                && text.contains("independent ")
                && text.contains(" tail")
        );
        let durable = db.restore_local(&scope)?;
        assert_eq!(durable.changes.len(), original.changes.len());
        assert_eq!(
            durable.snapshot.as_ref().unwrap().bytes,
            original.snapshot.as_ref().unwrap().bytes
        );
        assert_eq!(
            durable.snapshot.as_ref().unwrap().draft.as_deref(),
            Some(text.as_ref())
        );
        for (index, (stored, initial)) in durable.changes.iter().zip(&original.changes).enumerate()
        {
            assert_eq!((stored.id, &stored.update), (initial.id, &initial.update));
            assert_eq!(stored.rejected, index == 0);
        }
        drop(note);
        let reopened = live::open(bob, &scope, &path, BlockAccess::ReadWrite);
        let state = wait_held(&reopened, 3).await?;
        assert_eq!((state.pending, state.held), (3, 3));
        assert!(
            !state.connected
                && state
                    .error
                    .as_deref()
                    .unwrap()
                    .contains("recorded server refusal")
        );
        assert_eq!(state.draft, Some(text));
        let blocks = state.blocks.unwrap();
        // A recorded refusal is a barrier: reopen only the replay prefix in the
        // Editor. The complete held state stays in the durable snapshot/draft.
        assert_eq!(
            blocks.blocks.as_ref(),
            Note::from_snapshot(&before.update)?.blocks()?
        );
        assert!(!blocks.can_undo && !blocks.can_redo && blocks.selection.is_none());
        assert_eq!(db.restore_local(&scope)?, durable);
        for (decoy, expected) in decoys.iter().zip(untouched) {
            assert_eq!(db.restore_local(decoy)?, expected);
        }
        assert_eq!(alice.page(page.id).await?, before);
        assert_eq!(alice.page(other.id).await?.page.revision, 0);
        let pool = PgPool::connect_with(server.options.clone()).await?;
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM page_changes")
            .fetch_one(&pool)
            .await?;
        assert_eq!(count, 0);
        pool.close().await;
        Ok(())
    })
    .await
}

// Run in a separate process for each login, with an explicit temporary profile.
async fn editor(origin: &str) -> Result<()> {
    let client = Client::new(origin)?;
    let session = login(&client, "alice@example.org".into()).await?;
    let scope = Scope {
        server: client.server_url().to_owned(),
        user_id: session.user.id,
        page_id: env::var("RECOVERY_PAGE")?.parse()?,
    };
    let path = env::var("RECOVERY_PROFILE")?;
    let note = live::open(
        client.with_token(&session.token),
        &scope,
        Path::new(&path),
        BlockAccess::ReadWrite,
    );
    let Ok(cut) = env::var("RECOVERY_DISCONNECT") else {
        let [state] = wait_for([&note], [5]).await?;
        let blocks = state.blocks.unwrap();
        assert_eq!(blocks.blocks.len(), 2);
        assert_eq!(blocks.blocks[0].text, "план!");
        assert_eq!(blocks.blocks[1].id, "p");
        assert_eq!(blocks.blocks[1].text, "мой ");
        assert!(!blocks.can_undo && !blocks.can_redo && blocks.selection.is_none());
        return Ok(());
    };

    let [state] = wait_for([&note], [1]).await?;
    assert_blocks(&state, &[("p", "план")]);
    let queue = Outbox::open(Path::new(&path))?;
    assert!(queue.restore_local(&scope)?.changes.is_empty());
    // Signal the parent only after the initial snapshot has been displayed.
    TcpStream::connect(cut).await?;
    timeout(Duration::from_secs(5), async {
        while note.state().connected {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .context("editor did not notice the network loss")?;
    let state = insert(&note, "p", 0, "мой ")?;
    let displayed = state.blocks.unwrap().displayed;
    let at = note
        .block_selection(displayed, ("p".into(), 4), ("p".into(), 4))?
        .head;
    let state = note.command(displayed, BlockCommand::Split { at })?;
    let tail = state.blocks.unwrap().blocks[1].id.clone();
    command(
        &note,
        BlockCommand::MoveBefore {
            block: tail.clone(),
            before: Some("p".into()),
        },
    )?;
    let offline = note.state();
    assert!(offline.ready && !offline.connected);
    assert_eq!((offline.pending, offline.held), (3, 0));
    assert!(offline.error.is_some()); // The disconnect remains visible while editing offline.
    assert_blocks(&offline, &[(&tail, "план"), ("p", "мой ")]);

    // Commands return before commit. Observe the entire atomic FIFO+snapshot
    // from another connection before terminating without destructors.
    timeout(Duration::from_secs(5), async {
        loop {
            let local = queue.restore_local(&scope)?;
            if local.changes.len() == 3 {
                assert!(local.changes.iter().all(|c| !c.rejected));
                assert_eq!(
                    Note::from_snapshot(&local.snapshot.unwrap().bytes)?.blocks()?,
                    offline.blocks.as_ref().unwrap().blocks.as_ref()
                );
                break;
            }
            sleep(Duration::from_millis(10)).await;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("offline edit was not committed to SQLite")??;
    process::exit(0);
}

async fn run_editor(
    data: &Path,
    scope: &Scope,
    relay: &TcpListener,
    upstream: SocketAddr,
    disconnect: bool,
) -> Result<()> {
    let cut = TcpListener::bind("127.0.0.1:0").await?;
    let mut command = Command::new(env::current_exe()?);
    command
        .kill_on_drop(true)
        .args([
            "--ignored",
            "--exact",
            "recovery::offline_edit_survives_restart",
        ])
        .env("RECOVERY_PROFILE", data.join("outbox.sqlite3"))
        .env("RECOVERY_ORIGIN", &scope.server)
        .env("RECOVERY_PAGE", scope.page_id.to_string())
        .env_remove("RECOVERY_DISCONNECT");
    if disconnect {
        command.env("RECOVERY_DISCONNECT", cut.local_addr()?.to_string());
    }

    // Both processes see the same origin. Stop forwarding Alice's connections
    // and retries after the signal, keeping the port reserved until relaunch.
    let mut links = JoinSet::new();
    let output = command.output();
    tokio::pin!(output);
    let result = loop {
        tokio::select! {
            result = &mut output => break result?,
            signal = cut.accept(), if disconnect => {
                signal?;
                links.shutdown().await;
                break output.await?;
            }
            accepted = relay.accept() => {
                let (mut incoming, _) = accepted?;
                links.spawn(async move {
                    let mut server = TcpStream::connect(upstream).await?;
                    copy_bidirectional(&mut incoming, &mut server).await
                });
            }
        }
    };
    ensure!(result.status.success(), "editor failed: {result:?}");
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn offline_edit_survives_restart() -> Result<()> {
    if let Ok(origin) = env::var("RECOVERY_ORIGIN") {
        return editor(&origin).await;
    }
    with_server(async |server| {
        let (alice, bob, space) = shared_space(&server.start().await?).await?;
        let page = alice.create_page(space.id, "Recovery").await?;
        pages::insert_text(&bob, page.id, "p", 0, "план").await?;
        let data = tempfile::tempdir()?;
        let relay = TcpListener::bind("127.0.0.1:0").await?;
        let upstream = server.listener.local_addr()?;
        let scope = Scope {
            server: format!("http://{}", relay.local_addr()?),
            user_id: alice.me().await?.id,
            page_id: page.id,
        };
        run_editor(data.path(), &scope, &relay, upstream, true).await?;
        let queue = Outbox::open(&data.path().join("outbox.sqlite3"))?;
        let pending = queue.restore_local(&scope)?;
        assert_eq!(pending.changes.len(), 3);
        let offline = Note::from_snapshot(&pending.snapshot.as_ref().unwrap().bytes)?.blocks()?;

        // Bob edits the old server text while Alice's process is gone.
        pages::insert_text(&bob, page.id, "p", 4, "!").await?;
        // Restart the real router/pool as well as the client process; retain the
        // reserved endpoint, PostgreSQL schema and exact temporary SQLite file.
        let restarted = server.start().await?;
        let session = login(&restarted, "bob@example.org".into()).await?;
        let bob = restarted.with_token(&session.token);
        let (mut observer, before) = pages::open(&bob, page.id).await?;
        assert_eq!(before.page.revision, 2);
        assert_eq!(
            Note::from_snapshot(&before.update)?
                .block("p")?
                .unwrap()
                .text,
            "план!"
        );
        assert_eq!(queue.restore_local(&scope)?, pending);

        run_editor(data.path(), &scope, &relay, upstream, false).await?;
        for (index, change) in pending.changes.iter().enumerate() {
            assert_eq!(
                pages::applied(&mut observer, index as i64 + 3).await?,
                ClientMessage::Push {
                    change_id: change.id,
                    update: change.update.clone()
                }
            );
        }
        let acked = queue.restore_local(&scope)?;
        assert!(acked.changes.is_empty());
        assert_eq!(acked.snapshot, pending.snapshot);
        let saved = bob.page(page.id).await?;
        assert_eq!(saved.page.revision, 5);
        let mut expected = offline;
        expected[0].text.push('!');
        assert_eq!(Note::from_snapshot(&saved.update)?.blocks()?, expected);
        let db = PgPool::connect_with(server.options.clone()).await?;
        for change in &pending.changes {
            let rows: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT update_data FROM page_changes WHERE page_id=$1 AND change_id=$2",
            )
            .bind(page.id)
            .bind(change.id)
            .fetch_all(&db)
            .await?;
            assert_eq!(rows, std::slice::from_ref(&change.update));
        }
        db.close().await;
        Ok(())
    })
    .await
}
