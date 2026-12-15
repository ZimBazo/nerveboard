mod creation;

use gpui::{prelude::*, *};
use gpui_kit::{
    TestSupportExt,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        input::{InlineToken, InlineTokenClickEvent, InputContent},
    },
};
use nerveboard_client::Client;
use nerveboard_core::Issue;
use nerveboard_links::{referenced_issues, token};
use tokio::runtime::Handle;
use uuid::Uuid;

use super::Editor;
use crate::{shell::list_item, ui::*};

pub struct OpenIssue(pub Uuid);
impl EventEmitter<OpenIssue> for Editor {}

pub(super) struct Links {
    client: Client,
    runtime: Handle,
    visible: Vec<Issue>,
    loading: bool,
    loaded: bool,
    reload_after_fetch: bool,
    pub(super) picking: bool,
    error: Option<String>,
    creation: creation::Creation,
}

impl Links {
    pub(super) fn new(client: Client, runtime: Handle) -> Self {
        Self {
            client,
            runtime,
            visible: vec![],
            loading: false,
            loaded: false,
            reload_after_fetch: false,
            picking: false,
            error: None,
            creation: creation::Creation::default(),
        }
    }
}

fn issue_token(issue: &Issue) -> InlineToken {
    let archive = if issue.archived {
        " · В архиве"
    } else {
        ""
    };
    InlineToken::new(issue.id.to_string(), token(issue.id))
        .with_label(format!("{}  {}{archive}", issue.key, issue.title))
}

impl Editor {
    #[cfg(all(test, feature = "native-tests"))]
    pub(crate) fn preview_test_link(
        &mut self,
        issue: Issue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<super::TextareaState> {
        self.state.ready = true;
        self.state.text = token(issue.id);
        self.links.visible = vec![issue];
        self.links.loaded = true;
        self.input.update(cx, |input, cx| {
            input.set_value(self.state.text.clone(), window, cx)
        });
        self.preview_links(cx);
        cx.notify();
        self.input.clone()
    }

    pub fn refresh_links(&mut self, cx: &mut Context<Self>) {
        self.links.picking = false;
        if self.state.text.contains("[[issue:") {
            self.fetch_issues(cx);
        }
    }

    fn fetch_issues(&mut self, cx: &mut Context<Self>) {
        if self.links.loading {
            return;
        }
        self.links.loading = true;
        self.links.error = None;
        let client = self.links.client.clone();
        let id = self.page.space_id;
        let job = self
            .links
            .runtime
            .spawn(async move { client.all_issues(id).await });
        cx.spawn(async move |this, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|v| v);
            let _ = this.update(cx, |editor, cx| {
                let links = &mut editor.links;
                links.loading = false;
                if std::mem::take(&mut links.reload_after_fetch) {
                    return editor.fetch_issues(cx);
                }
                links.loaded = true;
                match result {
                    Ok(mut issues) => {
                        issues.retain(|issue| issue.space_id == id);
                        links.visible = issues;
                    }
                    Err(error) => {
                        links.visible.clear();
                        links.error = Some(crate::describe_error(&error));
                    }
                }
                editor.preview_links(cx);
                cx.notify();
            });
        })
        .detach();
    }

    // Only IDs enter the shared text. Rebuild presentation from the reader's own space query.
    pub(super) fn preview_links(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value();
        if !text.contains("[[issue:") || self.input.read(cx).is_composing() {
            return;
        }
        if !self.links.loaded {
            return self.fetch_issues(cx);
        }
        let mut content = InputContent::new(text.clone());
        for issue in referenced_issues(&text, &self.links.visible) {
            let link = issue_token(issue);
            for (offset, value) in text.match_indices(link.text().as_ref()) {
                let Ok(next) = content.with_token(offset..offset + value.len(), link.clone())
                else {
                    return;
                };
                content = next;
            }
        }
        // Kit declines to retokenize when the caret is in the middle of a pasted reference.
        self.input.update(cx, |input, cx| {
            let _ = input.set_tokens(content, cx);
        });
    }

    pub(super) fn open_link(
        &mut self,
        event: &InlineTokenClickEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Ok(id) = Uuid::parse_str(event.token().id())
            && self.links.visible.iter().any(|issue| issue.id == id)
        {
            cx.emit(OpenIssue(id));
        }
    }

    fn insert_issue(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_edit() || !self.state.ready || !self.links.picking {
            return;
        }
        let Some(issue) = self.links.visible.iter().find(|issue| issue.id == id) else {
            return;
        };
        let link = issue_token(issue);
        let result = self
            .input
            .update(cx, |input, cx| input.replace_with_token(link, window, cx));
        if result.is_ok() {
            self.links.picking = false;
            self.focus(window, cx);
            self.sync(window, cx);
        } else {
            self.links.error = Some("Поставьте курсор в текст и попробуйте снова.".into());
        }
        cx.notify();
    }

    pub(super) fn link_button(&self, cx: &Context<Self>) -> Button {
        Button::new("link-issue")
            .small()
            .ghost()
            .disabled(!self.state.ready)
            .icon(icon(Glyph::Link2, 16.))
            .label("Связать задачу")
            .on_click(cx.listener(|editor, _, _, cx| {
                editor.links.picking = !editor.links.picking;
                if editor.links.picking {
                    editor.fetch_issues(cx);
                }
                cx.notify();
            }))
    }

    pub(super) fn picker(&self, cx: &Context<Self>) -> Div {
        let links = &self.links;
        let list = column()
            .id("issue-options")
            .max_h(px(142.))
            .overflow_y_scroll();
        let list = if links.loading {
            list.child(caption("Загрузка задач…"))
        } else if let Some(error) = &links.error {
            list.child(warning(error))
        } else if links.visible.iter().all(|issue| issue.archived) {
            list.child(caption("Сначала создайте задачу в разделе «Задачи»."))
        } else {
            list.children(
                links
                    .visible
                    .iter()
                    .filter(|issue| !issue.archived)
                    .enumerate()
                    .map(|(idx, issue)| {
                        let id = issue.id;
                        let label = format!("{}    {}", issue.key, issue.title);
                        list_item(("link-choice", idx), Glyph::SquareCheck, &label, false)
                            .test_support()
                            .on_click(cx.listener(move |editor, _, window, cx| {
                                editor.insert_issue(id, window, cx)
                            }))
                    }),
            )
        };
        column()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(LINE))
            .rounded(px(8.))
            .p_2()
            .gap_1()
            .child(
                row()
                    .justify_between()
                    .pl_2()
                    .child(caption("Вставить ссылку на задачу пространства"))
                    .child(
                        icon_button("cancel-link", Glyph::X, "Закрыть").on_click(cx.listener(
                            |editor, _, window, cx| {
                                editor.links.picking = false;
                                editor.focus(window, cx);
                                cx.notify();
                            },
                        )),
                    ),
            )
            .child(list)
    }
}
