use gpui::{prelude::*, *};
use gpui_kit::component::ActiveTheme;
use nerveboard_core::IssueStatus;
use nerveboard_whiteboard::{ISSUE_HEIGHT, ISSUE_WIDTH, Shape, ShapeKind};
use uuid::Uuid;

use super::{Board, Camera, Gesture, Tool, surface::card_origin};
use crate::ui::{column, row};

enum Layer {
    Line(Path, Hsla),
    Dot(Bounds<Pixels>, Hsla),
    Card(AnyElement),
}

impl Board {
    pub(super) fn drawing(&self, cx: &Context<Self>) -> impl IntoElement {
        canvas(
            cx.processor(|board, bounds, window, cx| {
                board.camera.bounds = bounds;
                let mouse = window.mouse_position();
                let hover = board.can_edit() && bounds.contains(&mouse);
                let target = (hover && board.tool == Tool::Eraser)
                    .then(|| board.hit(mouse))
                    .flatten();
                let mut preview = None;
                if hover && let Tool::Issue(issue_id) = board.tool {
                    preview = Some(Shape {
                        id: Uuid::nil(),
                        kind: ShapeKind::Issue {
                            at: card_origin(board.camera.world(mouse)),
                            issue_id,
                        },
                        color: board.color,
                        width: 2.5,
                    });
                }
                let draft = match &board.gesture {
                    Some(Gesture::Draw(shape)) => Some(shape),
                    None => preview.as_ref(),
                    _ => None,
                };
                let layers: Vec<Layer> = board
                    .visible_shapes()
                    .chain(draft)
                    .filter_map(|shape| {
                        let color = if Some(shape.id) == target {
                            cx.theme().danger
                        } else {
                            rgb(shape.color).into()
                        };
                        match shape.kind {
                            ShapeKind::Issue { at, issue_id } => {
                                let zoom = board.camera.zoom;
                                let bounds = Bounds::new(
                                    board.camera.screen(at),
                                    size(px(ISSUE_WIDTH * zoom), px(ISSUE_HEIGHT * zoom)),
                                );
                                if !board.camera.bounds.intersects(&bounds) {
                                    return None;
                                }
                                let mut card = board
                                    .card(issue_id, color, cx)
                                    .w(bounds.size.width)
                                    .h(bounds.size.height)
                                    .when(shape.id.is_nil(), |card| card.opacity(0.75))
                                    .into_any_element();
                                card.prepaint_as_root(
                                    bounds.origin,
                                    bounds.size.into(),
                                    window,
                                    cx,
                                );
                                Some(Layer::Card(card))
                            }
                            _ => board.camera.line(shape, color, target == Some(shape.id)),
                        }
                    })
                    .collect();
                (board.camera, layers)
            }),
            |_, (camera, layers), window, cx| {
                camera.paint_grid(window, cx);
                for layer in layers {
                    match layer {
                        Layer::Line(path, color) => window.paint_path(path, color),
                        Layer::Dot(bounds, color) => window
                            .paint_quad(fill(bounds, color).corner_radii(bounds.size.width / 2.)),
                        Layer::Card(mut card) => card.paint(window, cx),
                    }
                }
            },
        )
        .size_full()
    }

    fn card(&self, issue_id: Uuid, color: Hsla, cx: &App) -> Div {
        let theme = cx.theme();
        let unit = |n: f32| px(n * self.camera.zoom);
        let card = column()
            .rounded(unit(6.))
            .border_1()
            .border_color(color)
            .bg(theme.background)
            .overflow_hidden()
            .px(unit(11.))
            .py(unit(8.))
            .gap(unit(4.));
        let Some(issue) = self.issues.iter().find(|i| i.id == issue_id) else {
            return card
                .justify_center()
                .text_size(unit(13.))
                .text_color(theme.muted_foreground)
                .child("Задача недоступна");
        };
        let (status, dot) = match issue.status {
            IssueStatus::Backlog => ("Бэклог", theme.muted_foreground),
            IssueStatus::Todo => ("К выполнению", theme.info),
            IssueStatus::InProgress => ("В работе", theme.warning),
            IssueStatus::Done => ("Готово", theme.success),
        };
        let status = if issue.archived {
            "В архиве"
        } else {
            status
        };
        let dot = if issue.archived {
            theme.muted_foreground
        } else {
            dot
        };
        card.child(
            row()
                .flex_none()
                .gap(unit(5.))
                .text_size(unit(11.))
                .line_height(unit(16.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.muted_foreground)
                        .child(issue.key.clone()),
                )
                .child(div().size(unit(6.)).rounded_full().bg(dot))
                .child(div().text_color(theme.muted_foreground).child(status)),
        )
        .child(
            div()
                .text_size(unit(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(unit(17.))
                .line_clamp(2)
                .text_color(theme.foreground)
                .child(issue.title.clone()),
        )
    }
}

impl Camera {
    fn paint_grid(self, window: &mut Window, cx: &App) {
        let spacing = 32. * self.zoom;
        let step = if spacing < 12. {
            spacing * 4.
        } else if spacing < 20. {
            spacing * 2.
        } else {
            spacing
        };
        let start = self.bounds.origin + self.pan.map(|x| px(x.as_f32().rem_euclid(step)));
        let color = cx.theme().muted_foreground.opacity(0.22);
        let mut y = start.y;
        while y < self.bounds.bottom() {
            let mut x = start.x;
            while x < self.bounds.right() {
                let dot = Bounds::new(point(x, y), size(px(1.6), px(1.6)));
                window.paint_quad(fill(dot, color).corner_radii(px(0.8)));
                x += px(step);
            }
            y += px(step);
        }
    }

    fn line(self, shape: &Shape, color: Hsla, highlight: bool) -> Option<Layer> {
        let width = px(shape.width * self.zoom + if highlight { 2. } else { 0. });
        let mut path = PathBuilder::stroke(width);
        match &shape.kind {
            ShapeKind::Stroke { points } => {
                let first = self.screen(*points.first()?);
                if points.len() == 1 {
                    let bounds = Bounds::new(first, Size::default()).dilate(width / 2.);
                    return Some(Layer::Dot(bounds, color));
                }
                if let PathStyle::Stroke(style) = &mut path.style {
                    style.line_cap = LineCap::Round;
                    style.line_join = LineJoin::Round;
                }
                path.move_to(first);
                for &p in &points[1..] {
                    path.line_to(self.screen(p));
                }
            }
            ShapeKind::Rectangle { from, to } | ShapeKind::Ellipse { from, to } => {
                let (a, b) = (self.screen(*from), self.screen(*to));
                let rect = Bounds::from_corners(a.min(&b), a.max(&b));
                if !self.bounds.intersects(&rect.dilate(width)) || a.x == b.x || a.y == b.y {
                    return None;
                }
                if matches!(shape.kind, ShapeKind::Rectangle { .. }) {
                    path.move_to(a);
                    path.line_to(point(a.x, b.y));
                    path.line_to(b);
                    path.line_to(point(b.x, a.y));
                } else {
                    let left = point(rect.left(), rect.center().y);
                    let right = point(rect.right(), rect.center().y);
                    let radii = rect.center() - rect.origin;
                    path.move_to(left);
                    path.arc_to(radii, px(0.), false, true, right);
                    path.arc_to(radii, px(0.), false, true, left);
                }
                path.close();
            }
            ShapeKind::Issue { .. } => return None,
        }
        path.build().ok().map(|path| Layer::Line(path, color))
    }
}
