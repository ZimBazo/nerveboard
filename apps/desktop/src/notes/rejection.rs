//! A decision belongs to the review on screen. Reopening only reads the outcome;
//! neither an error nor a new rejection ever resubmits the choice.
use super::*;
use nerveboard_live::{Draft, RejectionDecision, RejectionReview};

enum Step {
    Choose,
    Confirm(RejectionReview),
    Saving,
    Checking,
    Reopen(&'static str),
    Opening,
}

pub(super) struct Resolution {
    step: Step,
    generation: u64,
    // Keep a copy available even if the new WebSocket fails before its first snapshot.
    previous_draft: Option<Draft>,
    queue_start: usize,
    draft_start: usize,
    discard: FocusHandle,
    cancel: FocusHandle,
}

impl Resolution {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            step: Step::Choose,
            generation: 0,
            previous_draft: None,
            queue_start: 0,
            draft_start: 0,
            discard: cx.focus_handle(),
            cancel: cx.focus_handle(),
        }
    }

    fn set(&mut self, step: Step) {
        self.generation += 1;
        self.step = step;
    }

    pub(super) fn busy(&self) -> bool {
        matches!(self.step, Step::Saving | Step::Checking | Step::Opening)
    }

    pub(super) fn awaiting_queue(&self) -> bool {
        self.busy() || self.previous_draft.is_some()
    }

    pub(super) fn observe(&mut self, state: &LiveState) {
        if self.previous_draft.is_some() && state.page.is_some() {
            self.previous_draft = None;
            self.set(Step::Choose);
        }
        match &self.step {
            Step::Confirm(review) if state.rejection.as_ref() != Some(review) => {
                self.set(Step::Choose)
            }
            Step::Opening if state.error.is_some() => {
                self.set(Step::Reopen(
                    "Не удалось получить заметку с сервера. Проверьте доступ и откройте заново.",
                ));
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
enum Action {
    Retry,
    Discard,
    Cancel,
    Confirm,
}

const STALE: &str = "Не удалось применить решение. Скопируйте черновик, откройте заметку заново и проверьте очередь.";
const CHECK_FAILED: &str = "Не удалось проверить права. Проверьте подключение и откройте заметку заново. Решение не повторится.";
const QUEUE_PAGE: usize = 3;
const DRAFT_PAGE: usize = 512;

impl Editor {
    fn active_session(&self, cx: &Context<Self>) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.current(&self.page, &self.links.client, cx))
    }

    fn resolution_blocked(&self, cx: &App) -> bool {
        self.surface.read(cx).has_unsubmitted_input() || self.links.creation_in_flight()
    }

    fn decide(
        &mut self,
        generation: u64,
        review: &RejectionReview,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if generation != self.resolution.generation || !self.active_session(cx) {
            return;
        }
        let surface = self.surface.read(cx);
        if !self.can_edit() || surface.state().rejection.as_ref() != Some(review) {
            return;
        }
        let confirming = matches!(&self.resolution.step, Step::Confirm(shown) if shown == review);
        if confirming && matches!(action, Action::Cancel) {
            self.resolution.set(Step::Choose);
            window.focus(&self.resolution.discard, cx);
            cx.notify();
            return;
        }
        if self.resolution_blocked(cx) || surface.live.state().rejection.as_ref() != Some(review) {
            return;
        }
        let decision = match (&self.resolution.step, action) {
            (Step::Choose, Action::Discard) => {
                self.resolution.set(Step::Confirm(review.clone()));
                window.focus(&self.resolution.cancel, cx);
                cx.notify();
                return;
            }
            (Step::Choose, Action::Retry) => RejectionDecision::RetryHead,
            (_, Action::Confirm) if confirming => RejectionDecision::DiscardQueue,
            _ => return,
        };
        let Ok(receipt) = surface.live.resolve_rejection(review, decision) else {
            self.resolution.set(Step::Reopen(STALE));
            cx.notify();
            return;
        };
        let version = surface.live.version();
        let source = self.surface.entity_id();
        self.resolution.set(Step::Saving);
        let job = self.links.runtime.spawn(receipt);
        cx.spawn_in(window, async move |this, cx| {
            let committed = matches!(job.await, Ok(Ok(())));
            let _ = this.update_in(cx, |editor, window, cx| {
                if editor.surface.entity_id() != source
                    || !matches!(editor.resolution.step, Step::Saving)
                {
                    return;
                }
                if !committed {
                    editor.resolution.set(Step::Reopen(STALE));
                } else if !editor.active_session(cx)
                    || editor.resolution_blocked(cx)
                    || editor.surface.read(cx).live.version() != version
                {
                    editor.resolution.set(Step::Reopen(
                        "Решение записано на диске. Завершите ввод и откройте заметку заново.",
                    ));
                } else {
                    editor.check_access(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    // A held queue blocks navigation, so the role cached at initial open can be stale.
    fn check_access(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let surface = self.surface.read(cx);
        let Some(draft) = surface
            .state()
            .draft
            .as_ref()
            .or(self.resolution.previous_draft.as_ref())
            .cloned()
        else {
            return;
        };
        let source = self.surface.entity_id();
        let version = surface.live.version();
        let workspace = session.workspace();
        let space = self.page.space_id;
        let client = self.links.client.clone();
        self.resolution.set(Step::Checking);
        let job = self
            .links
            .runtime
            .spawn(async move { client.spaces(workspace).await });
        cx.spawn_in(window, async move |this, cx| {
            let role = job.await.ok().and_then(Result::ok).and_then(|spaces| {
                spaces
                    .into_iter()
                    .find(|s| s.id == space && s.workspace_id == workspace)
                    .map(|s| s.role)
            });
            let _ = this.update_in(cx, |editor, window, cx| {
                if editor.surface.entity_id() != source
                    || !matches!(editor.resolution.step, Step::Checking)
                {
                    return;
                }
                cx.notify();
                let Some(role) = role.filter(|_| {
                    editor.active_session(cx)
                        && !editor.resolution_blocked(cx)
                        && editor.surface.read(cx).live.version() == version
                }) else {
                    editor.resolution.set(Step::Reopen(CHECK_FAILED));
                    return;
                };
                let session = editor
                    .session
                    .as_mut()
                    .expect("active session checked above");
                session.refresh_role(role, cx);
                let live = session.open(editor.links.client.clone(), &editor.links.runtime);
                editor.editable = role.can_write();
                editor.resolution.previous_draft = Some(draft);
                editor.resolution.set(Step::Opening);
                editor.resolution.queue_start = 0;
                editor.resolution.draft_start = 0;
                // Keep any outstanding creation/request ID. Its old anchor cannot be
                // reused; only the explicit insert action captures a fresh target.
                editor.links.close_picker();
                editor.surface = Self::subscribe_surface(live, editor.can_edit(), window, cx);
                editor.surface_changed(cx);
                editor.focus(window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn draft_panel(&self, cx: &Context<Self>) -> Option<Div> {
        let state = self.surface.read(cx).state();
        let draft = state
            .draft
            .as_ref()
            .or(self.resolution.previous_draft.as_ref())?;
        let durable = state.draft_durable || self.resolution.previous_draft.is_some();
        let generation = self.resolution.generation;
        let source = self.surface.entity_id();
        let saved = if matches!(self.resolution.step, Step::Reopen(_)) {
            "Копия из открытой заметки. На диске уже может быть другая версия."
        } else if durable {
            "На диске до вашей следующей правки в этой заметке. Скопируйте заранее."
        } else {
            "Только в памяти. Запись на диск не подтверждена."
        };
        let draft = draft.clone();
        let shown = state.rejection.clone();
        let copy = Button::new("local-draft")
            .small()
            .label("Скопировать черновик LiveNote")
            .on_click(cx.listener(move |editor, _, _, cx| {
                if editor.surface.entity_id() != source
                    || (editor.session.is_some() && !editor.active_session(cx))
                {
                    return;
                }
                let text = shown.as_ref().map_or(&*draft, RejectionReview::draft);
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
            }));
        let mut panel = column()
            .w_full()
            .min_w_0()
            .flex_none()
            .gap_2()
            .p_2()
            .bg(rgb(PANEL))
            .rounded_md()
            .child(row().flex_wrap().gap_2().child(copy).child(caption(saved)));
        let blocked = self.resolution_blocked(cx);
        if blocked && state.held > 0 {
            panel = panel.child(caption(if self.links.creation_in_flight() {
                "Дождитесь ответа о создании задачи."
            } else {
                "Сначала скопируйте UI-черновик и нажмите «Вернуться к заметке»."
            }));
        }
        let message: &'static str = match &self.resolution.step {
            Step::Saving => "Сохраняем решение на диске…",
            Step::Checking => "Проверяем доступ к заметке…",
            Step::Opening => "Ждём свежую версию с сервера…",
            Step::Reopen(message) => message,
            _ if let Some(review) = &state.rejection => {
                return Some(panel.child(self.review_panel(review, blocked, cx)));
            }
            _ if durable && state.held > 0 && state.held == state.pending => {
                "Отправка остановлена. Для проверки прав и очереди откройте заметку заново."
            }
            _ => return Some(panel),
        };
        let version = state.version;
        Some(
            panel
                .child(
                    caption(message)
                        .id("rejection-status")
                        .test_support()
                        .aria_label(message),
                )
                .when(!self.resolution.busy(), |this| {
                    this.child(
                        row().child(
                            Button::new("rejection-reopen")
                                .small()
                                .label("Открыть заново")
                                .disabled(blocked)
                                .on_click(cx.listener(move |editor, _, window, cx| {
                                    if editor.resolution.generation == generation
                                        && editor.surface.entity_id() == source
                                        && editor.surface.read(cx).live.version() == version
                                        && editor.active_session(cx)
                                        && !editor.resolution_blocked(cx)
                                        && !editor.resolution.busy()
                                    {
                                        editor.check_access(window, cx);
                                    }
                                })),
                        ),
                    )
                }),
        )
    }

    fn review_content(&self, review: &RejectionReview, cx: &Context<Self>) -> Div {
        let generation = self.resolution.generation;
        let changes = review.changes();
        let count = changes.len();
        let first = self.resolution.queue_start.min(count.saturating_sub(1));
        let draft = review.draft();
        // Fixed byte pages with shared UTF-8 boundaries, including when going back.
        let offset = self.resolution.draft_start.min(draft.len());
        let start = draft.floor_char_boundary(offset);
        let end = draft.floor_char_boundary((offset + DRAFT_PAGE).min(draft.len()));
        let preview = if draft.is_empty() {
            "Черновик пуст"
        } else {
            &draft[start..end]
        };
        let pages = |queue: bool, prev: usize, next: usize, at_start: bool, at_end: bool| {
            let page = |id: &'static str, label: &'static str, offset, disabled| {
                Button::new(id)
                    .small()
                    .ghost()
                    .label(label)
                    .disabled(disabled)
                    .on_click(cx.listener(move |editor, _, _, cx| {
                        if editor.resolution.generation == generation {
                            if queue {
                                editor.resolution.queue_start = offset;
                            } else {
                                editor.resolution.draft_start = offset;
                            }
                            cx.notify();
                        }
                    }))
            };
            row()
                .flex_wrap()
                .gap_1()
                .child(if queue {
                    page("rejection-prev", "Правки назад", prev, at_start)
                } else {
                    page("draft-prev", "Текст назад", prev, at_start)
                })
                .child(if queue {
                    page("rejection-next", "Правки далее", next, at_end)
                } else {
                    page("draft-next", "Текст далее", next, at_end)
                })
        };
        let reason = match self
            .surface
            .read(cx)
            .state()
            .error
            .as_deref()
            .and_then(|error| error.split_once(':'))
        {
            Some(("page_full", _)) => "Заметка достигла ограничения по размеру.",
            Some(("forbidden", _)) => "Сервер запретил запись. Проверьте права.",
            Some(("invalid_update", _)) => "Сервер не смог применить правку.",
            _ => "Сервер отклонил правку.",
        };
        let heading = format!(
            "{reason} В очереди: {count}. Повтор начнётся с первой правки и остановится при новом отказе."
        );
        column()
            .min_w_0()
            .gap_1()
            .child(
                caption(heading.clone())
                    .id("rejection-status")
                    .test_support()
                    .aria_label(heading)
                    .text_color(rgb(INK)),
            )
            .children(
                changes
                    .iter()
                    .enumerate()
                    .skip(first)
                    .take(QUEUE_PAGE)
                    .map(|(i, change)| {
                        let status = if change.rejected {
                            "отклонена"
                        } else {
                            "зависимая"
                        };
                        let line = format!(
                            "{}. {status} · {} Б · {}",
                            i + 1,
                            change.update.len(),
                            change.id
                        );
                        caption(line.clone())
                            .id(("rejection-change", i))
                            .test_support()
                            .aria_label(line)
                    }),
            )
            .when(count > QUEUE_PAGE, |this| {
                this.child(pages(
                    true,
                    first.saturating_sub(QUEUE_PAGE),
                    first + QUEUE_PAGE,
                    first == 0,
                    first + QUEUE_PAGE >= count,
                ))
            })
            .child(
                div()
                    .id("rejection-draft")
                    .test_support()
                    .aria_label(preview.to_owned())
                    .max_h(px(86.))
                    .overflow_x_scroll()
                    .overflow_y_scroll()
                    .bg(rgb(PAPER))
                    .p_1()
                    .text_size(px(13.))
                    .child(preview.to_owned()),
            )
            .when(draft.len() > DRAFT_PAGE, |this| {
                this.child(pages(
                    false,
                    offset.saturating_sub(DRAFT_PAGE),
                    offset + DRAFT_PAGE,
                    start == 0,
                    end == draft.len(),
                ))
            })
    }

    fn review_panel(&self, review: &RejectionReview, blocked: bool, cx: &Context<Self>) -> Div {
        let panel = self.review_content(review, cx);
        let generation = self.resolution.generation;
        let button = |id: &'static str, label: &'static str, action: Action| {
            let shown = review.clone();
            Button::new(id)
                .small()
                .label(label)
                .disabled(blocked && !matches!(action, Action::Cancel))
                .on_click(cx.listener(move |editor, event: &ClickEvent, window, cx| {
                    if event.click_count() <= 1 {
                        editor.decide(generation, &shown, action, window, cx);
                    }
                }))
        };
        if matches!(&self.resolution.step, Step::Confirm(shown) if shown == review) {
            let count = review.changes().len();
            let shown = review.clone();
            let warning = format!(
                "Удалить всю очередь ({count}) с этого устройства? Эти правки не будут отправлены. Отменить удаление нельзя. Останутся версия сервера и временный черновик."
            );
            panel
                .on_key_down(
                    cx.listener(move |editor, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            cx.stop_propagation();
                            editor.decide(generation, &shown, Action::Cancel, window, cx);
                        }
                    }),
                )
                .child(
                    caption(warning.clone())
                        .id("rejection-warning")
                        .test_support()
                        .aria_label(warning)
                        .text_color(rgb(ERROR)),
                )
                .child(
                    row()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            button("rejection-cancel", "Отмена", Action::Cancel)
                                .track_focus(&self.resolution.cancel),
                        )
                        .child(
                            button("rejection-confirm", "Удалить всю очередь", Action::Confirm)
                                .danger(),
                        ),
                )
        } else {
            panel.child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .child(button("rejection-retry", "Повторить отправку", Action::Retry).primary())
                    .child(
                        button(
                            "rejection-discard",
                            "Отказаться от правок…",
                            Action::Discard,
                        )
                        .track_focus(&self.resolution.discard),
                    ),
            )
        }
    }
}
