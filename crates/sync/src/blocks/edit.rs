mod paste;

use super::history::{Commit, Session};
use super::{Anchor, Bias, Kind, Note, Point, Selection, check_update_size, format};
use crate::Error;
use std::ops::Range;
use uuid::Uuid;
use y_octo::{Any, DocOptions, SessionTxOrigin, SessionValue, TypeIdentity, YTypeKind};

/// A local writer. The read model shares the session's document store.
pub struct Editor {
    pub(super) note: Note,
    pub(super) session: Session,
    pub(super) selection: Option<Selection>,
}

enum SplitMode {
    Always,
    Enter,
}

impl Editor {
    pub fn new(mut note: Note, client: u64) -> Result<Self, Error> {
        if client == 0 || note.state_vector().get(&client) != 0 {
            return Err(Error::InvalidUpdate);
        }
        let mut session = Session::new(DocOptions::from_identity(client, String::new()), 0);
        session.apply_update_v1(&note.snapshot()?)?;
        note.doc = session.doc_ref().clone();
        Ok(Self {
            note,
            session,
            selection: None,
        })
    }

    pub fn note(&self) -> &Note {
        &self.note
    }

    /// A remote packet may echo our changes but cannot allocate our next ID.
    pub fn apply(&mut self, update: &[u8]) -> Result<(), Error> {
        check_update_size(update)?;
        let next = self.note.merged_copy(update)?;
        self.integrate(next, update)
    }

    /// Merge a validated reconnect snapshot without resetting personal history.
    /// Full snapshots have a different size limit from individual packets.
    pub fn merge(&mut self, other: &Note) -> Result<(), Error> {
        let snapshot = other.snapshot()?;
        let next = self.note.merged_copy(&snapshot)?;
        next.check_addresses(&other.parts)?;
        self.integrate(next, &snapshot)
    }

    fn integrate(&mut self, mut next: Note, update: &[u8]) -> Result<(), Error> {
        let before = self.note.state_vector();
        let after = next.state_vector();
        let client = self.session.client();
        if after.get(&client) != before.get(&client) {
            return Err(Error::InvalidUpdate);
        }
        // Deletions alone need not advance clocks.
        if before != after || self.note.doc.get_delete_sets() != next.doc.get_delete_sets() {
            self.session.apply_update_v1(update)?;
            next.doc = self.session.doc_ref().clone();
            self.note = next;
            self.refresh_selection();
        }
        Ok(())
    }

    fn next_id(&self) -> String {
        let client = self.session.client();
        format::id(client, self.note.state_vector().get(&client))
    }

    /// Start a new paragraph only when deletion has left no visible blocks.
    pub fn type_after_deletion(&mut self, text: &str) -> Result<(String, Vec<u8>), Error> {
        check_update_size(text.as_bytes())?;
        if !self.note.layout()?.blocks.is_empty() {
            return Err(Error::InvalidUpdate);
        }
        let id = self.next_id();
        let caret = (id.clone(), text.encode_utf16().count() as u64);
        let update = self.commit(self.selection.clone(), Some(caret), |s| {
            with_address(
                s,
                |s| append(s, "roots", Any::from(id.as_str())),
                |s| insert(s, &id, 0, text),
            )
        })?;
        Ok((id, update))
    }

    pub fn insert(&mut self, block: &str, at: u64, text: &str) -> Result<Vec<u8>, Error> {
        check_update_size(text.as_bytes())?;
        let (source, offset) = self
            .note
            .layout()?
            .source_position(block, at, Bias::Before)?;
        let caret = (block.to_owned(), at + text.encode_utf16().count() as u64);
        let before = Selection::caret(self.note.anchor(block, at, Bias::Before)?);
        self.commit(Some(before), Some(caret), |s| {
            tracked(s, |s| insert(s, &source, offset, text))
        })
    }

