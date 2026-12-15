mod links;

use std::time::Duration;

use gpui::{prelude::*, *};
use gpui_kit::TestSupportExt;
use gpui_kit::component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    input::{InputEvent, InputToken, Redo, Textarea, TextareaState, Undo},
};
use links::Links;
pub use links::OpenIssue;
use nerveboard_client::Client;
use nerveboard_core::Page;
use nerveboard_live::{LiveNote, LiveState};
use tokio::runtime::Handle;

use crate::ui::*;

pub struct Editor {
    pub page: Page,
    editable: bool,
    live: LiveNote,
    state: LiveState,
    links: Links,
    input: Entity<TextareaState>,
    edit_error: Option<String>,
    waiting_to_leave: bool,
    _updates: Task<()>,
}

impl Editor {
    pub fn new(
        page: Page,
        editable: bool,
        live: LiveNote,
        client: Client,
        runtime: Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder(if editable {
                "Начните писать…"
            } else {
                "Здесь пока нет текста."
            })
        });
        cx.subscribe_in(
            &input,
            window,
            |editor, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change | InputEvent::Blur) {
                    editor.sync(window, cx);
                }
            },
        )
        .detach();
        let updates = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
                if this
                    .update_in(cx, |editor, window, cx| {
                        if editor.live.version() != editor.state.version {
                            editor.sync(window, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            page,
            editable,
            live,
            state: LiveState::default(),
            links: Links::new(client, runtime),
            input,
            edit_error: None,
            waiting_to_leave: false,
            _updates: updates,
        }
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.input.focus_handle(cx), cx);
    }

    fn unsaved(&self, cx: &App) -> bool {
        self.state.pending > 0
            || self.input.read(cx).is_composing()
            || self.input.read(cx).value().as_ref() != self.state.text
    }

    pub fn can_leave(&mut self, cx: &mut Context<Self>) -> bool {
        self.waiting_to_leave = self.unsaved(cx);
        if self.waiting_to_leave {
            cx.notify();
        }
        !self.waiting_to_leave
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        if input.is_composing() {
            return;
        }
        let value = input.value();
        // state() drains the network queue. Submit what the user typed against the
        // last *displayed* replica before reading it, even if a tick beats Change.
        if self.editable
            && self.state.ready
            && value.as_ref() != self.state.text
            && let Err(error) = self.live.edit(value.to_string())
        {
            self.edit_error = Some(format!("Правка не отправлена. {error}"));
            cx.notify();
            return;
        }
        self.edit_error = None;
        let next = self.live.state();
        let text_changed = next.text != self.state.text;
        self.state = next;
        let text = &self.state.text;
        if value.as_ref() != text {
            self.input.update(cx, |input, cx| {
                let selection = input.selected_range();
                let reversed = input.is_selection_reversed();
                let scroll = input.scroll_offset();
                let shift = remap_offsets(&value, text);
                // Kit's set_value is silent, but resets both selection and scroll.
                input.set_value(text.clone(), window, cx);
                input.set_selected_range_with_direction(
                    shift(selection.start)..shift(selection.end),
                    reversed,
                    cx,
                );
                input.set_scroll_offset(scroll, cx);
            });
        }
        if self.state.pending == 0 {
            self.waiting_to_leave = false;
        }
        if text_changed {
            self.preview_links(cx);
        }
        cx.notify();
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editable || !self.state.ready || self.input.read(cx).is_composing() {
            return;
        }
        self.sync(window, cx);
        if self.edit_error.is_some() {
            return;
        }
        match self.live.undo() {
            Ok(()) => self.sync(window, cx),
            Err(error) => {
                self.edit_error = Some(format!("Не удалось отменить правку. {error}"));
                cx.notify();
            }
        }
        self.focus(window, cx);
    }

    fn status(&self) -> Div {
        let state = &self.state;
        let (color, label) = if !state.ready && state.error.is_none() {
            (MUTED, "Подключение…".to_string())
        } else if !state.connected {
            (
                0x99600e,
                format!("Нет связи · не отправлено {}", state.pending),
            )
        } else if state.pending > 0 {
            (MUTED, format!("Сохранение… ({})", state.pending))
        } else {
            (OK, "Синхронизировано".to_string())
        };
        row()
            .gap_2()
            .text_size(px(12.))
            .text_color(rgb(color))
            .child(div().size(px(7.)).rounded_full().bg(rgb(color)))
            .child(label)
    }

    fn warning_message(&self) -> Option<&str> {
        if let Some(error) = &self.edit_error {
            return Some(error);
        }
        if self.waiting_to_leave {
            return Some("Перед выходом дождитесь синхронизации правок.");
        }
        let error = self.state.error.as_deref()?;
        Some(if error.starts_with("forbidden") || error.contains("403") {
            "Доступ к заметке закрыт. Уточните права у администратора."
        } else if error.starts_with("unauthorized") || error.contains("401") {
            "Срок действия сеанса истёк. Войдите в аккаунт заново."
        } else if self.state.ready {
            "Можно продолжать писать. Правки отправятся после восстановления связи."
        } else {
            "Не удалось открыть заметку. Проверьте подключение к серверу."
        })
    }
}

