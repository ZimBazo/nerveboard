use super::*;
use crate::{
    bot_profile::{self, Config},
    profile::Profile,
    shell::Section,
    tools::Tools,
};
use gpui_kit::component::{
    Sizable,
    input::{Input, InputEvent, InputState},
};
use nerveboard_nervbot::NervBot;

const OPENAI: &str = "https://api.openai.com/v1";
const LOCAL: &str = "http://127.0.0.1:8080/v1";

pub(super) struct Form {
    profile: Profile,
    saved: Option<Config>,
    url: Entity<InputState>,
    model: Entity<InputState>,
    key: Entity<InputState>,
    choices: Vec<String>,
    message: Option<String>,
    unavailable: Option<String>,
}

#[derive(Clone, Copy)]
enum Action {
    Models,
    Check,
    Save,
    Disable,
    Delete,
}

enum Outcome {
    Models(Vec<String>),
    Checked(bool),
    Changed(Option<Config>),
}

impl Form {
    pub(super) fn new(profile: Profile, window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let (saved, unavailable) = if bot_profile::environment() {
            let message = match NervBot::from_env() {
                Ok(_) => "Этот запуск использует переменные окружения. Чтобы изменить сохранённый профиль, запустите приложение без NERVBOT_*.".to_owned(),
                Err(e) => format!("Проверьте параметры запуска. {e}"),
            };
            (None, Some(message))
        } else {
            match profile.read() {
                Ok(saved) => (saved, None),
                Err(e) => (None, Some(e.to_string())),
            }
        };
        let default_url = if crate::identity::ISOLATED {
            ""
        } else {
            OPENAI
        };
        let url = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(
                    saved
                        .as_ref()
                        .map_or(default_url, |s| s.url.as_str())
                        .to_owned(),
                )
                .placeholder("https://example.org/v1")
        });
        let model = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(saved.as_ref().map(|s| s.model.clone()).unwrap_or_default())
                .placeholder("Идентификатор модели")
        });
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Введите новый ключ")
        });
        for field in [&url, &model, &key] {
            cx.subscribe_in(
                field,
                window,
                |app, field, event: &InputEvent, window, cx| {
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    let Some(settings) = &mut app.settings else {
                        return;
                    };
                    let form = &mut settings.bot;
                    if field == &form.url {
                        form.key
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        form.model
                            .update(cx, |input, cx| input.set_value("", window, cx));
                    }
                    if field != &form.model {
                        form.choices.clear();
                    }
                    form.message = None;
                    app.error = None;
                    cx.notify();
                },
            )
            .detach();
        }
        Self {
            profile,
            saved,
            url,
            model,
            key,
            choices: vec![],
            message: None,
            unavailable,
        }
    }

    pub(super) fn panel(&self, busy: bool, cx: &Context<Desktop>) -> Div {
        if let Some(reason) = &self.unavailable {
            return column().child(caption(reason.clone()));
        }
        let url = self.url.read(cx).value();
        let matches = self
            .saved
            .as_ref()
            .is_some_and(|s| NervBot::endpoint(&url).ok().as_ref() == Some(&s.url));
        let button = |id: &'static str, label: &'static str, action| {
            Button::new(id)
                .small()
                .label(label)
                .disabled(busy)
                .on_click(cx.listener(move |app, _, window, cx| app.bot_action(action, window, cx)))
        };
        let presets = [
            ("bot-openai", "OpenAI", OPENAI),
            ("bot-openrouter", "OpenRouter", NervBot::OPENROUTER),
            ("bot-local", "Локальный", LOCAL),
            ("bot-custom", "Другой API", ""),
        ];
        let endpoint = url.trim().trim_end_matches('/');
        let selected = presets
            .iter()
            .find(|(_, _, addr)| *addr == endpoint)
            .map_or("bot-custom", |(id, _, _)| *id);
        column()
            .gap_2()
            .child(row().gap_2().flex_wrap().children(presets.into_iter().map(
                |(id, label, addr)| {
                    tab(id, label, id == selected)
                        .disabled(busy)
                        .on_click(cx.listener(move |app, _, window, cx| {
                            if let Some(s) = &app.settings {
                                if s.bot.url.read(cx).value().as_str() != addr {
                                    s.bot
                                        .url
                                        .update(cx, |input, cx| input.set_value(addr, window, cx));
                                }
                                window.focus(&s.bot.url.focus_handle(cx), cx);
                            }
                        }))
                },
            )))
            .child(caption("Адрес API модели · OpenAI Chat Completions"))
            .child(
                Input::new(&self.url)
                    .id("bot-url")
                    .aria_label("Адрес API модели")
                    .disabled(busy),
            )
            .child(caption(if matches {
                "API-ключ · сохранён в Keychain"
            } else {
                "API-ключ"
            }))
            .child(
                Input::new(&self.key)
                    .id("bot-key")
                    .aria_label("API-ключ")
                    .disabled(busy),
            )
            .child(
                row()
                    .justify_between()
                    .child(caption("Модель"))
                    .child(button("bot-models", "Получить модели", Action::Models)),
            )
            .child(
                Input::new(&self.model)
                    .id("bot-model")
                    .aria_label("Модель")
                    .disabled(busy),
            )
            .when(!self.choices.is_empty(), |this| {
                this.child(
                    column()
                        .id("bot-choices")
                        .max_h(px(92.))
                        .overflow_y_scroll()
                        .children(self.choices.iter().enumerate().map(|(i, model)| {
                            let name = model.clone();
                            list_item(("bot-choice", i), Glyph::Bot, model, false)
                                .test_support()
                                .aria_label(model.clone())
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    if !app.busy
                                        && let Some(s) = &mut app.settings
                                    {
                                        s.bot.choices.clear();
                                        s.bot.model.update(cx, |input, cx| {
                                            input.set_value(name.clone(), window, cx)
                                        });
                                        cx.notify();
                                    }
                                }))
                        })),
                )
            })
            .child(caption("Два тестовых запроса без задач. Возможна оплата."))
            .child(
                row()
                    .gap_2()
                    .child(
                        button("bot-check", "Проверить подключение", Action::Check).loading(busy),
                    )
                    .child(button("bot-save", "Сохранить", Action::Save).primary()),
            )
            .when_some(self.message.clone(), |this, m| {
                this.child(
                    caption(m.clone())
                        .id("bot-result")
                        .test_support()
                        .aria_label(m)
                        .text_color(rgb(OK)),
                )
            })
            .when_some(self.saved.as_ref(), |this, s| {
                this.child(
                    row()
                        .gap_2()
                        .when(s.enabled, |this| {
                            this.child(button("bot-disable", "Отключить", Action::Disable))
                        })
                        .when(!s.enabled, |this| this.child(caption("Отключён")))
                        .child(button("bot-delete", "Удалить ключ", Action::Delete)),
                )
            })
    }
}

