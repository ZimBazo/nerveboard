use gpui::{prelude::*, *};
use gpui_kit::component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
};
use nerveboard_core::{ApiError, CreateIssue, Issue, IssueStatus, MAX_ISSUE_TITLE_CHARS};
use nerveboard_outbox::IssueCreation;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{super::surface::TaskTarget, Editor};

#[derive(Default)]
pub(super) struct Creation {
    pending: Option<Pending>,
    sending: bool,
    reopen: bool,
    pub(super) message: Option<String>,
}

struct Pending {
    creation: IssueCreation,
    request: SavedRequest,
    target: Option<TaskTarget>,
    issue: Option<Issue>,
    queued: bool,
}

#[derive(Serialize, Deserialize)]
struct SavedRequest {
    input: CreateIssue,
    block_id: String,
    offset: u64,
    // A server revision alone cannot identify a view with local edits.
    revision: Option<i64>,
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
    pub(in crate::notes) fn restore_creation(&mut self, cx: &Context<Self>) {
        if !self.can_edit() {
            return;
        }
        let Some(creation) = self.surface.read(cx).live.take_issue_creation() else {
            return;
        };
        // A refusal review can reopen the surface under the same host.
        if creation.space_id != self.page.space_id || self.links.creation.pending.is_some() {
            return;
        }
        let Ok(request) = serde_json::from_str(&creation.payload) else {
            self.links.creation.reopen = true;
            self.links.creation.message =
                Some("Не удалось прочитать сохранённый запрос задачи.".into());
            return;
        };
        self.links.creation.pending = Some(Pending {
            creation,
            request,
            target: None,
            issue: None,
            queued: false,
        });
        self.links.creation.message =
            Some("Создание задачи не подтверждено. Нажмите «Повторить создание».".into());
    }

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
        let saving = creation.pending.as_ref().is_some_and(|pending| {
            pending.queued
                || pending
                    .issue
                    .as_ref()
                    .is_some_and(|issue| self.task_ids().contains(&issue.id))
        });
        let label = match (creation.sending, saving, creation.pending.as_ref()) {
            _ if creation.reopen => "Откройте заметку заново",
            (true, _, _) => "Создаём задачу…",
            (_, true, _) => "Сохраняем ссылку…",
            (_, _, Some(pending)) if pending.issue.is_some() => "Вставить ссылку",
            (_, _, Some(_)) => "Повторить создание",
            _ => "Создать задачу",
        };
        Button::new("create-note-issue")
            .small()
            .ghost()
            .icon(crate::ui::icon(crate::ui::Glyph::Plus, 15.))
            .label(label)
            .tooltip("Создать задачу из выделенного текста")
            .disabled(
                !self.surface.read(cx).mutation_ready()
                    || creation.sending
                    || creation.reopen
                    || saving,
            )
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
            || self.links.creation.reopen
            || self
                .links
                .creation
                .pending
                .as_ref()
                .is_some_and(|pending| pending.queued)
            || self
                .session
                .as_ref()
                .is_some_and(|session| !session.current(&self.page, &self.links.client, cx))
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
        let surface = self.surface.read(cx);
        let retry = self.links.creation.pending.is_some();
        if !retry {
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
            let request = SavedRequest {
                input: CreateIssue {
                    title,
                    status: IssueStatus::Todo,
                    start_date: None,
                    due_date: None,
                    assignee_id: None,
                },
                block_id: target.point.0.clone(),
                offset: target.point.1,
                revision: (surface.state().pending == 0).then_some(surface.state().revision),
            };
            let Ok(payload) = serde_json::to_string(&request) else {
                self.links.creation.message = Some("Не удалось подготовить запрос задачи.".into());
                cx.notify();
                return;
            };
            self.links.creation.pending = Some(Pending {
                creation: IssueCreation {
                    space_id: self.page.space_id,
                    request_id: Uuid::now_v7(),
                    payload,
                },
                request,
                target: Some(target),
                issue: None,
                queued: false,
            });
        }
        let pending = self.links.creation.pending.as_ref().unwrap();
        // Rebuild an anchor only on explicit retry, against the displayed view
        // at that click. A later edit or selection still invalidates it.
        let target = pending.target.clone().or_else(|| {
            let saved = &pending.request;
            let state = surface.state();
            if state.pending != 0 || saved.revision != Some(state.revision) {
                return None;
            }
            surface
                .task_target_at((saved.block_id.clone(), saved.offset))
                .ok()
        });
        let (space, request) = (pending.creation.space_id, pending.creation.request_id);
        let input = pending.request.input.clone();
        let Ok(receipt) = surface
            .live
            .prepare_issue_creation(pending.creation.clone(), retry)
        else {
            if !retry {
                self.links.creation.pending = None;
            }
            self.links.creation.message =
                Some("Проверьте доступ к заметке и повторите создание задачи.".into());
            cx.notify();
            return;
        };
        self.links.picking = false;
        self.links.creation.sending = true;
        self.links.creation.message = None;
        let client = self.links.client.clone();
        let job = self.links.runtime.spawn(async move {
            receipt.await?;
            anyhow::Ok(client.create_issue_once(space, request, &input).await)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job
                .await
                .map_err(anyhow::Error::from)
                .and_then(|result| result);
            let _ = this.update_in(cx, |editor, window, cx| {
                editor.links.creation.sending = false;
                cx.notify();
                let Ok(result) = result else {
                    editor.links.creation.pending = None;
                    editor.links.creation.reopen = true;
                    editor.links.creation.message = Some(
                        "Не удалось подтвердить локальную запись запроса. Откройте заметку заново."
                            .into(),
                    );
                    return;
                };
                if !editor.can_edit()
                    || editor
                        .session
                        .as_ref()
                        .is_some_and(|s| !s.current(&editor.page, &editor.links.client, cx))
                {
                    return;
                }
                match result {
                    Ok(issue) => editor.issue_created(issue, target, window, cx),
                    Err(error) => {
                        editor.links.creation.message = Some(creation_error(&error).into());
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn issue_created(
        &mut self,
        issue: Issue,
        target: Option<TaskTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if issue.space_id != self.page.space_id {
            self.links.creation.message =
                Some("Сервер вернул задачу другого пространства; ссылка не вставлена.".into());
            return;
        }
        if issue.archived {
            let pending = self.links.creation.pending.take().unwrap();
            self.surface
                .read(cx)
                .live
                .finish_issue_creation(pending.creation);
            self.links.creation.message = Some(format!(
                "Задача {} в архиве. Ссылка не вставлена.",
                issue.key
            ));
            return;
        }
        self.links.creation.message = Some(format!(
            "Задача {} создана. Поставьте курсор в нужное место и нажмите «Вставить ссылку».",
            issue.key
        ));
        self.links
            .visible
            .retain(|existing| existing.id != issue.id);
        self.links.visible.push(issue.clone());
        self.links.reload_after_fetch = self.links.loading;
        self.links.creation.pending.as_mut().unwrap().issue = Some(issue);
        self.surface_changed(cx);
        if let Some(target) = target {
            self.insert_created_link(target, window, cx);
        }
    }

    fn insert_created_link(
        &mut self,
        target: TaskTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.links.creation.pending.as_ref() else {
            return;
        };
        let Some(issue) = &pending.issue else {
            return;
        };
        let id = issue.id;
        if !self.can_edit() || pending.queued || self.task_ids().contains(&id) {
            return;
        }
        let creation = pending.creation.clone();
        if self
            .surface
            .update(cx, |surface, cx| {
                surface.insert_created_task(target, id, creation, window, cx)
            })
            .is_ok()
        {
            self.links.creation.pending.as_mut().unwrap().queued = true;
            self.links.creation.message = None;
            self.focus(window, cx);
            self.surface_changed(cx);
        }
    }

    pub(in crate::notes) fn finish_created_link(&mut self, cx: &Context<Self>) {
        let Some(pending) = &self.links.creation.pending else {
            return;
        };
        if !self.state.ready || self.state.pending != 0 {
            return;
        }
        if pending.queued {
            // Undo can already have removed the link. The FIFO owns both edits.
            self.links.creation = Creation::default();
        } else if pending
            .issue
            .as_ref()
            .is_some_and(|issue| self.task_ids().contains(&issue.id))
        {
            self.surface
                .read(cx)
                .live
                .finish_issue_creation(pending.creation.clone());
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
