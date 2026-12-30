mod studio;

use gpui::{prelude::*, *};
use gpui_kit::TestSupportExt;
use gpui_kit::component::{
    Disableable,
    button::{Button, ButtonVariants},
    spinner::Spinner,
    tooltip::Tooltip,
};
use nerveboard_core::{Page, Role, Space, User};
use nerveboard_live::LiveNote;
pub(crate) use studio::Studio;
use uuid::Uuid;

use crate::{
    Desktop, board,
    dialogs::Form,
    notes::{Editor, PageAction, PageChanged},
    people, tasks, tools,
    ui::*,
};

pub(crate) struct OpenIssue(pub Uuid);

/// The same profile and page must still be active when a disk receipt arrives.
pub(crate) struct NoteSession {
    owner: WeakEntity<Desktop>,
    scope: nerveboard_outbox::Scope,
    path: std::path::PathBuf,
    space: Space,
}

impl NoteSession {
    pub fn current(
        &self,
        page: &Page,
        client: &nerveboard_client::Client,
        cx: &Context<Editor>,
    ) -> bool {
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        let app = owner.read(cx);
        app.editor.as_ref() == Some(&cx.entity())
            && app.section == Section::Notes
            && app.dialog.is_none()
            && app.settings.is_none()
            && !app.busy
            && app
                .client
                .as_ref()
                .is_some_and(|active| active.same_session(client))
            && app
                .user
                .as_ref()
                .is_some_and(|user| user.id == self.scope.user_id)
            && app.space.as_ref() == Some(&self.space)
            && page.id == self.scope.page_id
            && page.space_id == self.space.id
            && app.pages.iter().any(|p| {
                p.id == page.id && p.space_id == page.space_id && p.archived == page.archived
            })
            && app
                .note_path(&self.scope)
                .is_ok_and(|path| path == self.path)
    }

    pub fn workspace(&self) -> Uuid {
        self.space.workspace_id
    }

    pub fn open(
        &self,
        client: nerveboard_client::Client,
        runtime: &tokio::runtime::Handle,
    ) -> LiveNote {
        LiveNote::open_blocks_persistent(
            client,
            runtime,
            if self.space.role.can_write() {
                nerveboard_live::BlockAccess::ReadWrite
            } else {
                nerveboard_live::BlockAccess::ReadOnly
            },
            self.scope.clone(),
            self.path.clone(),
        )
    }

