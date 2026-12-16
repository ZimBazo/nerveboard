mod paint;
mod surface;
#[cfg(all(test, feature = "native-tests"))]
mod tests;

use std::collections::{HashSet, VecDeque};

use gpui::{prelude::*, *};
use gpui_kit::component::{
    ActiveTheme, Disableable, Sizable,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};
use nerveboard_client::Client;
use nerveboard_core::{ApiError, Issue, Space};
use nerveboard_whiteboard::Shape;
use tokio::runtime::Handle;
use uuid::Uuid;

use crate::ui::{Glyph, column, icon, icon_button, row};
use surface::{Camera, Gesture};

const COLORS: [(u32, &str); 6] = [
    (0x303548, "Графит"),
    (0x5145cd, "Фиолетовый"),
    (0x277ad6, "Синий"),
    (0x0b906d, "Зелёный"),
    (0xe38b23, "Оранжевый"),
    (0xdc455e, "Красный"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Pan,
    Pen,
    Rectangle,
    Ellipse,
    Eraser,
    Issue(Uuid),
}

#[derive(Clone)]
enum Edit {
    Add(Shape),
    Delete(Uuid),
}

enum SyncState {
    Loading,
    Ready,
    LoadFailed(String),
    SaveFailed(String),
}

fn describe_error(error: &anyhow::Error) -> String {
    match error
        .downcast_ref::<ApiError>()
        .map(|api| api.code.as_str())
    {
        Some("board_full") => "Доска заполнена. Удалите ненужные объекты.".into(),
        Some("shape_conflict") => "Объект уже изменён. Обновите доску.".into(),
        Some("not_found") => "Доска или задача больше недоступна.".into(),
        _ => crate::describe_error(error),
    }
}

pub(crate) struct Board {
    client: Client,
    space: Space,
    runtime: Handle,
    state: SyncState,
    shapes: Vec<Shape>,
    issues: Vec<Issue>,
    pending: VecDeque<Edit>,
    tool: Tool,
    color: u32,
    camera: Camera,
    gesture: Option<Gesture>,
    focus: FocusHandle,
}

impl Board {
    pub(crate) fn new(
        client: Client,
        space: Space,
        runtime: Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tool = if space.role.can_write() {
            Tool::Pen
        } else {
            Tool::Pan
        };
        let mut board = Self {
            client,
            space,
            runtime,
            state: SyncState::Ready,
            shapes: vec![],
            issues: vec![],
            pending: VecDeque::new(),
            tool,
            color: COLORS[1].0,
            camera: Camera::default(),
            gesture: None,
            focus: cx.focus_handle(),
        };
        cx.observe_window_activation(window, |board, window, cx| {
            if !window.is_window_active() && board.gesture.take().is_some() {
                cx.notify();
            }
        })
        .detach();
        board.refresh(cx);
        board
    }

    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, SyncState::Loading) || !self.pending.is_empty() {
            return;
        }
        self.state = SyncState::Loading;
        self.gesture = None;
        let client = self.client.clone();
        let space = self.space.id;
        let task = self
            .runtime
            .spawn(async move { tokio::try_join!(client.board(space), client.all_issues(space)) });
        cx.spawn(async move |board, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|v| v);
            let _ = board.update(cx, |board, cx| {
                match result {
                    Ok((shapes, issues)) => {
                        board.shapes = shapes;
                        board.issues = issues;
                        if let Tool::Issue(id) = board.tool
                            && !board
                                .issues
                                .iter()
                                .any(|issue| issue.id == id && !issue.archived)
                        {
                            board.tool = Tool::Pan;
                        }
                        board.state = SyncState::Ready;
                    }
                    Err(error) => board.state = SyncState::LoadFailed(describe_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn can_edit(&self) -> bool {
        self.space.role.can_write() && matches!(self.state, SyncState::Ready)
    }

    // Apply unacknowledged edits on top of the last server snapshot, in paint order.
    fn visible_shapes(&self) -> impl DoubleEndedIterator<Item = &Shape> {
        let mut hidden = HashSet::new();
        for edit in &self.pending {
            if let Edit::Delete(id) = edit {
                hidden.insert(*id);
            }
        }
        let added = self.pending.iter().filter_map(|edit| match edit {
            Edit::Add(shape) => Some(shape),
            Edit::Delete(_) => None,
        });
        self.shapes
            .iter()
            .chain(added)
            .filter(move |shape| !hidden.contains(&shape.id))
    }

    fn enqueue(&mut self, edit: Edit, cx: &mut Context<Self>) {
        // A new stroke may already be in progress when an earlier request fails.
        if !self.space.role.can_write() {
            return;
        }
        self.pending.push_back(edit);
        if self.pending.len() == 1 {
            self.save_next(cx);
        }
    }

    fn save_next(&mut self, cx: &mut Context<Self>) {
        self.state = SyncState::Ready;
        cx.notify();
        let Some(edit) = self.pending.front().cloned() else {
            return;
        };
        let client = self.client.clone();
        let space = self.space.id;
        let task = self.runtime.spawn(async move {
            match edit {
                Edit::Add(shape) => client.add_shape(space, &shape).await.map(Edit::Add),
                Edit::Delete(id) => client
                    .delete_shape(space, id)
                    .await
                    .map(|()| Edit::Delete(id)),
            }
        });
        // Keep draining the queue if the user switches to a different section.
        let board = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|v| v);
            board.update(cx, |board, cx| {
                match result {
                    Ok(Edit::Add(shape)) => board.shapes.push(shape),
                    Ok(Edit::Delete(id)) => board.shapes.retain(|shape| shape.id != id),
                    Err(error) => {
                        board.state = SyncState::SaveFailed(describe_error(&error));
                        cx.notify();
                        return;
                    }
                }
                board.pending.pop_front();
                board.save_next(cx);
            });
        })
        .detach();
    }

    fn resume(&mut self, discard: bool, cx: &mut Context<Self>) {
        if matches!(self.state, SyncState::SaveFailed(_)) {
            if discard {
                self.pending.pop_front();
            }
            self.save_next(cx);
        }
    }

    fn select(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.gesture = None;
        self.tool = tool;
        cx.notify();
    }

    fn issue_picker(&self, cx: &Context<Self>) -> impl IntoElement {
        let board = cx.weak_entity();
        let selected = matches!(self.tool, Tool::Issue(_));
        Button::new("board-issue")
            .small()
            .ghost()
            .when(selected, |button| button.primary())
            .icon(Glyph::ListTodo)
            .label("Добавить карточку")
            .tooltip("Выберите существующую задачу и нажмите на доску")
            .dropdown_caret(true)
            .disabled(!self.can_edit())
            .dropdown_menu(move |mut menu, _, cx| {
                let Some(board) = board.upgrade() else {
                    return menu;
                };
                let data = board.read(cx);
                if data.issues.iter().all(|issue| issue.archived) {
                    return menu.label("В этом пространстве пока нет задач");
                }
                menu = menu.max_w(px(360.)).max_h(px(320.)).scrollable(true);
                for issue in data.issues.iter().filter(|issue| !issue.archived) {
                    let id = issue.id;
                    let board = board.downgrade();
                    menu = menu.item(
                        PopupMenuItem::new(format!("{}  {}", issue.key, issue.title))
                            .checked(data.tool == Tool::Issue(id))
                            .on_click(move |_, _, cx| {
                                let _ =
                                    board.update(cx, |board, cx| board.select(Tool::Issue(id), cx));
                            }),
                    );
                }
                menu
            })
    }

    fn toolbar(&self, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let mut bar = row()
            .flex_none()
            .flex_wrap()
            .px_3()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(theme.border);
        if self.space.role.can_write() {
            let mut tools = row().gap_1();
            for (tool, id, glyph, label) in [
                (Tool::Pan, "pan", Glyph::Hand, "Переместить холст"),
                (Tool::Pen, "pen", Glyph::Pencil, "Карандаш"),
                (
                    Tool::Rectangle,
                    "rectangle",
                    Glyph::RectangleHorizontal,
                    "Прямоугольник",
                ),
                (Tool::Ellipse, "ellipse", Glyph::Circle, "Эллипс"),
                (Tool::Eraser, "eraser", Glyph::Eraser, "Удалить объект"),
            ] {
                tools = tools.child(
                    icon_button(id, glyph, label)
                        .accessibility_label(label)
                        .when(self.tool == tool, |button| button.primary())
                        .disabled(tool != Tool::Pan && !self.can_edit())
                        .on_click(cx.listener(move |board, _, _, cx| board.select(tool, cx))),
                );
            }
            let palette =
                row().children(COLORS.into_iter().enumerate().map(|(i, (color, name))| {
                    Button::new(("board-color", i))
                        .ghost()
                        .small()
                        .compact()
                        .accessibility_label(name)
                        .tooltip(name)
                        .child(
                            row()
                                .justify_center()
                                .size(px(17.))
                                .rounded_full()
                                .bg(rgb(color))
                                .when(self.color == color, |dot| {
                                    dot.child(icon(Glyph::Check, 13.).text_color(white()))
                                }),
                        )
                        .disabled(!self.can_edit())
                        .on_click(cx.listener(move |board, _, _, cx| {
                            board.color = color;
                            if matches!(board.tool, Tool::Eraser | Tool::Pan) {
                                board.tool = Tool::Pen;
                            }
                            cx.notify();
                        }))
                }));
            let divider = || div().w_px().h(px(18.)).bg(theme.border);
            bar = bar
                .child(tools)
                .child(divider())
                .child(palette)
                .child(divider())
                .child(self.issue_picker(cx));
        } else {
            bar = bar.child(icon(Glyph::Eye, 16.)).child("Только просмотр");
        }
        bar.child(div().flex_1()).child(
            Button::new("board-refresh")
                .small()
                .ghost()
                .icon(Glyph::RefreshCw)
                .label("Обновить")
                .tooltip("Загрузить доску и задачи с сервера")
                .loading(matches!(self.state, SyncState::Loading))
                .disabled(!self.pending.is_empty())
                .on_click(cx.listener(|board, _, _, cx| board.refresh(cx))),
        )
    }

    fn status(&self, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let bar = row()
            .gap_2()
            .flex_none()
            .px_3()
            .py_1()
            .border_t_1()
            .border_color(theme.border)
            .text_size(px(12.))
            .text_color(theme.muted_foreground);
        if let SyncState::LoadFailed(message) | SyncState::SaveFailed(message) = &self.state {
            let saving = matches!(self.state, SyncState::SaveFailed(_));
            let reason = if saving {
                "Изменения не сохранены"
            } else {
                "Доска не загружена"
            };
            return bar
                .text_color(theme.danger)
                .child(icon(Glyph::CircleAlert, 16.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(format!("{reason}. {message}")),
                )
                .when(saving, |bar| {
                    bar.child(
                        Button::new("board-retry")
                            .small()
                            .primary()
                            .label("Повторить")
                            .on_click(cx.listener(|board, _, _, cx| board.resume(false, cx))),
                    )
                    .child(
                        Button::new("board-discard")
                            .small()
                            .ghost()
                            .label("Отменить правку")
                            .on_click(cx.listener(|board, _, _, cx| board.resume(true, cx))),
                    )
                });
        }
        let hint = match self.tool {
            _ if matches!(self.state, SyncState::Loading) => "Загружаем доску и задачи…".into(),
            _ if !self.pending.is_empty() => {
                format!("Сохраняем изменения ({})…", self.pending.len())
            }
            Tool::Pan => "Перетащите холст или нажмите на карточку задачи".into(),
            Tool::Pen => "Карандаш · Потяните мышью для рисования или нажмите на карточку".into(),
            Tool::Rectangle => "Прямоугольник · Потяните от угла к углу".into(),
            Tool::Ellipse => "Эллипс · Потяните от угла к углу".into(),
            Tool::Eraser => "Нажмите на линию или карточку, чтобы удалить её с доски".into(),
            Tool::Issue(id) => {
                let key = self
                    .issues
                    .iter()
                    .find(|i| i.id == id)
                    .map_or("", |i| i.key.as_str());
                format!("{key} · Нажмите на доску, чтобы разместить карточку")
            }
        };
        bar.child(div().flex_1().min_w_0().truncate().child(hint))
            .child(self.zoom_controls(cx))
    }
}

impl Render for Board {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        column()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(px(13.))
            .child(self.toolbar(cx))
            .child(self.surface(cx))
            .child(self.status(cx))
    }
}
