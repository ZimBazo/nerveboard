use std::{collections::VecDeque, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use nerveboard_client::Client;
use nerveboard_core::{ApiError, ClientMessage, ServerMessage, Snapshot};
use nerveboard_outbox::StoredChange;
use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, sleep, sleep_until, timeout, timeout_at},
};
use uuid::Uuid;

use crate::{
    Draft,
    storage::{Storage, recover},
};

const RETRY_MIN: Duration = Duration::from_millis(250);
const RETRY_MAX: Duration = Duration::from_secs(8);
const TIMEOUT: Duration = Duration::from_secs(15);
// Allow fast typing over high-latency links while limiting work on a stale socket.
const WINDOW: usize = 16;

pub(super) enum Event {
    Snapshot {
        snapshot: Snapshot,
        recovered: usize,
        draft: Option<Draft>,
    },
    Rebase {
        reason: String,
        paused: oneshot::Sender<Arc<str>>,
    },
    Remote {
        revision: i64,
        update: Vec<u8>,
    },
    Confirmed(i64),
    Offline(String),
    Stopped(String),
}

pub(super) async fn run(
    client: Client,
    page_id: Uuid,
    changes: mpsc::UnboundedReceiver<ClientMessage>,
    events: mpsc::Sender<Event>,
    storage: Option<Storage>,
) {
    let mut connection = Connection {
        client,
        page_id,
        changes,
        events,
        storage: storage.as_ref(),
        unconfirmed: VecDeque::new(),
        initial: true,
        rejected: None,
        local_text: None,
    };
    if let Some(storage) = &storage {
        tokio::select! {
            error = storage.failed() => {
                let _ = connection.events.send(Event::Stopped(error)).await;
            }
            _ = connection.reconnect() => {}
        }
    } else {
        connection.reconnect().await;
    }
}

struct Connection<'a> {
    client: Client,
    page_id: Uuid,
    changes: mpsc::UnboundedReceiver<ClientMessage>,
    events: mpsc::Sender<Event>,
    storage: Option<&'a Storage>,
    unconfirmed: VecDeque<ClientMessage>,
    initial: bool,
    rejected: Option<Uuid>,
    local_text: Option<Arc<str>>,
}

