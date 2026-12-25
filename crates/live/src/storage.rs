//! One FIFO writer for open editors. Requests retain the writer until processed,
//! so even a drop immediately followed by a reopen orders the final write before
//! the new read. The thread exits when the last editor and request are gone.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, Weak, mpsc},
    thread,
};

use anyhow::{Context, Result, ensure};
use nerveboard_core::ClientMessage;
use nerveboard_outbox::{IssueCreation, LocalState, Outbox, RejectionDecision, Scope};
use tokio::sync::{mpsc::UnboundedSender, oneshot, watch};
use uuid::Uuid;

use crate::{BlockAccess, Draft};

type Job = Box<dyn FnOnce() + Send>;
static WRITER: Mutex<Weak<mpsc::Sender<Job>>> = Mutex::new(Weak::new());

/// V1 disk primitives used by LiveNote::open_blocks_persistent.
/// Explicit profile path, no access to credentials. Each queued snapshot must
/// include all accepted commands through that packet. Restore before use.
#[derive(Clone)]
pub struct BlockStorage {
    writer: Arc<mpsc::Sender<Job>>,
    scope: Arc<Scope>,
    outgoing: UnboundedSender<ClientMessage>,
    failure: watch::Sender<Option<String>>,
    database: Arc<Mutex<Option<Outbox>>>,
    path: Arc<PathBuf>,
    // Outer None means restore has not completed. Only the FIFO writer mutates it.
    version: Arc<Mutex<Option<Option<Uuid>>>>,
    recovered_creation: Arc<Mutex<Option<IssueCreation>>>,
}

impl BlockStorage {
    pub fn new(path: PathBuf, scope: Scope, outgoing: UnboundedSender<ClientMessage>) -> Self {
        let mut current = WRITER.lock().unwrap();
        let writer = current.upgrade().unwrap_or_else(|| {
            let (tx, rx) = mpsc::channel::<Job>();
            let writer = Arc::new(tx);
            *current = Arc::downgrade(&writer);
            thread::spawn(move || {
                for job in rx {
                    job();
                }
            });
            writer
        });
        Self {
            writer,
            scope: Arc::new(scope),
            outgoing,
            failure: watch::Sender::new(None),
            database: Arc::new(Mutex::new(None)),
            path: Arc::new(path),
            version: Arc::new(Mutex::new(None)),
            recovered_creation: Arc::new(Mutex::new(None)),
        }
    }

