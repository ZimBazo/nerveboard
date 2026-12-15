use std::{fmt, sync::Arc};

use anyhow::{Context, Result, anyhow, bail, ensure};
use futures_util::{SinkExt, StreamExt};
use nerveboard_core::{
    ApiError, ClientMessage, MAX_SNAPSHOT_BYTES, MAX_UPDATE_BYTES, ServerMessage,
};
use reqwest::{Method, StatusCode, Upgraded, header};
use tokio::time::{Instant, timeout, timeout_at};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::{client::generate_key, derive_accept_key},
        protocol::{Role, WebSocketConfig},
    },
};
use uuid::Uuid;

use crate::{CONNECT_TIMEOUT, Client, REQUEST_TIMEOUT, redact};

// Each JSON array entry takes up to four bytes including the comma. Leave
// room for the page metadata even when the snapshot fills a single frame.
const MAX_MESSAGE_BYTES: usize = 4 * MAX_SNAPSHOT_BYTES + 16 * 1024;

/// One page subscription. The first `recv` delivers the initial snapshot.
pub struct PageSocket {
    stream: WebSocketStream<Upgraded>,
    token: Option<Arc<str>>,
    initial_deadline: Option<Instant>,
}

impl fmt::Debug for PageSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PageSocket").finish_non_exhaustive()
    }
}

impl Client {
    /// Open WS over HTTP or WSS over HTTPS, with the same TLS and auth as the API.
    pub async fn connect_page(&self, page_id: Uuid) -> Result<PageSocket> {
        // Let reqwest handle the upgrade so auth stays sensitive even at trace level
        // and HTTP failures return the complete ApiError before we switch protocols.
        let key = generate_key();
        let request = self
            .request(Method::GET, &format!("/pages/{page_id}/sync"))?
            .header(header::CONNECTION, "Upgrade")
            .header(header::UPGRADE, "websocket")
            .header(header::SEC_WEBSOCKET_VERSION, "13")
            .header(header::SEC_WEBSOCKET_KEY, &key)
            .timeout(CONNECT_TIMEOUT);
        let response = self.send(request).await?;
        ensure!(
            response.status() == StatusCode::SWITCHING_PROTOCOLS,
            "Expected WebSocket upgrade, received HTTP {}",
            response.status()
        );
        let headers = response.headers();
        let contains = |name, expected: &str| {
            headers
                .get_all(name)
                .iter()
                .filter_map(|v| v.to_str().ok())
                .flat_map(|v| v.split(','))
                .any(|v| v.trim().eq_ignore_ascii_case(expected))
        };
        let accept = derive_accept_key(key.as_bytes());
        ensure!(
            contains(header::CONNECTION, "upgrade")
                && contains(header::UPGRADE, "websocket")
                && headers
                    .get(header::SEC_WEBSOCKET_ACCEPT)
                    .is_some_and(|v| v == accept.as_str())
                && !headers.contains_key(header::SEC_WEBSOCKET_PROTOCOL)
                && !headers.contains_key(header::SEC_WEBSOCKET_EXTENSIONS),
            "Invalid WebSocket handshake"
        );

        let upgraded = timeout(CONNECT_TIMEOUT, response.upgrade())
            .await
            .context("WebSocket upgrade timed out")??;
        let config = WebSocketConfig::default()
            .max_frame_size(Some(MAX_MESSAGE_BYTES))
            .max_message_size(Some(MAX_MESSAGE_BYTES));
        Ok(PageSocket {
            stream: WebSocketStream::from_raw_socket(upgraded, Role::Client, Some(config)).await,
            token: self.token.clone(),
            initial_deadline: Some(Instant::now() + REQUEST_TIMEOUT),
        })
    }
}

