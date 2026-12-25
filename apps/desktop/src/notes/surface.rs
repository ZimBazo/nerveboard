//! Native note input. LiveNote is the only document owner.
mod bold;
mod clipboard;
mod groups;
mod handles;
mod model;
mod paint;
#[cfg(all(test, feature = "native-tests"))]
mod tests;

use gpui::{prelude::*, *};
use gpui_kit::TestSupportExt;
use gpui_kit::component::{Sizable, button::Button};
pub(super) use groups::GroupAction;
use model::Input;
use nerveboard_live::LiveNote;
use nerveboard_live::{BlockAnchor, BlockCommand, BlockKind, DisplayedRevision};
use std::{ops::Range, time::Duration};
use uuid::Uuid;

use crate::ui::*;

actions!(
    block_surface,
    [
        Copy,
        Paste,
        CutBlocks,
        DuplicateBlocks,
        SelectAll,
        SelectBlock,
        SelectSection,
        ToggleBold,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        Backspace,
        Delete,
        Enter,
        Newline,
        Undo,
        Redo,
        MoveUp,
        MoveDown,
        Up,
        Down,
        Home,
        End,
        SelectUp,
        SelectDown,
        SelectHome,
        SelectEnd,
        CancelComposition
    ]
);

/// Owns focus, preedit and layout only, not a second sync Editor or text queue.
pub(crate) struct BlockSurface {
    pub(super) live: LiveNote,
    input: Input,
    group: Option<groups::Group>,
    focus: FocusHandle,
    window_blurred: bool,
    layout: Vec<paint::Line>,
    dragging: bool,
    pressed: Option<(PointerTarget, Point<Pixels>)>,
    pub(super) kind_refused: bool,
    pub(super) bold_refused: bool,
    pub(super) group_error: Option<&'static str>,
    pub(super) scroll: ScrollHandle,
    reveal: bool,
    preferred_x: Option<Pixels>,
    _updates: Task<()>,
}

enum PointerTarget {
    Task(Uuid),
    Handle(handles::Press),
    Bold(Box<bold::Target>),
    Checkbox {
        displayed: DisplayedRevision,
        block: String,
        checked: bool,
    },
}

fn within_click(from: Point<Pixels>, to: Point<Pixels>) -> bool {
    (to.x - from.x).abs() <= px(3.) && (to.y - from.y).abs() <= px(3.)
}

fn hit(bounds: Bounds<Pixels>, position: Point<Pixels>) -> bool {
    position.x >= bounds.left()
        && position.x < bounds.right()
        && position.y >= bounds.top()
        && position.y < bounds.bottom()
}

pub(crate) struct SurfaceChanged;
impl EventEmitter<SurfaceChanged> for BlockSurface {}
impl EventEmitter<crate::shell::OpenIssue> for BlockSurface {}

/// An original displayed address, never a full-text snapshot or retry command.
#[derive(Clone)]
pub(crate) struct TaskTarget {
    displayed: DisplayedRevision,
    at: BlockAnchor,
    pub(super) point: (String, u64),
}

