mod tasks;

use super::{BlockSurface, model::byte_at};
use crate::ui::{ACCENT, Glyph, INK, MUTED, PAPER, TINT, icon};
use gpui::{prelude::*, *};
use gpui_kit::{TestSupportExt, component::tooltip::Tooltip};
use nerveboard_live::BlockKind;
use std::collections::HashMap;
use std::ops::Range;
use uuid::Uuid;

pub(super) const LINE_HEIGHT: Pixels = px(26.);
pub(super) const TASK_WIDTH: Pixels = px(28.);
pub(in crate::notes) const HANDLE: Pixels = px(30.);
const GAP: Pixels = px(8.);
const BODY_SIZE: Pixels = px(16.);
const GUTTER: Pixels = px(34.); // 26 px target and an 8 px gap before the text

pub(super) enum Marker {
    Bullet,
    Number(Box<ShapedLine>),
    Checkbox { block: String, checked: bool },
}

fn number_label(number: usize, window: &Window) -> ShapedLine {
    let label = format!("{number}.");
    let run = TextRun {
        len: label.len(),
        font: window.text_style().font(),
        color: rgb(MUTED).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(label.into(), BODY_SIZE, &[run], None)
}

pub(super) struct Line {
    pub row: usize,
    pub handle: Option<Bounds<Pixels>>,
    pub start: usize,
    pub bounds: Bounds<Pixels>,
    pub height: Pixels,
    pub marker: Option<Marker>,
    pub shaped: WrappedLine,
    tasks: Vec<InlineTask>,
}

struct InlineTask {
    id: Uuid,
    utf16: usize,
    byte: usize,
}

impl Line {
    pub(super) fn checkbox(&self) -> Option<(&str, bool, Bounds<Pixels>)> {
        let Marker::Checkbox { block, checked } = self.marker.as_ref()? else {
            return None;
        };
        let origin = self.bounds.origin - point(GUTTER, px(0.));
        Some((
            block,
            *checked,
            Bounds::new(origin, size(LINE_HEIGHT, LINE_HEIGHT)),
        ))
    }

    pub(super) fn position_for_index(&self, byte: usize) -> Option<Point<Pixels>> {
        // The first glyph after a soft break owns the caret at its left edge,
        // including when that glyph is an embedded task.
        let position = self.shaped.position_for_index(byte, self.height)?;
        let row = (position.y / self.height) as usize;
        if let Some(boundary) = self.shaped.wrap_boundaries.get(row) {
            let glyph = &self.shaped.runs()[boundary.run_ix].glyphs[boundary.glyph_ix];
            if glyph.index == byte {
                return Some(point(px(0.), position.y + self.height));
            }
        }
        Some(position)
    }
}

pub(super) struct Document {
    pub surface: Entity<BlockSurface>,
}

fn shape(surface: &BlockSurface, width: Pixels, window: &Window) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut y = px(0.);
    let style = window.text_style();
    let marked = surface.input.marked();
    let rows = &surface.input.projection.rows;
    // Measure the actual labels once per layout. Keep the text column stable
    // across digit changes without deriving a second numbering from row indices.
    let mut numbered_gutter = GUTTER;
    let mut blocks: HashMap<_, _> = surface
        .state()
        .blocks
        .iter()
        .flat_map(|view| view.blocks.iter())
        .map(|block| {
            let marker = match block.kind {
                BlockKind::BulletedItem => Some(Marker::Bullet),
                BlockKind::Checkbox(checked) => Some(Marker::Checkbox {
                    block: block.id.clone(),
                    checked,
                }),
                BlockKind::NumberedItem => block.number.map(|number| {
                    let label = number_label(number, window);
                    numbered_gutter = numbered_gutter.max(label.width.ceil() + GAP);
                    Marker::Number(Box::new(label))
                }),
                _ => None,
            };
            (block.id.as_str(), (block, marker))
        })
        .collect();
    for (row_index, text) in rows
        .iter()
        .map(|(_, text)| text.as_str())
        .chain(rows.is_empty().then_some(""))
        .enumerate()
    {
        let (kind, block, mut marker) = rows
            .get(row_index)
            .and_then(|(id, _)| blocks.remove(id.as_str()))
            .map(|(block, marker)| {
                // Old UTF-16 ranges can't address a changed preedit or refused draft.
                (block.kind, (block.text == text).then_some(block), marker)
            })
            .unwrap_or((BlockKind::Paragraph, None, None));
        let bold = block.map_or(&[][..], |block| block.bold.as_slice());
        let mut pending = block
            .filter(|_| !surface.has_unsubmitted_input())
            .into_iter()
            .flat_map(|block| &block.tasks)
            .peekable();
        let inset = HANDLE
            + match marker {
                Some(Marker::Number(_)) => numbered_gutter,
                Some(_) => GUTTER,
                None => px(0.),
            };
        let width = (width - inset).max(px(1.));
        let mut font = style.font();
        let (font_size, line_height) = match kind {
            BlockKind::Heading => {
                font.weight = FontWeight::BOLD;
                (px(26.), px(36.))
            }
            BlockKind::Heading2 => {
                font.weight = FontWeight::SEMIBOLD;
                (px(21.), px(31.))
            }
            _ => (BODY_SIZE, LINE_HEIGHT),
        };
        let row_start = start;
        let runs = text_runs(text, font, bold, row_start, marked.as_ref());
        if let Ok(shaped) = window.text_system().shape_text(
            text.to_owned().into(),
            font_size,
            &runs,
            Some(width),
            None,
        ) {
            for mut shaped in shaped {
                let mut len = 0;
                let mut line_tasks = Vec::new();
                for (byte, ch) in shaped.text.char_indices() {
                    if ch == '\u{fffc}'
                        && let Some(&(_, id)) =
                            pending.next_if(|(at, _)| row_start + *at as usize == start + len)
                    {
                        line_tasks.push(InlineTask {
                            id,
                            utf16: len,
                            byte,
                        });
                    }
                    len += ch.len_utf16();
                }
                if !line_tasks.is_empty() {
                    tasks::reserve(&mut shaped, &line_tasks, width);
                }
                let height = shaped.size(line_height).height;
                let handle = (row_start == start
                    && row_index < rows.len()
                    && surface.state().ready
                    && !surface.has_unsubmitted_input())
                .then(|| {
                    Bounds::new(
                        point(px(0.), y + (line_height - LINE_HEIGHT) / 2.),
                        size(LINE_HEIGHT, LINE_HEIGHT),
                    )
                });
                lines.push(Line {
                    row: row_index,
                    handle,
                    start,
                    bounds: Bounds::new(point(inset, y), size(width, height)),
                    height: line_height,
                    marker: marker.take(),
                    shaped,
                    tasks: line_tasks,
                });
                y += height;
                start += len + 1;
            }
        }
        y += GAP;
    }
    lines
}

