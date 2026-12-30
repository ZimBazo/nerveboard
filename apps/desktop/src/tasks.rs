mod assignee;
mod board;
mod editor;
mod roadmap;
#[cfg(all(test, feature = "native-tests"))]
mod tests;

use chrono::{Datelike, Local, NaiveDate};
use gpui::{App, Div, FontWeight, Hsla, ScrollHandle, Task, Window, div, prelude::*, px};
use gpui_kit::TestSupportExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    scroll::ScrollableElement,
    spinner::Spinner,
    v_flex,
};
use nerveboard_client::Client;
use nerveboard_core::{
    ApiError, CreateIssue, Issue, IssueAssignee, IssueAssignment, IssueStatus, Space, UpdateIssue,
};
use tokio::runtime::Handle;
use uuid::Uuid;

use crate::ui;
pub(crate) use assignee::issue_label;
use editor::Editor;

const STATUSES: [IssueStatus; 4] = [
    IssueStatus::Backlog,
    IssueStatus::Todo,
    IssueStatus::InProgress,
    IssueStatus::Done,
];

#[derive(Clone, Copy, PartialEq)]
enum View {
    Board,
    Roadmap,
    Archive,
}

pub(crate) struct Tasks {
    client: Client,
    workspace_id: Uuid,
    space_id: Uuid,
    can_write: bool,
    runtime: Handle,
    view: View,
    board_scroll: ScrollHandle,
    issues: Vec<Issue>,
    editor: Option<Editor>,
    // A standalone creation panel owns one idempotency key until it closes.
    creation_request: Option<Uuid>,
    state: State,
    error: Option<String>,
}

pub(crate) enum CreationEvent {
    Saved(Issue),
    AccessDenied,
    Closed,
}

impl gpui::EventEmitter<CreationEvent> for Tasks {}

enum State {
    Unloaded,
    Loading {
        _task: Task<()>,
        linked_issue: Option<Uuid>,
    },
    Ready,
    Saving,
}

enum Request {
    Create(Option<Uuid>, CreateIssue),
    Update(Uuid, UpdateIssue),
    Archive(Uuid, i64),
}

enum Response {
    Saved(Issue),
    Conflict(Issue),
}

fn access_denied(error: &anyhow::Error) -> bool {
    error.downcast_ref::<ApiError>().is_some_and(|error| {
        matches!(
            error.code.as_str(),
            "forbidden" | "not_found" | "unauthorized"
        )
    })
}

impl Request {
    async fn execute(self, client: Client, space_id: Uuid) -> anyhow::Result<Response> {
        match self {
            Self::Create(Some(id), data) => client
                .create_issue_once(space_id, id, &data)
                .await
                .map(Response::Saved),
            Self::Create(None, data) => client
                .create_issue(space_id, &data)
                .await
                .map(Response::Saved),
            Self::Update(id, data) => match client.update_issue(id, &data).await {
                Ok(issue) => Ok(Response::Saved(issue)),
                Err(error)
                    if error
                        .downcast_ref::<ApiError>()
                        .is_some_and(|e| e.code == "version_conflict") =>
                {
                    let current = client.issue(id).await?;
                    if !current.archived
                        && current.title == data.title
                        && current.status == data.status
                        && current.start_date == data.start_date
                        && current.due_date == data.due_date
                        && (data.assignee_id.is_keep()
                            || data.assignee_id == IssueAssignment::Set(current.assignee_id()))
                    {
                        Ok(Response::Saved(current))
                    } else {
                        Ok(Response::Conflict(current))
                    }
                }
                Err(error) => Err(error),
            },
            Self::Archive(id, version) => match client.archive_issue(id, version).await {
                Ok(issue) => Ok(Response::Saved(issue)),
                Err(error)
                    if error
                        .downcast_ref::<ApiError>()
                        .is_some_and(|error| error.code == "version_conflict") =>
                {
                    client.issue(id).await.map(Response::Conflict)
                }
                Err(error) => Err(error),
            },
        }
    }
}

