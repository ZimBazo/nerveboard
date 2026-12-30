mod auth;
mod board;
mod bot_profile;
mod dialogs;
mod identity;
mod mod_profile;
mod notes;
mod people;
mod profile;
mod settings;
mod shell;
mod tasks;
mod tools;
mod ui;

use auth::Auth;
use dialogs::Dialog;
use gpui::{prelude::*, *};
use gpui_kit::component::input::{Copy, Cut, Paste, SelectAll, Undo};
use nerveboard_client::Client;
use nerveboard_core::{ApiError, Page, Space, User, Workspace};
use notes::Editor;
use shell::Section;
use tokio::runtime::{Handle, Runtime};
use ui::*;

actions!(nerveboard, [Close, Quit]);

pub(crate) struct Desktop {
    #[cfg(test)]
    test_data_dir: Option<std::path::PathBuf>,
    pub(crate) runtime: Handle,
    pub(crate) space: Option<Space>,
    pub(crate) client: Option<Client>,
    auth: Auth,
    user: Option<User>,
    workspaces: Vec<Workspace>,
    workspace: Option<Workspace>,
    spaces: Vec<Space>,
    pages: Vec<Page>,
    editor: Option<Entity<Editor>>,
    studio: shell::Studio,
    tasks: Option<Entity<tasks::Tasks>>,
    board: Option<Entity<board::Board>>,
    tools: Option<Entity<tools::Tools>>,
    people: Option<Entity<people::People>>,
    section: Section,
    dialog: Option<Dialog>,
    settings: Option<settings::Settings>,
    dialog_focus: FocusHandle,
    return_focus: Option<FocusHandle>,
    busy: bool,
    error: Option<String>,
}

impl Desktop {
    fn new(runtime: Handle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            weak.update(cx, |app, cx| app.can_leave(cx)).unwrap_or(true)
        });
        Self {
            #[cfg(test)]
            test_data_dir: None,
            runtime,
            client: None,
            auth: Auth::new(auth::initial_server(), window, cx),
            user: None,
            workspaces: vec![],
            workspace: None,
            spaces: vec![],
            space: None,
            pages: vec![],
            editor: None,
            studio: shell::Studio::default(),
            tasks: None,
            board: None,
            tools: None,
            people: None,
            section: Section::Notes,
            dialog: None,
            settings: None,
            dialog_focus: cx.focus_handle(),
            return_focus: None,
            busy: false,
            error: None,
        }
    }

    fn fail(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.error = Some(message.into());
        cx.notify();
    }

    fn can_leave(&self, cx: &mut Context<Self>) -> bool {
        self.editor
            .as_ref()
            .is_none_or(|editor| editor.update(cx, Editor::can_leave))
    }

    // Serialize navigation and form submissions. Live editing has its own independent stream.
    fn request<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        request: impl Future<Output = anyhow::Result<T>> + Send + 'static,
        success: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let task = self.runtime.spawn(request);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |app, window, cx| {
                app.busy = false;
                match result {
                    Ok(value) => success(app, value, window, cx),
                    Err(error)
                        if app.dialog.as_ref().is_some_and(Dialog::manages_access)
                            && error
                                .downcast_ref::<ApiError>()
                                .is_some_and(|e| e.code == "forbidden") =>
                    {
                        app.access_denied(window, cx);
                    }
                    Err(error) => app.fail(describe_error(&error), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn describe_error(error: &anyhow::Error) -> String {
    if let Some(api) = error.downcast_ref::<ApiError>() {
        return match api.code.as_str() {
            "unauthorized" | "invalid_credentials" => {
                "Проверьте почту и пароль или войдите заново.".into()
            }
            "forbidden" => "У вас нет прав на это действие.".into(),
            "email_taken" | "email_in_use" => {
                "Этот адрес уже зарегистрирован. Войдите в аккаунт.".into()
            }
            "user_not_found" => "Пользователь с такой почтой ещё не зарегистрирован.".into(),
            "already_member" => "Участник уже добавлен.".into(),
            "registration_disabled" => "Регистрация на этом сервере отключена.".into(),
            _ if api.message == "Invalid email address" => {
                "Проверьте адрес электронной почты.".into()
            }
            _ => api.message.clone(),
        };
    }
    let message = error.to_string();
    if message.contains("sending request") || message.contains("timed out") {
        return "Сервер недоступен. Проверьте адрес и подключение к сети.".into();
    }
    format!("Не удалось выполнить запрос. {message}")
}

impl Render for Desktop {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .relative()
            .size_full()
            .bg(rgb(PAPER))
            .text_color(rgb(INK))
            .text_size(px(14.))
            .on_action(cx.listener(|app, _: &Close, window, cx| {
                if app.can_leave(cx) {
                    window.remove_window();
                }
            }))
            .on_action(cx.listener(|app, _: &Quit, _, cx| {
                if app.can_leave(cx) {
                    cx.quit();
                }
            }));
        if let Some(user) = &self.user {
            root.child(self.shell(user, cx))
                .when_some(self.settings.as_ref(), |this, settings| {
                    this.child(self.settings_panel(settings, user, cx))
                })
                .when_some(self.dialog.as_ref(), |this, dialog| {
                    this.child(self.modal(dialog, cx))
                })
        } else {
            root.child(self.sign_in(cx))
        }
    }
}

fn main() -> anyhow::Result<()> {
    // A side-effect-free build handshake, before GPUI, profiles, runtime or Keychain.
    if std::env::args().nth(1).as_deref() == Some("--print-build-identity") {
        println!("{}", identity::manifest());
        return Ok(());
    }
    identity::startup()?;
    #[cfg(all(target_os = "macos", feature = "isolated-test-identity"))]
    if bot_profile::vault::startup()? {
        return Ok(());
    }
    let runtime = Runtime::new()?;
    let handle = runtime.handle().clone();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            ui::init(cx);
            cx.bind_keys([
                KeyBinding::new("cmd-w", Close, None),
                KeyBinding::new("cmd-q", Quit, None),
            ]);
            cx.set_menus([
                Menu::new(identity::APP_NAME).items([MenuItem::action(
                    if identity::ISOLATED {
                        "Завершить тестовое приложение"
                    } else {
                        "Завершить Nervboard"
                    },
                    Quit,
                )]),
                Menu::new("Файл").items([MenuItem::action("Закрыть окно", Close)]),
                Menu::new("Правка").items([
                    MenuItem::action("Отменить", Undo),
                    MenuItem::separator(),
                    MenuItem::action("Вырезать", Cut),
                    MenuItem::action("Копировать", Copy),
                    MenuItem::action("Вставить", Paste),
                    MenuItem::action("Выбрать всё", SelectAll),
                ]),
            ]);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1240.), px(800.)), cx);
            let driven = cfg!(all(feature = "native-tests", debug_assertions))
                && std::env::var("GPUI_KIT_DRIVER").as_deref() == Ok("stdin");
            let options = WindowOptions {
                show: !driven,
                focus: !driven,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(960.), px(640.))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title(identity::APP_NAME);
                cx.new(|cx| Desktop::new(handle, window, cx))
            })
            .detach_and_log_err(cx);
            if !driven {
                cx.activate(true);
            }
        });
    Ok(())
}
