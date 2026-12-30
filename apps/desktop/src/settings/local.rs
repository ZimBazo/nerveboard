use super::*;
use crate::identity::data_dir;
use crate::{
    mod_profile::{Catalog, override_dir},
    profile::Profile,
};
use gpui_kit::component::{
    Sizable,
    input::{Input, InputState},
};
use nerveboard_outbox::{BlockProfileStatus, Outbox};
use std::path::PathBuf;

pub(super) struct Local {
    profile: Profile,
    path: Entity<InputState>,
    catalog: Option<Catalog>,
    data: Option<BlockProfileStatus>,
}

impl Local {
    pub(super) fn new(profile: Profile, window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let initial = profile
            .preferences()
            .ok()
            .and_then(|p| p.root)
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        Self {
            profile,
            path: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(initial)
                    .placeholder("Полный путь к папке модов")
            }),
            catalog: None,
            data: None,
        }
    }

    pub(super) fn mods(&self, busy: bool, cx: &Context<Desktop>) -> Div {
        let fixed = override_dir().is_some();
        let source = if fixed {
            "Папка задана при запуске · NERVEBOARD_MODS_DIR"
        } else {
            "Папка с локальными Wasm-модами"
        };
        let hint =
            "Разрешения сохраняются сразу. Запускайте отчёты в разделе «Инструменты → Моды».";
        let empty = "Моды не найдены. Выберите папку с подпапками пакетов.";
        column()
            .gap_3()
            .child(caption(source))
            .child(
                Input::new(&self.path)
                    .id("mods-path")
                    .aria_label(source)
                    .disabled(fixed || busy),
            )
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .when(!fixed, |this| {
                        this.child(
                            Button::new("mods-choose")
                                .small()
                                .ghost()
                                .label("Выбрать папку…")
                                .disabled(busy)
                                .on_click(
                                    cx.listener(|app, _, window, cx| app.choose_mods(window, cx)),
                                ),
                        )
                        .child(
                            Button::new("mods-apply")
                                .small()
                                .primary()
                                .label("Применить путь")
                                .disabled(busy)
                                .on_click(cx.listener(|app, _, window, cx| {
                                    if let Some(settings) = &app.settings {
                                        let path = settings.local.path.read(cx).value();
                                        app.refresh_mods(
                                            Some(PathBuf::from(path.as_str())),
                                            window,
                                            cx,
                                        );
                                    }
                                })),
                        )
                    })
                    .child(
                        Button::new("mods-refresh")
                            .small()
                            .ghost()
                            .label("Обновить каталог")
                            .disabled(busy)
                            .on_click(
                                cx.listener(|app, _, window, cx| {
                                    app.refresh_mods(None, window, cx)
                                }),
                            ),
                    ),
            )
            .child(caption(hint))
            .when_some(self.catalog.as_ref(), |this, cat| {
                let scan = &cat.scan;
                this.when(
                    scan.items.is_empty() && scan.errors.is_empty() && scan.disabled.is_empty(),
                    |this| this.child(caption(empty)),
                )
                .children(scan.items.iter().enumerate().map(|(i, item)| {
                    let enabled = cat.prefs.permits(item);
                    column()
                        .border_t_1()
                        .border_color(rgb(LINE))
                        .pt_3()
                        .gap_1()
                        .child(
                            row()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(item.name.clone()),
                                )
                                .child(
                                    Button::new((
                                        if enabled { "mod-disable" } else { "mod-enable" },
                                        i,
                                    ))
                                    .small()
                                    .label(if enabled {
                                        "Отключить"
                                    } else {
                                        "Включить"
                                    })
                                    .disabled(busy)
                                    .when(!enabled, |b| b.primary())
                                    .on_click(cx.listener(
                                        move |app, _, window, cx| app.toggle_mod(i, window, cx),
                                    )),
                                ),
                        )
                        .child(caption(format!("Пакет · {}", item.folder)))
                        .child(div().child(item.description.clone()))
                        .child(field_label(
                            i,
                            format!(
                                "Чтение задач текущей команды · {}",
                                item.permissions.join(", ")
                            ),
                        ))
                }))
                .children(
                    scan.disabled
                        .iter()
                        .map(|name| caption(format!("{name} · отключён в манифесте"))),
                )
                .children(scan.errors.iter().map(|e| warning(e)))
            })
    }

    pub(super) fn data(&self, app: &Desktop, cx: &Context<Desktop>) -> Div {
        column()
            .gap_3()
            .child(caption("Общая папка данных на этом устройстве"))
            .when_some(data_dir().ok(), |this, path| {
                this.child(div().child(path.display().to_string())).child(
                    row().child(
                        Button::new("show-data")
                            .small()
                            .label("Показать папку")
                            .on_click(move |_, _, cx| cx.reveal_path(&path)),
                    ),
                )
            })
            .child(
                row()
                    .justify_between()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .pt_3()
                    .child("Текущий профиль")
                    .child(
                        Button::new("data-refresh")
                            .small()
                            .label("Обновить")
                            .disabled(app.busy)
                            .on_click(
                                cx.listener(|app, _, window, cx| app.refresh_data(window, cx)),
                            ),
                    ),
            )
            .when_some(app.user.as_ref(), |this, user| {
                this.child(caption(user.email.clone()))
            })
            .when_some(app.client.as_ref(), |this, client| {
                this.child(caption(client.server_url().to_owned()))
            })
            .when_some(self.data.as_ref(), |this, data| {
                this.child(field(
                    "data-pending",
                    "Изменения в очереди",
                    &data.pending.to_string(),
                ))
                .child(field(
                    "data-drafts",
                    "Личные черновики",
                    &data.drafts.len().to_string(),
                ))
                .children(data.drafts.iter().enumerate().map(|(i, (page, text))| {
                    let text = text.clone();
                    let title = app
                        .pages
                        .iter()
                        .find(|p| p.id == *page)
                        .map(|p| p.title.clone())
                        .unwrap_or_else(|| page.to_string());
                    row()
                        .gap_2()
                        .child(
                            column()
                                .min_w_0()
                                .flex_1()
                                .child(div().truncate().child(title))
                                .child(caption("Личный черновик на этом устройстве").truncate()),
                        )
                        .child(
                            Button::new(("draft-reveal", i))
                                .small()
                                .label("Скопировать черновик")
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
                                }),
                        )
                }))
            })
    }
}