impl Tasks {
    pub(crate) fn new(client: Client, space: &Space, runtime: Handle) -> Self {
        Self {
            client,
            workspace_id: space.workspace_id,
            space_id: space.id,
            can_write: space.role.can_write(),
            runtime,
            view: View::Board,
            board_scroll: ScrollHandle::default(),
            issues: Vec::new(),
            editor: None,
            creation_request: None,
            state: State::Unloaded,
            error: None,
        }
    }

    fn busy(&self) -> bool {
        matches!(self.state, State::Loading { .. } | State::Saving)
    }

    pub(crate) fn show(
        &mut self,
        linked_issue: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        if linked_issue.is_some() {
            if matches!(self.state, State::Saving) {
                return Err("Дождитесь сохранения задачи и снова откройте задачу.");
            }
            if self.can_write
                && self
                    .editor
                    .as_ref()
                    .is_some_and(|editor| editor.has_draft(cx))
            {
                return Err(
                    "Сохраните или отмените правки в разделе «Задачи» и снова откройте задачу.",
                );
            }
            self.editor = None;
            self.issues.clear();
        }
        self.focus_editor(window, cx);
        if linked_issue.is_some() || (!self.busy() && self.editor.is_none()) {
            self.load(linked_issue, window, cx);
        }
        Ok(())
    }

    pub(crate) fn cancel_link(&mut self, _: &mut Context<Self>) {
        // The list can still refresh in the background, but the card must not take focus.
        if let State::Loading { linked_issue, .. } = &mut self.state {
            *linked_issue = None;
        }
    }

