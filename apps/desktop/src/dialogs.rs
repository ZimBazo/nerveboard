use gpui::{prelude::*, *};
use gpui_kit::TestSupportExt;
use gpui_kit::component::{
    Disableable, FocusTrapElement,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
};
use nerveboard_core::{AddMember, ApiError, Member, Role};
use uuid::Uuid;

use crate::{Desktop, shell::list_item, ui::*};

#[derive(Clone, Copy, PartialEq)]
pub enum Form {
    SwitchWorkspace,
    Workspace,
    Space,
    Page,
    RenamePage(Uuid),
    ArchivePage(Uuid),
    WorkspaceMembers,
    SpaceMembers,
}

impl Form {
    pub fn title(self) -> &'static str {
        match self {
            Self::SwitchWorkspace => "Рабочие области",
            Self::Workspace => "Создать рабочую область",
            Self::Space => "Создать пространство",
            Self::Page => "Создать заметку",
            Self::RenamePage(_) => "Переименовать заметку",
            Self::ArchivePage(_) => "Переместить заметку в архив",
            Self::WorkspaceMembers => "Пригласить в компанию",
            Self::SpaceMembers => "Пригласить в команду",
        }
    }

    fn members(self) -> bool {
        matches!(self, Self::WorkspaceMembers | Self::SpaceMembers)
    }
}

pub struct Dialog {
    form: Form,
    input: Entity<InputState>,
    members: Vec<Member>,
    role: Role,
    actor: Role,
}

impl Dialog {
    pub(crate) fn manages_access(&self) -> bool {
        self.form.members() || self.form == Form::Space
    }

    pub(crate) fn update_team_role(&mut self, role: Role) {
        if self.form == Form::SpaceMembers {
            self.actor = role;
            if !role.can_manage_role(self.role) {
                self.role = Role::Member;
            }
        }
    }
}

