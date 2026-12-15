use std::{env, fs, process::Command, time::Duration};

use anyhow::Result;
use futures_util::{SinkExt, StreamExt};
use nerveboard_client::Client;
use nerveboard_core::{ApiError, ClientMessage, MAX_UPDATE_BYTES, Page, ServerMessage, Snapshot};
use nerveboard_live::{Draft, EditError, LiveNote, LiveState, UndoDraft};
use nerveboard_outbox::{Outbox, Scope};
use nerveboard_sync::Note;
use tokio::{
    net::{TcpListener, TcpStream},
    runtime::Handle,
    time::{self, timeout},
};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};
use uuid::Uuid;

const LIMIT: Duration = Duration::from_secs(5);
type Socket = WebSocketStream<TcpStream>;

struct Server {
    listener: TcpListener,
    page: Uuid,
}

impl Server {
    async fn open() -> Result<(Self, LiveNote)> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let client = Client::new(&format!("http://{}", listener.local_addr()?))?;
        let page = Uuid::now_v7();
        let live = LiveNote::open(client, page, &Handle::current());
        Ok((Self { listener, page }, live))
    }

    async fn accept(&self) -> Result<Socket> {
        let (tcp, _) = timeout(LIMIT, self.listener.accept()).await??;
        Ok(timeout(LIMIT, accept_async(tcp)).await??)
    }

    async fn snapshot(&self, revision: i64, update: Vec<u8>) -> Result<Socket> {
        let mut socket = self.accept().await?;
        let page = Page {
            id: self.page,
            space_id: Uuid::nil(),
            title: String::new(),
            revision,
            archived: false,
        };
        send(
            &mut socket,
            ServerMessage::Snapshot {
                snapshot: Snapshot { page, update },
            },
        )
        .await?;
        Ok(socket)
    }
}

async fn send(socket: &mut Socket, message: ServerMessage) -> Result<()> {
    socket
        .send(Message::text(serde_json::to_string(&message)?))
        .await?;
    Ok(())
}

async fn push(socket: &mut Socket) -> Result<(Uuid, Vec<u8>)> {
    let frame = timeout(LIMIT, socket.next())
        .await?
        .expect("socket closed")?;
    let ClientMessage::Push { change_id, update } = serde_json::from_str(frame.to_text()?)?;
    Ok((change_id, update))
}

async fn applied(
    socket: &mut Socket,
    revision: i64,
    (change_id, update): (Uuid, Vec<u8>),
) -> Result<()> {
    send(
        socket,
        ServerMessage::Applied {
            change_id,
            revision,
            update,
        },
    )
    .await
}

