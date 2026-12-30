use nerveboard_mods::InstalledMod;

use super::*;

pub(super) enum Catalog {
    Unloaded,
    Loading,
    Failed(SharedString),
    Ready {
        items: Vec<InstalledMod>,
        report: Option<Report>,
    },
}

pub(super) struct Report {
    index: usize,
    result: Option<Result<SharedString, SharedString>>,
}

impl Catalog {
    fn busy(&self) -> bool {
        matches!(
            self,
            Self::Loading
                | Self::Ready {
                    report: Some(Report { result: None, .. }),
                    ..
                }
        )
    }
}

impl Tools {
    pub(crate) fn invalidate_mods(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.generation += 1;
        self.catalog = Catalog::Unloaded;
        if self.tab == Tab::Mods {
            self.reload_mods(window, cx);
        }
        cx.notify();
    }

    pub(super) fn reload_mods(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.catalog.busy() {
            return;
        }
        self.catalog = Catalog::Loading;
        let generation = self.generation;
        let profile = self.profile.clone();
        let task = self.runtime.spawn_blocking(move || profile.commands());
        Self::receive(task, window, cx, move |this, result, _, _| {
            if this.generation != generation {
                return;
            }
            this.catalog = match result {
                Ok(items) => Catalog::Ready {
                    items,
                    report: None,
                },
                Err(error) => Catalog::Failed(error_text(&error)),
            };
        });
    }

    fn run_mod(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab != Tab::Mods || self.catalog.busy() {
            return;
        }
        let Catalog::Ready { items, report } = &mut self.catalog else {
            return;
        };
        let Some(command) = items.get(index).cloned() else {
            return;
        };
        *report = Some(Report {
            index,
            result: None,
        });
        let client = self.client.clone();
        let space_id = self.space.id;
        let runtime = self.runtime.clone();
        let generation = self.generation;
        let profile = self.profile.clone();
        let task = self.runtime.spawn(async move {
            let command = runtime
                .spawn_blocking(move || {
                    profile
                        .commands()?
                        .into_iter()
                        .find(|m| {
                            m.folder == command.folder && m.fingerprint == command.fingerprint
                        })
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "Пакет изменён или отключён. Проверьте разрешения в настройках."
                            )
                        })
                })
                .await??;
            let mut issues = client.issues(space_id).await?;
            issues.retain(|issue| issue.space_id == space_id);
            runtime.spawn_blocking(move || command.run(&issues)).await?
        });
        Self::receive(task, window, cx, move |this, result, _, _| {
            if this.generation != generation {
                return;
            }
            if let Catalog::Ready {
                report: Some(report),
                ..
            } = &mut this.catalog
            {
                report.result = Some(result.map(Into::into).map_err(|e| error_text(&e)));
            }
        });
    }

    pub(super) fn refresh_button(&self, cx: &Context<Self>) -> Button {
        Button::new("mods-reload")
            .small()
            .outline()
            .icon(Icon::new(IconName::RefreshCw))
            .label("Обновить каталог")
            .loading(matches!(self.catalog, Catalog::Loading))
            .disabled(self.catalog.busy())
            .on_click(cx.listener(|this, _, window, cx| this.reload_mods(window, cx)))
    }

    pub(super) fn mods_panel(&self, cx: &Context<Self>) -> Div {
        let panel = v_flex().gap_4().child(
            v_flex()
                .gap_1()
                .child(heading("Отчёты по задачам").text_size(px(22.)))
                .child(note(
                    format!(
                        "Моды выполняются локально и могут только читать задачи пространства «{}».",
                        self.space.name
                    ),
                    cx,
                )),
        );
        match &self.catalog {
            Catalog::Unloaded | Catalog::Loading => panel.child(note("Загружаем каталог…", cx)),
            Catalog::Failed(message) => panel
                .child(problem(
                    format!("Не удалось загрузить каталог. {message}"),
                    cx,
                ))
                .child(setup(cx)),
            Catalog::Ready { items, .. } if items.is_empty() => panel
                .child(heading("Нет включённых модов"))
                .child(setup(cx)),
            Catalog::Ready { items, report } => {
                panel.children(items.iter().enumerate().map(|(index, item)| {
                    let active = report.as_ref().filter(|report| report.index == index);
                    let run = Button::new(("mod-run", index))
                        .small()
                        .outline()
                        .icon(Icon::new(IconName::Play))
                        .label("Запустить")
                        .accessibility_label(format!("Запустить отчёт «{}»", item.name))
                        .loading(active.is_some_and(|report| report.result.is_none()))
                        .disabled(self.catalog.busy())
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.run_mod(index, window, cx)),
                        );
                    let row = h_flex()
                        .gap_3()
                        .child(Icon::new(IconName::FileChartColumn).text_color(cx.theme().primary))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(heading(item.name.clone()))
                                .child(note(item.description.clone(), cx)),
                        )
                        .child(run);
                    v_flex()
                        .pt_4()
                        .gap_3()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(row)
                        .when_some(
                            active.and_then(|report| report.result.as_ref()),
                            |block, result| {
                                block.child(match result {
                                    Ok(text) => output("mod-copy", "Отчёт", text),
                                    Err(message) => {
                                        problem(format!("Не удалось получить отчёт. {message}"), cx)
                                    }
                                })
                            },
                        )
                }))
            }
        }
    }
}

fn setup(cx: &App) -> Div {
    v_flex().gap_2()
        .child(note("Откройте «Настройки → Мои моды», выберите папку и разрешите нужные отчёты.", cx))
        .child(note("В подпапку мода положите manifest.toml с enabled = true и файл report.wasm или report.wat. Нажмите «Обновить каталог».", cx))
}