impl Desktop {
    fn bot_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(settings) = &mut self.settings else {
            return;
        };
        let form = &mut settings.bot;
        form.message = None;
        form.choices.clear();
        let profile = form.profile.clone();
        let saved = form.saved.clone();
        let url = form.url.read(cx).value().to_string();
        let model = form.model.read(cx).value().trim().to_owned();
        let input = form.key.read(cx).value().to_string();
        self.request(
            window,
            cx,
            async move {
                if matches!(action, Action::Models | Action::Check) {
                    crate::identity::bot_url(&url)?;
                    let url = NervBot::endpoint(&url)?;
                    if matches!(action, Action::Models) && url == NervBot::OPENROUTER {
                        return Ok(Outcome::Models(NervBot::models(&url, "").await?));
                    }
                    let target = url.clone();
                    let key = tokio::task::spawn_blocking(move || {
                        profile.key(saved.as_ref(), &target, input)
                    })
                    .await??;
                    return if matches!(action, Action::Models) {
                        Ok(Outcome::Models(NervBot::models(&url, &key).await?))
                    } else {
                        Ok(Outcome::Checked(NervBot::probe(&url, &model, &key).await?))
                    };
                }
                tokio::task::spawn_blocking(move || {
                    match action {
                        Action::Save => {
                            crate::identity::bot_url(&url)?;
                            profile.save(saved.as_ref(), NervBot::endpoint(&url)?, model, input)?
                        }
                        Action::Disable => profile.update(
                            saved.as_ref(),
                            saved.clone().map(|mut c| {
                                c.enabled = false;
                                c
                            }),
                            None,
                        )?,
                        Action::Delete => profile.update(saved.as_ref(), None, None)?,
                        _ => unreachable!(),
                    }
                    Ok(Outcome::Changed(profile.read()?))
                })
                .await?
            },
            |app, result, window, cx| {
                let Some(settings) = &mut app.settings else {
                    return;
                };
                let form = &mut settings.bot;
                match result {
                    Outcome::Models(items) => form.choices = items,
                    Outcome::Checked(tools) => {
                        form.message = Some(
                            if tools {
                                "Модель доступна · вызов инструментов подтверждён"
                            } else {
                                "Модель доступна · вызов инструментов не подтверждён"
                            }
                            .to_owned(),
                        )
                    }
                    Outcome::Changed(saved) => {
                        let profile = form.profile.clone();
                        *form = Form::new(profile.clone(), window, cx);
                        form.message = Some(
                            match saved {
                                None => "Ключ удалён",
                                Some(c) if c.enabled => "Настройки сохранены",
                                _ => "NervBot отключён",
                            }
                            .to_owned(),
                        );
                        app.tools = None;
                        if app.section == Section::Tools
                            && let (Some(client), Some(space)) = (&app.client, &app.space)
                        {
                            app.tools = Some(cx.new(|cx| {
                                Tools::new(
                                    profile,
                                    client.clone(),
                                    space.clone(),
                                    app.runtime.clone(),
                                    window,
                                    cx,
                                )
                            }));
                        }
                    }
                }
            },
        );
    }
}