fn field_label(index: usize, text: String) -> impl IntoElement {
    caption(text.clone())
        .id(("mod-permission", index))
        .test_support()
        .aria_label(text)
}

impl Desktop {
    fn choose_mods(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        let paths = folder_prompt(cx);
        cx.spawn_in(window, async move |app, cx| {
            let result = paths.await;
            let _ = app.update_in(cx, |app, window, cx| {
                app.busy = false;
                match result {
                    Ok(Some(path)) => app.refresh_mods(Some(path), window, cx),
                    Ok(None) => {}
                    _ => app.fail("Не удалось открыть выбор папки. Введите путь вручную.", cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn refresh_mods(
        &mut self,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        let profile = settings.local.profile.clone();
        settings.local.catalog = None;
        self.request(window,cx,async move{
            tokio::task::spawn_blocking(move||profile.catalog(path.as_deref())).await?
        },|app,catalog,window,cx|{
            if let Some(s)=&mut app.settings{
                let value=catalog.prefs.root.as_ref().map(|p|p.display().to_string()).unwrap_or_default();
                s.local.path.update(cx,|field,cx|field.set_value(value,window,cx));
                s.local.catalog=Some(catalog);
            }
            if let Some(tools)=&app.tools{tools.update(cx,|t,cx|t.invalidate_mods(window,cx));}
        });
    }

    fn toggle_mod(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &self.settings else { return };
        let Some(cat) = &s.local.catalog else { return };
        let Some(item) = cat.scan.items.get(i).cloned() else {
            return;
        };
        let profile = s.local.profile.clone();
        let before = cat.prefs.clone();
        self.request(window,cx,async move{
            tokio::task::spawn_blocking(move||profile.toggle(&before,&item)).await?
        },|app,prefs,window,cx|{
            if let Some(cat)=app.settings.as_mut().and_then(|s|s.local.catalog.as_mut()){cat.prefs=prefs;}
            if let Some(tools)=&app.tools{tools.update(cx,|t,cx|t.invalidate_mods(window,cx));}
        });
    }

    pub(super) fn refresh_data(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(client), Some(user)) = (&self.client, &self.user) else {
            return;
        };
        let server = client.server_url().to_owned();
        let id = user.id;
        self.request(
            window,
            cx,
            async move {
                tokio::task::spawn_blocking(move || {
                    let path = Profile::new(&server, id).note_outbox_path()?;
                    Outbox::open(&path)?.block_profile_status(&server, id)
                })
                .await?
            },
            |app, data, _, _| {
                if let Some(settings) = &mut app.settings {
                    settings.local.data = Some(data);
                }
            },
        );
    }
}

fn folder_prompt(cx: &App) -> impl Future<Output = anyhow::Result<Option<PathBuf>>> + use<> {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Выбрать папку модов".into()),
    });
    async move { Ok(paths.await??.and_then(|mut paths| paths.pop())) }
}

#[cfg(all(test, feature = "native-tests"))]
mod tests {
    use super::folder_prompt;
    use std::path::PathBuf;
    #[gpui_kit::test]
    async fn picker_accepts_one_directory_or_cancellation(cx: &mut gpui::TestAppContext) {
        for selection in [Some(PathBuf::from("/test mods")), None] {
            let prompt = cx.update(|cx| folder_prompt(cx));
            let answer = selection.clone();
            cx.simulate_path_prompt_response(move |opts| {
                assert!(opts.directories && !opts.files && !opts.multiple);
                answer.map(|path| vec![path])
            });
            assert_eq!(prompt.await.unwrap(), selection);
        }
    }
}