    pub fn refresh_role(&mut self, role: Role, cx: &mut App) {
        if self.space.role == role {
            return;
        }
        self.space.role = role;
        let _ = self.owner.update(cx, |app, cx| {
            app.space = Some(self.space.clone());
            if let Some(space) = app
                .spaces
                .iter_mut()
                .find(|space| space.id == self.space.id)
            {
                space.role = role;
            }
            // These views cache their permission gates at construction.
            app.tasks = None;
            app.board = None;
            app.people = None;
            app.tools = None;
            cx.notify();
        });
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Section {
    Studio,
    Notes,
    Tasks,
    Board,
    Tools,
    People,
}

impl Desktop {
    fn cancel_task_link(&self, cx: &mut Context<Self>) {
        if self.section == Section::Tasks
            && let Some(tasks) = &self.tasks
        {
            tasks.update(cx, tasks::Tasks::cancel_link);
        }
    }

    fn set_section(&mut self, section: Section, cx: &mut Context<Self>) {
        if self.section == Section::Studio && section != Section::Studio {
            if let Some(panel) = &self.studio.task_panel {
                panel.update(cx, tasks::Tasks::cancel_link);
            }
            self.studio.close();
        }
        if section != Section::Tasks {
            self.cancel_task_link(cx);
        }
        self.section = section;
    }

    pub(crate) fn access_denied(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss(window, cx);
        self.reload_navigation(
            self.workspace.as_ref().map(|w| w.id),
            self.space.as_ref().map(|s| s.id),
            true,
            window,
            cx,
        );
    }

    pub fn reload(
        &mut self,
        workspace_id: Option<Uuid>,
        space_id: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reload_navigation(workspace_id, space_id, false, window, cx);
    }

    fn can_reload_navigation(&mut self, denied: bool, cx: &mut Context<Self>) -> bool {
        if self.can_leave(cx) {
            return true;
        }
        if denied {
            self.fail(
                "Недостаточно прав. После синхронизации заметки обновите списки.",
                cx,
            );
        }
        false
    }

    fn reload_navigation(
        &mut self,
        workspace_id: Option<Uuid>,
        space_id: Option<Uuid>,
        denied: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || !self.can_reload_navigation(denied, cx) {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        if self.space.as_ref().map(|space| space.id) != space_id {
            self.cancel_task_link(cx);
        }
        self.request(
            window,
            cx,
            async move {
                let workspaces = client.workspaces().await?;
                let workspace = workspaces
                    .iter()
                    .find(|w| Some(w.id) == workspace_id)
                    .or(workspaces.first())
                    .cloned();
                let spaces = match &workspace {
                    Some(workspace) => client.spaces(workspace.id).await?,
                    None => vec![],
                };
                let space = spaces
                    .iter()
                    .find(|s| Some(s.id) == space_id)
                    .or(spaces.first())
                    .cloned();
                let pages = match &space {
                    Some(space) => client.all_pages(space.id).await?,
                    None => vec![],
                };
                Ok((workspaces, workspace, spaces, space, pages))
            },
            move |app, (workspaces, workspace, spaces, space, pages), window, cx| {
                // A keystroke may have arrived while the HTTP request was in flight.
                if !app.can_reload_navigation(denied, cx) {
                    return;
                }
                app.workspaces = workspaces;
                app.workspace = workspace;
                app.spaces = spaces;
                app.set_space(space, pages, window, cx);
                if denied {
                    app.fail("Недостаточно прав. Список команд и роли обновлены.", cx);
                }
            },
        );
    }

    pub fn set_space(
        &mut self,
        space: Option<Space>,
        pages: Vec<Page>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Workspace navigation can also change scope when neither workspace has spaces.
        self.people = None;
        if self.section == Section::People || self.space != space {
            self.set_section(Section::Notes, cx);
        }
        if self.space != space {
            self.studio = Studio::default();
            self.editor = None;
            self.tasks = None;
            self.board = None;
            self.tools = None;
        }
        self.space = space;
        self.pages = pages;
        if self.section == Section::Studio {
            self.load_studio(window, cx);
            return;
        }
        let still_open = self.editor.as_ref().is_some_and(|editor| {
            self.pages
                .iter()
                .any(|page| page.id == editor.read(cx).page.id)
        });
        if !still_open {
            self.editor = None;
            if let Some(page) = self.pages.iter().find(|page| !page.archived).cloned() {
                self.open_page(page, window, cx);
            }
        }
        cx.notify();
    }

    fn note_path(&self, scope: &nerveboard_outbox::Scope) -> anyhow::Result<std::path::PathBuf> {
        let profile = crate::profile::Profile::new(&scope.server, scope.user_id);
        #[cfg(not(test))]
        return profile.note_outbox_path();
        // Headless shell fixtures must inject their own root, never consult device defaults.
        #[cfg(test)]
        self.test_data_dir
            .as_ref()
            .map(|root| profile.note_outbox_under(root))
            .ok_or_else(|| anyhow::anyhow!("Explicit headless test profile required."))
    }

    pub fn open_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if let Some(editor) = &self.editor
            && editor.read(cx).page.id == page.id
        {
            editor.update(cx, Editor::refresh_links);
            window.focus(&editor.focus_handle(cx), cx);
            self.set_section(Section::Notes, cx);
            cx.notify();
            return;
        }
        if !self.can_leave(cx) {
            return;
        }
        let (Some(client), Some(space), Some(user)) =
            (self.client.clone(), &self.space, &self.user)
        else {
            return;
        };
        if page.space_id != space.id {
            return;
        }
        let scope = nerveboard_outbox::Scope {
            server: client.server_url().to_owned(),
            user_id: user.id,
            page_id: page.id,
        };
        let path = match self.note_path(&scope) {
            Ok(path) => path,
            Err(error) => return self.fail(crate::describe_error(&error), cx),
        };
        let session = NoteSession {
            owner: cx.weak_entity(),
            scope,
            path,
            space: space.clone(),
        };
        let live = session.open(client.clone(), &self.runtime);
        let editor = cx.new(|cx| {
            let mut editor = Editor::new(
                page,
                space.role.can_write(),
                live,
                client,
                self.runtime.clone(),
                window,
                cx,
            );
            editor.session = Some(session);
            editor
        });
        cx.subscribe_in(
            &editor,
            window,
            |app, editor, event: &OpenIssue, window, cx| {
                if app.editor.as_ref() == Some(editor)
                    && app.section == Section::Notes
                    && app.space.as_ref().map(|s| s.id) == Some(editor.read(cx).page.space_id)
                {
                    app.switch(Section::Tasks, Some(event.0), window, cx);
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &editor,
            window,
            |app, editor, change: &PageChanged, _, cx| {
                if app.editor.as_ref() == Some(editor) {
                    app.remember_page(&change.0);
                    cx.notify();
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &editor,
            window,
            |app, editor, action: &PageAction, window, cx| {
                if app.editor.as_ref() == Some(editor) && app.section == Section::Notes {
                    let id = editor.read(cx).page.id;
                    let form = match action {
                        PageAction::Rename => Form::RenamePage(id),
                        PageAction::Archive => Form::ArchivePage(id),
                    };
                    app.show_form(form, window, cx);
                }
            },
        )
        .detach();
        self.error = None;
        self.set_section(Section::Notes, cx);
        window.focus(&editor.focus_handle(cx), cx);
        self.studio.remember(&editor.read(cx).page);
        self.editor = Some(editor);
        cx.notify();
    }

    pub(super) fn remember_page(&mut self, page: &Page) {
        if let Some(previous) = self.pages.iter_mut().find(|item| item.id == page.id) {
            self.studio.page_changed();
            previous.title.clone_from(&page.title);
            previous.archived = page.archived;
            previous.revision = previous.revision.max(page.revision);
        }
    }

    pub fn show_people(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.can_leave(cx) {
            return;
        }
        let (Some(client), Some(workspace), Some(me)) = (&self.client, &self.workspace, &self.user)
        else {
            return;
        };
        if let Some(people) = &self.people {
            people.update(cx, people::People::refresh);
        } else {
            let people = cx.new(|cx| {
                people::People::new(
                    client.clone(),
                    workspace.clone(),
                    self.space.clone(),
                    me.clone(),
                    self.runtime.clone(),
                    window,
                    cx,
                )
            });
            cx.subscribe_in(&people, window, Self::team_role_changed)
                .detach();
            cx.subscribe_in(
                &people,
                window,
                |app, source, _: &people::AccessDenied, window, cx| {
                    if app.people.as_ref() == Some(source)
                        && !app.busy
                        && app.section == Section::People
                        && app.dialog.is_none()
                        && app.settings.is_none()
                    {
                        app.access_denied(window, cx);
                    }
                },
            )
            .detach();
            self.people = Some(people);
        }
        self.set_section(Section::People, cx);
        self.error = None;
        cx.notify();
    }

    fn team_role_changed(
        &mut self,
        source: &Entity<people::People>,
        change: &people::TeamRoleChanged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(space) = &mut self.space else {
            return;
        };
        if self.people.as_ref() != Some(source) || space.id != change.id {
            return;
        }
        if space.role.can_write() != change.role.can_write() {
            // A change to read-only access requires rebuilding the open editors.
            let workspace = space.workspace_id;
            self.reload(Some(workspace), Some(change.id), window, cx);
            return;
        }
        space.role = change.role;
        if let Some(entry) = self.spaces.iter_mut().find(|s| s.id == change.id) {
            entry.role = change.role;
        }
        if let Some(dialog) = &mut self.dialog {
            dialog.update_team_role(change.role);
        }
        cx.notify();
    }

    fn switch(
        &mut self,
        section: Section,
        linked_issue: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.section == Section::Studio && section == Section::Studio {
            return self.return_to_studio(window, cx);
        }
        if self.busy || section == self.section || !self.can_leave(cx) {
            return;
        }
        let (Some(client), Some(space)) = (&self.client, &self.space) else {
            return;
        };
        let runtime = &self.runtime;
        match section {
            Section::Studio => self.load_studio(window, cx),
            Section::Tasks => {
                let tasks = self.tasks.get_or_insert_with(|| {
                    cx.new(|_| tasks::Tasks::new(client.clone(), space, runtime.clone()))
                });
                if let Err(message) =
                    tasks.update(cx, |tasks, cx| tasks.show(linked_issue, window, cx))
                {
                    return self.fail(message, cx);
                }
            }
            Section::Board if self.board.is_none() => {
                let board = cx.new(|cx| {
                    board::Board::new(client.clone(), space.clone(), runtime.clone(), window, cx)
                });
                cx.subscribe_in(
                    &board,
                    window,
                    |app, board, event: &OpenIssue, window, cx| {
                        if app.section == Section::Board && app.board.as_ref() == Some(board) {
                            app.switch(Section::Tasks, Some(event.0), window, cx);
                        }
                    },
                )
                .detach();
                self.board = Some(board);
            }
            Section::Board => {
                if let Some(board) = &self.board {
                    board.update(cx, board::Board::refresh);
                }
            }
            Section::Tools if self.tools.is_none() => {
                let Some(user) = &self.user else { return };
                self.tools = Some(cx.new(|cx| {
                    tools::Tools::new(
                        crate::profile::Profile::new(client.server_url(), user.id),
                        client.clone(),
                        space.clone(),
                        runtime.clone(),
                        window,
                        cx,
                    )
                }));
            }
            Section::Notes => {
                if let Some(editor) = &self.editor {
                    editor.update(cx, Editor::refresh_links);
                    window.focus(&editor.focus_handle(cx), cx);
                } else if let Some(page) = self.pages.iter().find(|page| !page.archived).cloned() {
                    return self.open_page(page, window, cx);
                }
            }
            _ => {}
        }
        self.set_section(section, cx);
        self.error = None;
        cx.notify();
    }

    pub fn shell(&self, user: &User, cx: &Context<Self>) -> Div {
        let main = column()
            .flex_1()
            .min_w_0()
            .h_full()
            .when(self.dialog.is_none() && self.settings.is_none(), |this| {
                this.when_some(self.error.as_deref(), |this, error| {
                    this.child(
                        row()
                            .mx_4()
                            .mt_2()
                            .gap_1()
                            .child(
                                div().flex_1().child(
                                    warning(error)
                                        .id("shell-error")
                                        .test_support()
                                        .aria_label(error.to_owned()),
                                ),
                            )
                            .child(icon_button("dismiss-error", Glyph::X, "Закрыть").on_click(
                                cx.listener(|app, _, _, cx| {
                                    app.error = None;
                                    cx.notify();
                                }),
                            )),
                    )
                })
            })
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.content(cx)),
            );
        row()
            .size_full()
            .child(self.sidebar(user, cx))
            .child(main)
            .when_some(self.studio.task_panel.clone(), |shell, panel| {
                shell.child(panel)
            })
    }

    fn sidebar(&self, user: &User, cx: &Context<Self>) -> Div {
        let workspace = self.workspace.as_ref();
        let name = workspace.map(|w| w.name.as_str()).unwrap_or("Nervboard");
        let workspace_hint = format!("Сменить рабочую область ({name})");
        let switcher = control("workspaces", workspace_hint.clone())
            .tooltip(move |window, cx| {
                Tooltip::new(workspace_hint.clone())
                    .max_w(px(340.))
                    .build(window, cx)
            })
            .test_support()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .h(px(40.))
            .rounded(px(6.))
            .px(px(4.))
            .gap(px(6.))
            .hover(|s| s.bg(rgb(HOVER)))
            .active(|s| s.bg(rgb(LINE)))
            .child(logo(24.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name.to_owned()),
            )
            .child(icon(Glyph::ChevronDown, 12.).text_color(rgb(MUTED)))
            .on_click(
                cx.listener(|app, _, window, cx| app.show_form(Form::SwitchWorkspace, window, cx)),
            );
        let brand = row().h(px(60.)).flex_none().child(switcher).child(
            icon_button("refresh", Glyph::RefreshCw, "Обновить списки")
                .text_color(rgb(MUTED))
                .loading(self.busy && self.dialog.is_none())
                .on_click(cx.listener(|app, _, window, cx| {
                    app.reload(
                        app.workspace.as_ref().map(|w| w.id),
                        app.space.as_ref().map(|s| s.id),
                        window,
                        cx,
                    );
                })),
        );
        let current_space = self.space.as_ref().map(|s| s.id);
        let spaces = column()
            .id("space-list")
            .flex_none()
            .max_h(px(102.))
            .overflow_y_scroll()
            .children(self.spaces.iter().enumerate().map(|(idx, space)| {
                let workspace_id = space.workspace_id;
                let id = space.id;
                let selected = current_space == Some(id);
                row()
                    .flex_none()
                    .gap(px(4.))
                    .child(
                        div().min_w_0().flex_1().child(
                            list_item(("space", idx), Glyph::Folder, &space.name, false)
                                .test_support()
                                .when(selected, |item| {
                                    item.font_weight(FontWeight::SEMIBOLD)
                                        .aria_selected(true)
                                        .child(icon(Glyph::Check, 14.).text_color(rgb(ACCENT)))
                                })
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    if app.space.as_ref().map(|s| s.id) != Some(id) {
                                        app.reload(Some(workspace_id), Some(id), window, cx);
                                    }
                                })),
                        ),
                    )
                    .when(selected && space.role.can_manage(), |row| {
                        row.child(self.form_button("team", Form::SpaceMembers, cx))
                    })
            }));
        let current_page = self.editor.as_ref().map(|editor| editor.read(cx).page.id);
        let sections = [
            (Section::Studio, "nav-studio", "Студия", Glyph::Layers),
            (Section::Tasks, "nav-tasks", "Задачи", Glyph::SquareCheck),
            (Section::Board, "nav-board", "Доска", Glyph::PanelsTopLeft),
            (Section::Tools, "nav-tools", "Инструменты", Glyph::Blocks),
        ];
        let lists = column()
            .id("navigation")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .when_some(workspace, |this, w| {
                this.child(
                    row()
                        .flex_none()
                        .justify_between()
                        .h(px(32.))
                        .pl_2()
                        .child(caption("Пространства").font_weight(FontWeight::MEDIUM))
                        .when(w.role.can_manage(), |row| {
                            row.child(self.form_button("new-space", Form::Space, cx))
                        }),
                )
                .child(spaces)
            })
            .when_some(self.space.as_ref(), |this, space| {
                this.child(
                    column()
                        .mt(px(12.))
                        .pt(px(12.))
                        .border_t_1()
                        .border_color(rgb(LINE))
                        .flex_none()
                        .children(sections.into_iter().map(|(section, id, label, glyph)| {
                            self.section_item(section, id, label, glyph, cx)
                        }))
                        .child(
                            row()
                                .gap(px(4.))
                                .mt(px(12.))
                                .child(div().flex_1().min_w_0().child(self.section_item(
                                    Section::Notes,
                                    "nav-notes",
                                    "Заметки",
                                    Glyph::NotebookText,
                                    cx,
                                )))
                                .when(space.role.can_write(), |row| {
                                    row.child(self.form_button("new-page", Form::Page, cx))
                                }),
                        )
                        .child(
                            column()
                                .pl(px(12.))
                                .children(self.page_items(false, current_page, cx))
                                .when(self.pages.iter().any(|page| page.archived), |notes| {
                                    notes
                                        .child(caption("Архив заметок").ml_2().mt_4().mb_1())
                                        .children(self.page_items(true, current_page, cx))
                                }),
                        ),
                )
            });
        let contact = format!("{}\n{}", user.display_name, user.email);
        let account = row()
            .border_t_1()
            .border_color(rgb(LINE))
            .flex_none()
            .py_3()
            .gap(px(4.))
            .pl_1()
            .child(avatar(&user.display_name, 30.))
            .child(
                div()
                    .id("account")
                    .flex_1()
                    .min_w_0()
                    .ml_1()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .tooltip(move |window, cx| {
                        Tooltip::new(contact.clone())
                            .max_w(px(340.))
                            .build(window, cx)
                    })
                    .child(user.display_name.clone()),
            )
            .child(
                icon_button("settings", Glyph::Settings, "Настройки")
                    .disabled(self.busy)
                    .on_click(cx.listener(|app, _, window, cx| app.open_settings(window, cx))),
            )
            .child(
                icon_button("logout", Glyph::LogOut, "Выйти из аккаунта")
                    .disabled(self.busy)
                    .on_click(cx.listener(|app, _, window, cx| app.logout(window, cx))),
            );
        column()
            .flex_none()
            .w(px(232.))
            .h_full()
            .text_size(px(13.))
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(LINE))
            .px(px(12.))
            .child(brand)
            .child(lists)
            .when_some(workspace, |this, workspace| {
                this.child(
                    row()
                        .gap_1()
                        .flex_none()
                        .mt_2()
                        .mb_2()
                        .child(
                            div().flex_1().min_w_0().child(
                                list_item(
                                    "nav-people",
                                    Glyph::Users,
                                    "Участники и роли",
                                    self.section == Section::People,
                                )
                                .test_support()
                                .on_click(
                                    cx.listener(|app, _, window, cx| app.show_people(window, cx)),
                                ),
                            ),
                        )
                        .when(workspace.role.can_manage(), |this| {
                            this.child(self.form_button(
                                "workspace-team",
                                Form::WorkspaceMembers,
                                cx,
                            ))
                        }),
                )
            })
            .child(account)
    }

