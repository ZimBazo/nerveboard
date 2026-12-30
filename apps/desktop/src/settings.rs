mod bot;
mod local;
use crate::{Desktop, dialogs::Form, shell::list_item, ui::*};
use gpui::{prelude::*, *};
use gpui_kit::{
    TestSupportExt,
    component::{
        Disableable, FocusTrapElement,
        button::{Button, ButtonVariants},
    },
};
use nerveboard_core::User;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Profile,
    Connection,
    Teams,
    Bot,
    Mods,
    Data,
}

pub(crate) struct Settings {
    tab: Tab,
    verified: bool,
    bot: bot::Form,
    local: local::Local,
}

fn field(id: &'static str, label: &str, value: &str) -> impl IntoElement + use<> {
    row()
        .flex_none()
        .items_start()
        .gap(px(16.))
        .child(caption(label.to_owned()).w(px(144.)).flex_none().pt(px(2.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .id(id)
                .test_support()
                .aria_label(value.to_owned())
                .child(value.to_owned()),
        )
}

impl Desktop {
    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.dialog.is_some() {
            return;
        }
        let (Some(client), Some(user)) = (&self.client, &self.user) else {
            return;
        };
        let profile = crate::profile::Profile::new(client.server_url(), user.id);
        self.settings = Some(Settings {
            local: local::Local::new(profile.clone(), window, cx),
            bot: bot::Form::new(profile, window, cx),
            tab: Tab::Profile,
            verified: false,
        });
        self.error = None;
        self.return_focus = window.focused(cx);
        window.focus(&self.dialog_focus, cx);
        cx.notify();
    }

    fn check_connection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(client), Some(settings)) = (self.client.clone(), &mut self.settings) else {
            return;
        };
        settings.verified = false;
        self.request(
            window,
            cx,
            async move {
                client
                    .health()
                    .await
                    .map_err(|_| anyhow::anyhow!("Сервер не подтвердил доступность."))
            },
            |app, (), _, _| {
                if let Some(settings) = &mut app.settings {
                    settings.verified = true;
                }
            },
        );
    }

    pub(crate) fn settings_panel(
        &self,
        settings: &Settings,
        user: &User,
        cx: &Context<Self>,
    ) -> Div {
        let tab = settings.tab;
        let nav = |id, glyph, title, target| {
            list_item(id, glyph, title, tab == target)
                .test_support()
                .on_click(cx.listener(move |app, _, window, cx| {
                    if !app.busy
                        && let Some(s) = &mut app.settings
                    {
                        s.tab = target;
                        match target {
                            Tab::Mods => app.refresh_mods(None, window, cx),
                            Tab::Data => app.refresh_data(window, cx),
                            _ => {}
                        }
                        app.error = None;
                        cx.notify();
                    }
                }))
        };
        let company = self.workspace.as_ref();
        let manage = company.is_some_and(|w| w.role.can_manage());
        let sidebar = column()
            .h_full()
            .w(px(216.))
            .flex_none()
            .bg(rgb(PANEL))
            .rounded_l(px(12.))
            .p_4()
            .gap(px(2.))
            .text_size(px(13.))
            .child(
                div()
                    .text_size(px(17.))
                    .pl_2()
                    .pt_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Настройки"),
            )
            .child(caption("Личные").px_2().mt_5().mb_1())
            .child(nav(
                "settings-profile",
                Glyph::User,
                "Профиль",
                Tab::Profile,
            ))
            .child(nav(
                "settings-connection",
                Glyph::Link2,
                "Подключение",
                Tab::Connection,
            ))
            .child(nav("settings-bot", Glyph::Bot, "NervBot", Tab::Bot))
            .child(nav("settings-mods", Glyph::Puzzle, "Мои моды", Tab::Mods))
            .child(nav("settings-data", Glyph::Folder, "Данные", Tab::Data))
            .when(manage, |this| {
                this.child(caption("Компания").px_2().mt_5().mb_1())
                    .child(
                        list_item("settings-people", Glyph::Users, "Участники и роли", false)
                            .test_support()
                            .on_click(cx.listener(|app, _, window, cx| {
                                if app.busy || !app.can_leave(cx) {
                                    return;
                                }
                                app.dismiss(window, cx);
                                app.people = None;
                                app.show_people(window, cx);
                            })),
                    )
                    .child(nav("settings-teams", Glyph::Folder, "Команды", Tab::Teams))
            });
        let title = match tab {
            Tab::Profile => "Профиль",
            Tab::Connection => "Подключение",
            Tab::Teams => "Команды",
            Tab::Bot => "NervBot",
            Tab::Mods => "Мои моды",
            Tab::Data => "Данные",
        };
        let content = column()
            .id("settings-body")
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .gap(px(20.));
        let switch_hint = "Чтобы сменить сервер, выйдите из аккаунта и откройте «Настройки подключения» на экране входа.";
        let body = match tab {
            Tab::Profile => content
                .child(
                    row()
                        .flex_none()
                        .gap(px(12.))
                        .pb(px(20.))
                        .border_b_1()
                        .border_color(rgb(LINE))
                        .child(avatar(&user.display_name, 40.))
                        .child(
                            div()
                                .id("profile-name")
                                .test_support()
                                .aria_label(user.display_name.clone())
                                .flex_1()
                                .min_w_0()
                                .text_size(px(17.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(user.display_name.clone()),
                        ),
                )
                .child(field("profile-email", "Почта", &user.email))
                .when_some(company, |this, w| {
                    this.child(field("profile-company", "Компания", &w.name))
                        .child(field("profile-role", "Роль в компании", role_label(w.role)))
                })
                .when_some(self.space.as_ref(), |this, s| {
                    this.child(field(
                        "profile-team",
                        "Команда",
                        &format!("{} · {}", s.name, role_label(s.role)),
                    ))
                }),
            Tab::Connection => content
                .when_some(self.client.as_ref(), |this, c| {
                    this.child(field("settings-server", "Адрес сервера", c.server_url()))
                })
                .child(field("connection-email", "Аккаунт", &user.email))
                .child(
                    row()
                        .gap_3()
                        .child(
                            Button::new("check-connection")
                                .label("Проверить подключение")
                                .disabled(self.busy)
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.check_connection(window, cx)
                                })),
                        )
                        .when(settings.verified, |this| {
                            this.child(
                                caption("Сервер доступен")
                                    .id("connection-ok")
                                    .test_support()
                                    .text_color(rgb(OK)),
                            )
                        }),
                )
                .child(caption(switch_hint)),
            Tab::Mods => content.child(settings.local.mods(self.busy, cx)),
            Tab::Data => content.child(settings.local.data(self, cx)),
            Tab::Bot => content.gap_2().child(settings.bot.panel(self.busy, cx)),
            Tab::Teams if manage => content
                .child(caption("Доступные команды компании"))
                .children(self.spaces.iter().map(|s| {
                    row()
                        .justify_between()
                        .child(div().truncate().child(s.name.clone()))
                        .child(caption(role_label(s.role)))
                }))
                .child(
                    row().child(
                        Button::new("settings-new-team")
                            .primary()
                            .disabled(self.busy)
                            .label("Создать команду")
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.dismiss(window, cx);
                                app.show_form(Form::Space, window, cx);
                            })),
                    ),
                ),
            _ => content,
        };
        let pane = column()
            .flex_1()
            .min_w_0()
            .h_full()
            .p(px(24.))
            .gap(px(24.))
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        icon_button("settings-close", Glyph::X, "Закрыть")
                            .disabled(self.busy)
                            .on_click(cx.listener(|app, _, window, cx| app.dismiss(window, cx))),
                    ),
            )
            .when_some(self.error.as_deref(), |this, e| this.child(warning(e)))
            .child(body)
            .when(matches!(tab, Tab::Profile | Tab::Connection), |this| {
                this.child(
                    row().border_t_1().border_color(rgb(LINE)).pt_3().child(
                        Button::new("settings-logout")
                            .label(if tab == Tab::Connection {
                                "Выйти для смены сервера"
                            } else {
                                "Выйти из аккаунта"
                            })
                            .disabled(self.busy)
                            .on_click(cx.listener(|app, _, window, cx| app.logout(window, cx))),
                    ),
                )
            });
        let panel = row()
            .w(px(824.))
            .h(px(560.))
            .bg(rgb(PAPER))
            .rounded(px(12.))
            .shadow_lg()
            .overflow_hidden()
            .child(sidebar)
            .child(pane)
            .capture_key_down(cx.listener(|app, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    app.dismiss(window, cx);
                }
            }))
            .focus_trap("settings-modal", &self.dialog_focus);
        row()
            .absolute()
            .inset_0()
            .occlude()
            .justify_center()
            .bg(rgba(SCRIM))
            .child(panel)
    }
}
