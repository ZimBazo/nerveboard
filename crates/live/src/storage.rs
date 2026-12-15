//! One FIFO writer for open editors. Requests retain the writer until processed,
//! so even a drop immediately followed by a reopen orders the final write before
//! the new read. The thread exits when the last editor and request are gone.

use std::{
    sync::{Arc, Mutex, Weak, mpsc},
    thread,
};

use anyhow::{Context, Result};
use nerveboard_core::{ClientMessage, MAX_SNAPSHOT_BYTES, MAX_UPDATE_BYTES};
use nerveboard_outbox::{Outbox, Scope, StoredChange};
use nerveboard_sync::{Note, merge_snapshot};
use tokio::sync::{mpsc::UnboundedSender, oneshot, watch};
use uuid::Uuid;

use crate::Draft;

type Job = Box<dyn FnOnce(&mut Option<Outbox>) + Send>;
static WRITER: Mutex<Weak<mpsc::Sender<Job>>> = Mutex::new(Weak::new());

#[derive(Clone)]
pub(super) struct Storage {
    writer: Arc<mpsc::Sender<Job>>,
    scope: Arc<Scope>,
    outgoing: UnboundedSender<ClientMessage>,
    failure: watch::Sender<Option<String>>,
}

impl Storage {
    pub fn new(scope: Scope, outgoing: UnboundedSender<ClientMessage>) -> Self {
        let mut current = WRITER.lock().unwrap();
        let writer = current.upgrade().unwrap_or_else(|| {
            let (tx, rx) = mpsc::channel::<Job>();
            let writer = Arc::new(tx);
            *current = Arc::downgrade(&writer);
            thread::spawn(move || {
                let mut db = None;
                for job in rx {
                    job(&mut db);
                }
            });
            writer
        });
        Self {
            writer,
            scope: Arc::new(scope),
            outgoing,
            failure: watch::Sender::new(None),
        }
    }

    fn submit(&self, op: impl FnOnce(&Outbox, &Scope) -> Result<()> + Send + 'static) {
        let storage = self.clone();
        let job = move |db: &mut Option<Outbox>| {
            if storage.failure.borrow().is_some() {
                return; // Later deltas can depend on the failed one.
            }
            let result = (|| {
                let queue = match db {
                    Some(queue) => queue,
                    None => db.insert(Outbox::at_default_path()?),
                };
                op(queue, &storage.scope)
            })();
            if let Err(error) = result {
                storage
                    .failure
                    .send_replace(Some(format!("Local outbox: {error:#}")));
            }
            drop(storage);
        };
        if self.writer.send(Box::new(job)).is_err() {
            self.failure
                .send_replace(Some("Local outbox stopped".into()));
        }
    }

    pub async fn failed(&self) -> String {
        let mut failure = self.failure.subscribe();
        let error = failure.wait_for(Option::is_some).await.unwrap();
        error.clone().unwrap()
    }

    pub async fn restore(&self) -> Result<(Vec<StoredChange>, Option<Draft>)> {
        let (tx, rx) = oneshot::channel();
        self.submit(move |db, scope| {
            let pending = db.restore(scope)?;
            let draft = db.latest_draft(scope)?.map(Draft::File);
            let _ = tx.send((pending, draft));
            Ok(())
        });
        rx.await.context("Opening local outbox")
    }

    pub fn reject(&self, id: Uuid) {
        self.submit(move |db, scope| db.reject(scope, id));
    }

    pub async fn archive(&self, ids: Vec<Uuid>, text: Arc<str>) -> Result<Draft> {
        let (tx, rx) = oneshot::channel();
        self.submit(move |db, scope| {
            let path = db.archive(scope, &ids, &text)?;
            let _ = tx.send(Draft::File(path));
            Ok(())
        });
        rx.await.context("Saving local draft")
    }

    pub fn enqueue(&self, push: ClientMessage) {
        let outgoing = self.outgoing.clone();
        self.submit(move |db, scope| {
            let ClientMessage::Push {
                change_id,
                ref update,
            } = push;
            db.enqueue(scope, change_id, update)
                .context("Saving change")?;
            // The editor may have closed while SQLite was committing.
            let _ = outgoing.send(push);
            Ok(())
        });
    }

    pub async fn ack(&self, change_id: Uuid) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.submit(move |db, scope| {
            db.ack(scope, change_id)
                .context("Removing confirmed change")?;
            let _ = tx.send(());
            Ok(())
        });
        rx.await.context("Local outbox stopped")
    }
}

pub(super) struct Recovery {
    pub merged: Vec<u8>,
    pub pending: Vec<ClientMessage>,
    pub draft: Option<(Vec<Uuid>, String)>,
}

/// Test each change against the server plus only the changes eligible for replay.
/// After a rejection a second replica keeps the rejected text and its descendants.
pub(super) fn recover(mut merged: Vec<u8>, changes: Vec<StoredChange>) -> Result<Recovery> {
    let mut pending = Vec::new();
    let mut rejected = Vec::new();
    let mut draft = None;
    for StoredChange {
        id,
        update,
        rejected: refused,
    } in changes
    {
        let next = if !refused && update.len() <= MAX_UPDATE_BYTES {
            merge_snapshot(&merged, &update)
                .ok()
                .filter(|bytes| bytes.len() <= MAX_SNAPSHOT_BYTES)
        } else {
            None
        };
        if next.is_none() {
            rejected.push(id);
            draft.get_or_insert_with(|| merged.clone());
        }
        if let Some(copy) = &mut draft
            && let Ok(updated) = merge_snapshot(copy, &update)
        {
            *copy = updated;
        }
        if let Some(next) = next {
            merged = next;
            pending.push(ClientMessage::Push {
                change_id: id,
                update,
            });
        }
    }
    let draft = match draft {
        Some(bytes) => Some((rejected, Note::from_snapshot(&bytes)?.text())),
        None => None,
    };
    Ok(Recovery {
        merged,
        pending,
        draft,
    })
}