impl Connection<'_> {
    async fn reconnect(&mut self) {
        let mut delay = RETRY_MIN;
        loop {
            let start = Instant::now();
            let Err(error) = self.session().await else {
                return;
            };
            if let Some(id) = self.rejected
                && !self.initial
            {
                if let Some(storage) = self.storage {
                    storage.reject(id);
                }
                let (paused, ready) = oneshot::channel();
                if self
                    .events
                    .send(Event::Rebase {
                        reason: error.to_string(),
                        paused,
                    })
                    .await
                    .is_err()
                {
                    return;
                }
                let Ok(text) = ready.await else { return };
                self.local_text = Some(text);
                self.initial = true;
                continue;
            }
            if permanent(&error) {
                let _ = self.events.send(Event::Stopped(error.to_string())).await;
                return;
            }
            if self
                .events
                .send(Event::Offline(error.to_string()))
                .await
                .is_err()
            {
                return;
            }
            if start.elapsed() >= RETRY_MAX {
                delay = RETRY_MIN;
            }
            sleep(delay).await;
            delay = (delay * 2).min(RETRY_MAX);
        }
    }

    async fn restore(&mut self, snapshot: &mut Snapshot) -> Result<Option<Draft>> {
        // The editor is paused. The FIFO database read includes every edit made
        // before the pause, including writes still waiting to reach the socket.
        let (mut changes, mut draft) = match self.storage {
            Some(storage) => storage.restore().await?,
            None => (Vec::new(), None),
        };
        while let Ok(change) = self.changes.try_recv() {
            self.unconfirmed.push_back(change);
        }
        if self.storage.is_none() {
            changes.extend(self.unconfirmed.drain(..).map(
                |ClientMessage::Push { change_id, update }| StoredChange {
                    id: change_id,
                    update,
                    rejected: self.rejected == Some(change_id),
                },
            ));
        }
        self.unconfirmed.clear();
        if !changes.is_empty() {
            if snapshot.page.archived && changes.iter().any(|change| change.rejected) {
                // After an archive rejection, every remaining update can only be recovered locally.
                for change in &mut changes {
                    change.rejected = true;
                }
            }
            let initial = std::mem::take(&mut snapshot.update);
            let recovery = tokio::task::spawn_blocking(move || recover(initial, changes)).await??;
            if let Some((ids, text)) = recovery.draft {
                let text = self.local_text.take().unwrap_or_else(|| text.into());
                draft = Some(match self.storage {
                    Some(storage) => storage.archive(ids, text).await?,
                    None => Draft::Text(text),
                });
            }
            snapshot.update = recovery.merged;
            self.unconfirmed = recovery.pending.into();
        }
        self.rejected = None;
        self.local_text = None;
        Ok(draft)
    }

    async fn session(&mut self) -> Result<()> {
        let mut socket = timeout(TIMEOUT, self.client.connect_page(self.page_id))
            .await
            .context("Connection timed out")??;
        match timeout(TIMEOUT, socket.recv())
            .await
            .context("Snapshot timed out")??
        {
            ServerMessage::Snapshot { mut snapshot } => {
                ensure!(
                    snapshot.page.id == self.page_id,
                    "Received snapshot of a different page"
                );
                let mut draft = None;
                if self.initial {
                    match self.restore(&mut snapshot).await {
                        Ok(saved) => draft = saved,
                        Err(error) => {
                            self.events
                                .send(Event::Stopped(format!("{error:#}")))
                                .await?;
                            return Ok(());
                        }
                    }
                }
                self.initial = false;
                self.events
                    .send(Event::Snapshot {
                        snapshot,
                        recovered: self.unconfirmed.len(),
                        draft,
                    })
                    .await?;
            }
            ServerMessage::Error { error } => return Err(error.into()),
            ServerMessage::Applied { .. } => bail!("Expected an initial snapshot"),
        }

        // A snapshot may already include some of these edits. Only their own
        // change IDs can confirm them. Replay the exact same deltas in order.
        let unconfirmed = &mut self.unconfirmed;
        let mut deadline = Instant::now() + TIMEOUT;
        let mut sent = 0;
        loop {
            while sent < unconfirmed.len().min(WINDOW) {
                timeout_at(deadline, socket.send(&unconfirmed[sent]))
                    .await
                    .context("Send timed out")??;
                sent += 1;
            }
            tokio::select! {
                next = self.changes.recv(), if unconfirmed.len() < WINDOW => {
                    let Some(push) = next else { return Ok(()) };
                    if unconfirmed.is_empty() {
                        deadline = Instant::now() + TIMEOUT;
                    }
                    // Save before sending, including on a partial socket write.
                    unconfirmed.push_back(push);
                }
                message = socket.recv() => match message? {
                    ServerMessage::Applied { change_id, revision, update } => {
                        let index = unconfirmed.iter().take(sent).position(|ClientMessage::Push { change_id: id, .. }| *id == change_id);
                        let event = if let Some(index) = index {
                            if let Some(storage) = self.storage {
                                storage.ack(change_id).await?;
                            }
                            unconfirmed.remove(index);
                            sent -= 1;
                            if index == 0 {
                                deadline = Instant::now() + TIMEOUT;
                            }
                            Event::Confirmed(revision)
                        } else {
                            Event::Remote { revision, update }
                        };
                        self.events.send(event).await?;
                    }
                    ServerMessage::Error { error } => {
                        // Only write responses are ordered. A handshake error must
                        // never retire a change that was not sent on this socket.
                        if sent > 0 && matches!(error.code.as_str(), "invalid_update" | "page_full" | "page_archived") {
                            let ClientMessage::Push { change_id, .. } = &unconfirmed[0];
                            self.rejected = Some(*change_id);
                        }
                        return Err(error.into());
                    }
                    ServerMessage::Snapshot { snapshot } => {
                        ensure!(snapshot.page.id == self.page_id, "Received snapshot of a different page");
                        self.events.send(Event::Snapshot { snapshot, recovered: 0, draft: None }).await?;
                    }
                },
                _ = sleep_until(deadline), if !unconfirmed.is_empty() => bail!("Change acknowledgement timed out"),
            }
        }
    }
}

fn permanent(error: &anyhow::Error) -> bool {
    if let Some(api) = error.downcast_ref::<ApiError>() {
        return !matches!(
            api.code.as_str(),
            "unavailable" | "internal_error" | "rate_limited"
        );
    }
    // A proxy can reject the HTTP upgrade without an API error body.
    matches!(
        error.root_cause().to_string().split_whitespace().nth(1),
        Some("401" | "403" | "404")
    )
}
