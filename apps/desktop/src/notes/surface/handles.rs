//! The pointer previews a gap between blocks. Only a release commits a move.
use super::*;

pub(super) struct Press {
    displayed: DisplayedRevision,
    row: usize,
    drag: Option<Point<Pixels>>,
}

impl BlockSurface {
    pub(super) fn press_handle(
        &mut self,
        row: usize,
        event: &MouseDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = &self.state().blocks else {
            return;
        };
        if event.modifiers == Modifiers::default() {
            self.pressed = Some((
                PointerTarget::Handle(Press {
                    displayed: view.displayed,
                    row,
                    drag: None,
                }),
                event.position,
            ));
            self.dragging = true;
            self.reveal = false;
            cx.notify();
        } else if event.modifiers
            == (Modifiers {
                shift: true,
                ..Default::default()
            })
        {
            self.select_handle(row, true, window, cx);
        }
    }

    pub(super) fn cancel_handle(&mut self) -> bool {
        if matches!(self.pressed, Some((PointerTarget::Handle(_), _))) {
            self.pressed = None;
            self.dragging = false;
            return true;
        }
        false
    }

    pub(super) fn drag_handle(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        let Some((PointerTarget::Handle(press), down)) = &mut self.pressed else {
            return false;
        };
        if event.modifiers != Modifiers::default()
            || event.pressed_button != Some(MouseButton::Left)
        {
            self.cancel_handle();
            cx.notify();
        } else if press.drag.is_some() || !within_click(*down, event.position) {
            if self.input.structural_ready() {
                press.drag = Some(event.position);
            } else {
                self.cancel_handle();
            }
            cx.notify();
        }
        true
    }

    fn drag_source(&self, row: usize) -> Range<usize> {
        self.group_range()
            .filter(|r| r.contains(&row))
            .unwrap_or(row..row + 1)
    }

    pub(super) fn drag_preview(&self) -> Option<(Range<usize>, Point<Pixels>)> {
        let (PointerTarget::Handle(press), _) = self.pressed.as_ref()? else {
            return None;
        };
        Some((self.drag_source(press.row), press.drag?))
    }

    pub(super) fn scroll_drag(&self, window: &mut Window) {
        let Some((PointerTarget::Handle(Press { drag: Some(at), .. }), _)) = &self.pressed else {
            return;
        };
        let viewport = self.scroll.bounds();
        if !hit(viewport, *at) || self.window_blurred || !self.focus.is_focused(window) {
            return;
        }
        let edge = px(24.).min(viewport.size.height / 4.);
        let step = (viewport.top() + edge - at.y).max(px(0.))
            - (at.y - (viewport.bottom() - edge)).max(px(0.));
        let current = self.scroll.offset();
        let y = (current.y + step / 2.).clamp(-self.scroll.max_offset().y, px(0.));
        if y != current.y {
            self.scroll.set_offset(point(current.x, y));
            window.request_animation_frame();
        }
    }

    pub(super) fn release_handle(
        &mut self,
        press: Press,
        down: Point<Pixels>,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.window_blurred
            || !self.focus.is_focused(window)
            || self.state().blocks.as_ref().map(|v| v.displayed) != Some(press.displayed)
        {
            return;
        }
        let Some(last) = press.drag else {
            if within_click(down, at) && self.handle_at(at) == Some(press.row) {
                self.select_handle(press.row, false, window, cx);
            }
            return;
        };
        if !self.input.structural_ready() {
            return;
        }
        let source = self.drag_source(press.row);
        let target =
            |position| gap(&self.layout, &source, position, self.scroll.bounds()).map(|g| g.0);
        let Some(index) = target(last) else { return };
        if target(at) != Some(index) {
            return;
        }

        // Delay changing the selection until release. Showing a different
        // toolbar while dragging would move the target in a narrow window.
        if self.group_range() != Some(source) && !self.choose_rows(press.row, press.row, window, cx)
        {
            return;
        }
        self.move_group(index, window, cx);
        self.reveal = false;
    }
}

/// Internal newlines and soft wraps share one midpoint. The boundary on
/// either side of the source would leave the order unchanged.
pub(super) fn gap(
    lines: &[paint::Line],
    source: &Range<usize>,
    position: Point<Pixels>,
    viewport: Bounds<Pixels>,
) -> Option<(usize, Pixels)> {
    if !viewport.is_empty() && !hit(viewport, position) {
        return None;
    }
    let first = lines.first()?;
    let last = lines.last()?;
    let mut result = (last.row + 1, last.bounds.bottom() + px(2.));
    for block in lines.chunk_by(|a, b| a.row == b.row) {
        let top = block.first()?.bounds.top();
        let bottom = block.last()?.bounds.bottom();
        if position.y < (top + bottom) / 2. {
            result = (block[0].row, (top - px(4.)).max(first.bounds.top()));
            break;
        }
    }
    if (source.start..=source.end).contains(&result.0) {
        return None;
    }
    Some(result)
}
