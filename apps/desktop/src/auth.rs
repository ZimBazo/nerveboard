use gpui::{prelude::*, *};
use gpui_kit::component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputContentType, InputEvent, InputState},
};
use nerveboard_client::Client;
use nerveboard_core::{LoginRequest, RegisterRequest};

use crate::{Desktop, ui::*};

pub struct Auth {
    register: bool,
    name: Entity<InputState>,
    email: Entity<InputState>,
    password: Entity<InputState>,
}

impl Auth {
    pub fn new(window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Как к вам обращаться"));
        let email = cx.new(|cx| InputState::new(window, cx).placeholder("name@company.ru"));
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        for field in [&name, &email, &password] {
            cx.subscribe_in(
                field,
                window,
                |app, field, event: &InputEvent, window, cx| {
                    if !matches!(event, InputEvent::PressEnter { .. }) || app.busy {
                        return;
                    }
                    if field == &app.auth.name {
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
        let server = self.server.clone();
        self.request(
            window,
            cx,
            async move {
                let client = Client::new(&server)?;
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
                Ok((client.with_token(&session.token), session.user))
            },
            |app, (client, user), window, cx| {
                app.auth
                    .password
                    .update(cx, |input, cx| input.set_value("", window, cx));
                app.client = Some(client);
                app.user = Some(user);
                app.reload(None, None, window, cx);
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
        self.dialog = None;
        self.workspaces.clear();
        self.workspace = None;
        self.spaces.clear();
        self.set_space(None, vec![], window, cx);
        self.auth = Auth::new(window, cx);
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
                .gap(px(6.))
                .child(div().font_weight(FontWeight::MEDIUM).child(label))
                .child(
                    input
                        .aria_label(label)
                        .large()
                        .text_size(px(15.))
                        .readonly(self.busy),
                )
        };
        let form = column()
            .w(px(354.))
            .gap_4()
            .child(
                row().mb_2().gap_3().child(logo(38.)).child(
                    div()
                        .text_size(px(25.))
                        .font_weight(FontWeight::BOLD)
                        .child("Nervboard"),
                ),
            )
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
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
            .when_some(self.error.as_deref(), |this, msg| this.child(warning(msg)))
            .child(
                Button::new("login-submit")
                    .primary()
                    .large()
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
                row()
                    .justify_center()
                    .gap_1()
                    .child(caption(if register {
                        "Уже есть аккаунт?"
                    } else {
                        "Нет аккаунта?"
                    }))
                    .child(
                        Button::new("auth-mode")
                            .ghost()
                            .small()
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
                    .mt_2()
                    .gap_2()
                    .justify_center()
                    .text_color(rgb(MUTED))
                    .child(icon(Glyph::Server, 14.))
                    .child(caption(self.server.clone()).truncate()),
            );
        column()
            .size_full()
            .justify_center()
            .items_center()
            .bg(rgb(PANEL))
            .child(
                div()
                    .rounded(px(16.))
                    .bg(rgb(PAPER))
                    .border_1()
                    .border_color(rgb(LINE))
                    .shadow_sm()
                    .p(px(32.))
                    .child(form),
            )
    }
}