impl BlockSurface {
    /// Pass the already opened `open_blocks_persistent` session, with explicit scope/path.
    pub(crate) fn new(
        live: LiveNote,
        writable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.bind_keys([
            KeyBinding::new("cmd-c", Copy, Some("BlockSurface")),
            KeyBinding::new("cmd-v", Paste, Some("BlockSurface")),
            KeyBinding::new("cmd-x", CutBlocks, Some("BlockSurface")),
            KeyBinding::new("cmd-d", DuplicateBlocks, Some("BlockSurface")),
            KeyBinding::new("cmd-a", SelectAll, Some("BlockSurface")),
            KeyBinding::new("cmd-shift-l", SelectBlock, Some("BlockSurface")),
            KeyBinding::new("cmd-shift-j", SelectSection, Some("BlockSurface")),
            KeyBinding::new("cmd-b", ToggleBold, Some("BlockSurface")),
            KeyBinding::new("left", Left, Some("BlockSurface")),
            KeyBinding::new("right", Right, Some("BlockSurface")),
            KeyBinding::new("shift-left", SelectLeft, Some("BlockSurface")),
            KeyBinding::new("shift-right", SelectRight, Some("BlockSurface")),
            KeyBinding::new("backspace", Backspace, Some("BlockSurface")),
            KeyBinding::new("delete", Delete, Some("BlockSurface")),
            KeyBinding::new("enter", Enter, Some("BlockSurface")),
            KeyBinding::new("shift-enter", Newline, Some("BlockSurface")),
            KeyBinding::new("cmd-shift-k", super::kind::ChooseKind, Some("BlockSurface")),
            KeyBinding::new("cmd-z", Undo, Some("BlockSurface")),
            KeyBinding::new("cmd-shift-z", Redo, Some("BlockSurface")),
            KeyBinding::new("alt-up", MoveUp, Some("BlockSurface")),
            KeyBinding::new("alt-down", MoveDown, Some("BlockSurface")),
            KeyBinding::new("up", Up, Some("BlockSurface")),
            KeyBinding::new("down", Down, Some("BlockSurface")),
            KeyBinding::new("home", Home, Some("BlockSurface")),
            KeyBinding::new("end", End, Some("BlockSurface")),
            KeyBinding::new("cmd-left", Home, Some("BlockSurface")),
            KeyBinding::new("cmd-right", End, Some("BlockSurface")),
            KeyBinding::new("shift-up", SelectUp, Some("BlockSurface")),
            KeyBinding::new("shift-down", SelectDown, Some("BlockSurface")),
            KeyBinding::new("shift-home", SelectHome, Some("BlockSurface")),
            KeyBinding::new("shift-end", SelectEnd, Some("BlockSurface")),
            KeyBinding::new("escape", CancelComposition, Some("BlockSurface")),
        ]);
        let input = Input::new(live.state(), writable);
        let focus = cx.focus_handle();
        cx.on_focus(&focus, window, |surface, _, cx| {
            surface.reveal = !matches!(surface.pressed, Some((PointerTarget::Checkbox { .. }, _)));
            cx.notify();
        })
        .detach();
        cx.on_blur(&focus, window, |surface, _, cx| {
            surface.pressed = None;
            surface.dragging = false;
            cx.notify();
        })
        .detach();
        // GPUI keeps the logical focus handle when another window takes focus.
        cx.observe_window_activation(window, |surface, window, cx| {
            surface.window_blurred = !window.is_window_active();
            surface.cancel_bold_press();
            surface.cancel_handle();
            cx.notify();
        })
        .detach();
        let updates = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                if this
                    .update_in(cx, |surface, window, cx| {
                        if surface.live.version() != surface.input.state.version {
                            surface.poll_live(window, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            live,
            input,
            group: None,
            focus,
            window_blurred: false,
            layout: Vec::new(),
            dragging: false,
            pressed: None,
            kind_refused: false,
            bold_refused: false,
            group_error: None,
            scroll: ScrollHandle::default(),
            reveal: true,
            preferred_x: None,
            _updates: updates,
        }
    }

    pub(crate) fn state(&self) -> &nerveboard_live::LiveState {
        &self.input.state
    }

    pub(crate) fn has_unsubmitted_input(&self) -> bool {
        self.input.marked().is_some() || self.input.warning.is_some()
    }

    pub(crate) fn copy_text(&self) -> String {
        self.input.projection.text()
    }

    /// Read-only driver observation of the painted input projection. Never an input API.
    #[cfg(feature = "native-tests")]
    fn automation_state(&self) -> String {
        let state = self.state();
        let displayed: std::collections::HashMap<_, _> = state
            .blocks
            .iter()
            .flat_map(|view| view.blocks.iter())
            .map(|block| (block.id.as_str(), block))
            .collect();
        let blocks: Vec<_> = self
            .input
            .projection
            .rows
            .iter()
            .map(|(id, text)| {
                let block = displayed.get(id.as_str());
                // Match paint: model offsets cannot address a changed IME or draft row.
                let bold = block
                    .filter(|b| b.text == *text)
                    .map_or(&[][..], |b| b.bold.as_slice());
                serde_json::json!({
                    "id": id, "text": text, "tasks": block.map(|b| &b.tasks),
                    "kind": block.map(|b| b.kind.encode()), "number": block.and_then(|b| b.number),
                    "bold": bold,
                })
            })
            .collect();
        let group: Vec<_> = self
            .group_range()
            .into_iter()
            .flat_map(|range| &self.input.projection.rows[range])
            .map(|(id, _)| id)
            .collect();
        serde_json::json!({
            "protocol": "block-surface-v1", "blocks": blocks, "group": group,
            "selection": {"start": self.input.selected.start, "end": self.input.selected.end,
                          "reversed": self.input.reversed},
            "ready": state.ready, "connected": state.connected, "pending": state.pending,
            "held": state.held, "error": state.error, "writable": self.input.can_write(),
            "unsubmitted": self.has_unsubmitted_input(),
            "can_undo": self.can_undo(), "can_redo": self.can_redo(),
        })
        .to_string()
    }

    pub(crate) fn reset_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.reset(&self.live);
        self.changed(window, cx);
        window.focus(&self.focus, cx);
    }

    pub(crate) fn set_writable(&mut self, writable: bool, cx: &mut Context<Self>) {
        self.pressed = None;
        self.dragging = false;
        self.layout.clear();
        self.live.set_access(if writable {
            nerveboard_live::BlockAccess::ReadWrite
        } else {
            nerveboard_live::BlockAccess::ReadOnly
        });
        self.input.set_writable(writable);
        self.input.poll(&self.live);
        self.reconcile_group();
        cx.notify();
    }

    pub(crate) fn mutation_ready(&self) -> bool {
        self.group.is_none() && self.input.structural_ready()
    }

    pub(super) fn current_block(&self) -> Option<(DisplayedRevision, String, BlockKind)> {
        let view = self.state().blocks.as_ref()?;
        let (id, _) = self.input.projection.point(self.head())?;
        let block = view.blocks.iter().find(|block| block.id == id)?;
        Some((view.displayed, id, block.kind))
    }

    pub(super) fn set_kind(
        &mut self,
        displayed: DisplayedRevision,
        block: String,
        kind: BlockKind,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let result =
            self.submit_target(displayed, BlockCommand::SetKind { block, kind }, window, cx);
        self.kind_refused = result.is_err();
        result
    }

    pub(crate) fn selected_text(&self) -> String {
        self.input
            .projection
            .slice(self.input.selected.clone())
            .unwrap_or_default()
    }

    /// Attach after the selection, preserving its source text.
    pub(crate) fn task_target(&self) -> anyhow::Result<TaskTarget> {
        let point = self
            .input
            .projection
            .point(self.input.selected.end)
            .ok_or_else(|| anyhow::anyhow!("Поставьте курсор в существующий блок"))?;
        self.task_target_at(point)
    }

    pub(super) fn task_target_at(&self, point: (String, u64)) -> anyhow::Result<TaskTarget> {
        anyhow::ensure!(self.mutation_ready(), "Ввод недоступен");
        let displayed = self.state().blocks.as_ref().unwrap().displayed;
        let at = self
            .live
            .block_selection(displayed, point.clone(), point.clone())?
            .head;
        Ok(TaskTarget {
            displayed,
            at,
            point,
        })
    }

    pub(super) fn insert_created_task(
        &mut self,
        target: TaskTarget,
        task: Uuid,
        creation: nerveboard_outbox::IssueCreation,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.submit_target(
            target.displayed,
            BlockCommand::InsertCreatedTask {
                at: target.at,
                task,
                creation,
            },
            window,
            cx,
        )
    }

    pub(crate) fn insert_task(
        &mut self,
        target: TaskTarget,
        task: Uuid,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.submit_target(
            target.displayed,
            BlockCommand::InsertTask {
                at: target.at,
                task,
            },
            window,
            cx,
        )
    }

    /// Submit the original address. Refresh on refusal, never retry at the new caret.
    fn submit_target(
        &mut self,
        displayed: DisplayedRevision,
        command: BlockCommand,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(self.group.is_none(), "Выбраны целые блоки");
        self.submit_edit(displayed, command, window, cx)
    }

    fn submit_edit(
        &mut self,
        displayed: DisplayedRevision,
        command: BlockCommand,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(self.input.structural_ready(), "Ввод недоступен");
        let result = self
            .live
            .command(displayed, command)
            .map(|state| self.input.adopt(state));
        if result.is_err() {
            self.input.poll(&self.live);
        }
        self.changed(window, cx);
        result
    }

    pub(crate) fn can_move(&self, down: bool) -> bool {
        self.input.structural_ready() && self.move_destination(down).is_some()
    }

    pub(crate) fn undo(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.group = None;
        self.input.history(false, &self.live);
        self.changed(window, cx);
    }

    pub(crate) fn redo(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.group = None;
        self.input.history(true, &self.live);
        self.changed(window, cx);
    }

    pub(crate) fn move_current(&mut self, down: bool, window: &Window, cx: &mut Context<Self>) {
        if self.group.is_some() {
            if self.input.structural_ready()
                && let Some(index) = self.move_destination(down)
            {
                self.move_group(index, window, cx);
            }
            return;
        }
        self.input.move_current(down, &self.live);
        self.changed(window, cx);
    }

    pub(crate) fn can_undo(&self) -> bool {
        self.input.structural_ready() && self.state().blocks.as_ref().is_some_and(|b| b.can_undo)
    }

    pub(crate) fn can_redo(&self) -> bool {
        self.input.structural_ready() && self.state().blocks.as_ref().is_some_and(|b| b.can_redo)
    }

    fn poll_live(&mut self, window: &Window, cx: &mut Context<Self>) {
        let displayed = self.state().blocks.as_ref().map(|view| view.displayed);
        let writable = self.mutation_ready();
        self.input.poll(&self.live);
        // An ACK changes the status, not the pointer target, scroll or preferred column.
        if displayed.is_some()
            && displayed == self.state().blocks.as_ref().map(|view| view.displayed)
            && writable == self.mutation_ready()
        {
            cx.emit(SurfaceChanged);
            cx.notify();
        } else {
            self.changed(window, cx);
        }
    }

    fn changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.reconcile_group();
        self.layout.clear(); // Native geometry must never answer for a previous projection.
        self.group_error = None;
        self.bold_refused = false;
        self.pressed = None;
        self.dragging = false;
        self.preferred_x = None;
        self.reveal = true;
        window.notify_text_input_changed(&self.focus);
        cx.emit(SurfaceChanged);
        cx.notify();
    }

    fn select(
        &mut self,
        range: Range<usize>,
        reversed: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.group = None;
        self.cancel_handle();
        self.cancel_bold_press();
        self.group_error = None;
        self.bold_refused = false;
        if self.input.select(range, reversed, &self.live).is_ok() {
            self.preferred_x = None;
            self.reveal = true;
            window.notify_text_selection_changed(&self.focus);
            cx.emit(SurfaceChanged);
            cx.notify();
        } else {
            self.input.poll(&self.live);
            self.changed(window, cx);
        }
    }

    fn select_to(&mut self, head: usize, extend: bool, window: &Window, cx: &mut Context<Self>) {
        let anchor = if extend {
            if self.input.reversed {
                self.input.selected.end
            } else {
                self.input.selected.start
            }
        } else {
            head
        };
        self.select(
            anchor.min(head)..anchor.max(head),
            head < anchor,
            window,
            cx,
        );
    }

    fn move_horizontal(
        &mut self,
        right: bool,
        extend: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.input.marked().is_some() {
            return;
        }
        let range = &self.input.selected;
        let head = if self.input.reversed {
            range.start
        } else {
            range.end
        };
        let text = self.copy_text();
        let Some(byte) = model::byte_at(&text, head) else {
            return;
        };
        let next = if !extend && !range.is_empty() {
            if right { range.end } else { range.start }
        } else if right {
            head + text[byte..].chars().next().map_or(0, char::len_utf16)
        } else {
            head - text[..byte].chars().next_back().map_or(0, char::len_utf16)
        };
        self.select_to(next, extend, window, cx);
    }

    fn delete_text(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.group.is_some() {
            self.group_action(GroupAction::Delete, window, cx);
            return;
        }
        if !self.mutation_ready() || self.input.projection.rows.is_empty() {
            return;
        }
        let mut range = self.input.selected.clone();
        if !forward && self.input.backspace_at_start(&self.live) {
            self.changed(window, cx);
            return;
        }
        if range.is_empty() {
            let text = self.copy_text();
            let Some(byte) = model::byte_at(&text, range.start) else {
                return;
            };
            if forward {
                range.end += text[byte..].chars().next().map_or(0, char::len_utf16);
            } else {
                range.start -= text[..byte].chars().next_back().map_or(0, char::len_utf16);
            }
            // Forward Delete does not infer structural joins from projection text.
            let from = self.input.projection.point(range.start);
            let to = self.input.projection.point(range.end);
            if from.as_ref().map(|point| &point.0) != to.as_ref().map(|point| &point.0) {
                return;
            }
        }
        self.replace_text_in_range(Some(range), "", window, cx);
    }

    fn move_vertical(&mut self, down: bool, extend: bool, window: &Window, cx: &mut Context<Self>) {
        if self.input.marked().is_some() {
            return;
        }
        if self.group.is_some() {
            self.step_group(down, extend, window, cx);
            return;
        }
        let head = self.head();
        let Some(rect) = paint::rectangles(&self.layout, head..head)
            .into_iter()
            .next()
        else {
            return;
        };
        let x = self.preferred_x.unwrap_or(rect.left());
        let target = point(
            x,
            rect.center().y
                + if down {
                    rect.size.height
                } else {
                    -rect.size.height
                },
        );
        if let Some(next) = self.index_at(target) {
            self.select_to(next, extend, window, cx);
            self.preferred_x = Some(x);
        }
    }

    fn head(&self) -> usize {
        if self.input.reversed {
            self.input.selected.start
        } else {
            self.input.selected.end
        }
    }

    fn move_edge(&mut self, end: bool, extend: bool, window: &Window, cx: &mut Context<Self>) {
        if self.input.marked().is_some() {
            return;
        }
        let head = self.head();
        let Some(rect) = paint::rectangles(&self.layout, head..head)
            .into_iter()
            .next()
        else {
            return;
        };
        let x = if end { px(1_000_000.) } else { px(-1_000_000.) };
        if let Some(next) = self.index_at(point(x, rect.center().y)) {
            self.select_to(next, extend, window, cx);
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        // Nearest insertion positions deliberately extend into whitespace. They
        // are caret targets, never evidence of hitting an embedded object.
        self.pressed = None;
        self.dragging = false;
        if let Some(row) = self.handle_at(event.position) {
            self.press_handle(row, event, window, cx);
            return;
        }
        window.request_virtual_keyboard();
        if event.modifiers == Modifiers::default() && event.click_count == 1 {
            if let Some((block, checked)) = self.checkbox_at(event.position) {
                if self.mutation_ready()
                    && let Some(view) = &self.state().blocks
                {
                    let target = PointerTarget::Checkbox {
                        displayed: view.displayed,
                        block: block.to_owned(),
                        checked,
                    };
                    self.pressed = Some((target, event.position));
                    self.dragging = true;
                    cx.notify();
                }
                // Preserve the original selection (and revision) until a drag starts.
                return;
            }
            if !self.has_unsubmitted_input()
                && self.input.selected.is_empty()
                && let Some(id) = self.task_at(event.position)
            {
                self.pressed = Some((PointerTarget::Task(id), event.position));
            }
        }
        if let Some(index) = self.index_at(event.position) {
            self.select_to(index, event.modifiers.shift, window, cx);
            self.dragging = true;
        }
    }

    fn checkbox_at(&self, position: Point<Pixels>) -> Option<(&str, bool)> {
        self.layout.iter().find_map(|line| {
            let (block, checked, bounds) = line.checkbox()?;
            hit(bounds, position).then_some((block, checked))
        })
    }

    fn task_at(&self, position: Point<Pixels>) -> Option<Uuid> {
        self.layout.iter().find_map(|line| {
            paint::task_bounds(line)
                .into_iter()
                .find_map(|(id, bounds)| hit(bounds, position).then_some(id))
        })
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.dragging {
            if self.drag_handle(event, cx) {
                return;
            }
            if let Some((target, down)) = &self.pressed {
                if within_click(*down, event.position) && event.modifiers == Modifiers::default() {
                    return;
                }
                if matches!(target, PointerTarget::Checkbox { .. })
                    && let Some(index) = self.index_at(*down)
                {
                    self.select_to(index, false, window, cx);
                }
                self.pressed = None;
            }
            if let Some(index) = self.index_at(event.position) {
                self.select_to(index, true, window, cx);
            }
        }
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.dragging) {
            cx.notify();
        }
        let Some((target, down)) = self.pressed.take() else {
            return;
        };
        if self.has_unsubmitted_input() || event.modifiers != Modifiers::default() {
            return;
        }
        if let PointerTarget::Handle(press) = target {
            self.release_handle(press, down, event.position, window, cx);
            return;
        }
        if !within_click(down, event.position) {
            return;
        }
        match target {
            PointerTarget::Task(id) if self.task_at(event.position) == Some(id) => {
                cx.emit(crate::shell::OpenIssue(id));
            }
            PointerTarget::Checkbox {
                displayed,
                block,
                checked,
            } if self.mutation_ready()
                && self.checkbox_at(event.position) == Some((&block, checked)) =>
            {
                let _ = self.set_kind(displayed, block, BlockKind::Checkbox(!checked), window, cx);
                // A pointer toggle must not scroll back to a distant selection.
                self.reveal = false;
            }
            _ => {}
        }
    }

    fn index_at(&self, position: Point<Pixels>) -> Option<usize> {
        let line = self
            .layout
            .iter()
            .find(|line| position.y < line.bounds.bottom())
            .or_else(|| self.layout.last())?;
        let local = point(
            position.x - line.bounds.left(),
            (position.y - line.bounds.top())
                .max(px(0.))
                .min(line.bounds.size.height - px(1.)),
        );
        let byte = line
            .shaped
            .closest_index_for_position(local, line.height)
            .unwrap_or_else(|index| index);
        // Refine using the actual caret geometry. In particular the shaper may
        // return line.len() anywhere after the last glyph's origin.
        let byte = line
            .shaped
            .text
            .char_indices()
            .map(|(index, _)| index)
            .chain([line.shaped.text.len()])
            .filter_map(|index| {
                let at = line.position_for_index(index)?;
                (at.y <= local.y && local.y < at.y + line.height)
                    .then_some((index, (at.x - local.x).abs()))
            })
            .min_by(|(_, a), (_, b)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
            .map_or(byte, |(index, _)| index);
        Some(line.start + line.shaped.text[..byte].encode_utf16().count())
    }
}

impl Focusable for BlockSurface {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for BlockSurface {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.input.projection.slice(range.clone())?;
        *actual = Some(range);
        Some(text)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.input.selected.clone(),
            reversed: self.input.reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select(range, false, window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.input.projection.len())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.input.marked()
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Native unmark accepts preedit. Escape is the explicit cancellation path.
        self.input.commit_marked(&self.live);
        self.changed(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.group.is_some() {
            return;
        }
        self.input.replace(range, text, &self.live);
        self.changed(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.group.is_some() {
            return;
        }
        self.input.mark(range, text, selected, &self.live);
        self.changed(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        paint::rectangles(&self.layout, range).into_iter().next()
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        paint::rectangles(&self.layout, range)
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.index_at(point)
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.group.is_none() && self.input.can_write()
    }
}

impl Render for BlockSurface {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let surface = column()
            .id("block-note-surface")
            .test_support()
            .aria_label("Текст заметки")
            .relative()
            .w_full()
            .min_h(px(80.))
            .bg(rgb(PAPER))
            .text_color(rgb(INK))
            // Let native IME candidate keys pass through, not editor shortcuts.
            .key_context(if self.input.marked().is_some() {
                "BlockSurfaceComposing"
            } else {
                "BlockSurface"
            })
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                this.copy_selection(cx);
            }))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                this.paste(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CutBlocks, window, cx| {
                this.group_action(GroupAction::Cut, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DuplicateBlocks, window, cx| {
                this.group_action(GroupAction::Duplicate, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectAll, window, cx| {
                this.select(0..this.input.projection.len(), false, window, cx)
            }))
            .on_action(cx.listener(Self::choose_block))
            .on_action(cx.listener(Self::choose_section))
            .on_action(cx.listener(Self::toggle_bold))
            .on_action(cx.listener(|this, _: &Left, window, cx| {
                this.move_horizontal(false, false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Right, window, cx| {
                this.move_horizontal(true, false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectLeft, window, cx| {
                this.move_horizontal(false, true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectRight, window, cx| {
                this.move_horizontal(true, true, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &Backspace, window, cx| this.delete_text(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &Delete, window, cx| this.delete_text(true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &Enter, window, cx| {
                if this.group.take().is_none() {
                    this.input.enter(&this.live);
                }
                this.changed(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Newline, window, cx| {
                if this.input.structural_ready() {
                    this.replace_text_in_range(None, "\n", window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Undo, window, cx| this.undo(window, cx)))
            .on_action(cx.listener(|this, _: &Redo, window, cx| this.redo(window, cx)))
            .on_action(
                cx.listener(|this, _: &MoveUp, window, cx| this.move_current(false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &MoveDown, window, cx| this.move_current(true, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &Up, window, cx| {
                    this.move_vertical(false, false, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &Down, window, cx| {
                    this.move_vertical(true, false, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &SelectUp, window, cx| {
                this.move_vertical(false, true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectDown, window, cx| {
                this.move_vertical(true, true, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &Home, window, cx| this.move_edge(false, false, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &End, window, cx| this.move_edge(true, false, window, cx)),
            )
            .on_action(cx.listener(|this, _: &SelectHome, window, cx| {
                this.move_edge(false, true, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &SelectEnd, window, cx| {
                    this.move_edge(true, true, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &CancelComposition, window, cx| {
                if this.cancel_handle() {
                    cx.notify();
                    return;
                }
                this.group = None;
                this.input.cancel_marked();
                this.changed(window, cx);
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    // The floating button may extend below a short document. Its
                    // own outside handler knows whether the release missed it.
                    if !matches!(this.pressed, Some((PointerTarget::Bold(_), _))) {
                        this.pressed = None;
                    }
                    if std::mem::take(&mut this.dragging) {
                        cx.notify();
                    }
                }),
            )
            .when(
                !self.input.can_write() && self.input.warning.is_none(),
                |this| this.child(caption("Только чтение / ввод недоступен")),
            )
            .when_some(self.input.warning.as_ref(), |this, message| {
                this.child(warning(message)).child(
                    row()
                        .gap_2()
                        .child(
                            Button::new("copy-block-draft")
                                .small()
                                .label("Скопировать UI-черновик")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        this.copy_text(),
                                    ))
                                })),
                        )
                        .child(
                            Button::new("reset-block-draft")
                                .small()
                                .label("Вернуться к заметке")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.reset_input(window, cx);
                                })),
                        ),
                )
            })
            .child(paint::Document {
                surface: cx.entity(),
            });
        // Keep normal accessibility names unchanged. Only test builds expose this
        // observation through the existing driver's accessibility reader, not a socket/API.
        #[cfg(feature = "native-tests")]
        let surface = surface.child(
            div()
                .id("block-note-state")
                .test_support()
                .aria_label(self.automation_state())
                .absolute()
                .top_0()
                // Keep the reader visible when the first row scrolls out of the editor.
                .bottom_0()
                .left_0()
                .w(px(1.)),
        );
        surface
    }
}
