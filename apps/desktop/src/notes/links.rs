mod creation;

use gpui::{prelude::*, *};
use gpui_kit::{
    TestSupportExt,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
    },
};
use nerveboard_client::Client;
use nerveboard_core::Issue;
use tokio::runtime::Handle;
use uuid::Uuid;

use super::Editor;
use crate::{
    shell::{OpenIssue, list_item},
    ui::*,
};

impl EventEmitter<OpenIssue> for Editor {}

pub(super) struct Links {
    pub(super) client: Client,
    pub(super) runtime: Handle,
    visible: Vec<Issue>,
    loading: bool,
    loaded: bool,
    reload_after_fetch: bool,
    pub(super) picking: bool,
    error: Option<String>,
    creation: creation::Creation,
    target: Option<super::surface::TaskTarget>,
    #[cfg(all(test, feature = "native-tests"))]
    test_ids: Vec<Uuid>,
}

impl Links {
    pub(super) fn close_picker(&mut self) {
        self.picking = false;
        self.target = None;
    }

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
            target: None,
            #[cfg(all(test, feature = "native-tests"))]
            test_ids: vec![],
        }
    }
}

impl Editor {
    #[cfg(all(test, feature = "native-tests"))]
    pub(crate) fn preview_test_link(
        &mut self,
        issue: Issue,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Presentation fixture only. Production insertion is covered with a
        // real v1 LiveNote/socket in surface tests, never a legacy token.
        self.links.test_ids = vec![issue.id];
        self.links.visible = vec![issue];
        self.links.loaded = true;
        self.preview_links(cx);
        cx.notify();
    }

    pub fn refresh_links(&mut self, cx: &mut Context<Self>) {
        self.links.picking = false;
        if !self.task_ids().is_empty() {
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

    // Only embedded UUIDs enter CRDT. Presentation comes from this reader's query.
    pub(super) fn preview_links(&mut self, cx: &mut Context<Self>) {
        if !self.task_ids().is_empty() && !self.links.loaded && !self.links.loading {
            self.fetch_issues(cx);
        }
    }

    pub(super) fn task_ids(&self) -> Vec<Uuid> {
        let ids = self
            .state
            .blocks
            .as_ref()
            .into_iter()
            .flat_map(|state| state.blocks.iter())
            .flat_map(|block| block.tasks.iter().map(|(_, id)| *id));
        #[cfg(all(test, feature = "native-tests"))]
        let ids = ids.chain(self.links.test_ids.iter().copied());
        ids.collect()
    }

    pub(super) fn linked_issues(&self, cx: &Context<Self>) -> impl IntoElement {
        let ids = self.task_ids();
        row()
            .id("note-linked-issues")
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .gap_1()
            .children(ids.iter().enumerate().map(|(index, id)| {
                let id = *id;
                let issue = self.links.visible.iter().find(|issue| issue.id == id);
                let label = issue.map_or_else(
                    || format!("Задача {}", index + 1),
                    |issue| {
                        format!(
                            "{}  {}{}",
                            issue.key,
                            issue.title,
                            if issue.archived {
                                " · В архиве"
                            } else {
                                ""
                            }
                        )
                    },
                );
                Button::new(("note-task", index))
                    .small()
                    .ghost()
                    .flex_none()
                    .max_w(px(240.))
                    .icon(icon(Glyph::SquareCheck, 14.))
                    .accessibility_label(label.clone())
                    .tooltip(label.clone())
                    .child(div().min_w_0().truncate().child(label))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenIssue(id))))
            }))
    }

    fn insert_issue(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_edit() || !self.state.ready || !self.links.picking {
            return;
        }
        if !self
            .links
            .visible
            .iter()
            .any(|issue| issue.id == id && !issue.archived)
        {
            return;
        }
        let Some(target) = self.links.target.clone() else {
            return;
        };
        let result = self.surface.update(cx, |surface, cx| {
            surface.insert_task(target, id, window, cx)
        });
        if result.is_ok() {
            self.links.picking = false;
            self.links.target = None;
            self.focus(window, cx);
            self.surface_changed(cx);
        } else {
            self.links.picking = false;
            self.links.creation.message = Some(
                "Место вставки изменилось. Поставьте курсор и заново нажмите «Связать задачу»."
                    .into(),
            );
        }
        cx.notify();
    }

    pub(super) fn link_button(&self, cx: &Context<Self>) -> Button {
        Button::new("link-issue")
            .small()
            .ghost()
            .disabled(!self.surface.read(cx).mutation_ready())
            .icon(icon(Glyph::Link2, 16.))
            .label("Связать задачу")
            .aria_expanded(self.links.picking)
            .tooltip("Вставить ссылку на существующую задачу")
            .on_click(cx.listener(|editor, _, _, cx| {
                editor.links.picking = !editor.links.picking;
                if editor.links.picking {
                    match editor.surface.read(cx).task_target() {
                        Ok(target) => editor.links.target = Some(target),
                        Err(_) => {
                            editor.links.picking = false;
                            editor.links.creation.message = Some("Диапазон изменился. Поставьте курсор в блок и снова нажмите «Связать задачу».".into());
                            cx.notify();
                            return;
                        }
                    }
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
                    .child(caption("Выберите задачу для вставки"))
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
