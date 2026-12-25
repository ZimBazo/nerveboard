//! Per-page WebSocket feed. PostgreSQL is the source of truth for both the
//! initial snapshot and any revisions missed by the in-process broadcast.

mod changes;

use std::time::Duration;

use axum::{
    Router,
    extract::{
        Path, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::Response,
    routing::get,
};
use nerveboard_core::{ApiError, ClientMessage, MAX_UPDATE_BYTES, Page, ServerMessage, Snapshot};
use sha2::{Digest, Sha256};
use tokio::{sync::broadcast::error::RecvError, time};
use uuid::Uuid;

use crate::{AppError, AppState, authenticate, space_role};

// The wire format is a JSON array, up to four bytes per u8 plus the envelope.
const MAX_MESSAGE_BYTES: usize = 4 * MAX_UPDATE_BYTES + 1024;
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const ACCESS_INTERVAL: Duration = Duration::from_secs(2);

pub fn routes() -> Router<AppState> {
    Router::new().route("/pages/{id}/sync", get(upgrade))
}

struct Subscription {
    state: AppState,
    user_id: Uuid,
    session_hash: [u8; 32],
    page_id: Uuid,
    space_id: Uuid,
}

async fn upgrade(
    State(state): State<AppState>,
    Path(page_id): Path<Uuid>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, AppError> {
    let user = authenticate(&state, &headers).await?;
    let space_id = sqlx::query_scalar("SELECT space_id FROM pages WHERE id = $1")
        .bind(page_id)
        .fetch_one(&state.pool)
        .await?;
    space_role(&state, user.id, space_id).await?;

    // authenticate has already validated the Bearer header. Retain only the
    // database key so an open socket can check the same session after logout.
    let (_, token) = headers
        .get(AUTHORIZATION)
        .and_then(|header| header.to_str().ok())
        .and_then(|header| header.split_once(' '))
        .ok_or_else(unauthorized)?;
    let subscription = Subscription {
        state,
        user_id: user.id,
        session_hash: Sha256::digest(token.as_bytes()).into(),
        page_id,
        space_id,
    };
    Ok(ws
        .max_frame_size(MAX_MESSAGE_BYTES)
        .max_message_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |mut socket| async move {
            if let Err(Disconnect::Rejected(err)) = subscription.run(&mut socket).await {
                if let Ok(json) = serde_json::to_string(&ServerMessage::Error { error: err.error })
                {
                    let _ = send(&mut socket, json).await;
                }
                let _ = time::timeout(WRITE_TIMEOUT, socket.send(Message::Close(None))).await;
            }
        }))
}

impl Subscription {
    // The composite FK on space_members also requires workspace membership.
    // Read grants, session and head in one statement, including on idle sockets.
    async fn authorized_page(&self) -> Result<Page, AppError> {
        let (valid, title, revision, archived): (bool, Option<String>, Option<i64>, Option<bool>) =
            sqlx::query_as(
                "SELECT EXISTS (SELECT 1 FROM sessions WHERE token_hash = $1
                            AND user_id = $2 AND expires_at > now()),
                    page.title, page.revision, page.archived
             FROM (VALUES (1)) AS anchor(n)
             LEFT JOIN (
                 SELECT p.title, p.revision, p.archived
                 FROM pages p JOIN space_members m ON m.space_id = p.space_id
                 WHERE p.id = $3 AND p.space_id = $4 AND m.user_id = $2
             ) AS page ON true",
            )
            .bind(self.session_hash.as_slice())
            .bind(self.user_id)
            .bind(self.page_id)
            .bind(self.space_id)
            .fetch_one(&self.state.pool)
            .await?;
        if !valid {
            return Err(unauthorized());
        }
        let (Some(title), Some(revision), Some(archived)) = (title, revision, archived) else {
            return Err(AppError::forbidden());
        };
        Ok(Page {
            id: self.page_id,
            space_id: self.space_id,
            title,
            revision,
            archived,
        })
    }

    async fn deliver(
        &self,
        socket: &mut WebSocket,
        message: ServerMessage,
    ) -> Result<(), Disconnect> {
        let json = serde_json::to_string(&message).map_err(|_| AppError::internal())?;
        // Validate after serialization and immediately before each write, even
        // for a buffered event, a replayed revision, or a duplicate ACK.
        self.authorized_page().await?;
        send(socket, json).await
    }

    async fn snapshot(&self) -> Result<Snapshot, AppError> {
        let (title, revision, archived, update) = sqlx::query_as(
            "SELECT title, revision, archived, snapshot FROM pages WHERE id = $1 AND space_id = $2",
        )
        .bind(self.page_id)
        .bind(self.space_id)
        .fetch_one(&self.state.pool)
        .await?;
        Ok(Snapshot {
            page: Page {
                id: self.page_id,
                space_id: self.space_id,
                title,
                revision,
                archived,
            },
            update: crate::resources::snapshot_update(update)?,
        })
    }

    async fn run(&self, socket: &mut WebSocket) -> Result<(), Disconnect> {
        // Subscribe first. Anything already reflected in this snapshot is
        // filtered out by the cursor, including delayed post-commit sends.
        let mut events = self.state.events.subscribe();
        let snapshot = self.snapshot().await?;
        let mut cursor = snapshot.page.revision;
        let mut metadata = snapshot.page.clone();
        self.deliver(socket, ServerMessage::Snapshot { snapshot })
            .await?;

        let mut check = time::interval(ACCESS_INTERVAL);
        check.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
        check.reset();
        loop {
            let reply = tokio::select! {
                frame = socket.recv() => {
                    let data = match frame {
                        Some(Ok(msg @ (Message::Text(_) | Message::Binary(_)))) => msg.into_data(),
                        Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                        _ => return Ok(()),
                    };
                    match serde_json::from_slice(&data) {
                        Ok(ClientMessage::Push { change_id, update }) => self.push(change_id, update).await?,
                        Err(_) => error("invalid_message", "Expected a JSON push message"),
                    }
                }
                event = events.recv() => match event {
                    Ok((id, msg @ ServerMessage::Applied { revision, .. }))
                        if id == self.page_id && revision > cursor => msg,
                    Ok(_) => continue,
                    Err(RecvError::Closed) => return Ok(()),
                    Err(RecvError::Lagged(_)) => {
                        // The channel is shared. Lost events may all concern other pages.
                        events = events.resubscribe();
                        let head = self.authorized_page().await?.revision;
                        self.replay(socket, &mut cursor, head).await?;
                        continue;
                    }
                },
                _ = check.tick() => {
                    let page = self.authorized_page().await?;
                    self.replay(socket, &mut cursor, page.revision).await?;
                    if page.title != metadata.title || page.archived != metadata.archived {
                        metadata = page.clone();
                        self.deliver(socket, ServerMessage::Snapshot {
                            snapshot: Snapshot { page, update: vec![] },
                        }).await?;
                    }
                    continue;
                }
            };

            if let ServerMessage::Applied { revision, .. } = reply {
                // Commits are ordered by the page lock, wakeups need not be.
                // A retry can also acknowledge an older revision directly.
                self.replay(socket, &mut cursor, revision - 1).await?;
                cursor = cursor.max(revision);
            }
            self.deliver(socket, reply).await?;
        }
    }

    async fn replay(
        &self,
        socket: &mut WebSocket,
        cursor: &mut i64,
        through: i64,
    ) -> Result<(), Disconnect> {
        while *cursor < through {
            // Bound memory and release the connection before any socket I/O.
            let rows = sqlx::query_as::<_, (i64, Uuid, Vec<u8>)>(
                "SELECT revision, change_id, update_data FROM page_changes
                 WHERE page_id = $1 AND revision > $2 AND revision <= $3
                 ORDER BY revision LIMIT 16",
            )
            .bind(self.page_id)
            .bind(*cursor)
            .bind(through)
            .fetch_all(&self.state.pool)
            .await
            .map_err(AppError::from)?;
            if rows.is_empty() {
                return Err(AppError::internal().into());
            }
            for (revision, change_id, update) in rows {
                if revision != *cursor + 1 {
                    return Err(AppError::internal().into());
                }
                self.deliver(
                    socket,
                    ServerMessage::Applied {
                        change_id,
                        revision,
                        update,
                    },
                )
                .await?;
                *cursor = revision;
            }
        }
        Ok(())
    }
}

enum Disconnect {
    Closed,
    Rejected(AppError),
}

impl From<AppError> for Disconnect {
    fn from(err: AppError) -> Self {
        Self::Rejected(err)
    }
}

async fn send(socket: &mut WebSocket, json: String) -> Result<(), Disconnect> {
    match time::timeout(WRITE_TIMEOUT, socket.send(Message::Text(json.into()))).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(Disconnect::Closed),
    }
}

fn unauthorized() -> AppError {
    AppError::new(
        StatusCode::UNAUTHORIZED,
        "unauthorized",
        "A valid session is required",
    )
}

fn error(code: &str, message: &str) -> ServerMessage {
    ServerMessage::Error {
        error: ApiError {
            code: code.into(),
            message: message.into(),
        },
    }
}
