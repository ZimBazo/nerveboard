use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use anyhow::Result;
use axum::{
    Router,
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    routing::get,
};
use nerveboard_client::Client;
use nerveboard_core::{ClientMessage, ServerMessage};
use nerveboard_live::{BlockAccess, BlockCommand};
use nerveboard_outbox::Outbox;
use sqlx::PgPool;
use tokio::{
    net::TcpListener,
    sync::{Notify, mpsc},
    task::JoinSet,
    time::{Duration, timeout},
};
use uuid::Uuid;

use crate::{
    live::{self, assert_blocks, command, insert, wait_for},
    pages, shared_space, with_server,
};

// This relay changes delivery only, never the real server's validation/ACK path.
// Record every actual Push; suppress the first ACK after PostgreSQL commits.
async fn forward(
    mut downstream: WebSocket,
    upstream: Client,
    page: Uuid,
    pushes: mpsc::UnboundedSender<ClientMessage>,
    mute: Arc<AtomicBool>,
    cut: Arc<Notify>,
) -> Result<()> {
    let (mut socket, snapshot) = pages::open(&upstream, page).await?;
    downstream
        .send(Message::Text(
            serde_json::to_string(&ServerMessage::Snapshot { snapshot })?.into(),
        ))
        .await?;
    loop {
        tokio::select! {
            biased;
            _ = cut.notified() => return Ok(()),
            message = downstream.recv() => {
                let Some(Ok(Message::Text(text))) = message else { return Ok(()); };
                let push: ClientMessage = serde_json::from_str(&text)?;
                pushes.send(push.clone())?;
                socket.send(&push).await?;
            }
            message = socket.recv() => {
                let message = message?;
                if !mute.load(Ordering::SeqCst) {
                    downstream.send(Message::Text(serde_json::to_string(&message)?.into())).await?;
                }
            }
        }
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn lost_ack_reconnect_retries_exact_packet_without_duplicate_and_keeps_history() -> Result<()>
{
    with_server(async |server| {
        let (alice, bob, space) = shared_space(&server.start().await?).await?;
        let page = alice.create_page(space.id, "Lost ACK").await?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let relay_origin = format!("http://{}", listener.local_addr()?);
        let (sent, mut pushes) = mpsc::unbounded_channel();
        let mute = Arc::new(AtomicBool::new(false));
        let muted = mute.clone();
        let cut = Arc::new(Notify::new());
        let disconnect = cut.clone();
        let upstream = alice.clone();
        let router = Router::new().route(
            &format!("/api/v1/pages/{}/sync", page.id),
            get(move |upgrade: WebSocketUpgrade| {
                let (client, sent, muted, cut) = (
                    upstream.clone(), sent.clone(), muted.clone(), disconnect.clone(),
                );
                async move {
                    upgrade.on_upgrade(move |socket| async move {
                        // An upstream disconnect deliberately closes this socket.
                        let _ = forward(socket, client, page.id, sent, muted, cut).await;
                    })
                }
            }),
        );
        let mut relay = JoinSet::new();
        relay.spawn(axum::serve(listener, router).into_future());
        let data = tempfile::tempdir()?;
        let path = data.path().join("alice.sqlite3");
        let mut scope = live::scope(&alice, page.id).await?;
        scope.server = relay_origin.clone();
        let left = live::open(
            Client::new(&relay_origin)?, &scope, &path, BlockAccess::ReadWrite,
        );
        let peer_scope = live::scope(&bob, page.id).await?;
        let right = live::open(
            bob.clone(), &peer_scope, &data.path().join("bob.sqlite3"), BlockAccess::ReadWrite,
        );
        wait_for([&left, &right], [0; 2]).await?;
        mute.store(true, Ordering::SeqCst);
        insert(&left, "p", 0, "мой🚲")?;
        let first = timeout(Duration::from_secs(5), pushes.recv()).await?.unwrap();
        // Push is exposed only after the atomic SQLite pair commits.
        let db = Outbox::open(&path)?;
        let disk = db.restore_local(&scope)?;
        let [original] = disk.changes.as_slice() else {
            panic!("missing durable packet")
        };
        assert_eq!(first, ClientMessage::Push {
            change_id: original.id, update: original.update.clone(),
        });
        let [peer] = wait_for([&right], [1]).await?;
        assert_blocks(&peer, &[("p", "мой🚲")]);
        assert!(!peer.blocks.unwrap().can_undo);
        let unconfirmed = left.state();
        assert_eq!(
            (unconfirmed.pending, unconfirmed.held, unconfirmed.revision), (1, 0, 0),
        );
        assert!(unconfirmed.error.is_none());
        assert_eq!(
            nerveboard_sync::blocks::Note::from_snapshot(
                &disk.snapshot.as_ref().unwrap().bytes,
            )?.blocks()?,
            unconfirmed.blocks.as_ref().unwrap().blocks.as_ref(),
        );
        assert_eq!(db.restore_local(&scope)?, disk);

        // The committed first ACK never reached Alice. Cut the relay socket,
        // retaining both LiveNotes, their histories and the original queue.
        cut.notify_one();
        mute.store(false, Ordering::SeqCst);
        let retry = timeout(Duration::from_secs(5), pushes.recv()).await?.unwrap();
        assert_eq!(retry, first);
        let states = wait_for([&left, &right], [1; 2]).await?;
        for state in &states {
            assert_blocks(state, &[("p", "мой🚲")]);
        }
        assert!(states[0].blocks.as_ref().unwrap().can_undo);
        assert!(!states[1].blocks.as_ref().unwrap().can_undo);
        assert!(db.restore_local(&scope)?.changes.is_empty());
        let pool = PgPool::connect_with(server.options.clone()).await?;
        let rows: Vec<(Uuid, Vec<u8>, i64)> = sqlx::query_as(
            "SELECT change_id, update_data, revision FROM page_changes WHERE page_id=$1 ORDER BY revision",
        ).bind(page.id).fetch_all(&pool).await?;
        assert_eq!(rows, [(original.id, original.update.clone(), 1)]);
        pool.close().await;

        command(&left, BlockCommand::Undo)?;
        let states = wait_for([&left, &right], [2; 2]).await?;
        for state in &states {
            assert_blocks(state, &[("p", "")]);
        }
        assert!(states[0].blocks.as_ref().unwrap().can_redo);
        command(&left, BlockCommand::Redo)?;
        let states = wait_for([&left, &right], [3; 2]).await?;
        for state in &states {
            assert_blocks(state, &[("p", "мой🚲")]);
        }
        assert!(db.restore_local(&scope)?.changes.is_empty());
        drop((left, right));
        relay.shutdown().await;
        Ok(())
    })
    .await
}
