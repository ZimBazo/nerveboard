//! Block notes (ADR-0005). Only complete, validated states are published.
//! A full snapshot and a single network update share the V1 encoding but
//! have different limits and different entry points.

mod edit;
pub mod format;
mod history;
mod layout;
mod read;
mod schema;
mod selection;

pub use edit::Editor;
pub use format::Kind;
pub use read::Block;
pub use selection::{Anchor, Bias, Point, Selection};

use crate::{Error, checked};
use nerveboard_core::{MAX_SNAPSHOT_BYTES, MAX_UPDATE_BYTES};
use schema::{Positions, validate};
use y_octo::{Any, Doc, DocOptions, StateVector};

/// Local document identity, shared with the strict anchor validity check.
/// Not a server revision or a portable/persistent token.
#[derive(Clone, Debug)]
pub struct Revision(std::sync::Arc<()>);

impl PartialEq for Revision {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Revision {}

/// A validated block document, independent of any local editing session.
pub struct Note {
    doc: Doc,
    parts: Positions,
    // Local identity only. Anchors can outlive this state for display.
    revision: std::sync::Arc<()>,
    view: std::sync::OnceLock<read::View>,
}

impl Note {
    pub fn revision(&self) -> Revision {
        Revision(self.revision.clone())
    }

    /// Every author starts with the same root item (client 0, clock 0).
    pub fn new() -> Result<Self, Error> {
        let doc = DocOptions::from_identity(0, String::new()).build();
        doc.get_or_create_array("roots")?.push(Any::from("p"))?;
        Self::validated(doc)
    }

    /// Open a complete snapshot. An empty byte slice is not a document.
    pub fn from_snapshot(snapshot: &[u8]) -> Result<Self, Error> {
        check_snapshot_size(snapshot)?;
        checked(|| Self::validated(Doc::try_from_binary_v1(snapshot)?))
    }

    fn validated(doc: Doc) -> Result<Self, Error> {
        let parts = validate(&doc)?;
        Ok(Self {
            doc,
            parts,
            revision: Default::default(),
            view: Default::default(),
        })
    }

    pub fn snapshot(&self) -> Result<Vec<u8>, Error> {
        let bytes = self.doc.encode_update_v1()?;
        if bytes.len() <= MAX_SNAPSHOT_BYTES {
            return Ok(bytes);
        }
        // Discard only the copy's history-retained tombstones before rejecting.
        Ok(Doc::try_from_binary_v1(bytes)?.encode_update_v1()?)
    }

    pub fn state_vector(&self) -> StateVector {
        self.doc.get_state_vector()
    }

    /// Apply one network packet. A rejected merge leaves this note untouched.
    pub fn apply(&mut self, update: &[u8]) -> Result<(), Error> {
        check_update_size(update)?;
        *self = self.merged_copy(update)?;
        Ok(())
    }

    /// Merge another full, independently validated snapshot.
    pub fn merge(&mut self, other: &Self) -> Result<(), Error> {
        let merged = self.merged_copy(&other.snapshot()?)?;
        merged.check_addresses(&other.parts)?;
        *self = merged;
        Ok(())
    }

    fn merged_copy(&self, bytes: &[u8]) -> Result<Self, Error> {
        let snapshot = self.snapshot()?;
        let previous = &self.parts;
        checked(|| {
            let doc = Doc::try_from_binary_v1(snapshot)?;
            Self::integrate(doc, previous, bytes).map(|(note, _)| note)
        })
    }

    /// Use a disposable copy when the caller still holds the original state.
    /// This avoids decoding the base again on each incoming update.
    pub fn into_merged(self, update: &[u8]) -> Result<Self, Error> {
        check_update_size(update)?;
        checked(move || Self::integrate(self.doc, &self.parts, update).map(|(note, _)| note))
    }

    fn integrate(
        mut doc: Doc,
        previous: &Positions,
        bytes: &[u8],
    ) -> Result<(Self, Vec<u8>), Error> {
        doc.apply_update_from_binary_v1(bytes)?;
        let merged = Self::validated(doc)?;
        merged.check_addresses(previous)?;
        let snapshot = merged.snapshot()?;
        check_snapshot_size(&snapshot)?;
        Ok((merged, snapshot))
    }

    // A split can become inactive but its marker must remain addressable.
    fn check_addresses(&self, previous: &Positions) -> Result<(), Error> {
        for (id, (source, _)) in previous {
            if !self
                .parts
                .get(id)
                .is_some_and(|(parent, _)| parent == source)
            {
                return Err(Error::InvalidNote);
            }
        }
        Ok(())
    }
}

/// Server-side merge of one packet into a stored snapshot.
/// An uninitialized database record starts with the common empty paragraph.
pub fn merge_snapshot(current: &[u8], update: &[u8]) -> Result<Vec<u8>, Error> {
    check_update_size(update)?;
    let base = if current.is_empty() {
        Note::new()?
    } else {
        Note::from_snapshot(current)?
    };
    checked(move || Note::integrate(base.doc, &base.parts, update).map(|(_, snapshot)| snapshot))
}

fn check_update_size(bytes: &[u8]) -> Result<(), Error> {
    if bytes.is_empty() {
        return Err(Error::InvalidUpdate);
    }
    if bytes.len() > MAX_UPDATE_BYTES {
        return Err(Error::UpdateTooLarge {
            max_bytes: MAX_UPDATE_BYTES,
        });
    }
    Ok(())
}

fn check_snapshot_size(bytes: &[u8]) -> Result<(), Error> {
    if bytes.len() > MAX_SNAPSHOT_BYTES {
        return Err(Error::SnapshotTooLarge {
            max_bytes: MAX_SNAPSHOT_BYTES,
        });
    }
    Ok(())
}