pub(super) fn text_runs(
    text: &str,
    font: Font,
    mut bold: &[Range<u64>],
    start: usize,
    marked: Option<&Range<usize>>,
) -> Vec<TextRun> {
    let mut runs: Vec<TextRun> = Vec::new();
    let mut local = 0;
    for ch in text.chars() {
        while bold.first().is_some_and(|range| range.end <= local) {
            bold = &bold[1..];
        }
        let weight = if bold.first().is_some_and(|range| range.contains(&local)) {
            FontWeight::BOLD
        } else {
            font.weight
        };
        let underline = marked
            .is_some_and(|range| range.contains(&(start + local as usize)))
            .then_some(UnderlineStyle {
                color: Some(rgb(INK).into()),
                thickness: px(1.),
                wavy: false,
            });
        if let Some(run) = runs.last_mut()
            && run.font.weight == weight
            && run.underline == underline
        {
            run.len += ch.len_utf8();
        } else {
            runs.push(TextRun {
                len: ch.len_utf8(),
                font: Font {
                    weight,
                    ..font.clone()
                },
                color: rgb(INK).into(),
                background_color: None,
                underline,
                strikethrough: None,
            });
        }
        local += ch.len_utf16() as u64;
    }
    runs
}

pub(super) fn task_bounds(line: &Line) -> Vec<(Uuid, Bounds<Pixels>)> {
    line.tasks
        .iter()
        .filter_map(|task| {
            let origin = line.position_for_index(task.byte)?
                + point(px(0.), (line.height - LINE_HEIGHT) / 2.);
            Some((
                task.id,
                Bounds::new(line.bounds.origin + origin, size(TASK_WIDTH, LINE_HEIGHT)),
            ))
        })
        .collect()
}

pub(super) struct PaintedDocument {
    lines: Vec<Line>,
    markers: Vec<AnyElement>,
    highlight: Vec<Bounds<Pixels>>,
    bold: Option<AnyElement>,
}

