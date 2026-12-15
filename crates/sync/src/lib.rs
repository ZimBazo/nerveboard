//! Plain text in a single gpdoc-compatible paragraph. Snapshots and edits are
//! both raw Yjs Update V1 bytes. Only the local replica owns its undo history.

mod diff;

use std::panic::{UnwindSafe, catch_unwind};
use std::sync::LazyLock;

use y_octo::{
    Doc, DocOptions, DocSession, Id, JwstCodecError, SessionConfig, SessionUndoConfig, TextInsert,
    TypeIdentity, TypeTarget, Value,
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Codec(#[from] JwstCodecError),
    #[error("invalid note structure")]
    InvalidNote,
    #[error("note update depends on missing changes")]
    Incomplete,
    #[error("invalid Yjs update")]
    InvalidUpdate,
}

const FIELD: &str = "default";
const PARAGRAPH: Id = Id {
    client: 0,
    clock: 0,
};
const TEXT: Id = Id {
    client: 0,
    clock: 1,
};
const TARGET: TypeTarget = TypeTarget::Identity(TypeIdentity::Item(TEXT));

// Client 0 creates just the two structural items, with the same IDs on every
// device. y-octo generates nonzero client IDs for subsequent user edits.
// Keeping XmlText alive even when empty prevents undo of the first insertion
// (or clearing the note) from dropping another author's edits inside it.
static EMPTY: LazyLock<Vec<u8>> = LazyLock::new(|| empty_snapshot().expect("valid note schema"));

fn empty_snapshot() -> Result<Vec<u8>, JwstCodecError> {
    let doc = DocOptions::from_identity(0, String::new()).build();
    let mut root = doc.get_or_create_xml_fragment(FIELD)?;
    let mut paragraph = doc.create_xml_element("paragraph")?;
    paragraph.push(doc.create_xml_text()?)?;
    root.push(paragraph)?;
    doc.encode_update_v1()
}

/// An independent editing session for a shared note.
pub struct Note {
    session: DocSession,
    text: String,
}

impl Default for Note {
    fn default() -> Self {
        Self::new()
    }
}

impl Note {
    /// Start a fresh peer on the common empty document.
    pub fn new() -> Self {
        Self::open(&EMPTY).expect("valid built-in empty note")
    }

    /// Restore a complete snapshot with a fresh peer ID and empty undo stack.
    /// An empty byte slice represents a new database record.
    pub fn from_snapshot(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.is_empty() {
            return Ok(Self::new());
        }
        checked(|| {
            validate(&Doc::try_from_binary_v1(bytes)?)?;
            Self::open(bytes)
        })
    }

    fn open(bytes: &[u8]) -> Result<Self, Error> {
        let config = SessionConfig {
            undo: SessionUndoConfig::Global {
                capture_timeout_ms: 0,
            },
        };
        let session = DocSession::from_update_v1(bytes, DocOptions::default(), config)?;
        let text = session.read_text_string(&TARGET)?;
        Ok(Self { session, text })
    }

    pub fn text(&self) -> String {
        self.text.clone()
    }

    /// Commit a whole-editor change as one undoable transaction. Only the
    /// operations from this transaction are returned for transmission.
    pub fn edit(&mut self, new_text: &str) -> Result<Option<Vec<u8>>, Error> {
        if new_text == self.text {
            return Ok(None);
        }
        let ops = diff::delta(&self.text, new_text);
        let commit = self.session.text_apply_delta(&TARGET, &ops)?;
        new_text.clone_into(&mut self.text);
        Ok(commit.map(|c| c.update))
    }

    /// Integrate a remote update or snapshot without tracking it for undo.
    /// Retry [`Error::Incomplete`] after applying the missing changes.
    pub fn apply(&mut self, update: &[u8]) -> Result<(), Error> {
        // Integration errors can leave partial changes in a y-octo document.
        // Try the merge on a disposable replica before touching local history.
        let current = self.snapshot()?;
        checked(|| integrate(&mut Doc::try_from_binary_v1(current)?, update))?;
        self.session.apply_update_v1(update)?;
        self.text = self.session.read_text_string(&TARGET)?;
        Ok(())
    }

    /// Export the entire CRDT, including deletion information.
    pub fn snapshot(&self) -> Result<Vec<u8>, Error> {
        Ok(self.session.encode_update_v1()?)
    }

    /// Undo one local edit and return the corresponding update for other peers.
    pub fn undo(&mut self) -> Result<Option<Vec<u8>>, Error> {
        let Some(commit) = self.session.undo()? else {
            return Ok(None);
        };
        self.text = self.session.read_text_string(&TARGET)?;
        Ok(Some(commit.update))
    }
}

/// Apply an update to a full database snapshot, or to a new record if
/// `current` is empty. A successful result is independently restorable.
pub fn merge_snapshot(current: &[u8], update: &[u8]) -> Result<Vec<u8>, Error> {
    checked(|| {
        let base = if current.is_empty() {
            &EMPTY[..]
        } else {
            current
        };
        let mut doc = Doc::try_from_binary_v1(base)?;
        validate(&doc)?;
        integrate(&mut doc, update)?;
        Ok(doc.encode_update_v1()?)
    })
}

fn integrate(doc: &mut Doc, update: &[u8]) -> Result<(), Error> {
    doc.apply_update_from_binary_v1(update)?;
    validate(doc)
}

// Only disposable documents are used within this boundary. A decoder panic
// must fail the write without unwinding the request handler.
fn checked<T>(f: impl FnOnce() -> Result<T, Error> + UnwindSafe) -> Result<T, Error> {
    catch_unwind(f).map_err(|_| Error::InvalidUpdate)?
}

fn validate(doc: &Doc) -> Result<(), Error> {
    if doc.has_pending_updates() {
        return Err(Error::Incomplete);
    }
    if doc.keys() != [FIELD] {
        return Err(Error::InvalidNote);
    }
    let root = doc.get_or_create_xml_fragment(FIELD)?;
    let Some(Value::XMLElement(paragraph)) = root.first_child() else {
        return Err(Error::InvalidNote);
    };
    let Some(Value::XMLText(text)) = paragraph.first_child() else {
        return Err(Error::InvalidNote);
    };
    if root.len() != 1
        || paragraph.id() != Some(PARAGRAPH)
        || paragraph.tag_name() != "paragraph"
        || paragraph.len() != 1
        || text.id() != Some(TEXT)
        || !has_only_note_content(doc, text.len())
        || text
            .identity_runs()?
            .iter()
            .any(|run| !matches!(run.insert, TextInsert::Text(_)) || !run.attributes.is_empty())
    {
        return Err(Error::InvalidNote);
    }
    Ok(())
}

// V1 omits root kinds. Map keys and formatting may be invisible when reading
// the fragment. Every live clock must belong to the seed or a UTF-16 unit.
fn has_only_note_content(doc: &Doc, text_len: u64) -> bool {
    let clocks = doc.get_state_vector();
    let total: u128 = clocks.iter().map(|(_, &end)| u128::from(end)).sum();
    let deleted: u128 = doc
        .get_delete_sets()
        .values()
        .flatten()
        .map(|range| u128::from(range.end - range.start))
        .sum();
    clocks.get(&0) == 2 && total.checked_sub(deleted) == Some(2 + u128::from(text_len))
}
