use std::{collections::VecDeque, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use nerveboard_client::Client;
use nerveboard_core::{ApiError, ClientMessage, ServerMessage, Snapshot};
use nerveboard_outbox::LocalState;
use nerveboard_sync::blocks;
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{Instant, sleep, sleep_until, timeout, timeout_at},
};
use uuid::Uuid;

use crate::{
    BlockAccess, BlockStorage, Draft,
    recovery::{RecoveryStop, readable, recover_blocks},
};

const RETRY_MIN: Duration = Duration::from_millis(250);
const RETRY_MAX: Duration = Duration::from_secs(8);
const TIMEOUT: Duration = Duration::from_secs(15);
const READ_ONLY: &str = "Block queue held: note is read only or archived";

pub(super) enum Event {
    Snapshot {
        snapshot: Snapshot,
        recovered: usize,
        draft: Option<Draft>,
        held: usize,
        blocked: Option<String>,
        draft_durable: bool,
    },
    PauseBlocks {
        reason: String,
        paused: oneshot::Sender<Arc<str>>,
    },
    DraftSaved,
    Rejection(Arc<LocalState>),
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
    storage: Option<BlockStorage>,
    access: watch::Receiver<BlockAccess>,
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
        barrier: None,
        access,
        held: 0,
        blocked: None,
    };
    if let Some(storage) = &storage {
        tokio::select! {
            biased;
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
    storage: Option<&'a BlockStorage>,
    unconfirmed: VecDeque<ClientMessage>,
    initial: bool,
    rejected: Option<Uuid>,
    barrier: Option<Uuid>,
    access: watch::Receiver<BlockAccess>,
    held: usize,
    blocked: Option<String>,
}

impl Connection<'_> {
    async fn reconnect(&mut self) {
        let mut delay = RETRY_MIN;
        loop {
            let start = Instant::now();
            let Err(error) = self.session().await else {
                return;
            };
            if let Some(head) = self.rejected {
                if let Err(error) = self.pause_blocks(head, error.to_string()).await {
                    let _ = self.events.send(Event::Stopped(format!("{error:#}"))).await;
                }
                return;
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

    async fn pause_blocks(&self, head: Uuid, reason: String) -> Result<()> {
        // The refusal was queued to disk directly in the receive branch, before
        // any await. Only the owner can close input; wait for its signal before
        // queuing the FIFO read, so it includes ALL commands accepted meanwhile.
        if let Some(storage) = self.storage {
            storage.flush().await?;
        }
        let (paused, ready) = oneshot::channel();
        self.events
            .send(Event::PauseBlocks { reason, paused })
            .await?;
        let text = ready.await?;
        if let Some(storage) = self.storage {
            let local = storage.review_rejection(head, Some(text)).await?;
            self.events.send(Event::Rejection(Arc::new(local))).await?;
        }
        Ok(())
    }

    async fn restore_blocks(&mut self, snapshot: &mut Snapshot) -> Result<RestoredDraft> {
        let Some(storage) = self.storage else {
            return Ok(RestoredDraft::default());
        };
        let local = storage.restore_page(Some(snapshot.page.space_id)).await?;
        if !local.changes.is_empty() && local.snapshot.is_none() {
            self.held = local.changes.len();
            self.blocked = Some(
                "Existing queue has no matching local snapshot; use a separate v1 profile".into(),
            );
            return Ok(RestoredDraft::default());
        }
        let writable = *self.access.borrow() == BlockAccess::ReadWrite && !snapshot.page.archived;
        let server = snapshot.update.clone();
        let restored =
            tokio::task::spawn_blocking(move || restore_block_fifo(&server, local, writable))
                .await??;
        snapshot.update = restored.snapshot;
        self.unconfirmed = restored.replay;
        self.held = restored.held;
        self.blocked = restored.blocked;
        self.barrier = restored.barrier;
        Ok(restored.draft)
    }

    async fn session(&mut self) -> Result<()> {
        let mut socket = timeout(TIMEOUT, self.client.connect_page(self.page_id))
            .await
            .context("Connection timed out")??;
        let mut archived;
        match timeout(TIMEOUT, socket.recv())
            .await
            .context("Snapshot timed out")??
        {
            ServerMessage::Snapshot { mut snapshot } => {
                ensure!(
                    snapshot.page.id == self.page_id,
                    "Received snapshot of a different page"
                );
                let mut restored = RestoredDraft::default();
                if self.initial {
                    let result = self.restore_blocks(&mut snapshot).await;
                    match result {
                        Ok(saved) => restored = saved,
                        Err(error) => {
                            self.events
                                .send(Event::Stopped(format!("{error:#}")))
                                .await?;
                            return Ok(());
                        }
                    }
                }
                self.initial = false;
                archived = snapshot.page.archived;
                self.events
                    .send(Event::Snapshot {
                        snapshot,
                        recovered: self.unconfirmed.len() + self.held,
                        draft: restored.draft,
                        held: self.held,
                        blocked: self.blocked.clone(),
                        draft_durable: restored.durable,
                    })
                    .await?;
                // Expose the readable copy before trying the draft write. If it
                // fails, the owner retains that text but never calls it durable.
                if let Some((version, text)) = restored.save
                    && let Some(storage) = self.storage
                {
                    storage.save_draft(version, text).await?;
                    self.events.send(Event::DraftSaved).await?;
                }
            }
            ServerMessage::Error { error } => return Err(error.into()),
            ServerMessage::Applied { .. } => bail!("Expected an initial snapshot"),
        }

        // A snapshot may already include some of these edits. Only their own
        // change IDs can confirm them. Replay the exact same deltas in order.
        let unconfirmed = &mut self.unconfirmed;
        let mut deadline = Instant::now() + TIMEOUT;
        let mut sent = 0;
        // Never pipeline past a potential refusal.
        let window = 1;
        loop {
            if self.blocked.is_some() && unconfirmed.is_empty() {
                // The last prefix ACK has committed. The editor has been closed
                // to input since the blocked snapshot; no more socket work.
                if let (Some(storage), Some(head)) = (self.storage, self.barrier) {
                    let event = match storage.review_rejection(head, None).await {
                        Ok(local) => Event::Rejection(Arc::new(local)),
                        Err(error) => Event::Stopped(format!("{error:#}")),
                    };
                    self.events.send(event).await?;
                }
                return Ok(());
            }
            while sent < unconfirmed.len().min(window) {
                if archived || *self.access.borrow() != BlockAccess::ReadWrite {
                    self.events.send(Event::Stopped(READ_ONLY.into())).await?;
                    return Ok(());
                }
                if let Some(error) = self.storage.and_then(BlockStorage::error) {
                    self.events.send(Event::Stopped(error)).await?;
                    return Ok(());
                }
                timeout_at(deadline, socket.send(&unconfirmed[sent]))
                    .await
                    .context("Send timed out")??;
                sent += 1;
            }
            tokio::select! {
                next = self.changes.recv(), if self.blocked.is_none() && unconfirmed.len() < window => {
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
                        if sent > 0 {
                            let ClientMessage::Push { change_id, .. } = &unconfirmed[0];
                            self.rejected = Some(*change_id);
                            if let Some(storage) = self.storage {
                                // Submit before yielding: drop/abort must not lose
                                // the server refusal and silently retry on reopen.
                                storage.reject(*change_id);
                            }
                        }
                        return Err(error.into());
                    }
                    ServerMessage::Snapshot { snapshot } => {
                        ensure!(snapshot.page.id == self.page_id, "Received snapshot of a different page");
                        archived = snapshot.page.archived;
                        self.events.send(Event::Snapshot {
                            snapshot, recovered: 0, draft: None, held: self.held,
                            blocked: self.blocked.clone(), draft_durable: false,
                        }).await?;
                    }
                },
                _ = sleep_until(deadline), if !unconfirmed.is_empty() => bail!("Change acknowledgement timed out"),
            }
        }
    }
}

struct RestoredBlocks {
    snapshot: Vec<u8>,
    replay: VecDeque<ClientMessage>,
    held: usize,
    blocked: Option<String>,
    barrier: Option<Uuid>,
    draft: RestoredDraft,
}

#[derive(Default)]
struct RestoredDraft {
    draft: Option<Draft>,
    durable: bool,
    save: Option<(Uuid, String)>,
}

fn restore_block_fifo(server: &[u8], local: LocalState, writable: bool) -> Result<RestoredBlocks> {
    let recovery = recover_blocks(
        server,
        &local.changes,
        local.snapshot.as_ref().map(|s| s.bytes.as_slice()),
    )?;
    let held = if writable {
        recovery.held.len()
    } else {
        local.changes.len()
    };
    let mut blocked = if !writable && held > 0 {
        Some(READ_ONLY.into())
    } else {
        recovery.blocked.map(|reason| match reason {
            RecoveryStop::ServerRejected => "Block queue held: recorded server refusal".into(),
            RecoveryStop::Local(error) => format!("Block queue held: {error}"),
        })
    };
    let mut draft = RestoredDraft::default();
    if let Some(local) = &local.snapshot {
        if let Some(text) = &local.draft {
            draft.draft = Some(text.clone().into());
            draft.durable = true;
        } else if held > 0 {
            let export = match recovery.draft {
                Some(draft) => draft.map(|draft| draft.text),
                None => blocks::Note::from_snapshot(&local.bytes).and_then(|note| readable(&note)),
            };
            match export {
                Ok(text) => {
                    draft.draft = Some(text.clone().into());
                    draft.save = Some((local.version, text));
                }
                Err(error) => {
                    blocked = Some(format!(
                        "{}; local draft unavailable: {error}",
                        blocked.as_deref().unwrap_or("Block queue held")
                    ))
                }
            }
        }
    }
    let replay = if writable {
        recovery
            .replay
            .iter()
            .map(|change| ClientMessage::Push {
                change_id: change.id,
                update: change.update.clone(),
            })
            .collect()
    } else {
        VecDeque::new()
    };
    Ok(RestoredBlocks {
        snapshot: recovery.snapshot,
        replay,
        held,
        blocked,
        barrier: recovery
            .held
            .first()
            .filter(|c| writable && c.rejected && draft.draft.is_some())
            .map(|c| c.id),
        draft,
    })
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