pub(super) fn rectangles(lines: &[Line], range: Range<usize>) -> Vec<Bounds<Pixels>> {
    let mut rectangles = Vec::new();
    for line in lines {
        let len = line.shaped.text.encode_utf16().count();
        if range.is_empty() {
            if let Some(at) = range.start.checked_sub(line.start).filter(|at| *at <= len)
                && let Some(byte) = byte_at(&line.shaped.text, at)
                && let Some(position) = line.position_for_index(byte)
            {
                return vec![Bounds::new(
                    line.bounds.origin + position,
                    size(px(1.5), line.height),
                )];
            }
            continue;
        }
        let mut offset = line.start;
        for (byte, ch) in line.shaped.text.char_indices() {
            let end = offset + ch.len_utf16();
            if offset < range.end
                && range.start < end
                && let Some(from) = line.position_for_index(byte)
            {
                // The end caret may already be on the next visual row. The
                // unwrapped advance includes the reserved width of inline tasks.
                let layout = &line.shaped.unwrapped_layout;
                let width = layout.x_for_index(byte + ch.len_utf8()) - layout.x_for_index(byte);
                rectangles.push(Bounds::new(
                    line.bounds.origin + from,
                    size(width.max(px(1.)), line.height),
                ));
            }
            offset = end;
        }
        // A selected newline is visible even on an otherwise empty row.
        if range.contains(&offset)
            && let Some(end) = line.position_for_index(line.shaped.text.len())
        {
            rectangles.push(Bounds::new(
                line.bounds.origin + end,
                size(px(3.), line.height),
            ));
        }
    }
    rectangles
}

fn handle(row: usize, selected: bool, writable: bool, show_tooltip: bool) -> AnyElement {
    div()
        .id(("block-handle", row))
        .test_support()
        .role(Role::Button)
        .aria_label(format!("Выделить блок {}", row + 1))
        .when(show_tooltip, |this| {
            let hint = if writable {
                "Выделить блок (⌘⇧L) · Shift для диапазона · Перетащите для переноса"
            } else {
                "Выделить блок (⌘⇧L) · Shift для диапазона"
            };
            this.tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
        })
        .cursor(if writable {
            CursorStyle::OpenHand
        } else {
            CursorStyle::PointingHand
        })
        .flex()
        .items_center()
        .justify_center()
        .size(LINE_HEIGHT)
        .rounded(px(4.))
        .text_color(rgb(if selected { ACCENT } else { MUTED }))
        .when(!selected, |this| this.opacity(0.48))
        .hover(|this| this.opacity(1.).bg(rgb(TINT)).text_color(rgb(INK)))
        .child(icon(Glyph::GripVertical, 14.))
        .into_any_element()
}