    pub fn set_kind(&mut self, block: &str, kind: Kind) -> Result<Option<Vec<u8>>, Error> {
        if self.note.layout()?.visible_parts(block).is_none() {
            return Err(Error::InvalidUpdate);
        }
        if self.note.kind(block)? == kind {
            return Ok(None);
        }
        self.commit(self.selection.clone(), None, |s| {
            tracked(s, |s| append_kind(s, block, kind))
        })
        .map(Some)
    }

    /// Set or clear bold in a half-open UTF-16 range of one visible block.
    pub fn set_bold(
        &mut self,
        block: &str,
        range: Range<u64>,
        enabled: bool,
    ) -> Result<Option<Vec<u8>>, Error> {
        let spans = self.note.layout()?.bold_ranges(block, range)?;
        self.apply_bold(&spans, enabled)
    }

    /// Format the selected text across visible blocks, keeping the current
    /// selection. Block boundaries alone produce no packet or history step.
    pub fn set_bold_selection(
        &mut self,
        selection: &Selection,
        enabled: bool,
    ) -> Result<Option<Vec<u8>>, Error> {
        let (anchor, head) = self.selection_points(selection)?;
        let layout = self.note.layout()?;
        let (blocks, start, end) = layout.selected_blocks(anchor, head)?;
        let spans = layout.selected_ranges(blocks, start, end);
        self.apply_bold(&spans, enabled)
    }

    fn apply_bold(
        &mut self,
        spans: &[(String, u64, u64)],
        enabled: bool,
    ) -> Result<Option<Vec<u8>>, Error> {
        if spans.is_empty() {
            return Ok(None);
        }
        self.commit(self.selection.clone(), None, |s| {
            tracked(s, |s| {
                for (source, at, len) in spans {
                    append_bold(s, source, *at..at + len, enabled)?;
                }
                Ok(())
            })
        })
        .map(Some)
    }

    pub fn insert_task(&mut self, block: &str, at: u64, task: Uuid) -> Result<Vec<u8>, Error> {
        if task.is_nil() {
            return Err(Error::InvalidUpdate);
        }
        let (source, offset) = self
            .note
            .layout()?
            .source_position(block, at, Bias::Before)?;
        let before = Selection::caret(self.note.anchor(block, at, Bias::Before)?);
        self.commit(Some(before), Some((block.to_owned(), at + 1)), |s| {
            tracked(s, |s| embed(s, &source, offset, format::encode_task(task)))
        })
    }

    /// Resolve both ends for a command, rejecting stale anchors without changing selection.
    pub fn selection_points(&self, selection: &Selection) -> Result<(Point, Point), Error> {
        self.check_selection(selection)?;
        self.note
            .resolve_selection(selection)?
            .ok_or(Error::StaleSelection)
    }

    /// Empty text deletes a range. An empty deletion creates no undo step.
    pub fn replace_selection(
        &mut self,
        selection: &Selection,
        text: &str,
    ) -> Result<Option<(Anchor, Vec<u8>)>, Error> {
        let (anchor, head) = self.selection_points(selection)?;
        if !text.is_empty() {
            check_update_size(text.as_bytes())?;
        }
        if anchor == head && text.is_empty() {
            return Ok(None);
        }
        let edit = self.note.layout()?.replacement(anchor, head)?;
        let (target, at) = edit.target;
        let inserted = text.encode_utf16().count() as u64;
        let caret = (edit.start.0, edit.start.1 + inserted);
        let packet = self.commit(Some(selection.clone()), Some(caret), |s| {
            tracked(s, |s| {
                if !text.is_empty() {
                    insert(s, &target, at, text)?;
                }
                for (source, mut offset, len) in edit.cuts.iter().cloned() {
                    if source == target && offset >= at {
                        offset += inserted;
                    }
                    s.text_remove_root(&source, offset, len)?;
                }
                for join in &edit.joins {
                    append(s, "joins", join.clone())?;
                }
                Ok(())
            })
        })?;
        let anchor = self
            .selection
            .as_ref()
            .expect("replacement sets a caret")
            .head
            .clone();
        Ok(Some((anchor, packet)))
    }

