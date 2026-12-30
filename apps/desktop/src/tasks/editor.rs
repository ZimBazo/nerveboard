use super::*;
use gpui::{Entity, rgba};
use gpui_kit::component::{
    FocusTrapElement,
    calendar::Date,
    date_picker::{DatePicker, DatePickerState},
    input::{Input, InputEvent, InputState},
};
use nerveboard_core::MAX_ISSUE_TITLE_CHARS;

use super::assignee::{AssigneePicker, assignee_line};

pub(super) struct Editor {
    base: Option<Issue>,
    focus: FocusHandle,
    title: Entity<InputState>,
    status: IssueStatus,
    start: Entity<DatePickerState>,
    due: Entity<DatePickerState>,
    pub(super) assignee: Option<IssueAssignee>,
    pub(super) assignee_picker: AssigneePicker,
}

impl Editor {
    pub(super) fn has_draft(&self, cx: &App) -> bool {
        let Some(base) = &self.base else { return true };
        if base.archived {
            return false;
        }
        let title = self.title.read(cx);
        let fields = self.fields(cx);
        title.is_composing()
            || title.value().as_ref() != base.title
            || fields.status != base.status
            || fields.start_date != base.start_date
            || fields.due_date != base.due_date
            || fields.assignee_id != base.assignee_id()
    }

    fn fields(&self, cx: &App) -> CreateIssue {
        let value = |picker: &Entity<DatePickerState>| {
            picker.read(cx).date().start().map(|date| date.to_string())
        };
        CreateIssue {
            title: self.title.read(cx).value().trim().to_owned(),
            status: self.status.to_owned(),
            start_date: value(&self.start),
            due_date: value(&self.due),
            assignee_id: self.assignee.as_ref().map(|assignee| assignee.id),
        }
    }

    fn newer_version<'a>(&self, issues: &'a [Issue]) -> Option<&'a Issue> {
        let base = self.base.as_ref()?;
        issues
            .iter()
            .find(|i| i.id == base.id && i.version != base.version)
    }
}

fn issue_fields(issue: &Issue) -> CreateIssue {
    CreateIssue {
        title: issue.title.clone(),
        status: issue.status.to_owned(),
        start_date: issue.start_date.clone(),
        due_date: issue.due_date.clone(),
        assignee_id: issue.assignee_id(),
    }
}

// Copy only fields changed in this draft onto the server version, then let the
// author review the result before submitting a new, versioned request.
fn rebase(mut draft: CreateIssue, base: &Issue, latest: &Issue) -> CreateIssue {
    if draft.title == base.title {
        draft.title = latest.title.clone();
    }
    if draft.status == base.status {
        draft.status = latest.status.to_owned();
    }
    if draft.start_date == base.start_date {
        draft.start_date = latest.start_date.clone();
    }
    if draft.due_date == base.due_date {
        draft.due_date = latest.due_date.clone();
    }
    if draft.assignee_id == base.assignee_id() {
        draft.assignee_id = latest.assignee_id();
    }
    draft
}

impl Tasks {
    pub(crate) fn creation_panel(
        &mut self,
        due: Option<NaiveDate>,
        assignee: Option<IssueAssignee>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panel = Some(Panel::New(Uuid::now_v7()));
        self.start_issue(IssueStatus::Backlog, due, assignee, window, cx);
    }

    pub(super) fn new_issue(
        &mut self,
        status: IssueStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_issue(status, None, None, window, cx);
    }

    fn start_issue(
        &mut self,
        status: IssueStatus,
        due: Option<NaiveDate>,
        assignee: Option<IssueAssignee>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_write || self.busy() || self.editor.is_some() {
            return;
        }
        let fields = CreateIssue {
            title: String::new(),
            status,
            start_date: None,
            due_date: due.map(|date| date.to_string()),
            assignee_id: assignee.as_ref().map(|person| person.id),
        };
        self.edit(None, fields, assignee, window, cx);
    }

    pub(super) fn open_issue(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() || self.editor.is_some() {
            return;
        }
        let Some(issue) = self.issues.iter().find(|i| i.id == id) else {
            self.error = Some("Задача по ссылке недоступна в этом пространстве.".into());
            cx.notify();
            return;
        };
        if self.panel.is_some() {
            cx.emit(PanelEvent::Changed(issue.clone()));
        }
        self.edit(
            Some(issue.clone()),
            issue_fields(issue),
            issue.assignee.clone(),
            window,
            cx,
        );
    }