fn checkbox(start: usize, checked: bool, enabled: bool) -> AnyElement {
    let border = if checked { ACCENT } else { MUTED };
    div()
        .id(("block-checkbox", start))
        .test_support()
        .role(Role::CheckBox)
        .aria_label(if checked {
            "Выполнено"
        } else {
            "Не выполнено"
        })
        .aria_toggled(checked.into())
        .flex()
        .items_center()
        .justify_center()
        .size(LINE_HEIGHT)
        .when(enabled, |this| {
            this.cursor(CursorStyle::PointingHand)
                .rounded(px(5.))
                .hover(|this| this.bg(rgb(TINT)))
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(18.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(border))
                .when(checked, |this| {
                    this.bg(rgb(ACCENT))
                        .child(icon(Glyph::Check, 14.).text_color(rgb(PAPER)))
                }),
        )
        .into_any_element()
}

impl Element for Document {
    type RequestLayoutState = ();
    type PrepaintState = PaintedDocument;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, ()) {
        let surface = self.surface.clone();
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        (
            window.request_measured_layout(style, move |known, available, window, cx| {
                let width = known.width.unwrap_or_else(|| match available.width {
                    AvailableSpace::Definite(width) => width,
                    _ => px(720.),
                });
                let lines = shape(surface.read(cx), width, window);
                let height = lines
                    .last()
                    .map_or(LINE_HEIGHT, |line| line.bounds.bottom() + GAP);
                size(width, known.height.unwrap_or(height))
            }),
            (),
        )
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> PaintedDocument {
        let surface = self.surface.read(cx);
        let mut lines = shape(surface, bounds.size.width, window);
        let enabled = surface.mutation_ready();
        let writable = surface.input.structural_ready();
        // GPUI can otherwise start a hover timer over the drop target while dragging.
        let show_tooltip = !surface.dragging;
        let selection = surface.input.selected.clone();
        let mut markers = Vec::new();
        let group = surface
            .drag_preview()
            .map(|(range, _)| range)
            .or_else(|| surface.group_range());
        let mut highlight = Vec::new();
        for line in &mut lines {
            line.bounds.origin += bounds.origin;
            let in_group = group
                .as_ref()
                .is_some_and(|range| range.contains(&line.row));
            if in_group {
                highlight.push(Bounds::new(
                    point(bounds.left(), line.bounds.top()),
                    size(bounds.size.width, line.bounds.size.height),
                ));
            }
            if let Some(area) = &mut line.handle {
                area.origin += bounds.origin;
                if window.content_mask().bounds.intersects(area) {
                    let mut grip = handle(line.row, in_group, writable, show_tooltip);
                    grip.layout_as_root(area.size.map(AvailableSpace::Definite), window, cx);
                    grip.prepaint_at(area.origin, window, cx);
                    markers.push(grip);
                }
            }
            if let Some((_, checked, bounds)) = line.checkbox() {
                let mut marker = checkbox(line.start, checked, enabled);
                marker.layout_as_root(bounds.size.map(AvailableSpace::Definite), window, cx);
                marker.prepaint_at(bounds.origin, window, cx);
                markers.push(marker);
            }
            for (index, (id, bounds)) in task_bounds(line).into_iter().enumerate() {
                let selected = selection.contains(&(line.start + line.tasks[index].utf16));
                let mut marker = div()
                    .id(("inline-task", line.start + index))
                    .test_support()
                    .role(Role::Button)
                    .aria_label(format!("Открыть задачу {id}"))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(TASK_WIDTH)
                    .h(LINE_HEIGHT)
                    .rounded(px(4.))
                    .bg(rgb(TINT))
                    .border_1()
                    .border_color(rgb(if selected { INK } else { ACCENT }))
                    .cursor(CursorStyle::PointingHand)
                    .child(icon(Glyph::SquareCheck, 16.))
                    .into_any_element();
                marker.layout_as_root(bounds.size.map(AvailableSpace::Definite), window, cx);
                marker.prepaint_at(bounds.origin, window, cx);
                markers.push(marker);
            }
        }
        if group.is_none() && !selection.is_empty() {
            highlight = rectangles(&lines, selection);
        }
        let bold = super::bold::button(&self.surface, &highlight, window, cx);
        PaintedDocument {
            lines,
            markers,
            highlight,
            bold,
        }
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        document: &mut PaintedDocument,
        window: &mut Window,
        cx: &mut App,
    ) {
        let lines = &mut document.lines;
        let surface = self.surface.read(cx);
        window.handle_input(
            &surface.focus,
            ElementInputHandler::new(bounds, self.surface.clone()),
            cx,
        );
        let selection = surface.input.selected.clone();
        let preview = surface.drag_preview();
        let draw_caret = preview.is_none()
            && surface.group.is_none()
            && selection.is_empty()
            && surface.focus.is_focused(window);
        let insertion = preview.and_then(|(source, position)| {
            super::handles::gap(lines, &source, position, surface.scroll.bounds())
        });
        for &rectangle in &document.highlight {
            window.paint_quad(fill(rectangle, rgb(TINT)));
        }
        for line in lines.iter() {
            match &line.marker {
                Some(Marker::Number(label)) => {
                    let origin = line.bounds.origin - point(GAP + label.width, px(0.));
                    let _ = label.paint(origin, line.height, TextAlign::Left, None, window, cx);
                }
                Some(Marker::Bullet) => {
                    let origin = line.bounds.origin + point(-GUTTER + px(10.), px(10.));
                    window.paint_quad(
                        fill(Bounds::new(origin, size(px(6.), px(6.))), rgb(INK))
                            .corner_radii(px(3.)),
                    );
                }
                _ => {}
            }
            let _ = line.shaped.paint(
                line.bounds.origin,
                line.height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        for marker in &mut document.markers {
            marker.paint(window, cx);
        }
        if let Some((_, y)) = insertion {
            let line = Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(2.)));
            window.paint_quad(fill(line, rgb(ACCENT)));
        }
        if let Some(button) = &mut document.bold {
            button.paint(window, cx);
            // Observe excursions outside both the button and the document, even
            // when the pointer returns to its starting point before release.
            let surface = self.surface.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture
                    && let Some((super::PointerTarget::Bold(_), down)) = &surface.read(cx).pressed
                    && (!super::within_click(*down, event.position)
                        || event.modifiers != Modifiers::default())
                {
                    surface.update(cx, |s, _| s.cancel_bold_press());
                }
            });
        }
        // The caret must remain visible at the start of an inline object too.
        if draw_caret {
            for caret in rectangles(lines, selection) {
                window.paint_quad(fill(caret, rgb(ACCENT)));
            }
        }
        self.surface.update(cx, |surface, _| {
            if document.bold.is_none() {
                surface.cancel_bold_press();
            }
            if surface.reveal && surface.focus.is_focused(window) {
                let head = surface.head();
                if let Some(caret) = rectangles(lines, head..head).first() {
                    let viewport = surface.scroll.bounds();
                    if viewport.size.height > px(0.) {
                        let delta = if caret.top() < viewport.top() {
                            viewport.top() - caret.top()
                        } else if caret.bottom() > viewport.bottom() {
                            viewport.bottom() - caret.bottom()
                        } else {
                            px(0.)
                        };
                        if delta != px(0.) {
                            let offset = surface.scroll.offset();
                            surface.scroll.set_offset(point(offset.x, offset.y + delta));
                            window.request_animation_frame();
                        }
                    }
                }
                surface.reveal = false;
            }
            surface.scroll_drag(window);
            surface.layout = std::mem::take(lines);
        });
    }
}
