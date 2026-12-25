//! A single collaborative block note. Keep `LiveNote` on the editor's thread.
//!
//! Poll [`LiveNote::version`] and read [`LiveNote::state`] on change. Commands
//! refer to that displayed state. The native desktop uses
//! [`LiveNote::open_blocks_persistent`] with an explicit v1 disk scope/path.

use std::{cell::RefCell, path::PathBuf, sync::Arc};

use anyhow::{Context, Result, ensure};
use nerveboard_client::Client;
use nerveboard_core::{ClientMessage, Page};
pub use nerveboard_outbox::RejectionDecision;
use nerveboard_outbox::{IssueCreation, LocalState, Scope, StoredChange};
pub use nerveboard_sync::Error as EditError;
use tokio::{runtime::Handle, sync::mpsc, task::JoinHandle};
use uuid::Uuid;

mod commands;
pub mod recovery;
mod storage;
#[cfg(test)]
mod tests;
mod transport;
use commands::BlockEditor;
pub use commands::{BlockAccess, BlockCommand, BlockKind, BlockState, DisplayedRevision};
pub use nerveboard_sync::blocks::{Anchor as BlockAnchor, Block};
use nerveboard_sync::blocks::{Point, Selection};
pub use storage::BlockStorage;
use transport::Event;

/// Readable local export. Durability is reported separately in LiveState.
pub type Draft = Arc<str>;

/// Immutable FIFO and saved draft for a single stopped persistent session.
/// Keep this exact handle while asking for confirmation, including on discard.
#[derive(Clone)]
pub struct RejectionReview(Arc<LocalState>);

impl RejectionReview {
    pub fn changes(&self) -> &[StoredChange] {
        &self.0.changes
    }

    pub fn draft(&self) -> &str {
        self.0
            .snapshot
            .as_ref()
            .and_then(|s| s.draft.as_deref())
            .expect("A review is issued only for a saved draft")
    }
}

