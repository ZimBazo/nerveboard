//! Pure recovery shared by persistent block opens. No I/O, ACKs, command replay
//! or new identities; stored packets remain opaque outside the sync boundary.

use nerveboard_outbox::StoredChange;
use nerveboard_sync::{Error, blocks};

pub enum RecoveryStop {
    /// A fresh snapshot cannot clear a recorded server refusal automatically.
    ServerRejected,
    Local(Error),
}

pub struct BlockRecovery<'a> {
    /// Valid server state plus exactly `replay`, ready to open with a fresh ID.
    pub snapshot: Vec<u8>,
    /// Still unconfirmed, including packets already present in the snapshot.
    pub replay: &'a [StoredChange],
    /// First blocked packet and the WHOLE remaining FIFO, with original bytes.
    pub held: &'a [StoredChange],
    pub blocked: Option<RecoveryStop>,
    /// Readable export only. Failure to decode a supplied local snapshot must
    /// not discard either partition or silently claim a complete draft.
    pub draft: Option<Result<BlockDraft, Error>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DraftSource {
    /// Caller-supplied complete local state; not merged with the server here.
    LocalSnapshot,
    /// Only this many packets from the start of the queue could be decoded.
    /// May include held packets, but this NEVER authorizes their transmission.
    QueuePrefix { applied: usize },
}

#[derive(Debug)]
pub struct BlockDraft {
    /// Full validated state behind `text`. Supplied local bytes stay exact.
    pub snapshot: Vec<u8>,
    /// Display order, newline between blocks; task embeds become `[task:<UUID>]`.
    /// This is a lossy readable export, not an editing or network format.
    pub text: String,
    pub source: DraftSource,
}

/// Recover the maximal eligible FIFO prefix over a complete server snapshot.
/// An empty server record starts with the shared paragraph. All inputs remain
/// caller-owned and untouched, including an undecodable local snapshot.
///
/// Stop on the first recorded refusal or failed merge. Never skip a packet to
/// seek a dependency later in the queue. `held` cannot be ACKed, archived away,
/// or sent merely because recovery produced a readable draft. Resolving a server
/// refusal and explicitly retrying the SAME ID/bytes is a separate operation.
///
/// For a full draft after an invalid/incomplete/over-limit merge, supply the
/// paused local snapshot from the same scope/FIFO separately. Without it the
/// export is explicitly just the decodable queue prefix. Arbitrary invalid bytes
/// cannot yield full text.
pub fn recover_blocks<'a>(
    server: &[u8],
    changes: &'a [StoredChange],
    local_snapshot: Option<&[u8]>,
) -> Result<BlockRecovery<'a>, Error> {
    let mut note = if server.is_empty() {
        blocks::Note::new()?
    } else {
        blocks::Note::from_snapshot(server)?
    };
    let mut count = 0;
    let mut blocked = None;
    for change in changes {
        if change.rejected {
            blocked = Some(RecoveryStop::ServerRejected);
            break;
        }
        if let Err(error) = note.apply(&change.update) {
            blocked = Some(RecoveryStop::Local(error));
            break;
        }
        count += 1;
    }
    let snapshot = note.snapshot()?;
    let (replay, held) = changes.split_at(count);
    let draft = if held.is_empty() {
        None
    } else {
        Some(match local_snapshot {
            Some(bytes) => blocks::Note::from_snapshot(bytes).and_then(|local| {
                readable(&local).map(|text| BlockDraft {
                    snapshot: bytes.to_vec(),
                    text,
                    source: DraftSource::LocalSnapshot,
                })
            }),
            None => {
                // A refusal may be locally valid. Decode for export only; use
                // no backup editor/history and do not modify the replay split.
                let mut applied = count;
                for change in held {
                    if note.apply(&change.update).is_err() {
                        break;
                    }
                    applied += 1;
                }
                note.snapshot().and_then(|snapshot| {
                    readable(&note).map(|text| BlockDraft {
                        snapshot,
                        text,
                        source: DraftSource::QueuePrefix { applied },
                    })
                })
            }
        })
    };
    Ok(BlockRecovery {
        snapshot,
        replay,
        held,
        blocked,
        draft,
    })
}

pub(super) fn readable(note: &blocks::Note) -> Result<String, Error> {
    Ok(readable_blocks(&note.blocks()?))
}

/// Export visible text, expanding only genuine task embeds to stable references.
pub fn readable_blocks(blocks: &[blocks::Block]) -> String {
    let mut text = String::new();
    for (index, block) in blocks.iter().enumerate() {
        if index != 0 {
            text.push('\n');
        }
        let mut tasks = block.tasks.iter().peekable();
        let mut offset = 0;
        for ch in block.text.chars() {
            if let Some((_, id)) = tasks.next_if(|(at, _)| *at == offset) {
                text.push_str(&format!("[task:{id}]"));
            } else {
                text.push(ch);
            }
            offset += ch.len_utf16() as u64;
        }
    }
    text
}