    fn load(&mut self, linked_issue: Option<Uuid>, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.state, State::Saving) || self.editor.is_some() {
            return;
        }
        self.error = None;
        let client = self.client.clone();
        let space_id = self.space_id;
        let workspace_id = self.workspace_id;
        let job = self.runtime.spawn(async move {
            // A role change may have happened while a note or board was open.
            let (issues, spaces) =
                tokio::try_join!(client.all_issues(space_id), client.spaces(workspace_id))?;
            let space = spaces
                .iter()
                .find(|space| space.id == space_id)
                .ok_or_else(|| ApiError {
                    code: "forbidden".into(),
                    message: "Нет доступа к команде.".into(),
                })?;
            Ok((issues, space.role.can_write()))
        });
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = view.update_in(cx, |this, window, cx| {
                let issues = result.map(|(issues, can_write)| {
                    this.can_write = can_write;
                    issues
                });
                this.loaded(issues, window, cx);
            });
        });
        // Dropping the previous GPUI task cancels delivery of its older snapshot.
        self.state = State::Loading {
            _task: task,
            linked_issue,
        };
        cx.notify();
    }

    fn loaded(
        &mut self,
        result: anyhow::Result<Vec<Issue>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let State::Loading { linked_issue, .. } = self.state else {
            return;
        };
        self.state = State::Ready;
        match result {
            Ok(mut issues) => {
                issues.retain(|issue| issue.space_id == self.space_id);
                self.issues = issues;
                if let Some(id) = linked_issue {
                    self.open_issue(id, window, cx);
                }
            }
            Err(error) => {
                if access_denied(&error) {
                    self.can_write = false;
                    self.issues.clear();
                }
                self.fail("загрузить задачи", error);
            }
        }
        cx.notify();
    }

    fn request(&mut self, request: Request, cx: &mut Context<Self>) {
        if self.busy() || !self.can_write {
            return;
        }
        self.state = State::Saving;
        self.error = None;
        let job = self
            .runtime
            .spawn(request.execute(self.client.clone(), self.space_id));
        cx.spawn(async move |view, cx| {
            let result = job
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let _ = view.update(cx, |this, cx| {
                this.state = State::Ready;
                match result {
                    Ok(Response::Saved(issue)) => this.saved(issue, cx),
                    Ok(Response::Conflict(issue)) => {
                        if this.editor.is_none() {
                            this.error = Some(format!(
                                "{} уже изменена. Загружена версия {}. Повторите перенос.",
                                issue.key, issue.version
                            ));
                        }
                        this.upsert(issue);
                    }
                    Err(error) => {
                        this.check_creation_access(&error, cx);
                        this.fail("сохранить задачу", error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn check_creation_access(&mut self, error: &anyhow::Error, cx: &mut Context<Self>) {
        if self.creation_request.is_some() && access_denied(error) {
            if let Some(editor) = &mut self.editor {
                editor.assignee_picker = assignee::AssigneePicker::Closed;
            }
            cx.emit(CreationEvent::AccessDenied);
        }
    }

    fn fail(&mut self, action: &str, error: anyhow::Error) {
        let reason = match error.downcast_ref::<ApiError>().map(|e| e.code.as_str()) {
            Some("forbidden") => "Недостаточно прав.",
            Some("unauthorized") => "Войдите в аккаунт заново.",
            Some("not_found") => "Задача или пространство недоступны.",
            Some("invalid_assignee") => "Выберите ответственного из участников этой команды.",
            Some(_) => "Сервер отклонил запрос.",
            None => "Проверьте подключение к серверу.",
        };
        self.error = Some(format!("Не удалось {action}. {reason}"));
    }

    fn upsert(&mut self, issue: Issue) {
        if let Some(row) = self.issues.iter_mut().find(|row| row.id == issue.id) {
            *row = issue;
        } else {
            self.issues.insert(0, issue);
        }
    }

    fn toolbar(&self, cx: &Context<Self>) -> Div {
        let disabled = self.busy() || self.editor.is_some();
        ui::toolbar()
            .justify_between()
            .child(
                h_flex().gap_1().children(
                    [
                        (View::Board, "Канбан"),
                        (View::Roadmap, "Дорожная карта"),
                        (View::Archive, "Архив задач"),
                    ]
                    .into_iter()
                    .map(|(view, name)| {
                        ui::tab(name, name, view == self.view)
                            .disabled(self.editor.is_some())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.view = view;
                                cx.notify();
                            }))
                    }),
                ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        ui::icon_button("tasks-refresh", IconName::RefreshCw, "Обновить задачи")
                            .loading(self.busy() && self.editor.is_none())
                            .disabled(disabled)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.load(None, window, cx)),
                            ),
                    )
                    .when(self.can_write && self.view != View::Archive, |row| {
                        row.child(
                            Button::new("tasks-create")
                                .primary()
                                .icon(IconName::Plus)
                                .label("Новая задача")
                                .disabled(disabled)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.new_issue(IssueStatus::Backlog, window, cx);
                                })),
                        )
                    })
                    .when(!self.can_write, |row| {
                        row.child(
                            h_flex()
                                .gap_1()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(Icon::new(IconName::Eye).small())
                                .child("Только чтение"),
                        )
                    }),
            )
    }
}

