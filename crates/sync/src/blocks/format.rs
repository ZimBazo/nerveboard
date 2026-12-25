//! Record encoding shared by the v1 validator and the block editor.

use std::ops::Range;
use uuid::Uuid;
use y_octo::{Any, JwstCodecError, RelativePosition};

pub const KIND: &str = "kind/";
pub const BOLD: &str = "bold/";

pub fn is_style(name: &str) -> bool {
    name.starts_with(KIND) || name.starts_with(BOLD)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Paragraph,
    /// First-level heading, retaining the original v1 tag.
    Heading,
    Heading2,
    BulletedItem,
    NumberedItem,
    Checkbox(bool),
}

impl Kind {
    pub fn encode(self) -> &'static str {
        match self {
            Self::Paragraph => "paragraph",
            Self::Heading => "heading",
            Self::Heading2 => "heading2",
            Self::BulletedItem => "bulleted",
            Self::NumberedItem => "numbered",
            Self::Checkbox(false) => "unchecked",
            Self::Checkbox(true) => "checked",
        }
    }

    pub fn decode(value: &str) -> Option<Self> {
        match value {
            "paragraph" => Some(Self::Paragraph),
            "heading" => Some(Self::Heading),
            "heading2" => Some(Self::Heading2),
            "bulleted" => Some(Self::BulletedItem),
            "numbered" => Some(Self::NumberedItem),
            "unchecked" => Some(Self::Checkbox(false)),
            "checked" => Some(Self::Checkbox(true)),
            _ => None,
        }
    }
}

pub fn encode_task(id: Uuid) -> Any {
    Any::Object(Box::new(
        [("task".to_owned(), Any::from(id.to_string()))]
            .into_iter()
            .collect(),
    ))
}

pub fn task_id(value: &Any) -> Option<Uuid> {
    let Any::Object(fields) = value else {
        return None;
    };
    let Any::String(id) = fields.get("task")? else {
        return None;
    };
    let uuid = Uuid::parse_str(id).ok()?;
    (fields.len() == 1 && !uuid.is_nil() && uuid.to_string() == *id).then_some(uuid)
}

// Anchor outside the selected text so insertions at either edge inherit the style.
pub fn encode_bold(
    range: Range<u64>,
    enabled: bool,
    anchor: impl Fn(u64, i64) -> Result<RelativePosition, JwstCodecError>,
) -> Result<Any, JwstCodecError> {
    Ok(Any::Array(vec![
        Any::Binary(anchor(range.start, -1)?.encode()?),
        Any::Binary(anchor(range.end, 0)?.encode()?),
        enabled.into(),
    ]))
}

pub fn bold_record(value: &Any) -> Option<(RelativePosition, RelativePosition, bool)> {
    let Any::Array(fields) = value else {
        return None;
    };
    let [Any::Binary(start), Any::Binary(end), enabled] = fields.as_slice() else {
        return None;
    };
    let enabled = match enabled {
        Any::True => true,
        Any::False => false,
        _ => return None,
    };
    let start = RelativePosition::decode(start).ok()?;
    let end = RelativePosition::decode(end).ok()?;
    (start.assoc == -1 && end.assoc == 0).then_some((start, end, enabled))
}

pub fn encode_pair(left: &str, right: &str) -> Any {
    Any::Array(vec![left.into(), right.into()])
}

pub fn pair(value: &Any) -> Option<(&str, &str)> {
    let Any::Array(fields) = value else {
        return None;
    };
    let [Any::String(left), Any::String(right)] = fields.as_slice() else {
        return None;
    };
    Some((left, right))
}

pub fn movement(value: &Any) -> Option<(Option<&str>, &[Any])> {
    let Any::Array(fields) = value else {
        return None;
    };
    let (before, ranges) = fields.split_first()?;
    let before = match before {
        Any::Null => None,
        Any::String(id) => Some(id.as_str()),
        _ => return None,
    };
    (!ranges.is_empty()).then_some((before, ranges))
}

pub fn id(client: u64, clock: u64) -> String {
    format!("{client}.{clock}")
}
