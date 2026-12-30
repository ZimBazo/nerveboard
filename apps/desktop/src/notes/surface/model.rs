//! Ephemeral input projection, never a document or an editing adapter.
use std::ops::Range;

use anyhow::{Result, anyhow, ensure};
use nerveboard_live::{BlockCommand, DisplayedRevision, LiveNote, LiveState};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Projection {
    pub rows: Vec<(String, String)>,
}

/// Exact conversions: a surrogate half is not rounded into another edit range.
pub(super) fn byte_at(text: &str, utf16: usize) -> Option<usize> {
    let mut offset = 0;
    for (byte, ch) in text.char_indices() {
        if offset == utf16 {
            return Some(byte);
        }
        offset += ch.len_utf16();
    }
    (offset == utf16).then_some(text.len())
}

impl Projection {
    pub fn text(&self) -> String {
        self.rows
            .iter()
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn len(&self) -> usize {
        self.rows
            .iter()
            .map(|(_, text)| text.encode_utf16().count())
            .sum::<usize>()
            + self.rows.len().saturating_sub(1)
    }

    pub fn point(&self, mut offset: usize) -> Option<(String, u64)> {
        for (id, text) in &self.rows {
            let len = text.encode_utf16().count();
            if offset <= len {
                byte_at(text, offset)?;
                return Some((id.clone(), offset as u64));
            }
            offset = offset.checked_sub(len + 1)?;
        }
        None
    }

    pub fn offset(&self, point: &(String, u64)) -> Option<usize> {
        let mut base = 0;
        for (id, text) in &self.rows {
            if *id == point.0 {
                byte_at(text, point.1 as usize)?;
                return Some(base + point.1 as usize);
            }
            base += text.encode_utf16().count() + 1;
        }
        None
    }

    pub fn slice(&self, range: Range<usize>) -> Option<String> {
        let text = self.text();
        text.get(byte_at(&text, range.start)?..byte_at(&text, range.end)?)
            .map(str::to_owned)
    }

    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Result<()> {
        ensure!(range.start <= range.end, "Invalid input range");
        if self.rows.is_empty() && range == (0..0) {
            // UI-only refused/preedit projection; never used as a model block ID.
            self.rows.push((String::new(), text.into()));
            return Ok(());
        }
        let from = self
            .point(range.start)
            .ok_or_else(|| anyhow!("Invalid UTF-16 start"))?;
        let to = self
            .point(range.end)
            .ok_or_else(|| anyhow!("Invalid UTF-16 end"))?;
        let first = self.rows.iter().position(|(id, _)| *id == from.0).unwrap();
        let last = self.rows.iter().position(|(id, _)| *id == to.0).unwrap();
        let left = byte_at(&self.rows[first].1, from.1 as usize).unwrap();
        let right = byte_at(&self.rows[last].1, to.1 as usize).unwrap();
        let replacement = format!(
            "{}{}{}",
            &self.rows[first].1[..left],
            text,
            &self.rows[last].1[right..]
        );
        self.rows[first].1 = replacement;
        self.rows.drain(first + 1..=last);
        Ok(())
    }
}

struct Composition {
    displayed: DisplayedRevision,
    command: BlockCommand,
    original: Range<usize>,
    marked: Range<usize>,
}

pub(super) struct Input {
    pub state: LiveState,
    pub projection: Projection,
    pub selected: Range<usize>,
    pub reversed: bool,
    pub warning: Option<String>,
    writable: bool,
    composition: Option<Composition>,
}

impl Input {
    pub fn set_writable(&mut self, writable: bool) {
        self.writable = writable;
    }

    pub fn new(state: LiveState, writable: bool) -> Self {
        let mut this = Self {
            state: LiveState::default(),
            projection: Projection::default(),
            selected: 0..0,
            reversed: false,
            warning: None,
            writable,
            composition: None,
        };
        this.adopt(state);
        this
    }

    pub(super) fn adopt(&mut self, state: LiveState) {
        if let Some(blocks) = &state.blocks {
            self.projection.rows = blocks
                .blocks
                .iter()
                .map(|block| (block.id.clone(), block.text.clone()))
                .collect();
            let points = blocks
                .selection_points
                .as_ref()
                .and_then(|(a, h)| Some((self.projection.offset(a)?, self.projection.offset(h)?)));
            let (anchor, head) = points.unwrap_or((0, 0));
            self.selected = anchor.min(head)..anchor.max(head);
            self.reversed = head < anchor;
        }
        self.state = state;
    }

    fn displayed(&self) -> Result<DisplayedRevision> {
        self.state
            .blocks
            .as_ref()
            .map(|state| state.displayed)
            .ok_or_else(|| anyhow!("Заметка ещё не загружена"))
    }

    pub fn can_write(&self) -> bool {
        self.writable
            && self.state.ready
            && self.state.held == 0
            && self.warning.is_none()
            && !self.state.page.as_ref().is_some_and(|page| page.archived)
    }

