//! V1 command contract used by the native note surface.

use std::{
    collections::HashSet,
    sync::{Arc, LazyLock, Mutex},
};

use anyhow::{Result, ensure};
use nerveboard_sync::{
    Error,
    blocks::{self, Anchor, Bias, Block, Point, Selection},
};
use tokio::sync::watch;
use uuid::Uuid;

pub use nerveboard_sync::blocks::Kind as BlockKind;

/// A local command/selection state, not sync status, server revision or a persistent token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayedRevision {
    pub(super) session: Uuid,
    pub(super) version: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockState {
    pub displayed: DisplayedRevision,
    pub blocks: Arc<[Block]>,
    pub selection: Option<Selection>,
    /// Resolved endpoints in this same displayed view, preserving direction.
    pub selection_points: Option<(Point, Point)>,
    pub can_undo: bool,
    pub can_redo: bool,
}

/// Text positions are relative anchors from the displayed revision;
/// structural targets are visible block IDs from the displayed revision.
#[derive(Debug)]
pub enum BlockCommand {
    Select(Option<Selection>),
    Insert {
        at: Anchor,
        text: String,
    },
    InsertTask {
        at: Anchor,
        task: Uuid,
    },
    InsertCreatedTask {
        at: Anchor,
        task: Uuid,
        creation: nerveboard_outbox::IssueCreation,
    },
    Replace {
        selection: Selection,
        text: String,
    },
    SetKind {
        block: String,
        kind: BlockKind,
    },
    /// Format the selected text across visible blocks, preserving the current selection.
    SetBold {
        selection: Selection,
        enabled: bool,
    },
    /// Keyboard intent, distinct from an unconditional split or join.
    Enter {
        selection: Selection,
    },
    BackspaceAtStart {
        selection: Selection,
    },
    Split {
        at: Anchor,
    },
    SplitSelection {
        selection: Selection,
    },
    JoinPrevious {
        right: String,
    },
    Delete {
        blocks: Vec<String>,
    },
    TypeAfterDeletion {
        text: String,
    },
    MoveBefore {
        block: String,
        before: Option<String>,
    },
    /// Copy visible content into fresh blocks, without importing IDs or numbering.
    PasteBefore {
        blocks: Vec<Block>,
        before: Option<String>,
    },
    MoveBlocksBefore {
        blocks: Vec<String>,
        before: Option<String>,
    },
    Undo,
    Redo,
}

/// The client-side gate does not replace the server's authorization checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockAccess {
    ReadOnly,
    ReadWrite,
}

static ACTIVE: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

struct ReplicaId(u64);

impl ReplicaId {
    fn claim(note: &blocks::Note, mut candidate: impl FnMut() -> u64) -> Self {
        let vector = note.state_vector();
        let mut active = ACTIVE.lock().unwrap();
        loop {
            let id = candidate();
            if id != 0 && vector.get(&id) == 0 && active.insert(id) {
                return Self(id);
            }
        }
    }
}

impl Drop for ReplicaId {
    fn drop(&mut self) {
        ACTIVE.lock().unwrap().remove(&self.0);
    }
}

pub(super) struct BlockEditor {
    pub(super) access: watch::Sender<BlockAccess>,
    session: Uuid,
    editor: Option<blocks::Editor>,
    replica: Option<ReplicaId>, // Hold the process-local reservation until close.
}

impl BlockEditor {
    pub fn set_access(&mut self, access: BlockAccess) -> bool {
        self.access.send_if_modified(|current| {
            let changed = *current != access;
            *current = access;
            changed
        })
    }

    pub fn new(access: BlockAccess) -> Self {
        Self {
            access: watch::Sender::new(access),
            session: Uuid::now_v7(),
            editor: None,
            replica: None,
        }
    }

