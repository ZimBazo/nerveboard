//! Block note synchronization. Schema, editing and merging live in [blocks].

pub mod blocks;

use std::panic::{UnwindSafe, catch_unwind};
use y_octo::JwstCodecError;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Codec(#[from] JwstCodecError),
    #[error("invalid note structure")]
    InvalidNote,
    #[error("note update depends on missing changes")]
    Incomplete,
    #[error("selection is no longer current")]
    StaleSelection,
    #[error("invalid Yjs update")]
    InvalidUpdate,
    #[error("note update exceeds {max_bytes} bytes")]
    UpdateTooLarge { max_bytes: usize },
    #[error("note snapshot exceeds {max_bytes} bytes")]
    SnapshotTooLarge { max_bytes: usize },
}

// Only disposable documents are used within this boundary. A decoder panic
// must fail the write without unwinding the request handler.
fn checked<T>(f: impl FnOnce() -> Result<T, Error> + UnwindSafe) -> Result<T, Error> {
    catch_unwind(f).map_err(|_| Error::InvalidUpdate)?
}