impl Desktop {
    pub fn show_form(&mut self, form: Form, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || (!form.members() && !self.can_leave(cx)) {
            return;
        }
        let actor = if form == Form::SpaceMembers {
            self.space.as_ref().map(|s| s.role)
        } else {
            self.workspace.as_ref().map(|w| w.role)
        }
        .unwrap_or(Role::Viewer);
        let title = match form {
            Form::RenamePage(id) | Form::ArchivePage(id) => {
                let Some(editor) = self.editor.as_ref().map(|editor| editor.read(cx)) else {
                    return;
                };
                if editor.page.id != id || !editor.can_edit() {
                    return;
                }
                editor.page.title.clone()
            }
            _ => String::new(),
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(title));
        cx.subscribe_in(&input, window, |app, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                app.submit(window, cx);
            }
        })
        .detach();
        if self.dialog.is_none() {
            self.return_focus = window.focused(cx);
        }
        if form == Form::SwitchWorkspace
            || matches!(form, Form::ArchivePage(_))
            || (form.members() && !actor.can_manage())
        {
            window.focus(&self.dialog_focus, cx);
        } else {
            window.focus(&input.focus_handle(cx), cx);
        }
        self.dialog = Some(Dialog {
            form,
            input,
            members: vec![],
            role: Role::Member,
            actor,
        });
        self.error = None;
        cx.notify();
        if form.members()
            && let Some(client) = self.client.clone()
        {
            let scope = if form == Form::SpaceMembers {
                self.space.as_ref().map(|s| s.id)
            } else {
                self.workspace.as_ref().map(|w| w.id)
            };
            let Some(id) = scope else {
                return;
            };
            self.request(
                window,
                cx,
                async move {
                    if form == Form::SpaceMembers {
                        client.space_members(id).await
                    } else {
                        client.workspace_members(id).await
                    }
                },
                |app, members, _, _| {
                    if let Some(dialog) = &mut app.dialog {
                        dialog.members = members;
                    }
                },
            );
        }
    }

    pub(crate) fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.dialog = None;
        self.settings = None;
        self.error = None;
        if self.section == crate::shell::Section::Studio {
            // A successful form submission may still navigate away in this update.
            cx.defer_in(window, Self::refresh_studio_access);
        }
        if let Some(trigger) = self.return_focus.take().filter(|f| f.is_rendered(window)) {
            window.focus(&trigger, cx);
        } else if self.section == crate::shell::Section::Notes
            && let Some(editor) = &self.editor
        {
            window.focus(&editor.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let (Some(dialog), Some(client)) = (&self.dialog, self.client.clone()) else {
            return;
        };
        let value = dialog.input.read(cx).value().trim().to_owned();
        let form = dialog.form;
        if let Form::ArchivePage(id) = form {
            return self.update_note(id, None, window, cx);
        }
        if form.members() {
            if !dialog.actor.can_manage_role(dialog.role) {
                return self.fail("У вас нет прав на назначение этой роли.", cx);
            }
            return self.add_member(form, dialog.role, value, window, cx);
        }
        if value.is_empty() {
            return self.fail("Введите название.", cx);
        }
        let limit = if matches!(form, Form::Page | Form::RenamePage(_)) {
            250
        } else {
            100
        };
        if value.chars().count() > limit {
            return self.fail(format!("Сократите название до {limit} символов."), cx);
        }
        if !self.can_leave(cx) {
            return;
        }
        match form {
            Form::RenamePage(id) => self.update_note(id, Some(value), window, cx),
            Form::Workspace => self.request(
                window,
                cx,
                async move { client.create_workspace(&value).await },
                |app, workspace, window, cx| {
                    app.dismiss(window, cx);
                    app.workspaces.push(workspace.clone());
                    app.workspace = Some(workspace);
                    app.spaces.clear();
                    app.set_space(None, vec![], window, cx);
                },
            ),
            Form::Space => {
                let Some(id) = self.workspace.as_ref().map(|w| w.id) else {
                    return;
                };
                self.request(
                    window,
                    cx,
                    async move { client.create_space(id, &value).await },
                    |app, space, window, cx| {
                        app.dismiss(window, cx);
                        app.spaces.push(space.clone());
                        app.set_space(Some(space), vec![], window, cx);
                    },
                );
            }
            Form::Page => {
                let Some(id) = self.space.as_ref().map(|s| s.id) else {
                    return;
                };
                self.request(
                    window,
                    cx,
                    async move { client.create_page(id, &value).await },
                    |app, page, window, cx| {
                        app.dismiss(window, cx);
                        app.pages.push(page.clone());
                        app.open_page(page, window, cx);
                    },
                );
            }
            _ => {}
        }
    }

    fn update_note(
        &mut self,
        id: Uuid,
        title: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_leave(cx) {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.request(
            window,
            cx,
            async move {
                match title {
                    Some(title) => client.rename_page(id, &title).await,
                    None => client.archive_page(id).await,
                }
            },
            |app, page, window, cx| {
                app.remember_page(&page);
                if let Some(editor) = &app.editor
                    && editor.read(cx).page.id == page.id
                {
                    editor.update(cx, |editor, cx| editor.set_metadata(&page, cx));
                }
                app.dismiss(window, cx);
            },
        );
    }

    fn add_member(
        &mut self,
        form: Form,
        role: Role,
        email: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !email.contains('@') {
            return self.fail("Введите почту зарегистрированного пользователя.", cx);
        }
        let (Some(workspace), Some(client)) = (&self.workspace, self.client.clone()) else {
            return;
        };
        let workspace_id = workspace.id;
        let manage = workspace.role.can_manage();
        let space = if form == Form::SpaceMembers {
            self.space.as_ref().map(|s| s.id)
        } else {
            None
        };
        let req = AddMember { email, role };
        self.request(
            window,
            cx,
            async move {
                let Some(space_id) = space else {
                    return client.add_workspace_member(workspace_id, &req).await;
                };
                // A space administrator must never be granted workspace administration implicitly.
                let mut joined = false;
                if manage {
                    let parent_role = if req.role == Role::Viewer {
                        Role::Viewer
                    } else {
                        Role::Member
                    };
                    let parent = AddMember {
                        email: req.email.clone(),
                        role: parent_role,
                    };
                    match client.add_workspace_member(workspace_id, &parent).await {
                        Ok(_) => joined = true,
                        Err(error)
                            if error
                                .downcast_ref::<ApiError>()
                                .is_some_and(|e| e.code == "already_member") => {}
                        Err(error) => return Err(error),
                    }
                }
                match client.add_space_member(space_id, &req).await {
                    Err(_) if joined => anyhow::bail!(
                        "Участник добавлен в компанию. Повторите добавление в команду."
                    ),
                    Err(error)
                        if !manage
                            && error
                                .downcast_ref::<ApiError>()
                                .is_some_and(|e| e.code == "user_not_found") =>
                    {
                        anyhow::bail!("Сначала добавьте человека в компанию.")
                    }
                    result => result,
                }
            },
            |app, member, window, cx| {
                if app.section == crate::shell::Section::People {
                    app.show_people(window, cx);
                }
                if let Some(dialog) = &mut app.dialog {
                    dialog.members.insert(0, member);
                    dialog
                        .input
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    window.focus(&dialog.input.focus_handle(cx), cx);
                }
            },
        );
    }

    pub fn modal(&self, dialog: &Dialog, cx: &Context<Self>) -> impl IntoElement + use<> {
        let form = dialog.form;
        let panel = column()
            .w(px(if form.members() { 500. } else { 432. }))
            .gap(px(20.))
            .p(px(24.))
            .bg(rgb(PAPER))
            .rounded(px(12.))
            .shadow_md()
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(form.title()),
                    )
                    .child(
                        icon_button("close-dialog", Glyph::X, "Закрыть")
                            .disabled(self.busy)
                            .on_click(cx.listener(|app, _, window, cx| app.dismiss(window, cx))),
                    ),
            )
            .when_some(self.error.as_deref(), |this, error| {
                this.child(warning(error))
            })
            .map(|this| match form {
                Form::SwitchWorkspace => this.child(self.workspace_picker(cx)),
                _ if form.members() => this.child(self.member_form(dialog, cx)),
                _ => this
                    .when(matches!(form, Form::ArchivePage(_)), |this| {
                        this.child(
                            column()
                                .gap_1()
                                .child(
                                    div()
                                        .truncate()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(dialog.input.read(cx).value()),
                                )
                                .child(caption(
                                    "В архиве заметку можно прочитать. Текст и ссылки сохранятся.",
                                )),
                        )
                    })
                    .when(!matches!(form, Form::ArchivePage(_)), |this| {
                        let label = match form {
                            Form::Workspace => "Название компании или команды",
                            Form::Space => "Название проекта или команды",
                            _ => "Заголовок заметки",
                        };
                        this.child(
                            column().gap(px(6.)).child(caption(label)).child(
                                Input::new(&dialog.input)
                                    .id("create-name")
                                    .readonly(self.busy)
                                    .aria_label(label),
                            ),
                        )
                    })
                    .child(
                        row()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("cancel")
                                    .ghost()
                                    .label("Отмена")
                                    .disabled(self.busy)
                                    .on_click(
                                        cx.listener(|app, _, window, cx| app.dismiss(window, cx)),
                                    ),
                            )
                            .child(
                                Button::new("create-submit")
                                    .primary()
                                    .label(match form {
                                        Form::RenamePage(_) => "Сохранить",
                                        Form::ArchivePage(_) => "В архив",
                                        _ => "Создать",
                                    })
                                    .loading(self.busy)
                                    .on_click(
                                        cx.listener(|app, _, window, cx| app.submit(window, cx)),
                                    ),
                            ),
                    ),
            })
            .capture_key_down(cx.listener(|app, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    app.dismiss(window, cx);
                }
            }))
            .focus_trap("dialog", &self.dialog_focus);
        row()
            .absolute()
            .inset_0()
            .occlude()
            .justify_center()
            .bg(rgba(SCRIM))
            .child(panel)
    }

    fn workspace_picker(&self, cx: &Context<Self>) -> Div {
        let current = self.workspace.as_ref().map(|w| w.id);
        column()
            .gap_3()
            .child(
                column()
                    .id("workspace-list")
                    .max_h(px(280.))
                    .overflow_y_scroll()
                    .gap_1()
                    .children(self.workspaces.iter().enumerate().map(|(idx, workspace)| {
                        let id = workspace.id;
                        list_item(
                            ("workspace", idx),
                            Glyph::Building2,
                            &workspace.name,
                            current == Some(id),
                        )
                        .test_support()
                        .child(caption(role_label(workspace.role)))
                        .on_click(cx.listener(
                            move |app, _, window, cx| {
                                app.dismiss(window, cx);
                                if current != Some(id) {
                                    app.reload(Some(id), None, window, cx);
                                }
                            },
                        ))
                    })),
            )
            .child(
                Button::new("new-workspace")
                    .icon(icon(Glyph::Plus, 15.))
                    .label(Form::Workspace.title())
                    .on_click(
                        cx.listener(|app, _, window, cx| {
                            app.show_form(Form::Workspace, window, cx)
                        }),
                    ),
            )
    }

    fn member_form(&self, dialog: &Dialog, cx: &Context<Self>) -> Div {
        let in_space = dialog.form == Form::SpaceMembers;
        let title = if in_space {
            self.space.as_ref().map(|s| &s.name)
        } else {
            self.workspace.as_ref().map(|w| &w.name)
        };
        let hint = if !in_space {
            "Доступ к каждой команде выдаётся отдельно."
        } else if self.workspace.as_ref().is_some_and(|w| w.role.can_manage()) {
            "Если пользователя ещё нет в компании, добавим его и туда."
        } else {
            "Добавить можно только участника компании."
        };
        let roles = [Role::Member, Role::Viewer, Role::Admin];
        column()
            .gap_3()
            .when_some(title, |this, name| {
                this.child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.clone()),
                )
            })
            .when(dialog.actor.can_manage(), |this| {
                this.child(caption(hint))
                    .child(caption("Электронная почта"))
                    .child(
                        row()
                            .gap_2()
                            .child(
                                div().flex_1().child(
                                    Input::new(&dialog.input)
                                        .id("member-email")
                                        .aria_label("Электронная почта")
                                        .readonly(self.busy),
                                ),
                            )
                            .child(
                                Button::new("member-submit")
                                    .primary()
                                    .label("Добавить")
                                    .loading(self.busy)
                                    .on_click(
                                        cx.listener(|app, _, window, cx| app.submit(window, cx)),
                                    ),
                            ),
                    )
                    .child(
                        row().gap_1().children(
                            roles
                                .into_iter()
                                .filter(|r| dialog.actor.can_manage_role(*r))
                                .map(|role| {
                                    tab(role.as_str(), role_label(role), dialog.role == role)
                                        .disabled(self.busy)
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            if let Some(dialog) = &mut app.dialog {
                                                dialog.role = role;
                                                cx.notify();
                                            }
                                        }))
                                }),
                        ),
                    )
            })
            .child(
                column()
                    .id("members")
                    .max_h(px(176.))
                    .overflow_y_scroll()
                    .children(dialog.members.iter().map(|member| {
                        row()
                            .py_2()
                            .gap_2()
                            .border_t_1()
                            .border_color(rgb(LINE))
                            .flex_none()
                            .child(avatar(&member.user.display_name, 32.))
                            .child(
                                column()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().child(member.user.display_name.clone()))
                                    .child(caption(member.user.email.clone()).truncate()),
                            )
                            .child(caption(role_label(member.role)))
                    })),
            )
    }
}