impl PageSocket {
    /// The server acknowledges accepted changes with `ServerMessage::Applied` on `recv`.
    pub async fn send(&mut self, message: &ClientMessage) -> Result<()> {
        let ClientMessage::Push { update, .. } = message;
        if update.len() > MAX_UPDATE_BYTES {
            // An oversized JSON frame can close the connection before the server
            // can return its permanent error (including on outbox replay).
            return Err(ApiError {
                code: "invalid_update".into(),
                message: "Invalid update size".into(),
            }
            .into());
        }
        let text = serde_json::to_string(message)?;
        timeout(REQUEST_TIMEOUT, self.stream.send(Message::text(text)))
            .await
            .context("Page update send timed out")??;
        Ok(())
    }

    /// After the initial snapshot an idle page may have no messages indefinitely.
    pub async fn recv(&mut self) -> Result<ServerMessage> {
        if let Some(deadline) = self.initial_deadline {
            let result = timeout_at(deadline, self.read_message())
                .await
                .context("Initial page snapshot timed out")?;
            self.initial_deadline = None;
            result
        } else {
            self.read_message().await
        }
    }

    async fn read_message(&mut self) -> Result<ServerMessage> {
        while let Some(frame) = self.stream.next().await {
            match frame? {
                Message::Text(text) => {
                    let mut message = serde_json::from_str(&text)
                        .map_err(|_| anyhow!("Invalid page sync JSON message"))?;
                    if let ServerMessage::Error { error } = &mut message {
                        redact(error, self.token.as_deref());
                    }
                    return Ok(message);
                }
                // Tungstenite queues the pong and flushes it on the next read.
                Message::Ping(_) | Message::Pong(_) => continue,
                Message::Close(_) => {
                    let _ = timeout(CONNECT_TIMEOUT, self.stream.flush()).await;
                    break;
                }
                _ => bail!("Expected a text message from page sync"),
            }
        }
        bail!("Page sync connection closed")
    }
}

#[cfg(test)]
#[tokio::test]
async fn full_snapshot_and_update_fit_and_an_oversized_push_stays_local() -> Result<()> {
    use nerveboard_core::{Page, Snapshot};
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async_with_config;

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let client = Client::new(&format!("http://{}", listener.local_addr()?))?;
    let id = Uuid::now_v7();
    let peer = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let limit = 4 * MAX_UPDATE_BYTES + 1024;
        let config = WebSocketConfig::default()
            .max_frame_size(Some(limit))
            .max_message_size(Some(limit));
        let mut ws = accept_async_with_config(stream, Some(config))
            .await
            .unwrap();
        let snapshot = Snapshot {
            page: Page {
                id,
                space_id: Uuid::nil(),
                title: "🚲".repeat(250),
                revision: i64::MAX,
                archived: false,
            },
            update: vec![255; MAX_SNAPSHOT_BYTES],
        };
        let json = serde_json::to_string(&ServerMessage::Snapshot { snapshot }).unwrap();
        ws.send(Message::text(json)).await.unwrap();
        let frame = ws.next().await.unwrap().unwrap();
        let ClientMessage::Push { update, .. } =
            serde_json::from_str(frame.to_text().unwrap()).unwrap();
        assert_eq!(update.len(), MAX_UPDATE_BYTES);
    });

    let mut socket = client.connect_page(id).await?;
    let ServerMessage::Snapshot { snapshot } = socket.recv().await? else {
        panic!("expected snapshot")
    };
    assert_eq!(snapshot.update.len(), MAX_SNAPSHOT_BYTES);
    assert!(snapshot.update.iter().all(|&byte| byte == 255));
    let push = |size| ClientMessage::Push {
        change_id: Uuid::now_v7(),
        update: vec![255; size],
    };
    let err = socket.send(&push(MAX_UPDATE_BYTES + 1)).await.unwrap_err();
    assert_eq!(
        err.downcast_ref::<ApiError>().unwrap().code,
        "invalid_update"
    );
    socket.send(&push(MAX_UPDATE_BYTES)).await?;
    timeout(REQUEST_TIMEOUT, peer).await??;
    Ok(())
}
