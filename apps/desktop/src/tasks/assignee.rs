use super::{editor::Editor, *};

pub(super) enum AssigneePicker {
    Closed,
    Loading { _task: Task<()> },
    Open(Vec<nerveboard_core::Member>),
    Failed,
}

pub(crate) fn issue_label(issue: &Issue) -> String {
    let archive = if issue.archived {
        " · В архиве"
    } else {
        ""
    };
    let label = format!("{} · {}{archive}", issue.key, issue.title);
    match &issue.assignee {
        Some(assignee) => format!("{label} · Ответственный — {}", assignee.display_name),
        None => label,
    }
}

pub(super) fn assignee_line(
    id: &'static str,
    assignee: &IssueAssignee,
    cx: &App,
) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .aria_label(format!("Ответственный — {}", assignee.display_name))
        .min_w_0()
        .truncate()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(assignee.display_name.clone())
}

impl Tasks {
    pub(super) fn assignee_field(&self, editor: &Editor, cx: &Context<Self>) -> Div {
        let current = editor.assignee.as_ref().map(|assignee| assignee.id);
        let display = editor.assignee.as_ref().map_or("Без ответственного", |a| {
            a.display_name.as_str()
        });
        let mut field = v_flex()
            .gap_1p5()
            .child(ui::caption("Ответственный").font_weight(FontWeight::MEDIUM))
            .child(
                Button::new("task-assignee")
                    .label(display.to_owned())
                    .dropdown_caret(true)
                    .aria_expanded(matches!(editor.assignee_picker, AssigneePicker::Open(_)))
                    .disabled(self.busy())
                    .loading(matches!(
                        editor.assignee_picker,
                        AssigneePicker::Loading { .. }
                    ))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_assignee_picker(cx))),
            );
        match &editor.assignee_picker {
            AssigneePicker::Open(members) => {
                field = field.child(
                    v_flex()
                        .id("task-assignee-options")
                        .max_h(px(146.))
                        .overflow_y_scrollbar()
                        .child(
                            Button::new("task-assignee-clear")
                                .small()
                                .ghost()
                                .label("Без ответственного")
                                .selected(current.is_none())
                                .disabled(self.busy())
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.choose_assignee(None, cx)),
                                ),
                        )
                        .children(members.iter().map(|member| {
                            let user = &member.user;
                            let assignee = IssueAssignee {
                                id: user.id,
                                display_name: user.display_name.clone(),
                            };
                            Button::new(gpui::SharedString::from(format!(
                                "task-assignee-{}",
                                user.id
                            )))
                            .small()
                            .ghost()
                            .label(format!("{} · {}", user.display_name, user.email))
                            .selected(current == Some(user.id))
                            .disabled(self.busy())
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.choose_assignee(Some(assignee.clone()), cx)
                                },
                            ))
                        })),
                );
            }
            AssigneePicker::Failed => {
                field =
                    field.child(div().text_xs().text_color(cx.theme().danger).child(
                        "Не удалось загрузить участников. Нажмите на поле, чтобы повторить.",
                    ));
            }
            _ => {}
        }
        field
    }

    fn toggle_assignee_picker(&mut self, cx: &mut Context<Self>) {
        if self.busy() || !self.can_write {
            return;
        }
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        if matches!(
            editor.assignee_picker,
            AssigneePicker::Open(_) | AssigneePicker::Loading { .. }
        ) {
            editor.assignee_picker = AssigneePicker::Closed;
        } else {
            let client = self.client.clone();
            let space_id = self.space_id;
            let request = self
                .runtime
                .spawn(async move { client.space_members(space_id).await });
            let task = cx.spawn(async move |view, cx| {
                let result = request.await;
                let _ = view.update(cx, |this, cx| {
                    if let Ok(Err(error)) = &result
                        && access_denied(error)
                    {
                        this.panel_access_denied(cx);
                    }
                    if let Some(editor) = this.editor.as_mut() {
                        editor.assignee_picker = match result {
                            Ok(Ok(members)) => AssigneePicker::Open(members),
                            _ => AssigneePicker::Failed,
                        };
                        cx.notify();
                    }
                });
            });
            editor.assignee_picker = AssigneePicker::Loading { _task: task };
        }
        cx.notify();
    }

    fn choose_assignee(&mut self, assignee: Option<IssueAssignee>, cx: &mut Context<Self>) {
        if self.busy() || !self.can_write {
            return;
        }
        if let Some(editor) = self.editor.as_mut() {
            editor.assignee = assignee;
            editor.assignee_picker = AssigneePicker::Closed;
            cx.notify();
        }
    }
}
