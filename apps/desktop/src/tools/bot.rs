use gpui::Entity;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use nerveboard_nervbot::{DISCLOSURE, NervBot, Proposal};

use super::*;

const MAX_PROMPT: usize = 2000;
const SETTINGS: [(&str, &str); 3] = [
    (
        "NERVBOT_BASE_URL",
        "Базовый адрес API без /chat/completions",
    ),
    ("NERVBOT_MODEL", "Идентификатор модели с поддержкой tools"),
    ("NERVBOT_API_KEY", "Личный API-ключ провайдера"),
];

pub(super) struct Assistant {
    connection: Connection,
    prompt: Entity<TextareaState>,
    response: Response,
}

enum Connection {
    Checking,
    Disconnected { expanded: bool },
    Invalid(SharedString),
    Ready(NervBot),
}

enum Response {
    Idle,
    Asking,
    Failed(SharedString),
    Answer {
        question: SharedString,
        text: SharedString,
        change: Option<Change>,
    },
}

enum Change {
    Proposed(Box<Proposal>),
    Applying,
    Applied(SharedString),
    Failed(SharedString),
}

impl Assistant {
    pub(super) fn new(runtime: &Handle, window: &mut Window, cx: &mut Context<Tools>) -> Self {
        let prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 7)
                .placeholder("Какие задачи в работе и когда у них срок?")
        });
        cx.subscribe_in(
            &prompt,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter {
                    secondary: true, ..
                } => this.ask(window, cx),
                _ => {}
            },
        )
        .detach();
        let task = runtime.spawn_blocking(|| {
            // Partial settings still need the specific error from NervBot.
            let configured = SETTINGS
                .iter()
                .any(|(name, _)| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
            configured.then(NervBot::from_env).transpose()
        });
        Tools::receive(task, window, cx, |this, result, _, _| {
            this.assistant.connection = match result {
                Ok(None) => Connection::Disconnected { expanded: false },
                Ok(Some(bot)) => Connection::Ready(bot),
                Err(error) => Connection::Invalid(error_text(&error)),
            };
        });
        Self {
            connection: Connection::Checking,
            prompt,
            response: Response::Idle,
        }
    }

    fn busy(&self) -> bool {
        matches!(
            self.response,
            Response::Asking
                | Response::Answer {
                    change: Some(Change::Applying),
                    ..
                }
        )
    }

    fn change(&mut self) -> Option<&mut Change> {
        match &mut self.response {
            Response::Answer { change, .. } => change.as_mut(),
            _ => None,
        }
    }
}