impl PartialEq for RejectionReview {
    fn eq(&self, other: &Self) -> bool {
        // Even sessions opened on identical disk contents are distinct.
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for RejectionReview {}

impl std::fmt::Debug for RejectionReview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RejectionReview")
            .field("pending", &self.changes().len())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveState {
    /// Absent until the first validated snapshot has opened the editor.
    pub blocks: Option<BlockState>,
    pub page: Option<Page>,
    /// Highest server revision observed, excluding unconfirmed local changes.
    pub revision: i64,
    /// Local changes still awaiting acknowledgement.
    pub pending: usize,
    /// Held FIFO tail, INCLUDED in pending; never a successful synchronization.
    pub held: usize,
    pub connected: bool,
    /// Editing is possible once the initial snapshot has arrived, even offline.
    pub ready: bool,
    pub error: Option<String>,
    /// Local copy of changes that cannot be submitted to the server.
    pub draft: Option<Draft>,
    /// The readable draft itself has committed to disk, not merely to memory.
    pub draft_durable: bool,
    /// Present only after the rejected head and the complete draft are durable.
    pub rejection: Option<RejectionReview>,
    /// Local change counter, independent of the server revision.
    pub version: u64,
}

pub struct LiveNote {
    editor: RefCell<Editor>,
    outgoing: mpsc::UnboundedSender<ClientMessage>,
    storage: Option<BlockStorage>,
    task: JoinHandle<()>,
}

struct Editor {
    document: BlockEditor,
    // Only command semantics invalidate displayed intent. ACK/connectivity/disk
    // status still advance LiveState.version for UI observation, not this token.
    command_version: u64,
    state: LiveState,
    incoming: mpsc::Receiver<Event>,
}

impl LiveNote {
    /// Update the caller's current permission gate, without replacing the session.
    /// Revocation/regrant invalidates prior intent; server authorization still applies.
    pub fn set_access(&self, access: BlockAccess) {
        self.state();
        let mut editor = self.editor.borrow_mut();
        if editor.document.set_access(access) {
            editor.state.rejection = None;
            editor.command_version += 1;
            editor.state.version += 1;
            if editor.state.blocks.is_some()
                && let Err(error) = editor.refresh()
            {
                editor.stop(error.to_string());
            }
        }
    }

    /// Ephemeral v1 path for integration tests, without SQLite.
    /// Read-only mode allows selection but never creates a local update.
    pub fn open_blocks(
        client: Client,
        page_id: Uuid,
        runtime: &Handle,
        access: BlockAccess,
    ) -> Self {
        Self::start(client, page_id, runtime, None, access)
    }

    /// Production persistent v1 entry, requiring a v1 peer.
    /// `path` is an explicit SQLite file in the chosen profile, never a default
    /// user directory. Scope uses a stable credential-free server URL and the
    /// authenticated user/page. Existing queues without a snapshot are held,
    /// never adopted. A fresh server snapshot is required before recovery.
    pub fn open_blocks_persistent(
        client: Client,
        runtime: &Handle,
        access: BlockAccess,
        scope: Scope,
        path: PathBuf,
    ) -> Self {
        Self::start(client, scope.page_id, runtime, Some((scope, path)), access)
    }

    fn start(
        client: Client,
        page_id: Uuid,
        runtime: &Handle,
        disk: Option<(Scope, PathBuf)>,
        access: BlockAccess,
    ) -> Self {
        let (outgoing, changes) = mpsc::unbounded_channel();
        let (events, incoming) = mpsc::channel(256);
        let storage = disk.map(|(scope, path)| BlockStorage::new(path, scope, outgoing.clone()));
        let document = BlockEditor::new(access);
        let task = runtime.spawn(transport::run(
            client,
            page_id,
            changes,
            events,
            storage.clone(),
            document.access.subscribe(),
        ));
        Self {
            editor: RefCell::new(Editor {
                document,
                command_version: 0,
                state: LiveState::default(),
                incoming,
            }),
            outgoing,
            storage,
            task,
        }
    }

    /// Submit the user's explicit choice once, against the displayed review.
    /// Keep this note alive while awaiting the receipt off the editor thread.
    /// Success means local commit only: reopen via `open_blocks_persistent`
    /// with current credentials/access. This editor stays stopped even on error;
    /// never resubmit a stale choice on a new session.
    pub fn resolve_rejection(
        &self,
        review: &RejectionReview,
        decision: RejectionDecision,
    ) -> Result<impl Future<Output = Result<()>> + Send + use<>> {
        self.state();
        let mut editor = self.editor.borrow_mut();
        let storage = self.storage.as_ref().context("Not a persistent note")?;
        ensure!(
            editor.state.rejection.as_ref() == Some(review),
            "Stale rejection review"
        );
        editor.state.rejection = None;
        editor.state.version += 1;
        Ok(storage.resolve_rejection(
            review.0.clone(),
            decision,
            editor.document.access.subscribe(),
        ))
    }

    /// One handoff after the first authorized snapshot and FIFO restore.
    pub fn take_issue_creation(&self) -> Option<IssueCreation> {
        let editor = self.editor.borrow();
        let page = editor.state.page.as_ref()?;
        if !editor.state.ready
            || page.archived
            || *editor.document.access.borrow() != BlockAccess::ReadWrite
        {
            return None;
        }
        self.storage
            .as_ref()?
            .take_issue_creation()
            .filter(|c| c.space_id == page.space_id)
    }

    /// Queue the write synchronously. No PUT until the receipt is successful.
    pub fn prepare_issue_creation(
        &self,
        request: IssueCreation,
        retry: bool,
    ) -> Result<impl Future<Output = Result<()>> + Send + use<>> {
        let state = self.state();
        let access = self.editor.borrow().document.access.subscribe();
        ensure!(
            state.ready
                && *access.borrow() == BlockAccess::ReadWrite
                && state
                    .page
                    .is_some_and(|page| page.space_id == request.space_id && !page.archived),
            "Task creation is unavailable"
        );
        let receipt = self
            .storage
            .as_ref()
            .map(|s| s.prepare_issue_creation(request, retry));
        Ok(async move {
            if let Some(receipt) = receipt {
                receipt.await?;
            }
            ensure!(
                matches!(access.has_changed(), Ok(false)),
                "Note closed or permissions changed"
            );
            Ok(())
        })
    }

    /// An archived task or a previously synchronized link needs no new packet.
    pub fn finish_issue_creation(&self, request: IssueCreation) {
        if let Some(storage) = &self.storage {
            storage.finish_issue_creation(request);
        }
    }

    /// Create relative endpoints against exactly the state the caller displayed.
    /// Queued events are consumed first, so unseen input produces StaleSelection.
    pub fn block_selection(
        &self,
        displayed: DisplayedRevision,
        from: Point,
        to: Point,
    ) -> Result<Selection> {
        self.state();
        let editor = self.editor.borrow();
        editor
            .document
            .check_revision(displayed, editor.command_version)?;
        editor.document.selection(from, to)
    }

    /// Serialize queued incoming events before this command. A stale command
    /// changes neither document, selection, history nor the outgoing queue.
    /// A successful action returns its new display state and enqueues at most once.
    pub fn command(
        &self,
        displayed: DisplayedRevision,
        command: BlockCommand,
    ) -> Result<LiveState> {
        self.state();
        let mut editor = self.editor.borrow_mut();
        let version = editor.command_version;
        ensure!(
            editor.state.ready && !self.outgoing.is_closed(),
            "Note is not ready for editing"
        );
        let selecting = matches!(command, BlockCommand::Select(_));
        ensure!(
            !editor.state.page.as_ref().is_some_and(|page| page.archived) || selecting,
            "Note is archived"
        );
        editor.document.check_revision(displayed, version)?;
        let creation = if let BlockCommand::InsertCreatedTask { task, creation, .. } = &command {
            ensure!(
                editor
                    .state
                    .page
                    .as_ref()
                    .is_some_and(|page| page.space_id == creation.space_id)
                    && editor.state.blocks.as_ref().is_some_and(|view| !view
                        .blocks
                        .iter()
                        .any(|block| block.tasks.iter().any(|(_, id)| id == task))),
                "Task already linked or belongs to another team"
            );
            Some(creation.clone())
        } else {
            None
        };
        let update = editor.document.command(command)?;
        if let Some(update) = update {
            let push = ClientMessage::Push {
                change_id: Uuid::now_v7(),
                update,
            };
            if let Some(storage) = &self.storage {
                storage.enqueue_change(
                    push,
                    editor.document.editor()?.note().snapshot()?,
                    creation,
                );
            } else {
                self.outgoing.send(push)?;
            }
            editor.state.pending += 1;
            editor.state.draft = None;
            editor.state.draft_durable = false;
        } else if !selecting {
            // Only Select can change the displayed intent without a sync packet.
            return Ok(editor.state.clone());
        }
        editor.state.version += 1;
        editor.command_version += 1;
        editor.refresh()?;
        Ok(editor.state.clone())
    }

    /// Read the current version without copying the blocks on every UI tick.
    pub fn version(&self) -> u64 {
        let editor = self.editor.borrow();
        editor.state.version + editor.incoming.len() as u64
    }

    /// Merge pending events and return a consistent snapshot for the UI.
    pub fn state(&self) -> LiveState {
        let mut editor = self.editor.borrow_mut();
        let mut changed = false;
        let before = editor.state.version;
        // Limit this tick to events already queued and materialize blocks once.
        for _ in 0..editor.incoming.len() {
            let Ok(event) = editor.incoming.try_recv() else {
                break;
            };
            editor.state.version += 1;
            match editor.receive(event) {
                Ok(blocks_changed) => {
                    if blocks_changed {
                        editor.command_version += 1;
                        changed = true;
                    }
                }
                Err(error) => {
                    self.task.abort();
                    editor.incoming.close();
                    while editor.incoming.try_recv().is_ok() {
                        editor.state.version += 1;
                    }
                    editor.stop(error.to_string());
                    break;
                }
            }
        }
        // Observe a sticky disk failure before another command can mutate the
        // Editor or call an already-stopped writer.
        if let Some(error) = self.storage.as_ref().and_then(BlockStorage::error)
            && editor.state.error.as_ref() != Some(&error)
        {
            editor.state.version += 1;
            editor.stop(error);
        }
        if (changed || (editor.state.blocks.is_some() && before != editor.state.version))
            && let Err(error) = editor.refresh()
        {
            self.task.abort();
            editor.stop(error.to_string());
        }
        editor.state.clone()
    }
}

impl Editor {
    fn refresh(&mut self) -> Result<()> {
        self.state.blocks = Some(self.document.state(self.command_version)?);
        Ok(())
    }

    fn receive(&mut self, event: Event) -> Result<bool> {
        match event {
            Event::Snapshot {
                snapshot,
                recovered,
                draft,
                held,
                blocked,
                draft_durable,
            } => {
                let page_changed = self.state.page.as_ref().is_none_or(|page| {
                    // Server revision is delivery metadata, not command intent.
                    (page.id, page.space_id, &page.title, page.archived)
                        != (
                            snapshot.page.id,
                            snapshot.page.space_id,
                            &snapshot.page.title,
                            snapshot.page.archived,
                        )
                });
                let mut changed = page_changed;
                // Merge reconnect snapshots into the same replica/history.
                if self.document.editor().is_err() {
                    changed |= self.document.snapshot(&snapshot.update)?;
                    self.state.pending = recovered;
                    self.state.held = held;
                    if draft.is_some() {
                        self.state.draft = draft;
                        self.state.draft_durable = draft_durable;
                    }
                } else if !snapshot.update.is_empty() {
                    changed |= self.document.snapshot(&snapshot.update)?;
                }
                self.state.revision = self.state.revision.max(snapshot.page.revision);
                self.state.page = Some(snapshot.page);
                self.state.connected = true;
                self.state.ready = true;
                self.state.error = None;
                if let Some(reason) = blocked {
                    // Never export a recovered prefix as the full local draft.
                    self.state.ready = false;
                    self.stop(reason);
                    self.state.held = held;
                }
                return Ok(changed);
            }
            Event::Remote { revision, update } => {
                let changed = self.document.apply(&update)?;
                self.state.revision = self.state.revision.max(revision);
                return Ok(changed);
            }
            Event::Confirmed(revision) => {
                self.state.pending -= 1;
                self.state.revision = self.state.revision.max(revision);
            }
            Event::Offline(error) => {
                self.state.connected = false;
                self.state.error = Some(error);
            }
            Event::Stopped(error) => self.stop(error),
            Event::PauseBlocks { reason, paused } => {
                self.state.held = self.state.pending;
                self.stop(reason);
                if let Some(text) = &self.state.draft {
                    let _ = paused.send(text.clone());
                }
            }
            Event::DraftSaved => self.state.draft_durable = true,
            Event::Rejection(local) => {
                ensure!(
                    !self.state.ready
                        && self.state.held == self.state.pending
                        && local.changes.len() == self.state.held
                        && self.state.draft.is_some()
                        && local.snapshot.as_ref().and_then(|s| s.draft.as_deref())
                            == self.state.draft.as_deref(),
                    "Paused queue or draft changed; reopen the note"
                );
                self.state.draft_durable = true;
                if *self.document.access.borrow() == BlockAccess::ReadWrite
                    && self.state.page.as_ref().is_some_and(|page| !page.archived)
                {
                    self.state.rejection = Some(RejectionReview(local));
                }
            }
        }
        Ok(false)
    }

    fn stop(&mut self, error: String) {
        self.state.rejection = None;
        let was_ready = self.state.ready;
        self.state.connected = false;
        self.state.ready = false;
        self.state.error = Some(error);
        self.state.held = self.state.pending;
        if was_ready
            && self.state.draft.is_none()
            && let Ok(text) = self
                .document
                .editor()
                .and_then(|editor| recovery::readable(editor.note()).map_err(Into::into))
        {
            self.state.draft = Some(text.into());
            self.state.draft_durable = false;
        }
    }
}

impl Drop for LiveNote {
    fn drop(&mut self) {
        self.task.abort();
    }
}
