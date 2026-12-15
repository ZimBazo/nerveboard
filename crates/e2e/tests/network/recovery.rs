use std::{env, net::SocketAddr, path::Path, process, time::Duration};

use anyhow::{Context, Result, ensure};
use nerveboard_client::Client;
use nerveboard_core::ClientMessage;
use nerveboard_live::LiveNote;
use nerveboard_outbox::{Outbox, Scope};
use nerveboard_sync::Note;
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
    process::Command,
    runtime::Handle,
    task::JoinSet,
    time::{sleep, timeout},
};

use super::{live::wait_for, login, pages, shared_space, with_server};

// Run in a separate process for each login. Only these processes have a test data directory.
async fn editor(origin: &str) -> Result<()> {
    let client = Client::new(origin)?;
    let session = login(&client, "alice@example.org".into()).await?;
    let scope = Scope {
        server: client.server_url().to_owned(),
        user_id: session.user.id,
        page_id: env::var("RECOVERY_PAGE")?.parse()?,
    };
    let note = LiveNote::open_persistent(
        client.with_token(&session.token),
        scope.page_id,
        &Handle::current(),
        &scope.server,
        scope.user_id,
    );
    let Ok(cut) = env::var("RECOVERY_DISCONNECT") else {
        return wait_for([&note], [("мой план!", 3)]).await;
    };

    wait_for([&note], [("план", 1)]).await?;
    let queue = Outbox::at_default_path()?;
    assert!(queue.pending(&scope)?.is_empty());
    // Signal the parent only after the initial snapshot has been displayed.
    TcpStream::connect(cut).await?;
    timeout(Duration::from_secs(5), async {
        while note.state().connected {
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .context("editor did not notice the network loss")?;
    note.edit("мой план".into())?;
    let offline = note.state();
    assert!(offline.ready && !offline.connected);
    assert_eq!(offline.pending, 1);
    assert_eq!(offline.text, "мой план");

    // edit() returns before the background writer commits. Observe the actual
    // row from another SQLite connection before terminating without destructors.
    timeout(Duration::from_secs(5), async {
        while queue.pending(&scope)?.is_empty() {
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
        .env("NERVEBOARD_DATA_DIR", data)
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
        pages::write_note(&bob, page.id, "план").await?;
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
        let pending = queue.pending(&scope)?;
        assert_eq!(pending.len(), 1);
        let (change_id, update) = pending.into_iter().next().unwrap();

        // Bob edits the old server text while Alice's process is gone.
        pages::write_note(&bob, page.id, "план!").await?;
        let (mut observer, before) = pages::open(&bob, page.id).await?;
        assert_eq!(before.page.revision, 2);
        assert_eq!(Note::from_snapshot(&before.update)?.text(), "план!");

        run_editor(data.path(), &scope, &relay, upstream, false).await?;
        assert_eq!(
            pages::applied(&mut observer, 3).await?,
            ClientMessage::Push { change_id, update }
        );
        assert!(queue.pending(&scope)?.is_empty());
        let saved = bob.page(page.id).await?;
        assert_eq!(saved.page.revision, 3);
        assert_eq!(Note::from_snapshot(&saved.update)?.text(), "мой план!");
        Ok(())
    })
    .await
}
