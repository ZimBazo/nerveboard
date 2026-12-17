//! A single collaborative note. Keep `LiveNote` on the editor's thread.
//!
//! Poll [`LiveNote::version`] and read [`LiveNote::state`] on change. Render
//! the resulting text before submitting the next edit. A local change is
//! visible immediately, including while the socket is reconnecting.

use std::{cell::RefCell, fmt, path::PathBuf, sync::Arc};

use anyhow::{Context, Result, ensure};
use nerveboard_client::Client;
use nerveboard_core::{ClientMessage, MAX_UPDATE_BYTES, Page};
use nerveboard_outbox::Scope;
use nerveboard_sync::Note;
pub use nerveboard_sync::{Error as EditError, remap_offsets};
use tokio::{runtime::Handle, sync::mpsc, task::JoinHandle};
use uuid::Uuid;

mod storage;
mod transport;
use storage::Storage;
use transport::Event;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Draft {
    File(PathBuf),
    Text(Arc<str>),
}

/// Full text after an undo that could not be sent, including merged peer edits.
#[derive(Debug)]
pub struct UndoDraft(pub String);

impl fmt::Display for UndoDraft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Undo exceeds the update limit")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveState {
    pub text: String,
    pub page: Option<Page>,
    /// Highest server revision observed, excluding unconfirmed local changes.
    pub revision: i64,
    /// Local changes still awaiting acknowledgement.
    pub pending: usize,
    pub connected: bool,
    /// Editing is possible once the initial snapshot has arrived, even offline.
    pub ready: bool,
    pub error: Option<String>,
    /// Local copy of changes that cannot be submitted to the server.
    pub draft: Option<Draft>,
    /// Local change counter, independent of the server revision.
    pub version: u64,
}

pub struct LiveNote {
    editor: RefCell<Editor>,
    outgoing: mpsc::UnboundedSender<ClientMessage>,
    storage: Option<Storage>,
    task: JoinHandle<()>,
}

struct Editor {
    note: Note,
    state: LiveState,
    incoming: mpsc::Receiver<Event>,
}

impl LiveNote {
    /// Start connecting immediately. Poll `state()` until the first snapshot arrives.
    pub fn open(client: Client, page_id: Uuid, runtime: &Handle) -> Self {
        Self::start(client, page_id, runtime, None)
    }

    /// Persist unconfirmed deltas for this user, server and page. Use the
    /// same credential-free server URL on each open. The first state ready
    /// for editing includes any recovered changes. Undo history is per open.
    pub fn open_persistent(
        client: Client,
        page_id: Uuid,
        runtime: &Handle,
        server: &str,
        user_id: Uuid,
    ) -> Self {
        let scope = Scope {
            server: server.to_owned(),
            user_id,
            page_id,
        };
        Self::start(client, page_id, runtime, Some(scope))
    }

    fn start(client: Client, page_id: Uuid, runtime: &Handle, scope: Option<Scope>) -> Self {
        let (outgoing, changes) = mpsc::unbounded_channel();
        let (events, incoming) = mpsc::channel(256);
        let storage = scope.map(|scope| Storage::new(scope, outgoing.clone()));
        let task = runtime.spawn(transport::run(
            client,
            page_id,
            changes,
            events,
            storage.clone(),
        ));
        Self {
            editor: RefCell::new(Editor {
                note: Note::new(),
                state: LiveState::default(),
                incoming,
            }),
            outgoing,
            storage,
            task,
        }
    }

    /// Edit relative to the last text displayed by the UI.
    pub fn edit(&self, text: String) -> Result<()> {
        self.change(Some(text))
    }

    /// Undo a local change and send its inverse as another change. If it exceeds
    /// the limit, recover the unsent text with `error.downcast::<UndoDraft>()`.
    /// Only this failure reopens the replica and resets its undo history.
    pub fn undo(&self) -> Result<()> {
        self.change(None)
    }

