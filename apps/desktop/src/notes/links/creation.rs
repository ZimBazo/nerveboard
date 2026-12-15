use gpui::{prelude::*, *};
use gpui_kit::component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
};
use nerveboard_core::{CreateIssue, Issue, IssueStatus, MAX_ISSUE_TITLE_CHARS};
use nerveboard_links::token;
use uuid::Uuid;

use super::Editor;

#[derive(Default)]
pub(super) struct Creation {
    pending: Option<Pending>,
    sending: bool,
    message: Option<String>,
}

struct Pending {
    request_id: Uuid,
    title: String,
    source: SharedString,
    offset: usize,
    issue: Option<Issue>,
}

impl Editor {
    pub(in crate::notes) fn create_issue_button(&self, cx: &Context<Self>) -> Button {
        let creation = &self.links.creation;
        let link_in_input = creation
            .pending
            .as_ref()
            .and_then(|pending| pending.issue.as_ref())
            .is_some_and(|issue| self.input.read(cx).value().contains(&token(issue.id)));
        let saving = link_in_input && self.edit_error.is_none();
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
            .disabled(!self.state.ready || creation.sending || saving)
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
            || self.input.read(cx).is_composing()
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
            let offset = self.input.read(cx).selected_range().end;
            return self.insert_created_link(offset, window, cx);
        }
        if self.links.creation.pending.is_none() {
            let input = self.input.read(cx);
            let source = input.value();
            let selection = input.selected_range();
            let title = selected_title(source.get(selection.clone()).unwrap_or_default());
            if title.is_empty() {
                self.links.creation.message = Some("Выделите текст для названия задачи.".into());
                cx.notify();
                return;
            }
            self.links.creation.pending = Some(Pending {
                request_id: Uuid::now_v7(),
                title,
                source,
                offset: selection.end,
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
            let result = job.await.map_err(anyhow::Error::from).and_then(|result| result);
            let _ = this.update_in(cx, |editor, window, cx| {
                editor.links.creation.sending = false;
                match result {
                    Ok(issue) => editor.issue_created(issue, window, cx),
                    Err(error) => {
                        editor.links.creation.message = Some(format!(
                            "Не удалось подтвердить создание задачи. {} Нажмите «Повторить создание».",
                            crate::describe_error(&error)
                        ));
                    }
                }
                cx.notify();
            });
        }).detach();
        cx.notify();
    }

    fn issue_created(&mut self, issue: Issue, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit_error.is_none() {
            self.sync(window, cx);
        }
        let pending = self.links.creation.pending.as_mut().unwrap();
        let input = self.input.read(cx);
        let automatic = input.value() == pending.source && !input.is_composing();
        let offset = pending.offset;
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
        if automatic {
            self.insert_created_link(offset, window, cx);
        }
    }

    fn insert_created_link(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(issue) = self
            .links
            .creation
            .pending
            .as_ref()
            .and_then(|pending| pending.issue.as_ref())
        else {
            return;
        };
        let reference = token(issue.id);
        let input = self.input.read(cx);
        let mut text = input.value().to_string();
        if text.contains(&reference) {
            return self.sync(window, cx);
        }
        if !self.can_edit() || !text.is_char_boundary(offset) || input.is_composing() {
            return;
        }
        let leading = if text[..offset].ends_with(|c: char| !c.is_whitespace()) {
            " "
        } else {
            ""
        };
        let trailing = if text[offset..].starts_with(char::is_alphanumeric) {
            " "
        } else {
            ""
        };
        let insert = format!("{leading}{reference}{trailing}");
        let caret = offset + insert.len();
        text.insert_str(offset, &insert);
        self.input.update(cx, |input, cx| {
            let scroll = input.scroll_offset();
            input.set_value(text, window, cx);
            input.set_selected_range_with_direction(caret..caret, false, cx);
            input.set_scroll_offset(scroll, cx);
        });
        self.links.creation.message = None;
        self.focus(window, cx);
        self.sync(window, cx);
    }

    pub(in crate::notes) fn finish_created_link(&mut self) {
        let issue = self
            .links
            .creation
            .pending
            .as_ref()
            .and_then(|pending| pending.issue.as_ref());
        if self.state.pending == 0
            && issue.is_some_and(|issue| self.state.text.contains(&token(issue.id)))
        {
            self.links.creation = Creation::default();
        }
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
