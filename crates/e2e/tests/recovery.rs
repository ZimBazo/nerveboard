use std::{
    env,
    net::SocketAddr,
    panic::AssertUnwindSafe,
    path::Path,
    process::{self, Command},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use futures_util::FutureExt;
use nerveboard_client::Client;
use nerveboard_core::{AddMember, LoginRequest, RegisterRequest, Role, Session};
use nerveboard_live::{LiveNote, LiveState};
use nerveboard_sync::Note;
use sqlx::{AssertSqlSafe, Executor, PgPool, postgres::PgConnectOptions};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
    runtime::Handle,
    task::{JoinSet, spawn_blocking},
    time::{sleep, timeout},
};
use uuid::Uuid;

const PASSWORD: &str = "network test password";

async fn wait(note: &LiveNote, ready: impl Fn(&LiveState) -> bool) -> Result<LiveState> {
    timeout(Duration::from_secs(10), async {
        loop {
            let state = note.state();
            if ready(&state) {
                return state;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .with_context(|| format!("timed out waiting for the editor, got {:?}", note.state()))
}

async fn synced(note: &LiveNote, text: &str, revision: i64) -> Result<()> {
    let state = wait(note, |s| s.ready && s.connected && s.pending == 0).await?;
    assert_eq!(state.text, text);
    assert_eq!(state.revision, revision);
    Ok(())
}

async fn register(client: &Client, name: &str) -> Result<Session> {
    client
        .register(&RegisterRequest {
            display_name: name.into(),
            email: format!("{name}@example.org").to_lowercase(),
            password: PASSWORD.into(),
        })
        .await
}

// Each invocation starts a fresh editor process, with a new session for the same user.
async fn editor(phase: &str) -> Result<()> {
    let addr: SocketAddr = env::var("RECOVERY_ADDR")?.parse()?;
    let page: Uuid = env::var("RECOVERY_PAGE")?.parse()?;
    let url = format!("http://{addr}");
    let client = Client::new(&url)?;
    let session = client
        .login(&LoginRequest {
            email: "alice@example.org".into(),
            password: PASSWORD.into(),
        })
        .await?;
    let runtime = Handle::current();
    let open =
        |client: Client| LiveNote::open_persistent(client, page, &runtime, &url, session.user.id);
    if phase != "offline" {
        let note = open(client.with_token(&session.token));
        return synced(&note, "мой план!", 3).await;
    }

    // Forward just Alice's WebSocket. Closing both ends also prevents retries
    // while Bob continues to reach the same real server directly.
    let relay = TcpListener::bind("127.0.0.1:0").await?;
    let proxied = Client::new(&format!("http://{}", relay.local_addr()?))?;
    let mut link = JoinSet::new();
    link.spawn(async move {
        let (mut downstream, _) = relay.accept().await?;
        let mut upstream = TcpStream::connect(addr).await?;
        copy_bidirectional(&mut downstream, &mut upstream).await
    });
    let alice = open(proxied.with_token(&session.token));
    synced(&alice, "", 0).await?;
    alice.edit("план".into())?;
    synced(&alice, "план", 1).await?;
    link.shutdown().await;
    wait(&alice, |s| s.ready && !s.connected).await?;
    alice.edit("мой план".into())?;
    let offline = alice.state();
    assert!(!offline.connected && offline.pending == 1);
    assert_eq!(offline.text, "мой план");

    // Bob's restore and ACK go through the same FIFO SQLite writer, after
    // Alice's asynchronous save. His scope must not pick up her pending edit.
    let bob = client
        .login(&LoginRequest {
            email: "bob@example.org".into(),
            password: PASSWORD.into(),
        })
        .await?;
    let peer = LiveNote::open_persistent(
        client.with_token(&bob.token),
        page,
        &runtime,
        &url,
        bob.user.id,
    );
    synced(&peer, "план", 1).await?;
    peer.edit("план!".into())?;
    synced(&peer, "план!", 2).await?;
    assert_eq!(alice.state().pending, 1);
    process::exit(0); // Leave the SQLite writer and offline editor open.
}

async fn scenario(db: &PgPool, data: &Path) -> Result<()> {
    nerveboard_server::migrate(db).await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let mut server = JoinSet::new();
    server.spawn(axum::serve(listener, nerveboard_server::app(db.clone())).into_future());
    let client = Client::new(&format!("http://{addr}"))?;
    let alice = client.with_token(&register(&client, "Alice").await?.token);
    let bob = register(&client, "Bob").await?;
    let workspace = alice.create_workspace("Company").await?;
    let space = alice.create_space(workspace.id, "Delivery").await?;
    let member = AddMember {
        email: bob.user.email,
        role: Role::Member,
    };
    alice.add_workspace_member(workspace.id, &member).await?;
    alice.add_space_member(space.id, &member).await?;
    let page = alice.create_page(space.id, "Recovery").await?;

    for (phase, revision, text) in [
        ("offline", 2, "план!"),
        ("recover", 3, "мой план!"),
        ("reopen", 3, "мой план!"),
    ] {
        let mut command = Command::new(env::current_exe()?);
        command
            .args(["--ignored", "--exact", "offline_edit_survives_restart"])
            .env("NERVEBOARD_DATA_DIR", data)
            .env("RECOVERY_ADDR", addr.to_string())
            .env("RECOVERY_PAGE", page.id.to_string())
            .env("RECOVERY_PHASE", phase);
        let output = spawn_blocking(move || command.output()).await??;
        ensure!(output.status.success(), "{phase} failed: {output:?}");
        let saved = alice.page(page.id).await?;
        assert_eq!(saved.page.revision, revision, "{phase}");
        assert_eq!(Note::from_snapshot(&saved.update)?.text(), text, "{phase}");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn offline_edit_survives_restart() -> Result<()> {
    if let Ok(phase) = env::var("RECOVERY_PHASE") {
        return editor(&phase).await;
    }
    let url = env::var("TEST_DATABASE_URL")
        .context("Set TEST_DATABASE_URL to a PostgreSQL test database")?;
    let schema = format!("nerveboard_e2e_{}", Uuid::now_v7().simple());
    let options = url
        .parse::<PgConnectOptions>()?
        .options([("search_path", &schema)]);
    ensure!(
        (url.starts_with("postgres://") || url.starts_with("postgresql://"))
            && options.get_database().is_some_and(|name| !name.is_empty()),
        "TEST_DATABASE_URL must name a PostgreSQL test database"
    );
    let db = PgPool::connect_with(options).await?;
    let path: String = sqlx::query_scalar("SHOW search_path")
        .fetch_one(&db)
        .await?;
    ensure!(path == schema, "PostgreSQL did not select the test schema");
    let data = tempfile::tempdir()?;
    db.execute(AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .await?;
    let run = scenario(&db, data.path());
    let result = AssertUnwindSafe(timeout(Duration::from_secs(60), run))
        .catch_unwind()
        .await;
    db.execute(AssertSqlSafe(format!("DROP SCHEMA {schema} CASCADE")))
        .await?;
    db.close().await;
    data.close()?;
    match result {
        Ok(result) => result.context("recovery scenario exceeded 60 seconds")?,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}