impl Focusable for Editor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.state.ready;
        let toolbar = row()
            .w_full()
            .pl(px(10.))
            .gap_3()
            .child(self.status())
            .child(div().flex_1())
            .when(self.editable, |this| this.child(self.link_button(cx)))
            .when(self.editable, |this| {
                this.child(
                    Button::new("undo")
                        .small()
                        .ghost()
                        .icon(icon(Glyph::Undo2, 16.))
                        .label("Отменить")
                        .tooltip("Отменить свою правку (⌘Z)")
                        .disabled(!ready)
                        .on_click(cx.listener(|editor, _, window, cx| editor.undo(window, cx))),
                )
            })
            .when(!self.editable, |this| this.child(caption("Только чтение")));
        let body = column()
            .size_full()
            .max_w(px(810.))
            .gap_3()
            .pt(px(34.))
            .pb(px(14.))
            .child(toolbar)
            .when(self.links.picking, |this| this.child(self.picker(cx)))
            .when_some(self.warning_message(), |this, msg| this.child(warning(msg)))
            .child(
                div()
                    .mt_3()
                    .pl(px(10.))
                    .text_size(px(31.))
                    .font_weight(FontWeight::BOLD)
                    .child(self.page.title.clone()),
            )
            .child(
                div()
                    .id("editor")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .capture_action(cx.listener(|editor, _: &Undo, window, cx| {
                        cx.stop_propagation();
                        editor.undo(window, cx);
                    }))
                    .capture_action(|_: &Redo, _, cx| cx.stop_propagation())
                    .child(
                        Textarea::new(&self.input)
                            .token(|token, _, _| {
                                InputToken::new(token)
                                    .icon(Glyph::SquareCheck)
                                    .text_size(px(14.))
                                    .cursor_pointer()
                                    .when(!token.is_selected(), |this| {
                                        this.bg(rgb(TINT))
                                            .border_color(rgb(TINT))
                                            .text_color(rgb(ACCENT))
                                    })
                            })
                            .on_token_click(cx.listener(Self::open_link))
                            .appearance(false)
                            .bordered(false)
                            .aria_label("Текст заметки")
                            .h(relative(1.))
                            .text_size(px(17.))
                            .line_height(px(27.))
                            .readonly(!ready || !self.editable),
                    ),
            )
            .when(ready, |this| {
                this.child(caption(format!("Версия {}", self.state.revision)).pl(px(10.)))
            });
        row().size_full().px(px(50.)).justify_center().child(body)
    }
}

// Input selections use byte offsets. Preserve the endpoints in the unchanged
// prefix and suffix. Keep the caret before a simultaneous insertion at its edge.
fn remap_offsets(old: &str, new: &str) -> impl Fn(usize) -> usize {
    let prefix = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let suffix = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let (old_end, new_end) = (old.len() - suffix, new.len() - suffix);
    move |offset| {
        if offset <= prefix {
            offset
        } else {
            new_end + offset.saturating_sub(old_end)
        }
    }
}