    fn page_items(
        &self,
        archived: bool,
        current_page: Option<Uuid>,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let key = if archived { "archived-page" } else { "page" };
        self.pages
            .iter()
            .enumerate()
            .filter(|(_, page)| page.archived == archived)
            .map(|(idx, page)| {
                let page = page.clone();
                list_item(
                    (key, idx),
                    Glyph::FileText,
                    &page.title,
                    current_page == Some(page.id) && self.section == Section::Notes,
                )
                .test_support()
                .on_click(
                    cx.listener(move |app, _, window, cx| app.open_page(page.clone(), window, cx)),
                )
                .into_any_element()
            })
            .collect()
    }

    fn form_button(&self, id: &'static str, form: Form, cx: &Context<Self>) -> Button {
        let glyph = match form {
            Form::WorkspaceMembers | Form::SpaceMembers => Glyph::UserPlus,
            _ => Glyph::Plus,
        };
        icon_button(id, glyph, form.title())
            .text_color(rgb(MUTED))
            .disabled(self.busy)
            .on_click(cx.listener(move |app, _, window, cx| app.show_form(form, window, cx)))
    }

    fn section_item(
        &self,
        section: Section,
        id: &'static str,
        label: &'static str,
        glyph: Glyph,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let active =
            section == self.section && (section != Section::Notes || self.editor.is_none());
        list_item(id, glyph, label, active)
            .test_support()
            .font_weight(FontWeight::MEDIUM)
            .on_click(cx.listener(move |app, _, window, cx| app.switch(section, None, window, cx)))
    }