    fn edit(
        &mut self,
        base: Option<Issue>,
        fields: CreateIssue,
        assignee: Option<IssueAssignee>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Название задачи")
                .default_value(fields.title)
        });
        if self.can_write {
            cx.subscribe(&title, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.save(cx);
                }
            })
            .detach();
        }
        let mut picker = |value: Option<String>| {
            cx.new(|cx| {
                let mut picker = DatePickerState::new(window, cx).date_format("%d.%m.%Y");
                picker.set_date(Date::Single(value.and_then(|s| s.parse().ok())), window, cx);
                picker
            })
        };
        self.editor = Some(Editor {
            base,
            focus,
            title,
            status: fields.status,
            start: picker(fields.start_date),
            due: picker(fields.due_date),
            assignee,
            assignee_picker: AssigneePicker::Closed,
        });
        self.focus_editor(window, cx);
        self.error = None;
        cx.notify();
    }

    pub(super) fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.editor {
            Some(editor)
                if self.can_write
                    && !self.busy()
                    && !editor.base.as_ref().is_some_and(|issue| issue.archived) =>
            {
                cx.focus_view(&editor.title, window)
            }
            Some(editor) => window.focus(&editor.focus, cx),
            None => window.blur(cx),
        }
    }

    fn close_editor(&mut self, cx: &mut Context<Self>) {
        if matches!(self.state, State::Saving) {
            return;
        }
        self.editor = None;
        self.error = None;
        if self.panel.is_some() {
            // Escape while opening must cancel delivery of the pending response.
            self.state = State::Ready;
            cx.emit(PanelEvent::Closed);
        }
        cx.notify();
    }

    pub(super) fn saved(&mut self, issue: Issue, cx: &mut Context<Self>) {
        if self.panel.is_some() {
            cx.emit(PanelEvent::Changed(issue.clone()));
            // A retry after losing the response can return a task created from an earlier draft.
            if let Some(editor) = &mut self.editor
                && editor.base.is_none()
                && (issue.archived || editor.fields(cx) != issue_fields(&issue))
            {
                self.error = Some(if issue.archived {
                    "Задача уже создана и находится в архиве.".into()
                } else {
                    "Задача уже создана. Проверьте правки и сохраните их в этой карточке.".into()
                });
                editor.base = Some(issue);
                return;
            }
        } else {
            self.upsert(issue);
        }
        self.close_editor(cx);
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        if self.busy()
            || !self.can_write
            || editor.newer_version(&self.issues).is_some()
            || editor.base.as_ref().is_some_and(|issue| issue.archived)
        {
            return;
        }
        let draft = editor.fields(cx);
        if draft.title.is_empty()
            || draft.title.chars().count() > MAX_ISSUE_TITLE_CHARS
            || draft.title.contains(char::is_control)
        {
            self.error = Some(format!(
                "Введите название в одну строку, от 1 до {MAX_ISSUE_TITLE_CHARS} символов."
            ));
            cx.notify();
            return;
        }
        if draft
            .start_date
            .as_ref()
            .zip(draft.due_date.as_ref())
            .is_some_and(|(a, b)| a > b)
        {
            self.error = Some("Срок не может быть раньше даты начала.".into());
            cx.notify();
            return;
        }
        let request = match &editor.base {
            Some(base) => Request::Update(
                base.id,
                UpdateIssue {
                    version: base.version,
                    title: draft.title,
                    status: draft.status,
                    start_date: draft.start_date,
                    due_date: draft.due_date,
                    assignee_id: if draft.assignee_id == base.assignee_id() {
                        IssueAssignment::Keep
                    } else {
                        IssueAssignment::Set(draft.assignee_id)
                    },
                },
            ),
            None => Request::Create(
                match self.panel {
                    Some(Panel::New(request)) => Some(request),
                    _ => None,
                },
                draft,
            ),
        };
        self.request(request, cx);
    }

    fn archive_current_issue(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        let Some(issue) = &editor.base else { return };
        if !issue.archived && !editor.has_draft(cx) && editor.newer_version(&self.issues).is_none()
        {
            self.request(Request::Archive(issue.id, issue.version), cx);
        }
    }

    fn apply_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        if let (Some(base), Some(latest)) = (&editor.base, editor.newer_version(&self.issues)) {
            let merged = rebase(editor.fields(cx), base, latest);
            let assignee = if merged.assignee_id == latest.assignee_id() {
                latest.assignee.clone()
            } else {
                editor.assignee.clone()
            };
            self.edit(Some(latest.clone()), merged, assignee, window, cx);
        }
    }

    fn edit_fields(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let caption = |s: &'static str| ui::caption(s).font_weight(FontWeight::MEDIUM);
        let date_field = |name, picker: &Entity<DatePickerState>| {
            v_flex()
                .flex_1()
                .min_w(px(156.))
                .gap_1p5()
                .child(caption(name))
                .child(
                    DatePicker::new(picker)
                        .placeholder("Не указано")
                        .cleanable(true)
                        .disabled(self.busy()),
                )
        };
        v_flex()
            .gap_4()
            .child(
                v_flex().gap_1p5().child(caption("Название")).child(
                    Input::new(&editor.title)
                        .id("task-title")
                        .aria_label("Название задачи")
                        .large()
                        .disabled(self.busy()),
                ),
            )
            .child(
                v_flex().gap_1p5().child(caption("Статус")).child(
                    h_flex()
                        .flex_wrap()
                        .gap_1()
                        .children(STATUSES.into_iter().map(|status| {
                            let label = status_name(&status);
                            Button::new(label)
                                .small()
                                .ghost()
                                .selected(editor.status == status)
                                .when(editor.status == status, |button| {
                                    button
                                        .bg(cx.theme().selection)
                                        .font_weight(FontWeight::SEMIBOLD)
                                })
                                .disabled(self.busy())
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .child(status_mark(&status, cx))
                                        .child(label),
                                )
                                .accessibility_label(label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(editor) = &mut this.editor {
                                        editor.status = status.to_owned();
                                        cx.notify();
                                    }
                                }))
                        })),
                ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .child(date_field("Дата начала", &editor.start))
                    .child(date_field("Срок", &editor.due)),
            )
            .child(self.assignee_field(editor, cx))
    }

    pub(super) fn editor_panel(&self, editor: &Editor, cx: &Context<Self>) -> impl IntoElement {
        let latest = editor.newer_version(&self.issues);
        let displayed = latest
            .filter(|issue| issue.archived)
            .or(editor.base.as_ref());
        let archived = displayed.is_some_and(|issue| issue.archived);
        let editable = self.can_write && !archived;
        let heading = displayed.map_or_else(|| "Новая задача".to_owned(), |i| i.key.clone());
        let content =
            v_flex()
                .h_auto()
                .gap_5()
                .p_6()
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(heading),
                        )
                        .when(archived, |row| {
                            row.child(
                                div()
                                    .id("task-archived")
                                    .test_support()
                                    .aria_label("В архиве")
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("В архиве"),
                            )
                        }),
                )
                .when(editable, |panel| panel.child(self.edit_fields(editor, cx)))
                .when(!editable, |panel| {
                    panel.when_some(displayed, |panel, issue| {
                        panel
                            .child(
                                div()
                                    .id("task-view-title")
                                    .test_support()
                                    .aria_label(issue.title.clone())
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .line_height(px(28.))
                                    .child(issue.title.clone()),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(status_mark(&issue.status, cx))
                                    .child(status_name(&issue.status)),
                            )
                            .child(
                                date_label(issue, Local::now().date_naive(), cx)
                                    .unwrap_or_else(|| div().child("Без сроков")),
                            )
                            .when_some(issue.assignee.as_ref(), |panel, assignee| {
                                panel.child(
                                    v_flex()
                                        .gap_1()
                                        .child(div().text_xs().child("Ответственный"))
                                        .child(assignee_line("task-view-assignee", assignee, cx)),
                                )
                            })
                    })
                })
                .when_some(latest.filter(|_| !archived), |panel, issue| {
                    panel.child(
                        v_flex()
                            .gap_1()
                            .p_3()
                            .rounded(cx.theme().radius)
                            .bg(cx.theme().warning.opacity(0.12))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("На сервере уже версия {}", issue.version)),
                            )
                            .child(issue.title.clone())
                            .when_some(issue.assignee.as_ref(), |panel, assignee| {
                                panel.child(assignee_line("task-latest-assignee", assignee, cx))
                            })
                            .child(
                                h_flex()
                                    .gap_2()
                                    .text_xs()
                                    .child(status_name(&issue.status))
                                    .child(
                                        date_label(issue, Local::now().date_naive(), cx)
                                            .unwrap_or_else(|| div().child("Без сроков")),
                                    ),
                            )
                            .child(div().text_xs().child(
                                "Перенесите свои правки и проверьте результат перед сохранением.",
                            )),
                    )
                })
                .when_some(self.error.as_ref(), |panel, error| {
                    panel.child(
                        div()
                            .id("task-error")
                            .test_support()
                            .aria_label(error.clone())
                            .text_sm()
                            .text_color(cx.theme().danger)
                            .child(error.clone()),
                    )
                })
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .pt_4()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .when(
                            editable && editor.base.is_some() && latest.is_none(),
                            |row| {
                                row.child(
                                    Button::new("task-archive")
                                        .ghost()
                                        .icon(IconName::Archive)
                                        .label("В архив")
                                        .disabled(self.busy() || editor.has_draft(cx))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.archive_current_issue(cx)
                                        })),
                                )
                                .child(div().flex_1())
                            },
                        )
                        .child(
                            Button::new("task-dismiss")
                                .ghost()
                                .disabled(self.busy())
                                .label(if editable {
                                    "Отмена"
                                } else {
                                    "Закрыть"
                                })
                                .on_click(cx.listener(|this, _, _, cx| this.close_editor(cx))),
                        )
                        .when(editable && latest.is_none(), |row| {
                            row.child(
                                Button::new("task-save")
                                    .primary()
                                    .loading(self.busy())
                                    .disabled(self.busy())
                                    .label(if editor.base.is_some() {
                                        "Сохранить"
                                    } else {
                                        "Создать"
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                            )
                        })
                        .when(editable && latest.is_some(), |row| {
                            row.child(
                                Button::new("task-rebase")
                                    .primary()
                                    .label("Перенести правки")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_draft(window, cx)
                                    })),
                            )
                        }),
                );

        self.panel_frame(content.overflow_y_scrollbar(), &editor.focus, cx)
    }

    pub(super) fn opening_panel(
        &self,
        focus: &FocusHandle,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let content = v_flex()
            .gap_3()
            .p_6()
            .when_some(self.error.as_ref(), |panel, message| {
                panel.child(
                    ui::warning(message)
                        .id("task-error")
                        .test_support()
                        .aria_label(message.clone()),
                )
            })
            .child(
                h_flex()
                    .gap_3()
                    .when(self.busy(), |row| {
                        row.child(Spinner::new()).child("Загрузка задачи…")
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("task-dismiss")
                            .ghost()
                            .label(if self.busy() {
                                "Отмена"
                            } else {
                                "Закрыть"
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.close_editor(cx))),
                    ),
            );
        self.panel_frame(content, focus, cx)
    }

    fn panel_frame(
        &self,
        content: impl IntoElement,
        focus: &FocusHandle,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(ui::SCRIM))
            .p_3()
            .flex()
            .items_center()
            .justify_center()
            .child(
                v_flex()
                    .w(px(552.))
                    .max_w_full()
                    .max_h_full()
                    .overflow_hidden()
                    .bg(cx.theme().popover)
                    .text_color(cx.theme().popover_foreground)
                    .shadow_md()
                    .border_1()
                    .border_color(cx.theme().border)
                    .rounded(cx.theme().radius_lg)
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                        if event.keystroke.key == "escape" {
                            this.close_editor(cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(content)
                    .focus_trap("task-editor", focus),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflict_preserves_remote_dates_and_assignment_unless_explicitly_cleared() {
        let base = Issue {
            id: Uuid::nil(),
            space_id: Uuid::nil(),
            key: "DEV-1".into(),
            title: "Задача".into(),
            status: IssueStatus::Todo,
            start_date: Some("2026-10-01".into()),
            due_date: Some("2026-10-20".into()),
            assignee: Some(IssueAssignee {
                id: Uuid::from_u128(1),
                display_name: "Алина".into(),
            }),
            version: 1,
            archived: false,
        };
        let latest = Issue {
            title: "Уточнённое название".into(),
            start_date: Some("2026-10-03".into()),
            due_date: Some("2026-10-21".into()),
            assignee: Some(IssueAssignee {
                id: Uuid::from_u128(2),
                display_name: "Борис".into(),
            }),
            version: 2,
            ..base.clone()
        };
        let draft = CreateIssue {
            title: base.title.clone(),
            status: IssueStatus::InProgress,
            start_date: base.start_date.clone(),
            due_date: None,
            assignee_id: None,
        };
        let unchanged_assignee = CreateIssue {
            assignee_id: base.assignee_id(),
            ..draft.clone()
        };
        assert_eq!(
            rebase(unchanged_assignee, &base, &latest).assignee_id,
            latest.assignee_id()
        );
        let merged = rebase(draft, &base, &latest);
        assert_eq!(merged.title, latest.title);
        assert_eq!(merged.start_date, latest.start_date);
        assert_eq!(merged.status, IssueStatus::InProgress);
        assert_eq!(merged.due_date, None);
        assert_eq!(merged.assignee_id, None);
    }
}
