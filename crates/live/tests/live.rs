use std::time::Duration;

use anyhow::Result;
use futures_util::{SinkExt, StreamExt};
use nerveboard_client::Client;
use nerveboard_core::{ApiError, ClientMessage, MAX_UPDATE_BYTES, Page, ServerMessage, Snapshot};
use nerveboard_live::{EditError, LiveNote, LiveState};
use nerveboard_outbox::{Outbox, Scope};
use tokio::{
    net::{TcpListener, TcpStream},
    runtime::Handle,
    time::{self, timeout},
};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};
use uuid::Uuid;

const LIMIT: Duration = Duration::from_secs(5);
type Socket = WebSocketStream<TcpStream>;

#[path = "live/blocks.rs"]
mod blocks;

struct Server {
    listener: TcpListener,
    page: Uuid,
}

impl Server {
    async fn accept(&self) -> Result<Socket> {
        let (tcp, _) = timeout(LIMIT, self.listener.accept()).await??;
        Ok(timeout(LIMIT, accept_async(tcp)).await??)
    }

    fn snapshot_frame(&self, revision: i64, update: Vec<u8>) -> Result<Message> {
        let page = Page {
            id: self.page,
            space_id: Uuid::nil(),
            title: String::new(),
            revision,
            archived: false,
        };
        frame(&ServerMessage::Snapshot {
            snapshot: Snapshot { page, update },
        })
    }

    async fn snapshot(&self, revision: i64, update: Vec<u8>) -> Result<Socket> {
        let mut socket = self.accept().await?;
        socket.send(self.snapshot_frame(revision, update)?).await?;
        Ok(socket)
    }
}

fn frame(message: &ServerMessage) -> Result<Message> {
    Ok(Message::text(serde_json::to_string(message)?))
}

async fn send(socket: &mut Socket, message: ServerMessage) -> Result<()> {
    socket.send(frame(&message)?).await?;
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
