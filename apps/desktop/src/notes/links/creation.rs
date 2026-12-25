use gpui::{prelude::*, *};
use gpui_kit::component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
};
use nerveboard_core::{ApiError, CreateIssue, Issue, IssueStatus, MAX_ISSUE_TITLE_CHARS};
use uuid::Uuid;

use super::Editor;

#[derive(Default)]
pub(super) struct Creation {
    pending: Option<Pending>,
    sending: bool,
    pub(super) message: Option<String>,
}

struct Pending {
    request_id: Uuid,
    title: String,
    target: super::super::surface::TaskTarget,
    issue: Option<Issue>,
}

impl super::Links {
    pub(in crate::notes) fn creation_in_flight(&self) -> bool {
        self.creation.sending
    }

    #[cfg(all(test, feature = "native-tests"))]
    pub(in crate::notes) fn has_pending_creation(&self) -> bool {
        self.creation.sending || self.creation.pending.is_some()
    }
}

impl Editor {
    pub(in crate::notes) fn creation_actions(&self, cx: &Context<Self>) -> Option<Div> {
        let issue = self.links.creation.pending.as_ref()?.issue.as_ref()?;
        let id = issue.id;
        Some(
            crate::ui::row()
                .gap_2()
                .child(
                    Button::new("open-created-issue")
                        .small()
                        .label(format!("Открыть {}", issue.key))
                        .on_click(
                            cx.listener(move |_, _, _, cx| cx.emit(crate::shell::OpenIssue(id))),
                        ),
                )
                .child(
                    Button::new("copy-created-issue")
                        .small()
                        .label("Скопировать UUID задачи")
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(id.to_string()))
                        }),
                ),
        )
    }

    pub(in crate::notes) fn create_issue_button(&self, cx: &Context<Self>) -> Button {
        let creation = &self.links.creation;
        let link_in_input = creation
            .pending
            .as_ref()
            .and_then(|pending| pending.issue.as_ref())
            .is_some_and(|issue| self.task_ids().contains(&issue.id));
        let saving = link_in_input;
        let label = match (creation.sending, saving, creation.pending.as_ref()) {
            (true, _, _) => "Создаём задачу…",
            (_, true, _) => "Сохраняем ссылку…",
            (_, _, Some(pending)) if pending.issue.is_some() => "Вставить ссылку",
            (_, _, Some(_)) => "Повторить создание",
            _ => "Создать задачу",
        };
        Button::new("create-note-issue")
            .small()
            .ghost()
            .label(label)
            .tooltip("Создать задачу из выделенного текста")
            .disabled(!self.surface.read(cx).mutation_ready() || creation.sending || saving)
            .on_click(
                cx.listener(|editor, _, window, cx| editor.create_issue_from_selection(window, cx)),
            )
    }

    pub(in crate::notes) fn issue_creation_message(&self) -> Option<&str> {
        self.links.creation.message.as_deref()
    }

    fn create_issue_from_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_edit()
            || !self.state.ready
            || self.links.creation.sending
            || !self.surface.read(cx).mutation_ready()
        {
            return;
        }
        if self
            .links
            .creation
            .pending
            .as_ref()
            .is_some_and(|pending| pending.issue.is_some())
        {
            let Ok(target) = self.surface.read(cx).task_target() else {
                self.links.creation.message = Some("Диапазон изменился. Задача сохранена; поставьте курсор в существующий блок и повторите вставку.".into());
                cx.notify();
                return;
            };
            return self.insert_created_link(target, window, cx);
        }
        if self.links.creation.pending.is_none() {
            let surface = self.surface.read(cx);
            let title = selected_title(&surface.selected_text());
            if title.is_empty() {
                self.links.creation.message = Some("Выделите текст для названия задачи.".into());
                cx.notify();
                return;
            }
            let Ok(target) = surface.task_target() else {
                self.links.creation.message = Some("Выберите текст в существующем блоке.".into());
                cx.notify();
                return;
            };
            self.links.creation.pending = Some(Pending {
                request_id: Uuid::now_v7(),
                title,
                target,
                issue: None,
            });
        }
        let pending = self.links.creation.pending.as_ref().unwrap();
        let (space, request) = (self.page.space_id, pending.request_id);
        let input = CreateIssue {
            title: pending.title.clone(),
            status: IssueStatus::Todo,
            start_date: None,
            due_date: None,
            assignee_id: None,
        };
        self.links.picking = false;
        self.links.creation.sending = true;
        self.links.creation.message = None;
        let client = self.links.client.clone();
        let job = self
            .links
            .runtime
            .spawn(async move { client.create_issue_once(space, request, &input).await });
        cx.spawn_in(window, async move |this, cx| {
            let result = job
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let _ = this.update_in(cx, |editor, window, cx| {
                editor.links.creation.sending = false;
                match result {
                    Ok(issue) => editor.issue_created(issue, window, cx),
                    Err(error) => {
                        editor.links.creation.message = Some(creation_error(&error).into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn issue_created(&mut self, issue: Issue, window: &mut Window, cx: &mut Context<Self>) {
        if issue.space_id != self.page.space_id {
            self.links.creation.message =
                Some("Сервер вернул задачу другого пространства; ссылка не вставлена.".into());
            return;
        }
        let pending = self.links.creation.pending.as_mut().unwrap();
        let target = pending.target.clone();
        self.links.creation.message = Some(format!(
            "Задача {} создана. Поставьте курсор в нужное место и нажмите «Вставить ссылку».",
            issue.key
        ));
        self.links
            .visible
            .retain(|existing| existing.id != issue.id);
        self.links.visible.push(issue.clone());
        self.links.reload_after_fetch = self.links.loading;
        pending.issue = Some(issue);
        self.insert_created_link(target, window, cx);
    }

    fn insert_created_link(
        &mut self,
        target: super::super::surface::TaskTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(issue) = self
            .links
            .creation
            .pending
            .as_ref()
            .and_then(|pending| pending.issue.as_ref())
        else {
            return;
        };
        let id = issue.id;
        if self.task_ids().contains(&id) {
            return self.surface_changed(cx);
        }
        if !self.can_edit() {
            return;
        }
        if self
            .surface
            .update(cx, |surface, cx| {
                surface.insert_task(target, id, window, cx)
            })
            .is_ok()
        {
            self.links.creation.message = None;
            self.focus(window, cx);
            self.surface_changed(cx);
        }
    }

    pub(in crate::notes) fn finish_created_link(&mut self) {
        let issue = self
            .links
            .creation
            .pending
            .as_ref()
            .and_then(|pending| pending.issue.as_ref());
        if self.state.pending == 0 && issue.is_some_and(|issue| self.task_ids().contains(&issue.id))
        {
            self.links.creation = Creation::default();
        }
    }
}

fn creation_error(error: &anyhow::Error) -> &'static str {
    match error
        .downcast_ref::<ApiError>()
        .map(|api| api.code.as_str())
    {
        Some("forbidden") => "Для создания задачи запросите право записи в команде.",
        Some("unauthorized" | "invalid_credentials") => "Войдите в аккаунт заново.",
        Some("not_found") => "Команда недоступна. Проверьте права доступа.",
        _ => "Не удалось подтвердить создание задачи. Нажмите «Повторить создание».",
    }
}

fn selected_title(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_ISSUE_TITLE_CHARS)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::{ApiError, creation_error};

    #[test]
    fn unconfirmed_creation_shows_the_retry_action_without_request_details() {
        let diagnostic = "error decoding response body for url (http://127.0.0.1:49152/api/v1/spaces/test/issue-requests/test)";
        let errors = [
            anyhow::Error::msg(diagnostic),
            ApiError {
                code: "unexpected".into(),
                message: diagnostic.into(),
            }
            .into(),
        ];
        for error in errors {
            assert_eq!(
                creation_error(&error),
                "Не удалось подтвердить создание задачи. Нажмите «Повторить создание»."
            );
        }
    }

    #[test]
    fn access_errors_explain_the_next_step_without_echoing_server_messages() {
        for (code, expected) in [
            (
                "forbidden",
                "Для создания задачи запросите право записи в команде.",
            ),
            ("unauthorized", "Войдите в аккаунт заново."),
            ("invalid_credentials", "Войдите в аккаунт заново."),
            ("not_found", "Команда недоступна. Проверьте права доступа."),
        ] {
            let error = ApiError {
                code: code.into(),
                message: "internal diagnostic".into(),
            };
            assert_eq!(creation_error(&error.into()), expected);
        }
    }
}