async fn wait(live: &LiveNote, predicate: impl Fn(&LiveState) -> bool) -> LiveState {
    timeout(LIMIT, async {
        loop {
            let state = live.state();
            if predicate(&state) {
                return state;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("Last state: {:?}", live.state()))
}

#[tokio::test]
async fn typing_before_paint_keeps_unseen_remote_text_and_undo_is_local() -> Result<()> {
    let (server, live) = Server::open().await?;
    assert!(!live.state().ready);
    assert!(live.edit("too early".into()).is_err());
    assert!(live.undo().is_err());

    let mut peer = Note::new();
    peer.edit("план")?;
    let mut socket = server.snapshot(1, peer.snapshot()?).await?;
    let initial = wait(&live, |s| s.ready).await;
    assert_eq!(initial.text, "план");
    live.undo()?;
    live.edit(initial.text.clone())?;
    assert_eq!(live.version(), initial.version);

    let remote = peer.edit("план 🚲")?.unwrap();
    applied(&mut socket, 2, (Uuid::now_v7(), remote)).await?;
    // The UI has detected an update but has not rendered it yet.
    timeout(LIMIT, async {
        while live.version() == initial.version {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    live.edit("мой план".into())?;
    let merged = live.state();
    assert_eq!(merged.text, "мой план 🚲");
    assert_eq!(merged.pending, 1);
    assert_eq!(merged.version, live.version());

    let edit = push(&mut socket).await?;
    peer.apply(&edit.1)?;
    assert_eq!(peer.text(), merged.text);
    applied(&mut socket, 3, edit).await?;
    live.undo()?;
    assert_eq!(live.state().text, "план 🚲");
    let undo = push(&mut socket).await?;
    peer.apply(&undo.1)?;
    applied(&mut socket, 4, undo).await?;
    let synced = wait(&live, |s| s.pending == 0).await;
    assert_eq!(synced.revision, 4);
    assert_eq!(synced.text, peer.text());
    Ok(())
}

#[tokio::test]
async fn reconnect_merges_offline_edits_and_retries_a_committed_push_with_its_original_id()
-> Result<()> {
    let (server, live) = Server::open().await?;
    let mut peer = Note::new();
    peer.edit("план")?;
    let mut socket = server.snapshot(1, peer.snapshot()?).await?;
    wait(&live, |s| s.ready).await;
    live.edit("мой план".into())?;
    let lost = push(&mut socket).await?;
    peer.apply(&lost.1)?;
    drop(socket); // Committed at revision 2, but the acknowledgement was lost.

    let disconnected = wait(&live, |s| !s.connected).await;
    assert!(disconnected.ready && disconnected.error.is_some());
    live.edit("мой план!".into())?;
    let offline = live.state();
    assert_eq!(offline.text, "мой план!");
    assert_eq!(offline.pending, 2);
    assert!(offline.version > disconnected.version);

    peer.edit("мой новый план")?;
    let mut socket = server.snapshot(3, peer.snapshot()?).await?;
    assert_eq!(push(&mut socket).await?, lost);
    let later = push(&mut socket).await?;
    assert_ne!(later.0, lost.0);
    applied(&mut socket, 2, lost).await?;
    let joined = wait(&live, |s| s.connected && s.pending == 1).await;
    assert_eq!(joined.revision, 3);
    assert_eq!(joined.text, "мой новый план!");
    assert!(joined.error.is_none());
    peer.apply(&later.1)?;
    applied(&mut socket, 4, later).await?;
    assert_eq!(wait(&live, |s| s.pending == 0).await.text, peer.text());
    live.undo()?;
    assert_eq!(live.state().text, "мой новый план");
    Ok(())
}

#[tokio::test]
async fn silent_socket_cannot_hold_a_push_forever() -> Result<()> {
    let (server, live) = Server::open().await?;
    let mut socket = server.snapshot(0, vec![]).await?;
    wait(&live, |s| s.ready).await;
    live.edit("first".into())?;
    let missing = push(&mut socket).await?;
    time::pause();
    time::advance(Duration::from_secs(20)).await;
    time::resume();
    wait(&live, |s| !s.connected).await;
    let mut retry = server.snapshot(0, vec![]).await?;
    assert_eq!(push(&mut retry).await?, missing);
    applied(&mut retry, 1, missing).await?;
    assert_eq!(wait(&live, |s| s.pending == 0).await.text, "first");
    Ok(())
}

#[tokio::test]
async fn forbidden_stops_retrying_and_keeps_the_local_text_visible() -> Result<()> {
    let (server, live) = Server::open().await?;
    let mut socket = server.snapshot(0, vec![]).await?;
    wait(&live, |s| s.ready).await;
    live.edit("draft".into())?;
    push(&mut socket).await?;
    let error = ApiError {
        code: "forbidden".into(),
        message: "Read only".into(),
    };
    send(&mut socket, ServerMessage::Error { error }).await?;
    let denied = wait(&live, |s| s.error.is_some()).await;
    assert!(!denied.ready && !denied.connected);
    assert_eq!(denied.text, "draft");
    assert!(denied.error.unwrap().contains("Read only"));
    assert!(live.edit("more".into()).is_err());
    time::pause();
    assert!(
        timeout(Duration::from_secs(30), server.listener.accept())
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn dropping_the_editor_cancels_an_incomplete_handshake() -> Result<()> {
    let (server, live) = Server::open().await?;
    let mut socket = server.accept().await?;
    drop(live);
    let closed = timeout(LIMIT, socket.next()).await?;
    assert!(matches!(
        closed,
        None | Some(Err(_) | Ok(Message::Close(_)))
    ));
    Ok(())
}

#[tokio::test]
async fn oversized_paste_leaves_replica_pending_changes_and_undo_intact() -> Result<()> {
    let (server, live) = Server::open().await?;
    let mut socket = server.snapshot(0, vec![]).await?;
    wait(&live, |s| s.ready).await;
    live.edit("первая".into())?;
    let first = push(&mut socket).await?;
    let before = live.state();
    let error = live.edit("я".repeat(MAX_UPDATE_BYTES)).unwrap_err();
    assert!(matches!(
        error.downcast_ref::<EditError>(),
        Some(EditError::UpdateTooLarge { .. })
    ));
    assert_eq!(live.state(), before);
    live.undo()?;
    assert_eq!(live.state().text, "");
    let inverse = push(&mut socket).await?;
    let mut peer = Note::new();
    peer.apply(&first.1)?;
    peer.apply(&inverse.1)?;
    assert_eq!(peer.text(), "");
    applied(&mut socket, 1, first).await?;
    applied(&mut socket, 2, inverse).await?;
    wait(&live, |s| s.pending == 0).await;
    live.edit("исправлено".into())?;
    peer.apply(&push(&mut socket).await?.1)?;
    assert_eq!(peer.text(), "исправлено");
    Ok(())
}

async fn persistent_server() -> Result<Option<(Server, Scope, Outbox)>> {
    // Set the data directory only for the child process, never for parallel tests.
    if env::var_os("NERVEBOARD_DRAFT_TEST").is_none() {
        let dir = env::temp_dir().join(format!("nerveboard-live-{}", Uuid::now_v7()));
        fs::create_dir(&dir)?;
        let result = Command::new(env::current_exe()?)
            .args(["--exact", std::thread::current().name().unwrap()])
            .env("NERVEBOARD_DRAFT_TEST", "1")
            .env("NERVEBOARD_DATA_DIR", &dir)
            .output()?;
        fs::remove_dir_all(dir)?;
        assert!(result.status.success(), "{result:?}");
        return Ok(None);
    }

    let server = Server {
        listener: TcpListener::bind("127.0.0.1:0").await?,
        page: Uuid::now_v7(),
    };
    let scope = Scope {
        server: format!("http://{}", server.listener.local_addr()?),
        page_id: server.page,
        user_id: Uuid::now_v7(),
    };
    Ok(Some((server, scope, Outbox::at_default_path()?)))
}

fn open_persistent(scope: &Scope) -> Result<LiveNote> {
    Ok(LiveNote::open_persistent(
        Client::new(&scope.server)?,
        scope.page_id,
        &Handle::current(),
        &scope.server,
        scope.user_id,
    ))
}

#[tokio::test]
async fn oversized_undo_recovers_concurrent_text_and_keeps_syncing() -> Result<()> {
    let Some((server, scope, db)) = persistent_server().await? else {
        return Ok(());
    };
    let rejected = Uuid::now_v7();
    db.enqueue(&scope, rejected, &Note::new().edit("older")?.unwrap())?;
    let prior = db.archive(&scope, &[rejected], "older")?;
    let live = open_persistent(&scope)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    wait(&live, |s| s.ready).await;
    let mut peer = Note::new();
    let first = "я".repeat(MAX_UPDATE_BYTES / 4);
    let last = "🚲".repeat(MAX_UPDATE_BYTES / 8 + 1);
    let original = format!("{first}{last}");
    for (revision, text) in [(1, &first), (2, &original)] {
        live.edit(text.clone())?;
        let edit = push(&mut socket).await?;
        peer.apply(&edit.1)?;
        applied(&mut socket, revision, edit).await?;
    }
    wait(&live, |s| s.pending == 0).await;

    // The other author inserted text in the middle while we cleared the note.
    live.edit(String::new())?;
    let clear = push(&mut socket).await?;
    let merged = format!("{first}чужое{last}");
    let insert = peer.edit(&merged)?.unwrap();
    applied(&mut socket, 3, (Uuid::now_v7(), insert)).await?;
    let before = wait(&live, |s| s.revision == 3).await;
    assert_eq!(before.text, "чужое");
    assert_eq!(before.pending, 1);
    assert_eq!(before.draft, Some(Draft::File(prior.clone())));

    let error = live.undo().unwrap_err();
    assert!(matches!(
        error.downcast_ref::<EditError>(),
        Some(EditError::UpdateTooLarge { .. })
    ));
    let UndoDraft(text) = error.downcast::<UndoDraft>()?;
    let copy = prior.with_file_name("copy.txt");
    fs::write(&copy, text)?;
    assert!(fs::read_to_string(copy)? == merged);
    assert_eq!(fs::read_to_string(prior)?, "older");
    assert_eq!(live.state(), before);
    assert_eq!(db.pending(&scope)?, std::slice::from_ref(&clear));

    live.edit("чужое!".into())?;
    let next = push(&mut socket).await?;
    assert!(next.1.len() <= MAX_UPDATE_BYTES);
    assert_eq!(db.pending(&scope)?, [clear.clone(), next.clone()]);
    peer.apply(&clear.1)?;
    peer.apply(&next.1)?;
    assert_eq!(peer.text(), "чужое!");
    applied(&mut socket, 4, clear).await?;
    applied(&mut socket, 5, next).await?;
    assert_eq!(wait(&live, |s| s.pending == 0).await.text, peer.text());
    live.undo()?;
    let undo = push(&mut socket).await?;
    peer.apply(&undo.1)?;
    assert_eq!(peer.text(), "чужое");
    applied(&mut socket, 6, undo).await?;
    assert_eq!(wait(&live, |s| s.pending == 0).await.text, peer.text());
    assert!(db.pending(&scope)?.is_empty());
    Ok(())
}

#[tokio::test]
async fn archiving_a_note_preserves_unconfirmed_edits_in_one_local_draft() -> Result<()> {
    let Some((server, scope, db)) = persistent_server().await? else {
        return Ok(());
    };
    let live = open_persistent(&scope)?;
    let mut writer = server.snapshot(0, vec![]).await?;
    wait(&live, |state| state.ready).await;
    live.edit("Локальный текст".into())?;
    let first = push(&mut writer).await?;
    let local = "Локальный текст и ещё одна правка";
    live.edit(local.into())?;
    let second = push(&mut writer).await?;
    assert_eq!(db.pending(&scope)?, [first, second]);
    send(
        &mut writer,
        ServerMessage::Error {
            error: ApiError {
                code: "page_archived".into(),
                message: "Page is archived".into(),
            },
        },
    )
    .await?;
    drop(writer);
    wait(&live, |state| !state.ready).await;

    let mut reader = server.accept().await?;
    send(
        &mut reader,
        ServerMessage::Snapshot {
            snapshot: Snapshot {
                page: Page {
                    id: server.page,
                    space_id: Uuid::nil(),
                    title: "Plan".into(),
                    revision: 0,
                    archived: true,
                },
                update: vec![],
            },
        },
    )
    .await?;
    let archived = wait(&live, |state| state.ready && state.draft.is_some()).await;
    assert!(archived.page.unwrap().archived);
    assert!(archived.text.is_empty());
    assert_eq!(archived.pending, 0);
    let Some(Draft::File(path)) = archived.draft else {
        panic!("expected saved draft")
    };
    assert_eq!(fs::read_to_string(path)?, local);
    assert!(db.pending(&scope)?.is_empty());
    assert!(live.edit("Another edit".into()).is_err());
    assert!(
        timeout(Duration::from_millis(100), reader.next())
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn rejected_edits_leave_recoverable_drafts_and_never_replay_after_reopen() -> Result<()> {
    let Some((server, scope, db)) = persistent_server().await? else {
        return Ok(());
    };
    // Older builds allowed a large edit and subsequent edits that depend on it.
    // An unrelated valid change on either side must retain its original ID.
    let mut source = Note::new();
    let first = (Uuid::now_v7(), source.edit("start")?.unwrap());
    db.enqueue(&scope, first.0, &first.1)?;
    let big = format!("start{}", "x".repeat(MAX_UPDATE_BYTES + 1));
    db.enqueue(&scope, Uuid::now_v7(), &source.edit(&big)?.unwrap())?;
    let local = format!("{big}end");
    db.enqueue(&scope, Uuid::now_v7(), &source.edit(&local)?.unwrap())?;
    let last = (Uuid::now_v7(), Note::new().edit("other")?.unwrap());
    db.enqueue(&scope, last.0, &last.1)?;

    let live = open_persistent(&scope)?;
    let mut socket = server.snapshot(0, vec![]).await?;
    let restored = wait(&live, |s| s.ready).await;
    assert_eq!(restored.pending, 2);
    assert_eq!(push(&mut socket).await?, first);
    assert_eq!(push(&mut socket).await?, last);
    let Some(Draft::File(path)) = restored.draft else {
        panic!("expected draft")
    };
    assert!(fs::read_to_string(&path)?.contains(&local));
    let mut peer = Note::new();
    peer.apply(&first.1)?;
    peer.apply(&last.1)?;
    applied(&mut socket, 1, first).await?;
    applied(&mut socket, 2, last).await?;
    assert_eq!(wait(&live, |s| s.pending == 0).await.text, peer.text());

    for code in ["page_full", "invalid_update"] {
        let local = format!("{}-{code}", peer.text());
        live.edit(local.clone())?;
        push(&mut socket).await?;
        live.edit(format!("{local}!"))?;
        send(
            &mut socket,
            ServerMessage::Error {
                error: ApiError {
                    code: code.into(),
                    message: "refused".into(),
                },
            },
        )
        .await?;
        let paused = wait(&live, |s| !s.ready).await;
        assert_eq!(paused.draft, Some(Draft::Text(format!("{local}!").into())));
        socket = server.snapshot(2, peer.snapshot()?).await?;
        let synced = wait(&live, |s| s.ready).await;
        assert_eq!(synced.text, peer.text());
        assert_eq!(synced.pending, 0);
        assert!(db.pending(&scope)?.is_empty());
        let Some(Draft::File(path)) = synced.draft else {
            panic!("expected draft")
        };
        assert_eq!(fs::read_to_string(path)?, format!("{local}!"));
    }
    drop(live);
    drop(socket);
    let live = open_persistent(&scope)?;
    let mut socket = server.snapshot(2, peer.snapshot()?).await?;
    let state = wait(&live, |s| s.ready).await;
    assert_eq!(state.pending, 0);
    assert!(state.draft.is_some());
    assert!(live.edit(big).is_err());
    live.edit("new edit".into())?;
    let edit = push(&mut socket).await?;
    assert_eq!(db.pending(&scope)?, std::slice::from_ref(&edit));
    peer.apply(&edit.1)?;
    assert_eq!(peer.text(), "new edit");
    applied(&mut socket, 3, edit).await?;
    wait(&live, |s| s.pending == 0).await;
    assert!(fs::read_to_string(path)?.contains(&local));
    Ok(())
}