    fn content(&self, cx: &Context<Self>) -> AnyElement {
        let view = match self.section {
            Section::Studio => return self.studio_view(cx),
            Section::Notes => self.editor.clone().map(IntoElement::into_any_element),
            Section::Tasks => self.tasks.clone().map(IntoElement::into_any_element),
            Section::Board => self.board.clone().map(IntoElement::into_any_element),
            Section::Tools => self.tools.clone().map(IntoElement::into_any_element),
            Section::People => self.people.clone().map(IntoElement::into_any_element),
        };
        if let Some(view) = view {
            return div().size_full().child(view).into_any_element();
        }
        if self.busy && self.dialog.is_none() {
            return row()
                .size_full()
                .justify_center()
                .gap_2()
                .child(Spinner::new())
                .child("Загрузка…")
                .into_any_element();
        }
        let (title, text, action) = if let Some(space) = &self.space {
            (
                "Заметок пока нет",
                if space.role.can_write() {
                    "Запишите план встречи или решения команды."
                } else {
                    "Здесь появятся заметки участников пространства."
                },
                space.role.can_write().then_some(Form::Page),
            )
        } else if let Some(workspace) = &self.workspace {
            (
                "Пространств пока нет",
                if workspace.role.can_manage() {
                    "Создайте пространство для команды или проекта."
                } else {
                    "Попросите администратора добавить вас в пространство."
                },
                workspace.role.can_manage().then_some(Form::Space),
            )
        } else {
            (
                "Первая рабочая область",
                "Здесь вы сможете пригласить коллег и создать пространства для проектов.",
                Some(Form::Workspace),
            )
        };
        column()
            .size_full()
            .justify_center()
            .items_center()
            .gap_3()
            .child(
                div()
                    .font_family("Georgia")
                    .text_size(px(30.))
                    .line_height(px(38.))
                    .child(title),
            )
            .child(
                div()
                    .max_w(px(390.))
                    .text_center()
                    .line_height(px(21.))
                    .text_color(rgb(MUTED))
                    .child(text),
            )
            .when_some(action, |this, form| {
                this.child(
                    Button::new("empty-create")
                        .primary()
                        .mt_2()
                        .label(form.title())
                        .disabled(self.busy)
                        .on_click(
                            cx.listener(move |app, _, window, cx| app.show_form(form, window, cx)),
                        ),
                )
            })
            .into_any_element()
    }
}

pub fn list_item(
    id: impl Into<ElementId>,
    glyph: Glyph,
    text: &str,
    active: bool,
) -> Stateful<Div> {
    let title = SharedString::from(text.to_owned());
    control(id, text.to_owned())
        .flex()
        .items_center()
        .w_full()
        .h(px(34.))
        .flex_none()
        .rounded(px(6.))
        .px_2()
        .gap(px(9.))
        .aria_selected(active)
        .when(title.chars().count() > 14, |item| {
            item.tooltip(move |window, cx| {
                Tooltip::new(title.clone())
                    .max_w(px(340.))
                    .build(window, cx)
            })
        })
        .active(|s| s.bg(rgb(LINE)))
        .when(!active, |this| this.hover(|s| s.bg(rgb(HOVER))))
        .when(active, |s| {
            s.bg(rgb(TINT))
                .text_color(rgb(ACCENT))
                .font_weight(FontWeight::SEMIBOLD)
        })
        .child(icon(glyph, 16.).text_color(rgb(if active { ACCENT } else { MUTED })))
        .child(div().flex_1().min_w_0().truncate().child(text.to_owned()))
}
