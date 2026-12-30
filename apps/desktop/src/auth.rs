use gpui::{prelude::*, *};
use gpui_kit::TestSupportExt;
use gpui_kit::component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputContentType, InputEvent, InputState},
};
use nerveboard_client::Client;
use nerveboard_core::{LoginRequest, RegisterRequest};

use crate::{Desktop, ui::*};

pub fn initial_server() -> String {
    if crate::identity::ISOLATED {
        // No saved/default server fallback in the test app, including on restart.
        return std::env::var("NERVEBOARD_SERVER_URL").unwrap_or_default();
    }
    std::env::var("NERVEBOARD_SERVER_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::fs::read_to_string(crate::identity::data_dir().ok()?.join("server-url")).ok()
        })
        .unwrap_or_else(|| "http://127.0.0.1:8787".into())
}

fn save_server(server: &str) -> anyhow::Result<()> {
    use std::io::Write;
    let dir = crate::identity::data_dir()?;
    std::fs::create_dir_all(&dir)?;
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    file.write_all(server.as_bytes())?;
    file.persist(dir.join("server-url"))?;
    Ok(())
}

pub struct Auth {
    server: Entity<InputState>,
    connection_open: bool,
    register: bool,
    name: Entity<InputState>,
    email: Entity<InputState>,
    password: Entity<InputState>,
}

impl Auth {
    pub fn new(address: String, window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let server = cx.new(|cx| InputState::new(window, cx).default_value(address));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Как к вам обращаться"));
        let email = cx.new(|cx| InputState::new(window, cx).placeholder("name@company.ru"));
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        for field in [&server, &name, &email, &password] {
            cx.subscribe_in(
                field,
                window,
                |app, field, event: &InputEvent, window, cx| {
                    if field == &app.auth.server && matches!(event, InputEvent::Change) {
                        app.auth
                            .password
                            .update(cx, |p, cx| p.set_value("", window, cx));
                        app.error = None;
                        cx.notify();
                    }
                    if !matches!(event, InputEvent::PressEnter { .. }) || app.busy {
                        return;
                    }
                    if field == &app.auth.server && app.auth.register {
                        window.focus(&app.auth.name.focus_handle(cx), cx);
                    } else if field == &app.auth.server || field == &app.auth.name {
                        window.focus(&app.auth.email.focus_handle(cx), cx);
                    } else if field == &app.auth.email
                        && app.auth.password.read(cx).value().is_empty()
                    {
                        window.focus(&app.auth.password.focus_handle(cx), cx);
                    } else {
                        app.authenticate(window, cx);
                    }
                },
            )
            .detach();
        }
        window.focus(&email.focus_handle(cx), cx);
        Self {
            server,
            connection_open: false,
            register: false,
            name,
            email,
            password,
        }
    }
}

