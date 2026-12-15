use std::{fmt, sync::Arc};

use anyhow::{Context, Result, anyhow, bail, ensure};
use futures_util::{SinkExt, StreamExt};
use nerveboard_core::{ClientMessage, ServerMessage};
use reqwest::{Method, StatusCode, Upgraded, header};
use tokio::time::{Instant, timeout, timeout_at};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::{client::generate_key, derive_accept_key},
        protocol::Role,
    },
};
use uuid::Uuid;

use crate::{CONNECT_TIMEOUT, Client, REQUEST_TIMEOUT, redact};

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
        Ok(PageSocket {
            stream: WebSocketStream::from_raw_socket(upgraded, Role::Client, None).await,
            token: self.token.clone(),
            initial_deadline: Some(Instant::now() + REQUEST_TIMEOUT),
        })
    }
}

impl PageSocket {
    /// The server acknowledges accepted changes with `ServerMessage::Applied` on `recv`.
    pub async fn send(&mut self, message: &ClientMessage) -> Result<()> {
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