    fn submit(&self, op: impl FnOnce(&Outbox, &Scope) -> Result<()> + Send + 'static) {
        let storage = self.clone();
        let job = move || {
            if storage.failure.borrow().is_some() {
                return; // Later deltas can depend on the failed one.
            }
            let result = (|| {
                let mut db = storage.database.lock().unwrap();
                let queue = match &mut *db {
                    Some(queue) => queue,
                    None => db.insert(Outbox::open(&storage.path)?),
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

    pub(super) fn error(&self) -> Option<String> {
        self.failure.borrow().clone()
    }

    pub async fn failed(&self) -> String {
        let mut failure = self.failure.subscribe();
        let error = failure.wait_for(Option::is_some).await.unwrap();
        error.clone().unwrap()
    }

    /// Also acts as a FIFO barrier: all earlier enqueues finish before this read,
    /// even if their editor/storage handle has already been dropped.
    pub async fn restore(&self) -> Result<LocalState> {
        self.restore_page(None).await
    }

    pub(super) async fn restore_page(&self, space_id: Option<Uuid>) -> Result<LocalState> {
        let (tx, rx) = oneshot::channel();
        let version = self.version.clone();
        let creation = self.recovered_creation.clone();
        self.submit(move |db, scope| {
            let state = db.restore_local(scope)?;
            if let Some(space_id) = space_id {
                *creation.lock().unwrap() = db.issue_creation(scope, space_id)?;
            }
            *version.lock().unwrap() = Some(state.snapshot.as_ref().map(|s| s.version));
            let _ = tx.send(state);
            Ok(())
        });
        rx.await.context("Opening local block outbox")
    }

    pub(super) fn take_issue_creation(&self) -> Option<IssueCreation> {
        self.recovered_creation.lock().unwrap().take()
    }

    pub(super) fn prepare_issue_creation(
        &self,
        request: IssueCreation,
        retry: bool,
    ) -> impl Future<Output = Result<()>> + use<> {
        let (tx, rx) = oneshot::channel();
        self.submit(move |db, scope| {
            let _ = tx.send(db.prepare_issue_creation(scope, &request, retry));
            Ok(())
        });
        async move { rx.await.context("Saving task request")? }
    }

    pub(super) fn finish_issue_creation(&self, request: IssueCreation) {
        self.submit(move |db, scope| db.finish_issue_creation(scope, &request));
    }

    /// Send to the transport channel ONLY after the atomic disk commit succeeds.
    /// On failure later dependent jobs stop too; observe failed() for the reason.
    pub fn enqueue(&self, push: ClientMessage, snapshot: Vec<u8>) {
        self.enqueue_change(push, snapshot, None);
    }

    pub(super) fn enqueue_change(
        &self,
        push: ClientMessage,
        snapshot: Vec<u8>,
        creation: Option<IssueCreation>,
    ) {
        let version = self.version.clone();
        let outgoing = self.outgoing.clone();
        self.submit(move |db, scope| {
            let mut version = version.lock().unwrap();
            let expected = (*version).context("Restore local block state before enqueue")?;
            let ClientMessage::Push {
                change_id,
                ref update,
            } = push;
            let next = db
                .enqueue_change(
                    scope,
                    change_id,
                    update,
                    &snapshot,
                    expected,
                    creation.as_ref(),
                )
                .context("Saving block change and local snapshot")?;
            *version = Some(Some(next));
            let _ = outgoing.send(push);
            Ok(())
        });
    }

    pub fn reject(&self, id: Uuid) {
        self.submit(move |db, scope| db.reject(scope, id));
    }

    /// Commit refusal before exposing a pause. Restore after the owner's signal
    /// is a separate FIFO barrier capturing input accepted before that pause.
    pub(super) async fn flush(&self) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.submit(move |_, _| {
            let _ = tx.send(());
            Ok(())
        });
        rx.await.context("Committing local block refusal")
    }

    pub async fn ack(&self, id: Uuid) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.submit(move |db, scope| {
            db.ack(scope, id).context("Removing confirmed change")?;
            let _ = tx.send(());
            Ok(())
        });
        rx.await.context("Local outbox stopped")
    }

    pub async fn save_draft(&self, version: Uuid, text: String) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.submit(move |db, scope| {
            db.save_draft(scope, version, &text)?;
            let _ = tx.send(());
            Ok(())
        });
        rx.await.context("Saving local block draft")
    }

    /// FIFO barrier after owner pause or the last prefix ACK. Unlike restore,
    /// never adopt another writer's version for this session's readable export.
    pub(super) async fn review_rejection(
        &self,
        head: Uuid,
        paused: Option<Draft>,
    ) -> Result<LocalState> {
        let (tx, rx) = oneshot::channel();
        let version = self.version.clone();
        self.submit(move |db, scope| {
            let mut local = db.restore_local(scope)?;
            let snapshot = local.snapshot.as_mut().context("Missing local snapshot")?;
            ensure!(
                *version.lock().unwrap() == Some(Some(snapshot.version))
                    && local
                        .changes
                        .first()
                        .is_some_and(|c| c.id == head && c.rejected),
                "Paused queue changed; reopen the note"
            );
            if let Some(text) = paused
                && snapshot.draft.is_none()
            {
                db.save_draft(scope, snapshot.version, &text)?;
                snapshot.draft = Some(text.to_string());
            }
            let _ = tx.send(local);
            Ok(())
        });
        rx.await.context("Reviewing paused block queue")
    }

    /// Submit synchronously on the owner's thread; only the receipt can travel
    /// to a background task. Never read a replacement for the reviewed state.
    pub(super) fn resolve_rejection(
        &self,
        expected: Arc<LocalState>,
        decision: RejectionDecision,
        access: watch::Receiver<BlockAccess>,
    ) -> impl Future<Output = Result<()>> + use<> {
        let (tx, rx) = oneshot::channel();
        self.submit(move |db, scope| {
            let result = if matches!(access.has_changed(), Ok(false)) {
                db.resolve_rejection(scope, &expected, decision)
            } else {
                Err(anyhow::anyhow!(
                    "Note closed or permissions changed before resolving refusal"
                ))
            };
            let _ = tx.send(result);
            Ok(())
        });
        async move { rx.await.context("Resolving local block refusal")? }
    }
}
