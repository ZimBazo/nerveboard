use gpui::{prelude::*, *};
use gpui_kit::TestSupportExt;
use gpui_kit::component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
};
use nerveboard_whiteboard::{
    ISSUE_HEIGHT, ISSUE_WIDTH, MAX_STROKE_POINTS, Point as WorldPoint, Shape, ShapeKind,
};
use uuid::Uuid;

use super::{Board, Edit, SyncState, Tool};
use crate::shell::OpenIssue;
use crate::ui::{Glyph, icon_button, row};

const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 4.;

#[derive(Clone, Copy)]
pub(super) struct Camera {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) pan: Point<Pixels>,
    pub(super) zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            bounds: Bounds::default(),
            pan: Point::default(),
            zoom: 1.,
        }
    }
}

impl Camera {
    pub(super) fn screen(self, p: WorldPoint) -> Point<Pixels> {
        self.bounds.origin + self.pan + point(px(p.x), px(p.y)) * self.zoom
    }

    pub(super) fn world(self, p: Point<Pixels>) -> WorldPoint {
        let local = (p - self.bounds.origin - self.pan) / self.zoom;
        WorldPoint {
            x: local.x.into(),
            y: local.y.into(),
        }
    }

    fn zoom_at(&mut self, anchor: Point<Pixels>, factor: f32) {
        let zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.pan += (anchor - self.bounds.origin - self.pan) * (1. - zoom / self.zoom);
        self.zoom = zoom;
    }
}

impl EventEmitter<OpenIssue> for Board {}

pub(super) enum Gesture {
    Card { start: Point<Pixels>, issue: Uuid },
    Pan(Point<Pixels>),
    Draw(Shape),
    Erase(Uuid),
}

pub(super) fn card_origin(p: WorldPoint) -> WorldPoint {
    WorldPoint {
        x: p.x - ISSUE_WIDTH / 2.,
        y: p.y - ISSUE_HEIGHT / 2.,
    }
}

impl Board {
    fn top_shape(&self, position: Point<Pixels>) -> Option<&Shape> {
        let p = self.camera.world(position);
        self.visible_shapes()
            .rev()
            .find(|shape| shape.hit_test(p, 5. / self.camera.zoom))
    }

    pub(super) fn hit(&self, position: Point<Pixels>) -> Option<Uuid> {
        self.top_shape(position).map(|shape| shape.id)
    }

    fn card_at(&self, position: Point<Pixels>) -> Option<Uuid> {
        match self.top_shape(position)?.kind {
            ShapeKind::Issue { issue_id, .. } => Some(issue_id),
            _ => None,
        }
    }

    fn start(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let pos = event.position;
        self.gesture = if matches!(self.tool, Tool::Pan | Tool::Pen)
            && let Some(issue) = self.card_at(pos)
        {
            Some(Gesture::Card { start: pos, issue })
        } else {
            self.begin_tool(pos)
        };
        cx.notify();
    }

    fn begin_tool(&self, pos: Point<Pixels>) -> Option<Gesture> {
        let p = self.camera.world(pos);
        if self.tool == Tool::Pan || !self.can_edit() {
            Some(Gesture::Pan(pos - self.camera.pan))
        } else if self.tool == Tool::Eraser {
            self.hit(pos).map(Gesture::Erase)
        } else {
            let kind = match self.tool {
                Tool::Pen => ShapeKind::Stroke { points: vec![p] },
                Tool::Rectangle => ShapeKind::Rectangle { from: p, to: p },
                Tool::Ellipse => ShapeKind::Ellipse { from: p, to: p },
                Tool::Issue(issue_id) => ShapeKind::Issue {
                    at: card_origin(p),
                    issue_id,
                },
                Tool::Pan | Tool::Eraser => unreachable!(),
            };
            Some(Gesture::Draw(Shape {
                id: Uuid::now_v7(),
                color: self.color,
                width: 2.5,
                kind,
            }))
        }
    }

    fn drag(&mut self, pos: Point<Pixels>) {
        if let Some(Gesture::Card { start, .. }) = self.gesture {
            let delta = pos - start;
            if f32::from(delta.x).hypot(delta.y.into()) < 4. {
                return;
            }
            // Once a drag starts, returning to the card must not open it.
            self.gesture = self.begin_tool(start);
        }
        let p = self.camera.world(pos);
        match &mut self.gesture {
            Some(Gesture::Pan(grab)) => self.camera.pan = pos - *grab,
            Some(Gesture::Draw(shape)) => match &mut shape.kind {
                ShapeKind::Stroke { points } => {
                    let last = points[points.len() - 1];
                    if (last.x - p.x).hypot(last.y - p.y) * self.camera.zoom >= 1. {
                        // Keep the whole gesture within the model's point budget.
                        if points.len() == MAX_STROKE_POINTS {
                            *points = points.iter().step_by(2).copied().collect();
                        }
                        points.push(p);
                    }
                }
                ShapeKind::Rectangle { to, .. } | ShapeKind::Ellipse { to, .. } => *to = p,
                ShapeKind::Issue { at, .. } => *at = card_origin(p),
            },
            _ => {}
        }
    }

