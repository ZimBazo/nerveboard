use super::*;
use nerveboard_live::Block;

#[derive(Clone, Copy)]
pub(in crate::notes) enum GroupAction {
    Section,
    Copy,
    Cut,
    Paste,
    Duplicate,
    Delete,
}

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
    pub(in crate::notes) fn group_writable(&self) -> bool {
        self.input.structural_ready()
    }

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

    pub(super) fn choose_rows(
        &mut self,
        anchor: usize,
        head: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.has_unsubmitted_input() || !self.state().ready {
            return false;
        }
        let Some(view) = self.state().blocks.as_ref() else {
            return false;
        };
        let Some(rows) = view.blocks.get(anchor.min(head)..=anchor.max(head)) else {
            return false;
        };
        let group = Group {
            ids: rows.iter().map(|b| b.id.clone()).collect(),
            reversed: head < anchor,
        };
        // A real caret lets the ordinary relative-position logic restore
        // keyboard focus when a selected row disappears.
        let point = (view.blocks[head].id.clone(), 0);
        let Some(at) = self.input.projection.offset(&point) else {
            return false;
        };
        if self.input.select(at..at, false, &self.live).is_err() {
            self.input.poll(&self.live);
            self.changed(window, cx);
            return false;
        }
        self.group = Some(group);
        self.pressed = None;
        self.dragging = false;
        self.preferred_x = None;
        self.reveal = true;
        self.group_error = None;
        self.bold_refused = false;
        window.notify_text_selection_changed(&self.focus);
        cx.emit(SurfaceChanged);
        cx.notify();
        true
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
        if let Some(view) = &self.state().blocks
            && let Some(range) = self.group_range()
        {
            let blocks = &view.blocks[range];
            let item = clipboard::encode(blocks).unwrap_or_else(|| {
                ClipboardItem::new_string(nerveboard_live::recovery::readable_blocks(blocks))
            });
            cx.write_to_clipboard(item);
        } else if let Some(text) = self.input.projection.slice(self.input.selected.clone()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub(super) fn move_destination(&self, down: bool) -> Option<usize> {
        let range = if self.group.is_some() {
            self.group_range()?
        } else {
            let index = self.row_at_head()?;
            index..index + 1
        };
        if down {
            (range.end < self.input.projection.rows.len()).then_some(range.end + 1)
        } else {
            range.start.checked_sub(1)
        }
    }

    pub(super) fn move_group(&mut self, index: usize, window: &Window, cx: &mut Context<Self>) {
        let Some(group) = &self.group else { return };
        let before = self
            .input
            .projection
            .rows
            .get(index)
            .map(|(id, _)| id.clone());
        self.apply_group(
            BlockCommand::MoveBlocksBefore {
                blocks: group.ids.clone(),
                before,
            },
            window,
            cx,
        );
    }

    fn apply_group(&mut self, command: BlockCommand, window: &Window, cx: &mut Context<Self>) {
        let Some(view) = &self.state().blocks else {
            return;
        };
        if !self.input.structural_ready() {
            return;
        }
        let paste = matches!(command, BlockCommand::PasteBefore { .. });
        if self
            .submit_edit(view.displayed, command, window, cx)
            .is_err()
        {
            self.group_error =
                Some("Блоки не изменены. Проверьте выделение, размер правки и доступ к заметке.");
        } else if paste {
            self.group = None;
        }
    }

    fn paste_blocks(&mut self, blocks: Vec<Block>, window: &Window, cx: &mut Context<Self>) {
        let rows = &self.input.projection.rows;
        let index = if let Some(range) = self.group_range() {
            range.end
        } else if rows.is_empty() {
            0
        } else if let Some(head) = self.row_at_head() {
            head + 1
        } else {
            return;
        };
        let before = rows.get(index).map(|(id, _)| id.clone());
        self.apply_group(BlockCommand::PasteBefore { blocks, before }, window, cx);
    }

    pub(super) fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.input.structural_ready() {
            return;
        }
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        if let Some(blocks) = clipboard::decode(&item) {
            self.paste_blocks(blocks, window, cx);
        } else if let Some(text) = item.text() {
            if self.group.is_some() {
                let paragraph = Block {
                    id: String::new(),
                    number: None,
                    kind: BlockKind::Paragraph,
                    text,
                    tasks: vec![],
                    bold: vec![],
                };
                self.paste_blocks(vec![paragraph], window, cx);
            } else {
                self.replace_text_in_range(None, &text, window, cx);
            }
        }
    }

    pub(in crate::notes) fn group_action(
        &mut self,
        action: GroupAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(range) = self.group_range() else {
            return;
        };
        let Some(view) = &self.state().blocks else {
            return;
        };
        let rows = &view.blocks[range];
        match action {
            GroupAction::Section => self.choose_section(&SelectSection, window, cx),
            GroupAction::Copy => self.copy_selection(cx),
            _ if !self.input.structural_ready() => {}
            GroupAction::Paste => self.paste(window, cx),
            GroupAction::Duplicate => self.paste_blocks(rows.to_vec(), window, cx),
            GroupAction::Cut | GroupAction::Delete => {
                let blocks = rows.iter().map(|b| b.id.clone()).collect();
                if matches!(action, GroupAction::Cut) {
                    // The platform write has no result. Never delete unless we can
                    // read back exactly what was exported, including empty rows.
                    let copied = clipboard::encode(rows).is_some_and(|item| {
                        cx.write_to_clipboard(item.clone());
                        cx.read_from_clipboard().as_ref() == Some(&item)
                    });
                    if !copied {
                        self.group_error =
                            Some("Не удалось скопировать блоки. Выделение оставлено на месте.");
                        cx.emit(SurfaceChanged);
                        cx.notify();
                        return;
                    }
                }
                self.apply_group(BlockCommand::Delete { blocks }, window, cx);
            }
        }
    }
}