impl Render for Tasks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.creation_request.is_some() {
            return div()
                .absolute()
                .inset_0()
                .when_some(self.editor.as_ref(), |area, editor| {
                    area.child(self.editor_panel(editor, cx))
                });
        }
        let today = Local::now().date_naive();
        let waiting = self.issues.is_empty() && (self.busy() || self.error.is_some());
        v_flex()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .text_sm()
            .text_color(cx.theme().foreground)
            .bg(cx.theme().background)
            .child(self.toolbar(cx))
            .when(self.editor.is_none(), |area| {
                area.when_some(self.error.as_ref(), |area, error| {
                    area.child(
                        h_flex()
                            .flex_none()
                            .gap_2()
                            .px_4()
                            .py_2()
                            .bg(cx.theme().danger.opacity(0.08))
                            .child(Icon::new(IconName::CircleAlert).text_color(cx.theme().danger))
                            .child(div().flex_1().min_w_0().child(error.clone()))
                            .child(
                                Button::new("tasks-reload")
                                    .ghost()
                                    .small()
                                    .label("Обновить")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.load(None, window, cx)
                                    })),
                            ),
                    )
                })
            })
            .when(waiting && self.busy() && self.editor.is_none(), |area| {
                area.child(
                    h_flex()
                        .flex_1()
                        .justify_center()
                        .gap_2()
                        .text_color(cx.theme().muted_foreground)
                        .child(Spinner::new())
                        .child("Загрузка задач…"),
                )
            })
            .when(!waiting || self.editor.is_some(), |area| match self.view {
                View::Board => area.child(self.board(today, cx)),
                View::Roadmap => area.child(self.roadmap(today, cx)),
                View::Archive => area.child(self.archive_view(today, cx)),
            })
            .when_some(self.editor.as_ref(), |area, editor| {
                area.child(self.editor_panel(editor, cx))
            })
    }
}

pub(crate) fn status_name(status: &IssueStatus) -> &'static str {
    match status {
        IssueStatus::Backlog => "Бэклог",
        IssueStatus::Todo => "К выполнению",
        IssueStatus::InProgress => "В работе",
        IssueStatus::Done => "Готово",
    }
}

fn status_color(status: &IssueStatus, cx: &App) -> Hsla {
    match status {
        IssueStatus::Backlog => cx.theme().muted_foreground,
        IssueStatus::Todo => cx.theme().info,
        IssueStatus::InProgress => cx.theme().warning,
        IssueStatus::Done => cx.theme().success,
    }
}

pub(crate) fn status_mark(status: &IssueStatus, cx: &App) -> Div {
    let color = status_color(status, cx);
    let mark = h_flex()
        .flex_none()
        .size(px(15.))
        .justify_center()
        .text_color(color);
    match status {
        IssueStatus::Done => mark.child(Icon::new(IconName::CircleCheck).size(px(15.))),
        IssueStatus::Backlog => mark.child(Icon::new(IconName::Inbox).size(px(15.))),
        IssueStatus::Todo | IssueStatus::InProgress => mark.child(
            h_flex()
                .size(px(13.))
                .justify_center()
                .rounded_full()
                .border_2()
                .border_color(color)
                .when(*status == IssueStatus::InProgress, |circle| {
                    circle.child(div().rounded_full().size(px(5.)).bg(color))
                }),
        ),
    }
}

pub(crate) fn date(value: Option<&str>) -> Option<NaiveDate> {
    value?.parse().ok()
}

pub(crate) fn short_date(date: NaiveDate, year: i32) -> String {
    const MONTHS: [&str; 12] = [
        "янв", "фев", "мар", "апр", "мая", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
    ];
    let day = format!("{} {}", date.day(), MONTHS[date.month0() as usize]);
    if date.year() == year {
        day
    } else {
        format!("{day} {}", date.year())
    }
}

fn date_label(issue: &Issue, today: NaiveDate, cx: &App) -> Option<Div> {
    let start = date(issue.start_date.as_deref());
    let due = date(issue.due_date.as_deref());
    let fmt = |d| short_date(d, today.year());
    let label = match (start, due) {
        (Some(a), Some(b)) if a == b => fmt(a),
        (Some(a), Some(b)) => format!("{} – {}", fmt(a), fmt(b)),
        (Some(a), None) => format!("С {}", fmt(a)),
        (None, Some(b)) => format!("До {}", fmt(b)),
        (None, None) => return None,
    };
    let overdue = issue.status != IssueStatus::Done && due.is_some_and(|d| d < today);
    Some(
        h_flex()
            .gap_1()
            .text_xs()
            .text_color(if overdue {
                cx.theme().danger
            } else {
                cx.theme().muted_foreground
            })
            .child(Icon::new(IconName::Calendar).size(px(12.)))
            .child(div().min_w_0().truncate().child(label)),
    )
}
