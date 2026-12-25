//! Whole blocks use the same plain text as recovery. Metadata carries only
//! content: a paste creates new block IDs and recalculates list numbers.
use gpui::{ClipboardEntry, ClipboardItem};
use nerveboard_core::MAX_SNAPSHOT_BYTES;
use nerveboard_live::{Block, BlockKind, recovery::readable_blocks};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, ops::Range};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
enum Metadata<'a> {
    #[serde(rename = "nervboard.blocks.v1", borrow)]
    Blocks(Vec<Content<'a>>),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Content<'a> {
    kind: &'a str,
    text: Cow<'a, str>,
    tasks: Cow<'a, [(u64, Uuid)]>,
    bold: Cow<'a, [Range<u64>]>,
}

pub(super) fn encode(blocks: &[Block]) -> Option<ClipboardItem> {
    if blocks.is_empty() {
        return None;
    }
    let rows = blocks
        .iter()
        .map(|block| Content {
            kind: block.kind.encode(),
            text: Cow::Borrowed(&block.text),
            tasks: Cow::Borrowed(&block.tasks),
            bold: Cow::Borrowed(&block.bold),
        })
        .collect();
    let metadata = serde_json::to_string(&Metadata::Blocks(rows)).ok()?;
    if metadata.len() > MAX_SNAPSHOT_BYTES {
        return None;
    }
    Some(ClipboardItem::new_string_with_metadata(
        readable_blocks(blocks),
        metadata,
    ))
}

pub(super) fn decode(item: &ClipboardItem) -> Option<Vec<Block>> {
    // ClipboardItem::text() discards a single empty row. A multi-entry
    // clipboard cannot be described by a single block payload.
    let [ClipboardEntry::String(entry)] = item.entries() else {
        return None;
    };
    let metadata = entry.metadata.as_deref()?;
    if metadata.len() > MAX_SNAPSHOT_BYTES || entry.text.len() > MAX_SNAPSHOT_BYTES {
        return None;
    }
    let Metadata::Blocks(rows) = serde_json::from_str(metadata).ok()?;
    if rows.is_empty() {
        return None;
    }
    let mut blocks = Vec::with_capacity(rows.len());
    for row in rows {
        let block = Block {
            id: String::new(),
            number: None,
            kind: BlockKind::decode(row.kind)?,
            text: row.text.into_owned(),
            tasks: row.tasks.into_owned(),
            bold: row.bold.into_owned(),
        };
        block.validate_content().ok()?;
        blocks.push(block);
    }
    (readable_blocks(&blocks) == entry.text).then_some(blocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: BlockKind, text: &str) -> Block {
        Block {
            id: String::new(),
            number: None,
            kind,
            text: text.to_owned(),
            tasks: Vec::new(),
            bold: Vec::new(),
        }
    }

    #[test]
    fn exports_only_content_and_distinguishes_task_from_literal_placeholder() {
        let task = Uuid::now_v7();
        let mut first = row(BlockKind::NumberedItem, "🚲\u{fffc}\u{fffc}\nБ");
        first.id = "source-id".into();
        first.number = Some(17);
        first.tasks.push((3, task));
        first.bold.extend([0..2, 3..6]);
        let mut blocks = [
            first,
            row(BlockKind::Heading2, ""),
            row(BlockKind::Checkbox(true), "готово"),
        ];
        let item = encode(&blocks).unwrap();
        assert_eq!(
            item.text().unwrap(),
            format!("🚲\u{fffc}[task:{task}]\nБ\n\nготово")
        );
        assert!(!item.metadata().unwrap().contains("source-id"));
        assert!(!item.metadata().unwrap().contains("\"number\""));
        blocks[0].id.clear();
        blocks[0].number = None;
        assert_eq!(decode(&item).unwrap(), blocks);
    }

    #[test]
    fn accepts_one_empty_block_but_not_zero_blocks_or_plain_tokens() {
        let blocks = [row(BlockKind::Paragraph, "")];
        assert_eq!(decode(&encode(&blocks).unwrap()).unwrap(), blocks);
        assert!(encode(&[]).is_none());
        let literal = format!("[task:{}]", Uuid::now_v7());
        assert!(decode(&ClipboardItem::new_string(literal)).is_none());
        assert!(
            decode(&ClipboardItem::new_string_with_metadata(
                String::new(),
                r#"{"nervboard.blocks.v1":[]}"#.into(),
            ))
            .is_none()
        );
    }

    #[test]
    fn rejects_untrusted_metadata_and_partial_matches() {
        let mut item = encode(&[row(BlockKind::Heading, "🚲")]).unwrap();
        let json = item.metadata().unwrap();
        for metadata in [
            "{".to_string(),
            json.replace("blocks.v1", "blocks.v2"),
            json.replace("heading", "unknown"),
            json.replace("🚲", "другой текст"),
            json.replace("\"bold\":[]", r#""bold":[{"start":0,"end":1}]"#),
            format!("{json}{}", " ".repeat(MAX_SNAPSHOT_BYTES)),
        ] {
            assert!(
                decode(&ClipboardItem::new_string_with_metadata(
                    "🚲".into(),
                    metadata
                ))
                .is_none()
            );
        }
        item.entries.push(String::new().into());
        assert!(decode(&item).is_none());
    }
}
