use super::{
    Editor, Error, Kind, Session, append, append_bold, append_kind, embed, format, insert,
    with_address,
};
use crate::blocks::Block;
use nerveboard_core::MAX_UPDATE_BYTES;
use y_octo::{Any, TypeIdentity};

impl Block {
    /// Verify the UTF-16 ranges and task references of imported content.
    /// The encoded size of a paste is checked by the editor.
    pub fn validate_content(&self) -> Result<(), Error> {
        task_bytes(self).map(|_| ())
    }
}

impl Editor {
    /// Insert independent copies in display order, ignoring source IDs and list numbers.
    /// The caret follows the last copy. None inserts at the end, even in an empty note.
    pub fn paste_before(
        &mut self,
        blocks: &[Block],
        before: Option<&str>,
    ) -> Result<Vec<u8>, Error> {
        if let Some(target) = before
            && self.note.layout()?.visible_parts(target).is_none()
        {
            return Err(Error::InvalidUpdate);
        }

        let client = self.session.client();
        let clock = self.note.state_vector().get(&client);
        let mut copies = Vec::new();
        let mut bytes = 0;
        for (i, block) in blocks.iter().enumerate() {
            // Allocate the permanent roots consecutively. Their IDs occur once in
            // roots and twice in the move. The trial checks the full encoded size.
            let id = format::id(client, clock + i as u64);
            bytes += 3 * id.len() + block.text.len();
            // At least a UUID instead of a three-byte placeholder and two
            // binary anchors per style. Bound work before constructing records.
            bytes += (36 - '\u{fffc}'.len_utf8()) * block.tasks.len() + 4 * block.bold.len();
            if bytes > MAX_UPDATE_BYTES {
                return Err(Error::UpdateTooLarge {
                    max_bytes: MAX_UPDATE_BYTES,
                });
            }
            copies.push((id, block, task_bytes(block)?));
        }
        let (id, last, _) = copies.last().ok_or(Error::InvalidUpdate)?;
        let caret = (id.clone(), last.text.encode_utf16().count() as u64);
        let first = self.note.doc.get_or_create_array("deletions")?.len();
        self.commit(self.selection.clone(), Some(caret), |s| {
            with_address(
                s,
                |s| {
                    for (id, ..) in &copies {
                        append(s, "roots", id.as_str().into())?;
                    }
                    // A root must outlive undo. Create the copies hidden, then
                    // track only their reveal so undo leaves no empty paragraphs
                    // and redo retains concurrent edits, including later splits.
                    let mut movement = vec![before.map_or(Any::Null, Any::from)];
                    for (id, block, tasks) in &copies {
                        content(s, id, block, tasks)?;
                        let range = format::encode_pair(id, id);
                        append(s, "deletions", range.clone())?;
                        movement.push(range);
                    }
                    append(s, "moves", Any::Array(movement))
                },
                |s| {
                    let target = TypeIdentity::Root("deletions".into()).into();
                    s.array_remove(&target, first, copies.len() as u64)?;
                    Ok(())
                },
            )
        })
    }
}

// Walk the UTF-16 boundaries once. Unmatched U+FFFCs remain literal text.
fn task_bytes(block: &Block) -> Result<Vec<usize>, Error> {
    if block.bold.iter().any(|range| range.is_empty()) {
        return Err(Error::InvalidUpdate);
    }
    let mut edges = block.bold.iter().flat_map(|r| [r.start, r.end]).peekable();
    let mut tasks = block.tasks.iter().peekable();
    let mut bytes = Vec::new();
    let mut at = 0;
    for (byte, ch) in block.text.char_indices() {
        while edges.next_if_eq(&at).is_some() {}
        if let Some((_, task)) = tasks.next_if(|(pos, _)| *pos == at) {
            if ch != '\u{fffc}' || task.is_nil() {
                return Err(Error::InvalidUpdate);
            }
            bytes.push(byte);
        }
        at += ch.len_utf16() as u64;
    }
    if tasks.next().is_some() || edges.any(|edge| edge != at) {
        return Err(Error::InvalidUpdate);
    }
    Ok(bytes)
}

fn content(s: &mut Session, id: &str, block: &Block, bytes: &[usize]) -> Result<(), Error> {
    let (mut start, mut offset) = (0, 0);
    for (&byte, &(at, task)) in bytes.iter().zip(&block.tasks) {
        if start < byte {
            insert(s, id, offset, &block.text[start..byte])?;
        }
        embed(s, id, at, format::encode_task(task))?;
        start = byte + '\u{fffc}'.len_utf8();
        offset = at + 1;
    }
    if start < block.text.len() {
        insert(s, id, offset, &block.text[start..])?;
    }
    if block.kind != Kind::Paragraph {
        append_kind(s, id, block.kind)?;
    }
    for range in &block.bold {
        append_bold(s, id, range.clone(), true)?;
    }
    Ok(())
}