impl Desktop {
    fn authenticate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let register = self.auth.register;
        let email = self.auth.email.read(cx).value().trim().to_owned();
        let display_name = self.auth.name.read(cx).value().trim().to_owned();
        let password = self.auth.password.read(cx).value().to_string();
        if register && display_name.is_empty() {
            return self.fail("Укажите имя.", cx);
        }
        if !email.contains('@') {
            return self.fail("Введите адрес электронной почты.", cx);
        }
        if password.trim().is_empty() {
            return self.fail("Введите пароль.", cx);
        }
        if register && password.chars().count() < 8 {
            return self.fail("В пароле должно быть не меньше 8 символов.", cx);
        }
        let server = self.auth.server.read(cx).value().trim().to_owned();
        self.request(
            window,
            cx,
            async move {
                crate::identity::server(&server)?;
                let client = Client::new(&server).map_err(|_| {
                    anyhow::anyhow!("Укажите адрес сервера с http:// или https:// без логина, пароля, параметров и фрагмента.")
                })?;
                let session = if register {
                    client
                        .register(&RegisterRequest {
                            display_name,
                            email,
                            password,
                        })
                        .await?
                } else {
                    client.login(&LoginRequest { email, password }).await?
                };
                // Preserve the entered proxy path, even when it ends in /api/v1.
                let saved = save_server(&server).is_ok();
                Ok((client.with_token(&session.token), session.user, saved))
            },
            |app, (client, user, saved), window, cx| {
                app.auth
                    .password
                    .update(cx, |input, cx| input.set_value("", window, cx));
                app.client = Some(client);
                app.user = Some(user);
                app.reload(None, None, window, cx);
                if !saved {
                    app.fail("Не удалось сохранить адрес сервера. Проверьте права на папку данных.", cx);
                }
            },
        );
    }

    pub fn logout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.can_leave(cx) {
            return;
        }
        let Some(client) = self.client.take() else {
            return;
        };
        self.user = None;
        self.settings = None;
        self.return_focus = None;
        self.dialog = None;
        self.workspaces.clear();
        self.workspace = None;
        self.spaces.clear();
        self.set_space(None, vec![], window, cx);
        self.auth = Auth::new(
            self.auth.server.read(cx).value().trim().to_owned(),
            window,
            cx,
        );
        // Drop all local session state immediately, including when the server is offline.
        self.request(
            window,
            cx,
            async move { client.logout().await },
            |_, _, _, _| {},
        );
    }

    pub fn sign_in(&self, cx: &Context<Self>) -> Div {
        let register = self.auth.register;
        let field = |label: &'static str, input: Input| {
            column()
                .flex_none()
                .gap(px(6.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label),
                )
                .child(
                    input
                        .aria_label(label)
                        .large()
                        .text_size(px(15.))
                        .readonly(self.busy),
                )
        };
        let form = column()
            .w(px(340.))
            .flex_none()
            .py(px(32.))
            .gap(px(16.))
            .child(
                row().gap(px(8.)).child(logo(26.)).child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Nervboard"),
                ),
            )
            .child(
                div()
                    .font_family("Georgia")
                    .text_size(px(32.))
                    .line_height(px(42.))
                    .mb(px(8.))
                    .child(if register {
                        "Создать аккаунт"
                    } else {
                        "Вход в аккаунт"
                    }),
            )
            .when(register, |this| {
                this.child(field(
                    "Имя",
                    Input::new(&self.auth.name)
                        .id("login-name")
                        .content_type(InputContentType::Name),
                ))
            })
            .child(field(
                "Электронная почта",
                Input::new(&self.auth.email)
                    .id("login-email")
                    .content_type(InputContentType::EmailAddress),
            ))
            .child(field(
                if register {
                    "Пароль от 8 символов"
                } else {
                    "Пароль"
                },
                Input::new(&self.auth.password)
                    .id("login-password")
                    .mask_toggle()
                    .content_type(if register {
                        InputContentType::NewPassword
                    } else {
                        InputContentType::Password
                    }),
            ))
            .when_some(self.error.as_deref(), |this, msg| {
                this.child(
                    warning(msg)
                        .id("login-error")
                        .test_support()
                        .aria_label(msg.to_owned()),
                )
            })
            .child(
                Button::new("login-submit")
                    .primary()
                    .large()
                    .h(px(40.))
                    .mt(px(4.))
                    .w_full()
                    .loading(self.busy)
                    .label(if register {
                        "Зарегистрироваться"
                    } else {
                        "Войти"
                    })
                    .on_click(cx.listener(|app, _, window, cx| app.authenticate(window, cx))),
            )
            .child(
                row().justify_center().gap_1().child(
                    Button::new("auth-mode")
                        .ghost()
                        .text_size(px(14.))
                        .text_color(rgb(ACCENT))
                        .disabled(self.busy)
                        .label(if register {
                            "Войти"
                        } else {
                            "Зарегистрироваться"
                        })
                        .on_click(cx.listener(|app, _, window, cx| {
                            let auth = &mut app.auth;
                            auth.register = !auth.register;
                            auth.password.update(cx, |p, cx| {
                                p.set_masked(true, window, cx);
                                p.set_value("", window, cx);
                            });
                            let first = if auth.register {
                                &auth.name
                            } else {
                                &auth.email
                            };
                            window.focus(&first.focus_handle(cx), cx);
                            app.error = None;
                            cx.notify();
                        })),
                ),
            )
            .child(
                row()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .pt(px(12.))
                    .justify_center()
                    .child(
                        Button::new("connection-settings")
                            .ghost()
                            .small()
                            .icon(icon(Glyph::Settings, 14.))
                            .aria_expanded(self.auth.connection_open)
                            .text_color(rgb(MUTED))
                            .disabled(self.busy)
                            .label(if self.auth.connection_open {
                                "Скрыть настройки подключения"
                            } else {
                                "Настройки подключения"
                            })
                            .on_click(cx.listener(|app, _, window, cx| {
                                let auth = &mut app.auth;
                                auth.connection_open = !auth.connection_open;
                                let field = if auth.connection_open {
                                    &auth.server
                                } else if auth.register {
                                    &auth.name
                                } else {
                                    &auth.email
                                };
                                window.focus(&field.focus_handle(cx), cx);
                                cx.notify();
                            })),
                    ),
            )
            .when(self.auth.connection_open, |this| {
                this.child(field(
                    "Адрес сервера",
                    Input::new(&self.auth.server).id("login-server"),
                ))
            });
        column().size_full().child(
            column()
                .id("auth-form")
                .size_full()
                .overflow_y_scroll()
                .items_center()
                .child(div().flex_1())
                .child(form)
                .child(div().flex_1()),
        )
    }
}
