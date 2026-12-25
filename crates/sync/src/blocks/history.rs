use super::{Anchor, Bias, Editor, Note, Point, Selection, check_snapshot_size, check_update_size};
use crate::Error;
use y_octo::{DocSession, SessionCommit, UndoStack, UndoStackId};

type Ends = (Option<Selection>, Option<Selection>);
pub(super) type Session = DocSession<Ends>;
pub(super) type Commit = SessionCommit<Ends>;

impl Selection {
    pub fn caret(anchor: Anchor) -> Self {
        Self {
            head: anchor.clone(),
            anchor,
        }
    }
}

impl Editor {
    pub fn selection(&self) -> Option<&Selection> {
        self.selection.as_ref()
    }

    /// Record a UI selection change without creating an undo step.
    pub fn set_selection(&mut self, selection: Option<Selection>) -> Result<(), Error> {
        if let Some(range) = &selection {
            self.check_selection(range)?;
        }
        self.selection = selection;
        Ok(())
    }

    /// Reject anchors from a different displayed document before a command.
    pub fn check_selection(&self, selection: &Selection) -> Result<(), Error> {
        for end in [&selection.anchor, &selection.head] {
            if !std::sync::Arc::ptr_eq(&end.revision, &self.note.revision) {
                return Err(Error::StaleSelection);
            }
        }
        Ok(())
    }

    pub fn can_undo(&self) -> bool {
        self.session.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.session.can_redo()
    }

    pub fn undo(&mut self) -> Result<Option<Vec<u8>>, Error> {
        self.history(UndoStack::Undo)
    }

    pub fn redo(&mut self) -> Result<Option<Vec<u8>>, Error> {
        self.history(UndoStack::Redo)
    }

    fn history(&mut self, stack: UndoStack) -> Result<Option<Vec<u8>>, Error> {
        let Some(commit) = self.execute(|session| {
            Ok(match stack {
                UndoStack::Undo => session.undo()?,
                UndoStack::Redo => session.redo()?,
            })
        })?
        else {
            return Ok(None);
        };
        if let Some(ends) = commit.selection_meta {
            let (other, selection) = match stack {
                UndoStack::Undo => (UndoStack::Redo, ends.0.clone()),
                UndoStack::Redo => (UndoStack::Undo, ends.1.clone()),
            };
            self.session
                .set_stack_selection_meta(UndoStackId(0), other, ends)?;
            self.selection = selection;
            self.refresh_selection();
        }
        Ok(Some(commit.update))
    }

    // Keep a live selection bound to surviving items when a peer undoes text.
    // An older copy held by a delayed command keeps its original revision.
    pub(super) fn refresh_selection(&mut self) {
        let Some(selection) = &mut self.selection else {
            return;
        };
        for end in [&mut selection.anchor, &mut selection.head] {
            if let Some(pos) = self.note.doc.resolve_relative_position(&end.position, true)
                && let y_octo::TypeIdentity::Root(source) = pos.r#type
                && let Ok(text) = self.note.doc.get_or_create_text(source)
                && let Ok(position) = text.relative_position(pos.index, pos.assoc)
            {
                end.position = position;
            }
            end.revision = self.note.revision.clone();
        }
    }

    pub(super) fn commit(
        &mut self,
        before: Option<Selection>,
        caret: Option<Point>,
        edit: impl Fn(&mut Session) -> Result<Commit, Error>,
    ) -> Result<Vec<u8>, Error> {
        let result = self
            .execute(|session| edit(session).map(Some))?
            .ok_or(Error::InvalidUpdate)?;
        self.selection = before.clone();
        if let Some((block, at)) = caret {
            self.selection = Some(Selection::caret(self.note.anchor(
                &block,
                at,
                Bias::Before,
            )?));
        } else {
            self.refresh_selection();
        }
        self.session
            .set_undo_selection_meta((before, self.selection.clone()))?;
        Ok(result.update)
    }

    // A failed pop consumes only the trial stack. No work can interleave
    // between validation and execution on the sole live session.
    fn execute(
        &mut self,
        run: impl Fn(&mut Session) -> Result<Option<Commit>, Error>,
    ) -> Result<Option<Commit>, Error> {
        let mut trial = self.session.history_trial()?;
        let expected = run(&mut trial)?;
        if let Some(change) = &expected {
            check_update_size(&change.update)?;
        }
        let mut next = Note::validated(trial.doc_ref().clone())?;
        next.check_addresses(&self.note.parts)?;
        let snapshot = next.snapshot()?;
        check_snapshot_size(&snapshot)?;
        drop(trial);
        let actual = run(&mut self.session)?;
        debug_assert!(expected.as_ref().map(|c| &c.update) == actual.as_ref().map(|c| &c.update));
        next.doc = self.session.doc_ref().clone();
        debug_assert!(snapshot == next.snapshot()?);
        if actual.is_some() {
            self.note = next;
        }
        Ok(actual)
    }
}
