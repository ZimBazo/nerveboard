use super::*;
use nerveboard_live::Block;

/// Keep every ID, including empty rows. A peer insertion between the two
/// endpoints must never become part of a later structural command.
pub(super) struct Group {
    ids: Vec<String>,
    reversed: bool,
}

impl Group {
    fn range(&self, blocks: &[Block]) -> Option<Range<usize>> {
        let start = blocks.iter().position(|block| block.id == self.ids[0])?;
        let range = start..start + self.ids.len();
        let current = blocks.get(range.clone())?.iter().map(|b| &b.id);
        current.eq(&self.ids).then_some(range)
    }
}

impl BlockSurface {
    pub(in crate::notes) fn group_range(&self) -> Option<Range<usize>> {
        self.group
            .as_ref()?
            .range(&self.state().blocks.as_ref()?.blocks)
    }

    pub(super) fn reconcile_group(&mut self) {
        if !self.state().ready || self.has_unsubmitted_input() || self.group_range().is_none() {
            self.group = None;
        }
    }

    fn row_at_head(&self) -> Option<usize> {
        let (id, _) = self.input.projection.point(self.head())?;
        self.input
            .projection
            .rows
            .iter()
            .position(|(row, _)| *row == id)
    }

    fn endpoints(&self) -> Option<(usize, usize)> {
        if let Some(group) = &self.group {
            let range = self.group_range()?;
            return Some(if group.reversed {
                (range.end - 1, range.start)
            } else {
                (range.start, range.end - 1)
            });
        }
        let row = self.row_at_head()?;
        Some((row, row))
    }

    fn choose_rows(&mut self, anchor: usize, head: usize, window: &Window, cx: &mut Context<Self>) {
        if self.has_unsubmitted_input() || !self.state().ready {
            return;
        }
        let Some(view) = self.state().blocks.as_ref() else {
            return;
        };
        let Some(rows) = view.blocks.get(anchor.min(head)..=anchor.max(head)) else {
            return;
        };
        let group = Group {
            ids: rows.iter().map(|b| b.id.clone()).collect(),
            reversed: head < anchor,
        };
        // A real caret lets the ordinary relative-position logic restore
        // keyboard focus when a selected row disappears.
        let point = (view.blocks[head].id.clone(), 0);
        let Some(at) = self.input.projection.offset(&point) else {
            return;
        };
        if self.input.select(at..at, false, &self.live).is_err() {
            self.input.poll(&self.live);
            self.changed(window, cx);
            return;
        }
        self.group = Some(group);
        self.pressed = None;
        self.dragging = false;
        self.preferred_x = None;
        self.reveal = true;
        self.bold_refused = false;
        window.notify_text_selection_changed(&self.focus);
        cx.emit(SurfaceChanged);
        cx.notify();
    }

    pub(super) fn choose_block(
        &mut self,
        _: &SelectBlock,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(row) = self.row_at_head() {
            self.choose_rows(row, row, window, cx);
        }
    }

    pub(super) fn choose_section(
        &mut self,
        _: &SelectSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use BlockKind::{Heading, Heading2};
        let Some(start) = self.row_at_head() else {
            return;
        };
        let Some(view) = self.state().blocks.as_ref() else {
            return;
        };
        let Some(heading) = view
            .blocks
            .get(start)
            .filter(|b| matches!(b.kind, Heading | Heading2))
        else {
            return;
        };
        let count = view.blocks[start + 1..]
            .iter()
            .take_while(|b| b.kind != Heading && !(heading.kind == Heading2 && b.kind == Heading2))
            .count();
        self.choose_rows(start, start + count, window, cx);
    }

    pub(super) fn step_group(
        &mut self,
        down: bool,
        extend: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some((anchor, head)) = self.endpoints() else {
            return;
        };
        let Some(next) = head.checked_add_signed(if down { 1 } else { -1 }) else {
            return;
        };
        self.choose_rows(if extend { anchor } else { next }, next, window, cx);
    }

    pub(super) fn handle_at(&self, position: Point<Pixels>) -> Option<usize> {
        self.layout
            .iter()
            .find_map(|line| hit(line.handle?, position).then_some(line.row))
    }

    pub(super) fn select_handle(
        &mut self,
        row: usize,
        extend: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let anchor = if extend {
            self.endpoints().map_or(row, |ends| ends.0)
        } else {
            row
        };
        self.choose_rows(anchor, row, window, cx);
        self.reveal = false;
    }

    pub(super) fn copy_selection(&self, cx: &mut Context<Self>) {
        let text = if let Some(view) = &self.state().blocks
            && let Some(range) = self.group_range()
        {
            nerveboard_live::recovery::readable_blocks(&view.blocks[range])
        } else if let Some(text) = self.input.projection.slice(self.input.selected.clone()) {
            text
        } else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }
}