    fn finish(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.gesture.is_none() {
            return;
        }
        let bounds = self.camera.bounds;
        let pos = event.position;
        let inside = bounds.contains(&pos);
        self.drag(pos.clamp(&bounds.origin, &bounds.bottom_right()));
        match self.gesture.take() {
            Some(Gesture::Card { issue, .. }) if inside && self.card_at(pos) == Some(issue) => {
                cx.emit(OpenIssue(issue));
            }
            Some(Gesture::Draw(shape)) if shape.validate().is_ok() => {
                if matches!(shape.kind, ShapeKind::Issue { .. }) {
                    if !inside {
                        cx.notify();
                        return;
                    }
                    self.tool = Tool::Pan;
                }
                self.enqueue(Edit::Add(shape), cx);
            }
            Some(Gesture::Erase(id)) if inside && self.hit(pos) == Some(id) => {
                self.enqueue(Edit::Delete(id), cx);
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn zoom_controls(&self, cx: &Context<Self>) -> Div {
        let zoom_button = |id, icon, label, factor, disabled| {
            icon_button(id, icon, label)
                .disabled(disabled)
                .on_click(cx.listener(move |board, _, _, cx| {
                    board.camera.zoom_at(board.camera.bounds.center(), factor);
                    cx.notify();
                }))
        };
        let zoom = self.camera.zoom;
        row()
            .flex_none()
            .child(zoom_button(
                "board-minus",
                Glyph::Minus,
                "Уменьшить",
                0.8,
                zoom <= MIN_ZOOM,
            ))
            .child(
                Button::new("board-reset")
                    .ghost()
                    .small()
                    .w(px(58.))
                    .tooltip("Сбросить масштаб и положение")
                    .label(format!("{:.0}%", zoom * 100.))
                    .on_click(cx.listener(|board, _, _, cx| {
                        board.camera.zoom = 1.;
                        board.camera.pan = Point::default();
                        cx.notify();
                    })),
            )
            .child(zoom_button(
                "board-plus",
                Glyph::Plus,
                "Увеличить",
                1.25,
                zoom >= MAX_ZOOM,
            ))
    }

    pub(super) fn surface(&self, cx: &Context<Self>) -> impl IntoElement {
        let cursor = if matches!(self.gesture, Some(Gesture::Pan(_))) {
            CursorStyle::ClosedHand
        } else if self.tool == Tool::Pan || !self.can_edit() {
            CursorStyle::OpenHand
        } else {
            CursorStyle::Crosshair
        };
        let empty = self.visible_shapes().next().is_none()
            && self.gesture.is_none()
            && !matches!(self.tool, Tool::Issue(_));
        let message = match self.state {
            SyncState::Loading if empty => Some("Загружаем доску…"),
            SyncState::LoadFailed(_) if empty => Some("Не удалось загрузить доску"),
            SyncState::Ready if empty && self.can_edit() => {
                Some("Выберите инструмент или добавьте карточку задачи")
            }
            SyncState::Ready if empty => Some("На доске пока нет объектов"),
            _ => None,
        };
        div()
            .id("board-surface")
            .test_support()
            .aria_label("Холст доски")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .cursor(cursor)
            .track_focus(&self.focus)
            .tab_stop(true)
            .focus_visible(|canvas| canvas.border_1().border_color(cx.theme().ring))
            .on_key_down(cx.listener(|board, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    if board.gesture.take().is_none() {
                        board.tool = Tool::Pan;
                    }
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::start))
            .on_mouse_move(cx.listener(|board, event: &MouseMoveEvent, _, cx| {
                if board.gesture.is_some() {
                    if event.dragging() {
                        board.drag(event.position);
                    } else {
                        board.gesture = None;
                    }
                    cx.notify();
                } else if matches!(board.tool, Tool::Eraser | Tool::Issue(_)) {
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|board, _, _, cx| {
                if matches!(board.tool, Tool::Eraser | Tool::Issue(_)) {
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::finish))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish))
            .on_scroll(cx.listener(|board, event: &ScrollEvent, _, cx| {
                if board.gesture.is_none() {
                    let delta = event.delta.pixel_delta(px(32.));
                    if event.control || event.platform || !event.delta.precise() {
                        board
                            .camera
                            .zoom_at(event.position, (f32::from(delta.y) / 240.).exp());
                    } else {
                        board.camera.pan += delta;
                    }
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .on_pinch(cx.listener(|board, event: &PinchEvent, _, cx| {
                if board.gesture.is_none() {
                    board.camera.zoom_at(event.position, 1. + event.delta);
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .child(self.drawing(cx))
            .when_some(message, |area, message| {
                area.child(
                    row().absolute().inset_0().justify_center().child(
                        div()
                            .rounded_md()
                            .bg(cx.theme().background)
                            .px_3()
                            .py_2()
                            .text_color(cx.theme().muted_foreground)
                            .child(message),
                    ),
                )
            })
    }
}