    pub fn snapshot(&mut self, bytes: &[u8]) -> Result<bool> {
        let before = self.editor.as_ref().map(|editor| editor.note().revision());
        // A new server record has the same common root as blocks::merge_snapshot.
        let note = if bytes.is_empty() {
            blocks::Note::new()?
        } else {
            blocks::Note::from_snapshot(bytes)?
        };
        match &mut self.editor {
            Some(editor) => editor.merge(&note)?,
            None => {
                let id = ReplicaId::claim(&note, || Uuid::now_v7().as_u64_pair().1);
                self.editor = Some(blocks::Editor::new(note, id.0)?);
                self.replica = Some(id);
            }
        }
        Ok(before != Some(self.editor()?.note().revision()))
    }

    pub fn editor(&self) -> Result<&blocks::Editor> {
        self.editor
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Snapshot has not arrived"))
    }

    pub fn apply(&mut self, bytes: &[u8]) -> Result<bool> {
        let before = self.editor()?.note().revision();
        self.editor
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("Snapshot has not arrived"))?
            .apply(bytes)?;
        Ok(before != self.editor()?.note().revision())
    }

    pub fn state(&self, version: u64) -> Result<BlockState> {
        let editor = self.editor()?;
        Ok(BlockState {
            displayed: DisplayedRevision {
                session: self.session,
                version,
            },
            blocks: editor.note().blocks()?.into(),
            selection: editor.selection().cloned(),
            selection_points: editor
                .selection()
                .map(|selection| editor.note().resolve_selection(selection))
                .transpose()?
                .flatten(),
            can_undo: editor.can_undo(),
            can_redo: editor.can_redo(),
        })
    }

    pub fn check_revision(&self, displayed: DisplayedRevision, version: u64) -> Result<()> {
        if displayed
            != (DisplayedRevision {
                session: self.session,
                version,
            })
        {
            return Err(Error::StaleSelection.into());
        }
        Ok(())
    }

    pub fn selection(&self, from: Point, to: Point) -> Result<Selection> {
        let note = self.editor()?.note();
        Ok(Selection {
            anchor: note.anchor(&from.0, from.1, Bias::Before)?,
            head: note.anchor(&to.0, to.1, Bias::Before)?,
        })
    }

    pub fn command(&mut self, command: BlockCommand) -> Result<Option<Vec<u8>>> {
        ensure!(
            *self.access.borrow() == BlockAccess::ReadWrite
                || matches!(command, BlockCommand::Select(_)),
            "Note is read only"
        );
        let editor = self
            .editor
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("Snapshot has not arrived"))?;
        Ok(match command {
            BlockCommand::Select(selection) => {
                editor.set_selection(selection)?;
                None
            }
            BlockCommand::Insert { at, text } => editor
                .replace_selection(&Selection::caret(at), &text)?
                .map(|(_, bytes)| bytes),
            BlockCommand::InsertTask { at, task }
            | BlockCommand::InsertCreatedTask { at, task, .. } => {
                let ((block, offset), _) = editor.selection_points(&Selection::caret(at))?;
                Some(editor.insert_task(&block, offset, task)?)
            }
            BlockCommand::Replace { selection, text } => editor
                .replace_selection(&selection, &text)?
                .map(|(_, bytes)| bytes),
            BlockCommand::SetKind { block, kind } => editor.set_kind(&block, kind)?,
            BlockCommand::SetBold { selection, enabled } => {
                editor.set_bold_selection(&selection, enabled)?
            }
            BlockCommand::Enter { selection } => Some(editor.enter(&selection)?),
            BlockCommand::BackspaceAtStart { selection } => {
                editor.backspace_at_start(&selection)?
            }
            BlockCommand::Split { at } => {
                let ((block, offset), _) = editor.selection_points(&Selection::caret(at))?;
                Some(editor.split(&block, offset)?.1)
            }
            BlockCommand::SplitSelection { selection } => {
                Some(editor.split_selection(&selection)?.1)
            }
            BlockCommand::JoinPrevious { right } => Some(editor.join_previous(&right)?),
            BlockCommand::Delete { blocks } => {
                Some(editor.delete(&blocks.iter().map(String::as_str).collect::<Vec<_>>())?)
            }
            BlockCommand::TypeAfterDeletion { text } => {
                if text.is_empty() {
                    None
                } else {
                    Some(editor.type_after_deletion(&text)?.1)
                }
            }
            BlockCommand::MoveBefore { block, before } => {
                Some(editor.move_before(&block, before.as_deref())?)
            }
            BlockCommand::PasteBefore { blocks, before } => {
                Some(editor.paste_before(&blocks, before.as_deref())?)
            }
            BlockCommand::MoveBlocksBefore { blocks, before } => editor.move_blocks_before(
                &blocks.iter().map(String::as_str).collect::<Vec<_>>(),
                before.as_deref(),
            )?,
            BlockCommand::Undo => editor.undo()?,
            BlockCommand::Redo => editor.redo()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replica_id_skips_zero_snapshot_and_active_ids() -> Result<()> {
        let mut source = blocks::Editor::new(blocks::Note::new()?, 17)?;
        source.insert("p", 0, "seed")?;
        let first = ReplicaId::claim(source.note(), || 18);
        let mut candidates = [0, 17, 18, 19].into_iter();
        let second = ReplicaId::claim(source.note(), || candidates.next().unwrap());
        assert_eq!(second.0, 19);
        drop(first);
        let reused = ReplicaId::claim(source.note(), || 18);
        assert_eq!(reused.0, 18);
        Ok(())
    }

    #[test]
    fn two_opens_reserve_distinct_free_ids_and_reconnect_keeps_the_same_session() -> Result<()> {
        let mut first = BlockEditor::new(BlockAccess::ReadWrite);
        let mut second = BlockEditor::new(BlockAccess::ReadWrite);
        first.snapshot(&[])?;
        second.snapshot(&[])?;
        let id = first.replica.as_ref().unwrap().0;
        assert_ne!(id, 0);
        assert_ne!(id, second.replica.as_ref().unwrap().0);
        assert_eq!(first.editor()?.note().state_vector().get(&id), 0);
        let at = first.selection(("p".into(), 0), ("p".into(), 0))?.head;
        let packet = first
            .command(BlockCommand::Insert {
                at,
                text: "мой".into(),
            })?
            .unwrap();
        second.apply(&packet)?;
        first.snapshot(&second.editor()?.note().snapshot()?)?;
        assert_eq!(first.replica.as_ref().unwrap().0, id);
        assert!(first.editor()?.can_undo());
        assert!(!second.editor()?.can_undo());
        Ok(())
    }

    #[test]
    fn recovered_fifo_is_merged_before_claiming_a_fresh_editor_id() -> Result<()> {
        let mut author = blocks::Editor::new(blocks::Note::new()?, 17)?;
        let changes = vec![nerveboard_outbox::StoredChange {
            id: Uuid::now_v7(),
            update: author.insert("p", 0, "restored")?,
            rejected: false,
        }];
        let recovery = crate::recovery::recover_blocks(&[], &changes, None)?;
        let mut open = BlockEditor::new(BlockAccess::ReadWrite);
        open.snapshot(&recovery.snapshot)?;
        let id = open.replica.as_ref().unwrap().0;
        assert_ne!(id, 0);
        assert_ne!(id, 17);
        assert_eq!(open.editor()?.note().state_vector().get(&id), 0);
        assert_eq!(open.editor()?.note().blocks()?, author.note().blocks()?);
        assert!(!open.editor()?.can_undo() && !open.editor()?.can_redo());
        assert!(open.editor()?.selection().is_none());
        Ok(())
    }

    #[tokio::test]
    async fn stale_command_preserves_exact_snapshot_selection_history_and_outgoing_queue()
    -> Result<()> {
        use crate::{Editor, LiveNote, LiveState};
        use std::cell::RefCell;
        use tokio::sync::mpsc;

        let (outgoing, mut queued) = mpsc::unbounded_channel();
        let (_events, incoming) = mpsc::channel(8);
        let mut blocks = BlockEditor::new(BlockAccess::ReadWrite);
        blocks.snapshot(&[])?;
        let live = LiveNote {
            editor: RefCell::new(Editor {
                document: blocks,
                command_version: 0,
                state: LiveState {
                    ready: true,
                    ..Default::default()
                },
                incoming,
            }),
            outgoing,
            storage: None,
            task: tokio::spawn(std::future::pending()),
        };
        live.editor.borrow_mut().refresh()?;
        let initial = live.state().blocks.unwrap();
        let selection =
            live.block_selection(initial.displayed, ("p".into(), 0), ("p".into(), 0))?;
        let edited = live.command(
            initial.displayed,
            BlockCommand::Insert {
                at: selection.head.clone(),
                text: "я🚲".into(),
            },
        )?;
        let before = live.state();
        let snapshot = || -> Result<Vec<u8>> {
            let owner = live.editor.borrow();
            Ok(owner.document.editor()?.note().snapshot()?)
        };
        let bytes = snapshot()?;
        assert_eq!(queued.len(), 1); // Exactly one packet for this action.
        let _ = queued.try_recv()?;
        for command in [
            BlockCommand::Select(Some(selection.clone())),
            BlockCommand::Insert {
                at: selection.head.clone(),
                text: "lost".into(),
            },
            BlockCommand::InsertTask {
                at: selection.head.clone(),
                task: Uuid::now_v7(),
            },
            BlockCommand::SetKind {
                block: "p".into(),
                kind: BlockKind::NumberedItem,
            },
            BlockCommand::SetBold {
                selection: selection.clone(),
                enabled: true,
            },
            BlockCommand::Enter {
                selection: selection.clone(),
            },
            BlockCommand::BackspaceAtStart {
                selection: selection.clone(),
            },
            BlockCommand::Split {
                at: selection.head.clone(),
            },
            BlockCommand::SplitSelection {
                selection: selection.clone(),
            },
            BlockCommand::JoinPrevious { right: "p".into() },
            BlockCommand::Delete {
                blocks: vec!["p".into()],
            },
            BlockCommand::TypeAfterDeletion {
                text: "stale".into(),
            },
            BlockCommand::MoveBefore {
                block: "p".into(),
                before: None,
            },
            BlockCommand::PasteBefore {
                blocks: initial.blocks.to_vec(),
                before: None,
            },
            BlockCommand::MoveBlocksBefore {
                blocks: vec!["p".into()],
                before: None,
            },
            BlockCommand::Undo,
            BlockCommand::Redo,
        ] {
            assert!(live.command(initial.displayed, command).is_err());
            assert_eq!(snapshot()?, bytes);
            assert_eq!(live.state(), before);
            assert!(queued.is_empty());
        }
        let undone = live.command(edited.blocks.unwrap().displayed, BlockCommand::Undo)?;
        assert_eq!(queued.len(), 1);
        let _ = queued.try_recv()?;
        let empty = live.command(undone.blocks.unwrap().displayed, BlockCommand::Undo)?;
        assert!(queued.is_empty()); // Empty history creates no packet.
        let state = empty.blocks.as_ref().unwrap();
        assert!(!state.can_undo && state.can_redo);
        let bytes = snapshot()?;
        let at = live
            .block_selection(state.displayed, ("p".into(), 0), ("p".into(), 0))?
            .head;
        for command in [
            BlockCommand::Insert {
                at,
                text: "x".repeat(nerveboard_core::MAX_UPDATE_BYTES),
            },
            BlockCommand::MoveBefore {
                block: "missing".into(),
                before: None,
            },
        ] {
            assert!(live.command(state.displayed, command).is_err());
            assert_eq!(snapshot()?, bytes);
            assert_eq!(live.state(), empty);
            assert!(queued.is_empty());
        }
        Ok(())
    }
}