impl Tools {
    fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Connection::Ready(bot) = &self.assistant.connection else {
            return;
        };
        if self.tab != Tab::NervBot || self.assistant.busy() {
            return;
        }
        let value = self.assistant.prompt.read(cx).value();
        let prompt = value.trim().to_owned();
        if !(1..=MAX_PROMPT).contains(&prompt.chars().count()) {
            return;
        }
        self.assistant.response = Response::Asking;
        let (bot, client, space) = (bot.clone(), self.client.clone(), self.space.clone());
        let task = self.runtime.spawn(async move {
            let reply = bot.ask(&client, &space, &prompt).await?;
            Ok((prompt, reply))
        });
        Self::receive(task, window, cx, |this, result, window, cx| {
            this.assistant.response = match result {
                Ok((prompt, reply)) => {
                    this.assistant
                        .prompt
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    Response::Answer {
                        question: prompt.into(),
                        text: reply.text.into(),
                        change: reply.proposal.map(|p| Change::Proposed(Box::new(p))),
                    }
                }
                Err(error) => Response::Failed(error_text(&error)),
            };
        });
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab != Tab::NervBot || !self.space.role.can_write() {
            return;
        }
        let Some(change @ Change::Proposed(_)) = self.assistant.change() else {
            return;
        };
        // Consume the proposal before dispatch. Even a timeout can follow a successful create.
        let Change::Proposed(proposal) = std::mem::replace(change, Change::Applying) else {
            return;
        };
        let client = self.client.clone();
        let task = self
            .runtime
            .spawn(async move { proposal.apply(&client).await });
        Self::receive(task, window, cx, |this, result, _, _| {
            let Some(change) = this.assistant.change() else {
                return;
            };
            *change = match result {
                Ok(issue) if issue.space_id == this.space.id => {
                    Change::Applied(format!("{} · {}", issue.key, issue.title).into())
                }
                Ok(_) => Change::Failed("Сервер вернул задачу другого пространства.".into()),
                Err(error) => Change::Failed(error_text(&error)),
            };
        });
    }

    pub(super) fn bot_panel(&self, cx: &Context<Self>) -> Div {
        match &self.assistant.connection {
            Connection::Checking => return v_flex().items_center().child(Spinner::new().small()),
            Connection::Disconnected { expanded } => return Self::disconnected(*expanded, cx),
            Connection::Ready(_) | Connection::Invalid(_) => {}
        }
        let mut panel = v_flex().gap_4().child(
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_3()
                        .child(heading("Спросить о задачах").text_size(px(18.)))
                        .when(!self.space.role.can_write(), |row| {
                            row.child(note("Только чтение", cx))
                        }),
                )
                .child(note(DISCLOSURE, cx)),
        );
        if let Connection::Invalid(message) = &self.assistant.connection {
            return panel.child(
                v_flex()
                    .gap_2()
                    .pt_3()
                    .child(heading("Подключение NervBot"))
                    .child(message.clone())
                    .child(note(
                        "Задайте переменные окружения и перезапустите Nervboard.",
                        cx,
                    ))
                    .child(settings(cx)),
            );
        }
        let count = self
            .assistant
            .prompt
            .read(cx)
            .value()
            .trim()
            .chars()
            .count();
        let busy = self.assistant.busy();
        let shortcut = if cfg!(target_os = "macos") {
            "⌘ Enter"
        } else {
            "Ctrl + Enter"
        };
        panel = panel.child(
            v_flex()
                .gap_2()
                .child(
                    Textarea::new(&self.assistant.prompt)
                        .aria_label("Запрос к NervBot")
                        .readonly(busy),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            note(format!("{count} / {MAX_PROMPT}"), cx)
                                .when(count > MAX_PROMPT, |n| n.text_color(cx.theme().danger)),
                        )
                        .child(div().flex_1())
                        .child(note(shortcut, cx))
                        .child(
                            Button::new("nervbot-ask")
                                .primary()
                                .icon(Icon::new(IconName::Send))
                                .label("Отправить")
                                .disabled(busy || !(1..=MAX_PROMPT).contains(&count))
                                .loading(matches!(self.assistant.response, Response::Asking))
                                .on_click(cx.listener(|this, _, window, cx| this.ask(window, cx))),
                        ),
                ),
        );
        match &self.assistant.response {
            Response::Idle | Response::Asking => panel,
            Response::Failed(message) => panel.child(problem(message.clone(), cx)),
            Response::Answer {
                question,
                text,
                change,
            } => panel
                .child(
                    note(question.clone(), cx)
                        .pt_4()
                        .border_t_1()
                        .border_color(cx.theme().border),
                )
                .when(
                    matches!(change, None | Some(Change::Proposed(_))),
                    |panel| panel.child(output("nervbot-copy", "Ответ NervBot", text)),
                )
                .when_some(change.as_ref(), |panel, change| {
                    panel.child(self.confirmation(change, cx))
                }),
        }
    }

    fn disconnected(expanded: bool, cx: &Context<Self>) -> Div {
        let (label, icon) = if expanded {
            ("Скрыть инструкцию", IconName::ChevronUp)
        } else {
            ("Как подключить", IconName::ChevronDown)
        };
        let toggle = Button::new("nervbot-connect-help")
            .primary()
            .icon(Icon::new(icon))
            .label(label)
            .aria_expanded(expanded)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Connection::Disconnected { expanded } = &mut this.assistant.connection {
                    *expanded = !*expanded;
                    cx.notify();
                }
            }));
        v_flex()
            .items_center()
            .gap_3()
            .child(Icon::new(IconName::Bot).mt_8().size(px(38.)).text_color(cx.theme().primary))
            .child(heading("NervBot не подключён").text_size(px(22.)))
            .child(
                div()
                    .max_w(px(416.))
                    .text_center()
                    .line_height(px(21.))
                    .text_color(cx.theme().muted_foreground)
                    .child("Чтобы задавать вопросы о задачах, подключите провайдера модели со своим API-ключом."),
            )
            .child(toggle)
            .when(expanded, |panel| {
                panel.child(
                    v_flex()
                        .mt_3()
                        .w_full()
                        .max_w(px(590.))
                        .gap_2()
                        .child("1. Создайте API-ключ у провайдера с поддержкой OpenAI Chat Completions.")
                        .child("2. В терминале задайте три переменные окружения.")
                        .child(settings(cx))
                        .child("3. Закройте Nervboard и запустите его из того же терминала."),
                )
            })
    }

    fn confirmation(&self, change: &Change, cx: &Context<Self>) -> Div {
        let block = h_flex()
            .gap_3()
            .p_3()
            .rounded(cx.theme().radius)
            .bg(cx.theme().primary.opacity(0.06));
        match change {
            Change::Proposed(proposal) => block
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(heading("Предложение"))
                        .child(proposal.summary()),
                )
                .when(self.space.role.can_write(), |row| {
                    row.child(
                        Button::new("nervbot-apply")
                            .primary()
                            .label("Применить")
                            .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
                    )
                }),
            Change::Applying => block
                .child(Spinner::new().small())
                .child("Применяем изменение…"),
            Change::Applied(issue) => block
                .child(Icon::new(IconName::CircleCheck).text_color(cx.theme().success))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(heading("Изменение применено"))
                        .child(issue.clone()),
                ),
            Change::Failed(message) => problem(
                format!("{message} Проверьте список задач перед новым запросом."),
                cx,
            ),
        }
    }
}

fn settings(cx: &App) -> Div {
    v_flex()
        .gap_2()
        .children(SETTINGS.into_iter().map(|(name, description)| {
            h_flex()
                .gap_2()
                .pt_2()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .w(px(152.))
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(px(13.))
                        .child(name),
                )
                .child(
                    Clipboard::new(name)
                        .value(name)
                        .accessibility_label(format!("Скопировать {name}"))
                        .tooltip("Скопировать имя переменной"),
                )
                .child(note(description, cx).ml_2().flex_1())
        }))
}
