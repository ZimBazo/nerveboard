use super::{Bias, Layout};

impl Layout {
    // Plain text cannot change boundaries. Follow only this source's
    // fragments, regardless of their current display order.
    pub fn insert_text(&mut self, source: &str, offset: u64, text: &str) {
        let added = text.encode_utf16().count() as u64;
        let mut id = source.to_owned();
        loop {
            let part = self.parts.get_mut(&id).unwrap();
            if part.start > offset {
                part.start += added;
            } else if offset <= part.start + part.len() {
                let mut units = offset - part.start;
                for (at, _) in &mut part.tasks {
                    if *at >= units {
                        *at += added;
                    }
                }
                let mut byte = 0;
                for ch in part.text.chars() {
                    if units == 0 {
                        break;
                    }
                    units -= ch.len_utf16() as u64;
                    byte += ch.len_utf8();
                }
                part.text.insert_str(byte, text);
            }
            if part.end == source {
                break;
            }
            id.clone_from(&part.end);
        }
    }

    pub(super) fn block(&self, id: &str) -> &Vec<String> {
        self.visible_parts(id).unwrap()
    }

    pub fn position(&self, block: &str, at: u64, bias: Bias) -> (String, u64) {
        self.source_position(block, at, bias).unwrap()
    }
}
