use std::time::Duration;

use similar::{ChangeTag, TextDiff, utils::TextDiffRemapper};
use y_octo::{TextDelta, TextDeltaOp, TextInsert};

// Match complete Unicode scalars, slice at UTF-8 boundaries and address the
// Yjs sequence in UTF-16 code units. Newlines are ordinary text in the node.
pub(super) fn delta(old: &str, new: &str) -> TextDelta {
    let mut ops = Vec::with_capacity(3);
    visit_changes(old, new, |tag, part| ops.push(operation(tag, part)));
    ops
}

/// Map UTF-8 byte offsets through the same unchanged runs used for edits.
/// A caret on an insertion boundary stays before the inserted text.
pub fn remap_offsets(old: &str, new: &str) -> impl Fn(usize) -> usize + use<> {
    let mut runs = Vec::new();
    let (mut before, mut after) = (0, 0);
    let suffix = visit_changes(old, new, |tag, part| match tag {
        ChangeTag::Equal => {
            runs.push((before, after, part.len()));
            before += part.len();
            after += part.len();
        }
        ChangeTag::Insert => after += part.len(),
        ChangeTag::Delete => before += part.len(),
    });
    runs.push((before, after, suffix));
    move |offset| {
        if offset == 0 {
            return 0;
        }
        for &(start, target, len) in &runs {
            if offset <= start + len {
                return target + offset.saturating_sub(start);
            }
        }
        after
    }
}

fn visit_changes(old: &str, new: &str, mut visit: impl FnMut(ChangeTag, &str)) -> usize {
    let prefix = common_bytes(old.chars(), new.chars());
    if prefix > 0 {
        visit(ChangeTag::Equal, &old[..prefix]);
    }
    let (old, new) = (&old[prefix..], &new[prefix..]);
    let suffix = common_bytes(old.chars().rev(), new.chars().rev());
    let (old, new) = (&old[..old.len() - suffix], &new[..new.len() - suffix]);
    if old.is_empty() {
        visit(ChangeTag::Insert, new);
    } else if new.is_empty() {
        visit(ChangeTag::Delete, old);
    } else {
        // A paste or multi-cursor edit can change several separate ranges.
        // Preserve unchanged runs between them, bounding work on large rewrites.
        let diff = TextDiff::configure()
            .timeout(Duration::from_millis(10))
            .diff_chars(old, new);
        let remap = TextDiffRemapper::from_text_diff(&diff, old, new);
        for op in diff.ops() {
            for (tag, part) in remap.iter_slices(op) {
                visit(tag, part);
            }
        }
    }
    suffix
}

// A V1 varuint takes at most 10 bytes. The commit header, the framing of a
// plain string (two origin IDs, length and flags), and a delete range with
// its client header each fit in 64 bytes. In the most fragmented document
// every deleted UTF-16 unit could belong to a different client.
pub(super) fn update_size_bound(ops: &[TextDeltaOp]) -> usize {
    const OVERHEAD: usize = 64;
    let mut bytes = OVERHEAD;
    for op in ops {
        let size = match op {
            TextDeltaOp::Retain { format: None, .. } => continue,
            TextDeltaOp::Insert {
                insert: TextInsert::Text(text),
                format: None,
            } => text.len().saturating_add(OVERHEAD),
            TextDeltaOp::Delete { delete } => (*delete as usize).saturating_mul(OVERHEAD),
            _ => return usize::MAX,
        };
        bytes = bytes.saturating_add(size);
    }
    bytes
}

fn common_bytes(a: impl Iterator<Item = char>, b: impl Iterator<Item = char>) -> usize {
    a.zip(b)
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum()
}

fn operation(tag: ChangeTag, part: &str) -> TextDeltaOp {
    match tag {
        ChangeTag::Equal => TextDeltaOp::Retain {
            retain: part.encode_utf16().count() as u64,
            format: None,
        },
        ChangeTag::Delete => TextDeltaOp::Delete {
            delete: part.encode_utf16().count() as u64,
        },
        ChangeTag::Insert => TextDeltaOp::Insert {
            insert: TextInsert::Text(part.to_owned()),
            format: None,
        },
    }
}

#[test]
fn selection_between_remote_edits() {
    let shift = remap_offsets("abCDxy", "a!bCDx?y");
    assert_eq!(shift(3), 4);
    assert_eq!((shift(4), shift(2)), (5, 3));
    let shift = remap_offsets("а🦀б", "яа🦀б!");
    assert_eq!(shift("а🦀".len()), "яа🦀".len());
    assert_eq!(remap_offsets("ab", "a!b")(1), 1);
    assert_eq!(remap_offsets("abc", "")(2), 0);
}