    pub fn marked(&self) -> Option<Range<usize>> {
        self.composition
            .as_ref()
            .map(|composition| composition.marked.clone())
    }

    pub fn poll(&mut self, live: &LiveNote) {
        let next = live.state();
        if self.composition.is_some() || self.warning.is_some() {
            if next.blocks.as_ref().map(|state| state.displayed)
                != self.state.blocks.as_ref().map(|state| state.displayed)
                && self.composition.is_some()
            {
                self.warning = Some("Пока вы вводили текст, заметка изменилась. Скопируйте ввод перед возвратом к заметке.".into());
            }
            self.state = next;
        } else {
            self.adopt(next);
        }
    }

    pub fn select(&mut self, range: Range<usize>, reversed: bool, live: &LiveNote) -> Result<()> {
        ensure!(
            range.start <= range.end && self.projection.slice(range.clone()).is_some(),
            "Invalid selection"
        );
        if self.composition.is_none()
            && self.warning.is_none()
            && self.state.ready
            && !self.projection.rows.is_empty()
        {
            let from = self
                .projection
                .point(if reversed { range.end } else { range.start })
                .unwrap();
            let to = self
                .projection
                .point(if reversed { range.start } else { range.end })
                .unwrap();
            let displayed = self.displayed()?;
            let selection = live.block_selection(displayed, from, to)?;
            self.state = live.command(displayed, BlockCommand::Select(Some(selection)))?;
        }
        self.selected = range;
        self.reversed = reversed;
        Ok(())
    }

    fn command(&self, range: Range<usize>, text: &str, live: &LiveNote) -> Result<BlockCommand> {
        if self.projection.rows.is_empty() && range == (0..0) {
            return Ok(BlockCommand::TypeAfterDeletion { text: text.into() });
        }
        let from = self
            .projection
            .point(range.start)
            .ok_or_else(|| anyhow!("Invalid input start"))?;
        let to = self
            .projection
            .point(range.end)
            .ok_or_else(|| anyhow!("Invalid input end"))?;
        let selection = live.block_selection(self.displayed()?, from, to)?;
        Ok(if range.is_empty() {
            BlockCommand::Insert {
                at: selection.head,
                text: text.into(),
            }
        } else {
            BlockCommand::Replace {
                selection,
                text: text.into(),
            }
        })
    }

    /// A failed attempt freezes the UI draft. No automatic retry with a new token.
    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str, live: &LiveNote) {
        if !self.writable {
            return;
        }
        if !self.can_write() && self.composition.is_none() && self.warning.is_none() {
            return;
        }
        let range = range
            .or_else(|| self.marked())
            .unwrap_or_else(|| self.selected.clone());
        let command = if let Some(composition) = self.composition.take() {
            // Only the active marked range can commit its original anchored intent.
            if range != composition.marked {
                self.warning = Some(
                    "Место вставки изменилось. Скопируйте ввод перед возвратом к заметке.".into(),
                );
            }
            let command = with_text(composition.command, text);
            Some((composition.displayed, command))
        } else if self.warning.is_none() {
            match self.command(range.clone(), text, live) {
                Ok(command) => self.displayed().ok().map(|displayed| (displayed, command)),
                Err(_) => {
                    self.warning = Some(
                        "Выделенный текст изменился. Скопируйте ввод перед возвратом к заметке."
                            .into(),
                    );
                    None
                }
            }
        } else {
            None
        };
        if self.projection.replace(range.clone(), text).is_err() {
            self.warning =
                Some("Не удалось определить границу символа. Правка не отправлена.".into());
            return;
        }
        let caret = range.start + text.encode_utf16().count();
        self.selected = caret..caret;
        self.reversed = false;
        // Native text/paste (including newlines) is literal within the target
        // block. Only the explicit Enter action changes block structure.
        if self.warning.is_none()
            && let Some((displayed, command)) = command
        {
            match live.command(displayed, command) {
                Ok(state) => self.adopt(state),
                Err(_) => {
                    self.warning = Some(
                        "Не удалось применить правку. Скопируйте ввод перед возвратом к заметке."
                            .into(),
                    )
                }
            }
        }
    }

    pub fn structural_ready(&self) -> bool {
        self.can_write() && self.composition.is_none()
    }

    fn submit(&mut self, command: Result<BlockCommand>, live: &LiveNote) -> bool {
        let result = command.and_then(|command| live.command(self.displayed()?, command));
        match result {
            Ok(state) => {
                self.adopt(state);
                true
            }
            Err(_) => {
                self.warning = Some(
                    "Не удалось выполнить действие. Скопируйте ввод перед возвратом к заметке."
                        .into(),
                );
                false
            }
        }
    }

