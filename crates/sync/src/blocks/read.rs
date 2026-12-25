use super::layout::{Fragment, Layout, apply_bold};
use super::{Anchor, Bias, Kind, Note, Point, Selection, format, schema::array};
use crate::Error;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;
use uuid::Uuid;
use y_octo::{Any, Doc, Value};

/// One visible block. All offsets are UTF-16 units in the displayed text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub id: String,
    pub kind: Kind,
    /// One-based position in a visible run of numbered items, never part of `text`.
    pub number: Option<usize>,
    pub text: String,
    /// Each task occupies one U+FFFC placeholder. A literal U+FFFC has no entry.
    pub tasks: Vec<(u64, Uuid)>,
    /// Sorted, non-overlapping half-open ranges of bold text.
    pub bold: Vec<Range<u64>>,
}

// A new validated state replaces this entire view on a successful merge.
pub(super) struct View {
    layout: Layout,
    visible: HashMap<String, VisibleBlock>,
    bold: HashMap<String, OnceLock<Vec<bool>>>,
}

struct VisibleBlock {
    index: usize,
    kind: Kind,
    number: Option<usize>,
}

impl Note {
    /// Visible IDs in display order, without resolving formatting ranges.
    pub fn block_ids(&self) -> Result<Vec<&str>, Error> {
        Ok(self
            .view()?
            .layout
            .blocks
            .iter()
            .map(|parts| parts[0].as_str())
            .collect())
    }

    /// Hidden fragments and IDs inside a joined block have no separate block.
    pub fn block(&self, id: &str) -> Result<Option<Block>, Error> {
        let view = self.view()?;
        view.visible
            .get(id)
            .map(|block| view.render(self, block))
            .transpose()
    }

    pub fn blocks(&self) -> Result<Vec<Block>, Error> {
        let view = self.view()?;
        view.layout
            .blocks
            .iter()
            .map(|parts| view.render(self, &view.visible[&parts[0]]))
            .collect()
    }

    pub fn anchor(&self, block: &str, at: u64, bias: Bias) -> Result<Anchor, Error> {
        let (source, index) = self.layout()?.source_position(block, at, bias)?;
        let text = self.doc.get_or_create_text(source)?;
        Ok(Anchor {
            revision: self.revision.clone(),
            block: block.into(),
            position: text.relative_position(index, bias.assoc())?,
        })
    }

    /// Resolve for display. A missing dependency or an empty note has no point.
    pub fn resolve(&self, anchor: &Anchor) -> Result<Option<Point>, Error> {
        let Some(pos) = self.doc.resolve_relative_position(&anchor.position, true) else {
            return Ok(None);
        };
        Ok(self.layout()?.resolve_position(anchor, pos))
    }

    pub fn resolve_selection(
        &self,
        selection: &Selection,
    ) -> Result<Option<(Point, Point)>, Error> {
        Ok(self
            .resolve(&selection.anchor)?
            .zip(self.resolve(&selection.head)?))
    }

    fn view(&self) -> Result<&View, Error> {
        if let Some(view) = self.view.get() {
            return Ok(view);
        }
        let strings = |name| {
            array(&self.doc, name)?
                .into_iter()
                .map(|v| match v {
                    Any::String(id) => Ok(id),
                    _ => Err(Error::InvalidNote),
                })
                .collect::<Result<Vec<_>, _>>()
        };
        let mut fragments = Vec::new();
        let mut bold = HashMap::new();
        for source in strings("roots")? {
            let runs = self.doc.get_or_create_text(&source)?.identity_runs()?;
            fragments.extend(Fragment::read(
                &source,
                runs.into_iter().map(|run| run.insert),
            )?);
            bold.insert(source, OnceLock::new());
        }
        let layout = Layout::build(
            fragments,
            strings("splits")?,
            array(&self.doc, "moves")?,
            array(&self.doc, "deletions")?,
            array(&self.doc, "joins")?,
        );
        let mut visible = HashMap::with_capacity(layout.blocks.len());
        let mut number = None;
        for (index, parts) in layout.blocks.iter().enumerate() {
            let kind = self.kind(&parts[0])?;
            number = (kind == Kind::NumberedItem).then(|| number.unwrap_or(0) + 1);
            visible.insert(
                parts[0].clone(),
                VisibleBlock {
                    index,
                    kind,
                    number,
                },
            );
        }
        Ok(self.view.get_or_init(|| View {
            layout,
            visible,
            bold,
        }))
    }

    pub(super) fn layout(&self) -> Result<&Layout, Error> {
        Ok(&self.view()?.layout)
    }

    pub(super) fn kind(&self, id: &str) -> Result<Kind, Error> {
        let kinds = self
            .doc
            .get_or_create_array(format!("{}{id}", format::KIND))?;
        match kinds.len().checked_sub(1).and_then(|i| kinds.get(i)) {
            Some(Value::Any(Any::String(name))) => Kind::decode(&name).ok_or(Error::InvalidNote),
            None => Ok(Kind::Paragraph),
            _ => Err(Error::InvalidNote),
        }
    }
}

impl View {
    fn render(&self, note: &Note, block: &VisibleBlock) -> Result<Block, Error> {
        let parts = &self.layout.blocks[block.index];
        self.layout
            .render(parts, block.kind, block.number, |source| {
                self.source_bold(&note.doc, source)
            })
    }

    fn source_bold(&self, doc: &Doc, source: &str) -> Result<&[bool], Error> {
        let cache = &self.bold[source];
        if let Some(flags) = cache.get() {
            return Ok(flags);
        }
        let mut flags = vec![false; doc.get_or_create_text(source)?.len() as usize];
        apply_bold(
            array(doc, &format!("{}{source}", format::BOLD))?,
            |anchor| {
                doc.resolve_relative_position(anchor, false)
                    .map(|pos| pos.index)
            },
            |range, enabled| flags[range].fill(enabled),
        )?;
        Ok(cache.get_or_init(|| flags))
    }
}
