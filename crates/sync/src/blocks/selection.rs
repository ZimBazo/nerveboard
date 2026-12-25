use super::layout::Layout;
use crate::Error;
use std::ops::Range;
use y_octo::{AbsolutePosition, Any, RelativePosition, TypeIdentity};

/// Which side of a concurrent insertion or split a position follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bias {
    Before,
    After,
}

impl Bias {
    pub(super) fn assoc(self) -> i64 {
        match self {
            Self::Before => -1,
            Self::After => 0,
        }
    }
}

/// Visible block ID and UTF-16 offset within its displayed text.
pub type Point = (String, u64);

/// A local caret or selection endpoint. Keep it separately from the note snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    pub(super) revision: std::sync::Arc<()>,
    pub(super) block: Box<str>,
    pub(super) position: RelativePosition,
}

/// The head is the moving end. Neither endpoint is sorted by display order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Anchor,
    pub head: Anchor,
}

impl Layout {
    // At a seam, typing and splitting use the end of the left fragment.
    pub(super) fn source_position(
        &self,
        block: &str,
        at: u64,
        bias: Bias,
    ) -> Result<(String, u64), Error> {
        let parts = self.visible_parts(block).ok_or(Error::InvalidUpdate)?;
        let (source, offset) = self.position_in(parts, at, bias)?;
        Ok((source.to_owned(), offset))
    }

    fn position_in(&self, parts: &[String], mut at: u64, bias: Bias) -> Result<(&str, u64), Error> {
        for (i, id) in parts.iter().enumerate() {
            let part = &self.parts[id];
            let len = part.len();
            if at < len || (at == len && (bias == Bias::Before || i + 1 == parts.len())) {
                if matches!(
                    part.text.encode_utf16().nth(at as usize),
                    Some(0xdc00..=0xdfff)
                ) {
                    return Err(Error::InvalidUpdate);
                }
                return Ok((&part.source, part.start + at));
            }
            at -= len;
        }
        Err(Error::InvalidUpdate)
    }

    // Locate the source offset first: a split can change the fragment ID.
    pub(super) fn resolve_position(&self, anchor: &Anchor, pos: AbsolutePosition) -> Option<Point> {
        let TypeIdentity::Root(source) = pos.r#type else {
            return None;
        };
        let (target, offset) = self
            .order
            .iter()
            .enumerate()
            .find_map(|(i, id)| {
                let part = &self.parts[id];
                if part.source != source {
                    return None;
                }
                let offset = pos.index.checked_sub(part.start)?;
                (offset <= part.len()).then_some((i, offset))
            })
            .or_else(|| {
                self.order
                    .iter()
                    .position(|id| id == anchor.block.as_ref())
                    .map(|i| (i, 0))
            })?;

        // Hidden fragments keep their place. Prefer the next survivor in a tie.
        let nearest = if self.deleted.contains(&self.order[target]) {
            self.order
                .iter()
                .enumerate()
                .filter(|(_, id)| !self.deleted.contains(*id))
                .min_by_key(|(i, _)| (i.abs_diff(target), *i < target))?
                .0
        } else {
            target
        };
        let part = &self.order[nearest];
        let parts = self.blocks.iter().find(|parts| parts.contains(part))?;
        let mut at = 0;
        if nearest <= target {
            for id in parts {
                if nearest == target && id == part {
                    at += offset;
                    break;
                }
                at += self.parts[id].len();
            }
        }
        Some((parts[0].clone(), at))
    }

    // Normalize only for the edit; the selection in history keeps its direction.
    pub(super) fn selected_blocks(
        &self,
        anchor: Point,
        head: Point,
    ) -> Result<(&[Vec<String>], u64, u64), Error> {
        let locate = |(id, offset): Point| {
            self.blocks
                .iter()
                .position(|parts| parts[0] == id)
                .map(|index| (index, offset))
                .ok_or(Error::StaleSelection)
        };
        let mut ends = [locate(anchor)?, locate(head)?];
        ends.sort();
        let [(first, start), (last, end)] = ends;
        Ok((&self.blocks[first..=last], start, end))
    }

    pub(super) fn replacement(&self, anchor: Point, head: Point) -> Result<Replacement, Error> {
        let (selected, start, end) = self.selected_blocks(anchor, head)?;
        let block = &selected[0][0];
        Ok(Replacement {
            start: (block.clone(), start),
            target: self.source_position(block, start, Bias::Before)?,
            cuts: self.selected_ranges(selected, start, end),
            joins: selected
                .windows(2)
                .map(|pair| self.join(&pair[0], &pair[1][0]))
                .collect(),
        })
    }

    pub(super) fn bold_ranges(
        &self,
        block: &str,
        range: Range<u64>,
    ) -> Result<Vec<(String, u64, u64)>, Error> {
        if range.start > range.end {
            return Err(Error::InvalidUpdate);
        }
        let parts = self.visible_parts(block).ok_or(Error::InvalidUpdate)?;
        if range.start == range.end {
            return Ok(Vec::new());
        }
        // Validate both UTF-16 boundaries before clipping to individual fragments.
        self.position_in(parts, range.start, Bias::Before)?;
        self.position_in(parts, range.end, Bias::After)?;
        Ok(self.selected_ranges(std::slice::from_ref(parts), range.start, range.end))
    }

    pub(super) fn selected_ranges(
        &self,
        selected: &[Vec<String>],
        start: u64,
        end: u64,
    ) -> Vec<(String, u64, u64)> {
        let mut cuts = Vec::new();
        for (i, parts) in selected.iter().enumerate() {
            let mut base = 0;
            for id in parts {
                let part = &self.parts[id];
                let len = part.len();
                let from = if i == 0 {
                    start.saturating_sub(base)
                } else {
                    0
                };
                let to = if i + 1 == selected.len() {
                    end.saturating_sub(base).min(len)
                } else {
                    len
                };
                if from < to {
                    cuts.push((part.source.clone(), part.start + from, to - from));
                }
                base += len;
            }
        }

        // Two moved fragments can share a source in reverse display order.
        cuts.sort_by_key(|(_, offset, _)| std::cmp::Reverse(*offset));
        cuts
    }
}

pub(super) struct Replacement {
    pub start: Point,
    pub target: (String, u64),
    pub cuts: Vec<(String, u64, u64)>,
    pub joins: Vec<Any>,
}