    pub fn enter(&mut self, live: &LiveNote) {
        if !self.structural_ready() {
            return;
        }
        // No visible block: a literal newline starts one paragraph atomically.
        if self.projection.rows.is_empty() {
            self.replace(None, "\n", live);
            return;
        }
        let command = (|| {
            let (from, to) = if self.reversed {
                (self.selected.end, self.selected.start)
            } else {
                (self.selected.start, self.selected.end)
            };
            let selection = live.block_selection(
                self.displayed()?,
                self.projection
                    .point(from)
                    .ok_or_else(|| anyhow!("Invalid selection anchor"))?,
                self.projection
                    .point(to)
                    .ok_or_else(|| anyhow!("Invalid selection head"))?,
            )?;
            Ok(BlockCommand::Enter { selection })
        })();
        if !self.submit(command, live) {
            // Preserve the refused Enter intent as copyable UI text, not a retry.
            let range = self.selected.clone();
            if self.projection.replace(range.clone(), "\n").is_ok() {
                self.selected = range.start + 1..range.start + 1;
                self.reversed = false;
            }
        }
    }

    pub fn backspace_at_start(&mut self, live: &LiveNote) -> bool {
        if !self.structural_ready() || !self.selected.is_empty() {
            return false;
        }
        let Some(point @ (_, 0)) = self.projection.point(self.selected.start) else {
            return false;
        };
        let command = self
            .displayed()
            .and_then(|displayed| live.block_selection(displayed, point.clone(), point))
            .map(|selection| BlockCommand::BackspaceAtStart { selection });
        self.submit(command, live);
        true
    }

    pub fn move_current(&mut self, down: bool, live: &LiveNote) {
        if !self.structural_ready() {
            return;
        }
        let head = if self.reversed {
            self.selected.start
        } else {
            self.selected.end
        };
        let Some((block, _)) = self.projection.point(head) else {
            return;
        };
        let rows = &self.projection.rows;
        let index = rows.iter().position(|(id, _)| *id == block).unwrap();
        if (!down && index == 0) || (down && index + 1 == rows.len()) {
            return;
        }
        let before = rows
            .get(if down { index + 2 } else { index - 1 })
            .map(|(id, _)| id.clone());
        self.submit(Ok(BlockCommand::MoveBefore { block, before }), live);
    }

    pub fn history(&mut self, redo: bool, live: &LiveNote) {
        if self.structural_ready() {
            self.submit(
                Ok(if redo {
                    BlockCommand::Redo
                } else {
                    BlockCommand::Undo
                }),
                live,
            );
        }
    }

    pub fn mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        live: &LiveNote,
    ) {
        if !self.writable
            || (!self.can_write() && self.composition.is_none() && self.warning.is_none())
        {
            return;
        }
        if text.is_empty() {
            self.cancel_marked();
            return;
        }
        let range = range
            .or_else(|| self.marked())
            .unwrap_or_else(|| self.selected.clone());
        if self.composition.is_none() {
            let command = self.command(range.clone(), "", live);
            let Ok(command) = command else {
                // Preserve even the first preedit when unseen events made its range stale.
                self.replace(Some(range), text, live);
                return;
            };
            self.composition = Some(Composition {
                displayed: self.displayed().unwrap(),
                command,
                original: self.selected.clone(),
                marked: range.clone(),
            });
        } else if self.marked() != Some(range.clone()) {
            self.warning =
                Some("Место вставки изменилось. Скопируйте ввод перед возвратом к заметке.".into());
            return;
        }
        if self.projection.replace(range.clone(), text).is_err() {
            return;
        }
        let len = text.encode_utf16().count();
        self.composition.as_mut().unwrap().marked = range.start..range.start + len;
        self.selected = range.start + len..range.start + len;
        self.reversed = false;
        let selected = selected.unwrap_or(len..len);
        let start = selected.start.min(len);
        let end = selected.end.min(len);
        if byte_at(text, start).is_some() && byte_at(text, end).is_some() && start <= end {
            self.selected = range.start + start..range.start + end;
            self.reversed = false;
        }
    }

    pub fn commit_marked(&mut self, live: &LiveNote) {
        if let Some(range) = self.marked()
            && let Some(text) = self.projection.slice(range)
        {
            self.replace(None, &text, live);
        }
    }

    pub fn cancel_marked(&mut self) {
        if let Some(composition) = self.composition.take() {
            // Cancellation is explicit: discard only preedit, never an accepted edit.
            let original = composition.original;
            let unchanged = self.displayed().ok() == Some(composition.displayed);
            let state = self.state.clone();
            self.adopt(state);
            if unchanged {
                self.selected = original;
            }
        }
    }

    pub fn reset(&mut self, live: &LiveNote) {
        self.composition = None;
        self.warning = None;
        self.adopt(live.state());
    }
}

fn with_text(command: BlockCommand, text: &str) -> BlockCommand {
    match command {
        BlockCommand::Insert { at, .. } => BlockCommand::Insert {
            at,
            text: text.into(),
        },
        BlockCommand::Replace { selection, .. } => BlockCommand::Replace {
            selection,
            text: text.into(),
        },
        BlockCommand::TypeAfterDeletion { .. } => {
            BlockCommand::TypeAfterDeletion { text: text.into() }
        }
        _ => unreachable!("composition stores only text intent"),
    }
}
