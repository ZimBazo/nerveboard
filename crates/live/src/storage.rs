//! One FIFO writer for open editors. Requests retain the writer until processed,
//! so even a drop immediately followed by a reopen orders the final write before
//! the new read. The thread exits when the last editor and request are gone.

use std::{
    sync::{Arc, Mutex, Weak, mpsc},
    thread,
};

use anyhow::{Context, Result};
use nerveboard_core::ClientMessage;
use nerveboard_outbox::{Outbox, Scope};
use nerveboard_sync::Note;
use tokio::sync::{mpsc::UnboundedSender, oneshot, watch};
use uuid::Uuid;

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

    pub async fn restore(&self, snapshot: &mut Vec<u8>) -> Result<usize> {
        let (tx, rx) = oneshot::channel();
        self.submit(move |db, scope| {
            let _ = tx.send(db.pending(scope).context("Reading local outbox"));
            Ok(())
        });
        let pending = rx.await.context("Opening local outbox")??;
        if pending.is_empty() {
            return Ok(0);
        }
        // Rebuild away from the UI thread. Only bytes cross the thread boundary.
        let initial = std::mem::take(snapshot);
        let (merged, pending) = tokio::task::spawn_blocking(move || -> Result<_> {
            let mut note = Note::from_snapshot(&initial)?;
            for (_, update) in &pending {
                note.apply(update).context("Recovering local change")?;
            }
            Ok((note.snapshot()?, pending))
        })
        .await??;
        *snapshot = merged;
        let count = pending.len();
        for (change_id, update) in pending {
            self.outgoing
                .send(ClientMessage::Push { change_id, update })?;
        }
        Ok(count)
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