    pub fn split(&mut self, block: &str, at: u64) -> Result<(String, Vec<u8>), Error> {
        let selection = Selection::caret(self.note.anchor(block, at, Bias::Before)?);
        self.split_selection(&selection)
    }

    /// Always create a new right block, even for an empty list item.
    pub fn split_selection(&mut self, selection: &Selection) -> Result<(String, Vec<u8>), Error> {
        self.split_or_exit(selection, SplitMode::Always)
    }

    /// A caret in an empty item ends the list in place. Otherwise replace
    /// the selection and split in one history step and packet.
    pub fn enter(&mut self, selection: &Selection) -> Result<Vec<u8>, Error> {
        Ok(self.split_or_exit(selection, SplitMode::Enter)?.1)
    }

    fn split_or_exit(
        &mut self,
        selection: &Selection,
        mode: SplitMode,
    ) -> Result<(String, Vec<u8>), Error> {
        let (anchor, head) = self.selection_points(selection)?;
        let at_start = anchor == head && anchor.1 == 0;
        let layout = self.note.layout()?;
        let edit = layout.replacement(anchor, head)?;
        let left = edit.start.0;
        let continuation = match self.note.kind(&left)? {
            Kind::Paragraph | Kind::Heading | Kind::Heading2 => None,
            kind @ (Kind::BulletedItem | Kind::NumberedItem) => Some(kind),
            Kind::Checkbox(_) => Some(Kind::Checkbox(false)),
        };
        if matches!(mode, SplitMode::Enter) && at_start && continuation.is_some() {
            let parts = layout.visible_parts(&left).ok_or(Error::InvalidUpdate)?;
            if parts.iter().all(|id| layout.parts[id].text.is_empty()) {
                let update = self.reset_to_paragraph(&left, selection)?;
                return Ok((left, update));
            }
        }
        let (source, offset) = edit.target;
        let right = self.next_id();
        let update = self.commit(Some(selection.clone()), Some((right.clone(), 0)), |s| {
            with_address(
                s,
                |s| embed(s, &source, offset, right.as_str().into()),
                |s| {
                    for (target, mut at, len) in edit.cuts.iter().cloned() {
                        if target == source && at >= offset {
                            at += 1; // Do not delete the permanent split marker.
                        }
                        s.text_remove_root(&target, at, len)?;
                    }
                    for join in &edit.joins {
                        append(s, "joins", join.clone())?;
                    }
                    append(s, "splits", right.as_str().into())?;
                    if let Some(kind) = continuation {
                        append_kind(s, &right, kind)?;
                    }
                    Ok(())
                },
            )
        })?;
        Ok((right, update))
    }

    pub fn move_before(&mut self, block: &str, before: Option<&str>) -> Result<Vec<u8>, Error> {
        let movement = self.note.layout()?.movement(block, before)?;
        self.append("moves", vec![movement])
    }

    /// Move consecutive visible blocks in display order as one v1 record.
    /// Dropping at the existing successor preserves both history stacks.
    pub fn move_blocks_before(
        &mut self,
        blocks: &[&str],
        before: Option<&str>,
    ) -> Result<Option<Vec<u8>>, Error> {
        let layout = self.note.layout()?;
        let range = layout.move_range(blocks, before)?;
        if layout.blocks.get(range.end).map(|parts| parts[0].as_str()) == before {
            return Ok(None);
        }
        let movement = layout.move_record(range, before);
        self.append("moves", vec![movement]).map(Some)
    }

    pub fn join_previous(&mut self, right: &str) -> Result<Vec<u8>, Error> {
        self.join(right, self.selection.clone())
    }

    /// Structural Backspace accepts only a caret at UTF-16 offset zero.
    /// The first paragraph has no predecessor and produces no packet.
    pub fn backspace_at_start(&mut self, selection: &Selection) -> Result<Option<Vec<u8>>, Error> {
        let (anchor, head) = self.selection_points(selection)?;
        if anchor != head || anchor.1 != 0 {
            return Err(Error::InvalidUpdate);
        }
        let block = anchor.0;
        if self.note.kind(&block)? != Kind::Paragraph {
            return self.reset_to_paragraph(&block, selection).map(Some);
        }
        let layout = self.note.layout()?;
        let first = layout.blocks.first().ok_or(Error::StaleSelection)?;
        if first[0] == block {
            return Ok(None);
        }
        self.join(&block, Some(selection.clone())).map(Some)
    }

