use super::*;
use gpui_kit::component::Selectable;

const SIDE: Pixels = px(28.);
const GAP: Pixels = px(4.);

pub(super) struct Target {
    displayed: DisplayedRevision,
    command: BlockCommand,
}

impl BlockSurface {
    fn can_format(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
            && !self.window_blurred
            && !self.dragging
            && self.mutation_ready()
    }

    /// Intersect with the actual text of each block, skipping only the synthetic
    /// separators. Neither a heading's base weight nor the shaped runs are marks.
    fn selection_bold(&self, window: &Window) -> Option<bool> {
        let selected = &self.input.selected;
        if selected.is_empty() || !self.can_format(window) {
            return None;
        }
        let view = self.state().blocks.as_ref()?;
        view.selection.as_ref()?;
        let mut base = 0;
        let mut found = false;
        for block in view.blocks.iter() {
            if base >= selected.end {
                break;
            }
            let len = block.text.encode_utf16().count();
            let mut start = selected.start.saturating_sub(base) as u64;
            let end = (selected.end - base).min(len) as u64;
            base += len + 1;
            if start >= end {
                continue;
            }
            found = true;
            for range in &block.bold {
                if range.start > start || start >= end {
                    break;
                }
                start = start.max(range.end);
            }
            if start < end {
                return Some(false);
            }
        }
        found.then_some(true)
    }

    fn bold_target(&self, window: &Window) -> Option<Target> {
        let view = self.state().blocks.as_ref()?;
        Some(Target {
            displayed: view.displayed,
            command: BlockCommand::SetBold {
                enabled: !self.selection_bold(window)?,
                selection: view.selection.clone()?,
            },
        })
    }

    fn submit_bold(&mut self, target: Target, window: &Window, cx: &mut Context<Self>) {
        let Some(view) = &self.state().blocks else {
            return;
        };
        if !self.can_format(window)
            || view.displayed != target.displayed
            || !matches!(&target.command, BlockCommand::SetBold { selection, .. } if view.selection.as_ref() == Some(selection))
        {
            return;
        }
        self.bold_refused = self
            .submit_target(target.displayed, target.command, window, cx)
            .is_err();
        self.reveal = false;
    }

    pub(super) fn toggle_bold(
        &mut self,
        _: &ToggleBold,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(target) = self.bold_target(window) {
            self.submit_bold(target, window, cx);
        }
    }

    pub(super) fn cancel_bold_press(&mut self) {
        if matches!(self.pressed, Some((PointerTarget::Bold(_), _))) {
            self.pressed = None;
        }
    }
}

/// Prefer the visible end nearest the head. Try both sides and the margins
/// before giving up if the selection occupies the entire viewport.
fn position(
    rects: &[Bounds<Pixels>],
    reversed: bool,
    viewport: Bounds<Pixels>,
) -> Option<Point<Pixels>> {
    if viewport.size.width < SIDE || viewport.size.height < SIDE {
        return None;
    }
    // Highlight rectangles are emitted in visual row order. Keep placement
    // work bounded by the viewport even when the whole note is selected.
    let start = rects.partition_point(|r| r.bottom() <= viewport.top());
    let end = rects.partition_point(|r| r.top() < viewport.bottom());
    let rects = rects.get(start..end)?;
    let mut visible = rects.iter().filter(|r| viewport.intersects(r));
    let first = visible.next()?;
    let last = visible.next_back().unwrap_or(first);
    for start in [reversed, !reversed] {
        let edge = if start { first } else { last };
        let head = if start { edge.left() } else { edge.right() };
        let x = (head - SIDE / 2.).clamp(viewport.left(), viewport.right() - SIDE);
        let y = (edge.center().y - SIDE / 2.).clamp(viewport.top(), viewport.bottom() - SIDE);
        let above = point(x, edge.top() - GAP - SIDE);
        let below = point(x, edge.bottom() + GAP);
        let beside = rects
            .iter()
            .filter(|r| r.bottom() > y && r.top() < y + SIDE)
            .fold(*edge, |area, r| area.union(r));
        for origin in [
            if start { above } else { below },
            if start { below } else { above },
            point(beside.right() + GAP, y),
            point(beside.left() - GAP - SIDE, y),
        ] {
            let button = Bounds::new(origin, size(SIDE, SIDE));
            // The bottom/right edges may coincide. Bounds::contains excludes
            // those edges, which would hide a button clamped to the viewport.
            if viewport.contains(&origin)
                && button.right() <= viewport.right()
                && button.bottom() <= viewport.bottom()
                && !rects.iter().any(|r| r.intersects(&button))
            {
                return Some(origin);
            }
        }
    }
    None
}

pub(super) fn button(
    surface: &Entity<BlockSurface>,
    rects: &[Bounds<Pixels>],
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let s = surface.read(cx);
    let active = s.selection_bold(window)?;
    let displayed = s.state().blocks.as_ref()?.displayed;
    let mut viewport = window.content_mask().bounds;
    if !s.scroll.bounds().is_empty() {
        viewport = viewport.intersect(&s.scroll.bounds());
    }
    let origin = position(rects, s.input.reversed, viewport)?;
    let bounds = Bounds::new(origin, size(SIDE, SIDE));
    let mut button = Button::new("block-bold")
        .small()
        .size(SIDE)
        .tab_stop(false)
        .label("B")
        .font_weight(FontWeight::BOLD)
        .selected(active)
        .toggled(active)
        .when(active, |this| this.bg(rgb(ACCENT)).text_color(rgb(PAPER)))
        .accessibility_label("Жирное начертание")
        .tooltip("Жирное начертание (⌘B)")
        .on_mouse_down(
            MouseButton::Left,
            window.listener_for(surface, move |s, event: &MouseDownEvent, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
                s.pressed = None;
                if event.modifiers == Modifiers::default()
                    && hit(bounds, event.position)
                    && let Some(target) = s.bold_target(window)
                    && target.displayed == displayed
                {
                    s.pressed = Some((PointerTarget::Bold(Box::new(target)), event.position));
                }
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            window.listener_for(surface, |s, _, _, _| s.cancel_bold_press()),
        )
        .on_click(window.listener_for(surface, move |s, event, window, cx| {
            cx.stop_propagation();
            if let ClickEvent::Mouse(click) = event {
                if let Some((PointerTarget::Bold(target), down)) = s.pressed.take()
                    && click.up.button == MouseButton::Left
                    && click.up.modifiers == Modifiers::default()
                    && within_click(down, click.up.position)
                    && hit(bounds, click.up.position)
                {
                    s.submit_bold(*target, window, cx);
                }
            } else if let Some(target) = s.bold_target(window).filter(|t| t.displayed == displayed)
            {
                s.submit_bold(target, window, cx);
            }
        }))
        .into_any_element();
    button.layout_as_root(bounds.size.map(AvailableSpace::Definite), window, cx);
    button.prepaint_at(origin, window, cx);
    Some(button)
}