    fn change(&self, text: Option<String>) -> Result<()> {
        let mut editor = self.editor.borrow_mut();
        ensure!(
            editor.state.ready
                && !self.outgoing.is_closed()
                && !editor.state.page.as_ref().is_some_and(|page| page.archived),
            "Note is not ready for editing"
        );
        // Never consume unseen network edits here. A full-text edit must be
        // diffed against the replica the user saw, then merged with peers.
        let update = match &text {
            Some(text) => editor.note.edit_limited(text, MAX_UPDATE_BYTES)?,
            None => {
                // Undoing a small deletion can reinsert a very large string.
                let before = editor.note.snapshot()?;
                let undo = editor.note.undo()?;
                if undo
                    .as_ref()
                    .is_some_and(|update| update.len() > MAX_UPDATE_BYTES)
                {
                    // y-octo has no undo preview. Redo would leave clocks that
                    // peers never saw. Return the merged text to this caller
                    // separately from any draft recovered from the outbox.
                    let draft = UndoDraft(editor.note.text());
                    editor.note = Note::from_snapshot(&before)?;
                    return Err(EditError::UpdateTooLarge {
                        max_bytes: MAX_UPDATE_BYTES,
                    })
                    .context(draft);
                }
                undo
            }
        };
        if let Some(update) = update {
            editor.state.text = text.unwrap_or_else(|| editor.note.text());
            editor.state.pending += 1;
            editor.state.version += 1;
            let push = ClientMessage::Push {
                change_id: Uuid::now_v7(),
                update,
            };
            if let Some(storage) = &self.storage {
                storage.enqueue(push);
            } else {
                self.outgoing.send(push)?;
            }
        }
        Ok(())
    }

    /// Read the current version without copying the text on every UI tick.
    pub fn version(&self) -> u64 {
        let editor = self.editor.borrow();
        editor.state.version + editor.incoming.len() as u64
    }

    /// Merge pending events and return a consistent snapshot for the UI.
    pub fn state(&self) -> LiveState {
        let mut editor = self.editor.borrow_mut();
        let mut changed = false;
        // Limit this tick to events already queued and materialize text once.
        for _ in 0..editor.incoming.len() {
            let Ok(event) = editor.incoming.try_recv() else {
                break;
            };
            editor.state.version += 1;
            match editor.receive(event) {
                Ok(text_changed) => changed |= text_changed,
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
        if changed {
            editor.state.text = editor.note.text();
        }
        editor.state.clone()
    }
}

impl Editor {
    fn receive(&mut self, event: Event) -> Result<bool> {
        match event {
            Event::Snapshot {
                snapshot,
                recovered,
                draft,
            } => {
                // Replacing an existing replica would discard offline edits
                // and local undo history. Yjs state updates are idempotent.
                if !self.state.ready {
                    self.note = Note::from_snapshot(&snapshot.update)?;
                    self.state.pending = recovered;
                    if draft.is_some() {
                        self.state.draft = draft;
                    }
                } else if !snapshot.update.is_empty() {
                    self.note.apply(&snapshot.update)?;
                }
                self.state.revision = self.state.revision.max(snapshot.page.revision);
                self.state.page = Some(snapshot.page);
                self.state.connected = true;
                self.state.ready = true;
                self.state.error = None;
                return Ok(true);
            }
            Event::Remote { revision, update } => {
                self.note.apply(&update)?;
                self.state.revision = self.state.revision.max(revision);
                return Ok(true);
            }
            Event::Confirmed(revision) => {
                self.state.pending -= 1;
                self.state.revision = self.state.revision.max(revision);
            }
            Event::Offline(error) => {
                self.state.connected = false;
                self.state.error = Some(error);
            }
            Event::Rebase { reason, paused } => {
                self.stop(reason);
                let text: Arc<str> = self.note.text().into();
                self.state.draft = Some(Draft::Text(text.clone()));
                // Every edit made against the rejected replica precedes this signal.
                let _ = paused.send(text);
            }
            Event::Stopped(error) => self.stop(error),
        }
        Ok(false)
    }

    fn stop(&mut self, error: String) {
        self.state.connected = false;
        self.state.ready = false;
        self.state.error = Some(error);
    }
}

impl Drop for LiveNote {
    fn drop(&mut self) {
        self.task.abort();
    }
}