    fn reset_to_paragraph(&mut self, block: &str, selection: &Selection) -> Result<Vec<u8>, Error> {
        self.commit(Some(selection.clone()), Some((block.to_owned(), 0)), |s| {
            tracked(s, |s| append_kind(s, block, Kind::Paragraph))
        })
    }

    fn join(&mut self, right: &str, before: Option<Selection>) -> Result<Vec<u8>, Error> {
        let layout = self.note.layout()?;
        let join = layout.join_previous(right)?;
        let index = layout
            .blocks
            .iter()
            .position(|parts| parts[0] == right)
            .ok_or(Error::InvalidUpdate)?;
        let left = &layout.blocks[index - 1]; // join_previous validated a predecessor.
        let seam = left.iter().map(|id| layout.parts[id].len()).sum();
        let caret = (left[0].clone(), seam);
        self.commit(before, Some(caret), |s| {
            tracked(s, |s| append(s, "joins", join.clone()))
        })
    }

    pub fn delete(&mut self, blocks: &[&str]) -> Result<Vec<u8>, Error> {
        let ranges = self.note.layout()?.deletions(blocks)?;
        self.append("deletions", ranges)
    }

    fn append(&mut self, array: &str, records: Vec<Any>) -> Result<Vec<u8>, Error> {
        self.commit(self.selection.clone(), None, |s| {
            tracked(s, |s| {
                for record in &records {
                    append(s, array, record.clone())?;
                }
                Ok(())
            })
        })
    }
}

fn append_kind(s: &mut Session, block: &str, kind: Kind) -> Result<(), Error> {
    append(s, &format!("{}{block}", format::KIND), kind.encode().into())
}

fn append_bold(
    s: &mut Session,
    source: &str,
    range: Range<u64>,
    enabled: bool,
) -> Result<(), Error> {
    let target = TypeIdentity::Root(source.to_owned()).into();
    let record = format::encode_bold(range, enabled, |i, assoc| {
        s.create_relative_position(&target, i, assoc)
    })?;
    append(s, &format!("{}{source}", format::BOLD), record)
}

fn append(s: &mut Session, array: &str, record: Any) -> Result<(), Error> {
    let target = s.ensure_root(array, YTypeKind::Array)?.into();
    s.array_push(&target, vec![SessionValue::Any(Any::Array(vec![record]))])?;
    Ok(())
}

fn insert(s: &mut Session, source: &str, at: u64, text: &str) -> Result<(), Error> {
    s.ensure_root(source, YTypeKind::Text)?;
    s.text_insert_root(source, at, text)?;
    Ok(())
}

fn embed(s: &mut Session, source: &str, at: u64, value: Any) -> Result<(), Error> {
    let target = s.ensure_root(source, YTypeKind::Text)?.into();
    s.text_insert_embed(&target, at, value)?;
    Ok(())
}

fn tracked(
    s: &mut Session,
    edit: impl FnOnce(&mut Session) -> Result<(), Error>,
) -> Result<Commit, Error> {
    s.begin_tx(SessionTxOrigin::Tracked)?;
    edit(s)?;
    s.commit_tx()?.ok_or(Error::InvalidUpdate)
}

// A source or split marker outlives undo. Send both transactions as one packet.
fn with_address(
    s: &mut Session,
    address: impl FnOnce(&mut Session) -> Result<(), Error>,
    edit: impl FnOnce(&mut Session) -> Result<(), Error>,
) -> Result<Commit, Error> {
    let before = s.encode_state_vector_v1()?;
    s.begin_tx(SessionTxOrigin::Untracked)?;
    address(s)?;
    s.commit_tx()?;
    let mut commit = tracked(s, edit)?;
    commit.update = s.encode_diff_v1(&before)?;
    Ok(commit)
}
