mod kind;
mod links;
mod rejection;
pub(crate) mod surface;

use gpui::{prelude::*, *};
use gpui_kit::{
    TestSupportExt,
    component::{
        Disableable, Sizable,
        button::{Button, ButtonVariants},
        menu::PopupMenu,
    },
};
use links::Links;
use nerveboard_client::Client;
use nerveboard_core::Page;
use nerveboard_live::{LiveNote, LiveState};
use surface::{BlockSurface, GroupAction, SurfaceChanged};
use tokio::runtime::Handle;

use crate::{shell::OpenIssue, ui::*};

#[derive(Clone)]
pub struct PageChanged(pub Page);
impl EventEmitter<PageChanged> for Editor {}

#[derive(Clone, Copy)]
pub enum PageAction {
    Rename,
    Archive,
}
impl EventEmitter<PageAction> for Editor {}

/// Host owns metadata and task presentation, not document text or another LiveNote.
pub struct Editor {
    pub page: Page,
    editable: bool,
    state: LiveState,
    links: Links,
    surface: Entity<BlockSurface>,
    kind_menu: Option<Entity<PopupMenu>>,
    pub(crate) session: Option<crate::shell::NoteSession>,
    resolution: rejection::Resolution,
    waiting_to_leave: bool,
}

impl Editor {
    pub(super) fn can_edit(&self) -> bool {
        self.editable && !self.page.archived
    }

    pub fn set_metadata(&mut self, page: &Page, cx: &mut Context<Self>) {
        if page.id != self.page.id || page.space_id != self.page.space_id {
            return;
        }
        if self.page.title != page.title || self.page.archived != page.archived {
            self.page.title.clone_from(&page.title);
            self.page.archived = page.archived;
            let writable = self.can_edit();
            self.surface
                .update(cx, |surface, cx| surface.set_writable(writable, cx));
            self.restore_creation(cx);
            cx.emit(PageChanged(self.page.clone()));
            cx.notify();
        }
    }

    pub fn new(
        page: Page,
        editable: bool,
        live: LiveNote,
        client: Client,
        runtime: Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let surface = Self::subscribe_surface(live, editable && !page.archived, window, cx);
        let state = surface.read(cx).state().clone();
        let mut editor = Self {
            page,
            editable,
            state,
            links: Links::new(client, runtime),
            surface,
            kind_menu: None,
            session: None,
            resolution: rejection::Resolution::new(cx),
            waiting_to_leave: false,
        };
        editor.restore_creation(cx);
        editor
    }

    fn subscribe_surface(
        live: LiveNote,
        writable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<BlockSurface> {
        let surface = cx.new(|cx| BlockSurface::new(live, writable, window, cx));
        cx.subscribe(&surface, |editor, source, _: &SurfaceChanged, cx| {
            if source == editor.surface {
                editor.surface_changed(cx);
            }
        })
        .detach();
        cx.subscribe(&surface, |editor, source, event: &OpenIssue, cx| {
            if source == editor.surface {
                cx.emit(OpenIssue(event.0));
            }
        })
        .detach();
        surface
    }

    fn surface_changed(&mut self, cx: &mut Context<Self>) {
        let next = self.surface.read(cx).state().clone();
        let metadata_changed = next.page != self.state.page;
        self.resolution.observe(&next);
        self.state = next;
        // A local host metadata response may beat the WebSocket metadata. Do
        // not undo it merely because selection/status emitted another event.
        if metadata_changed && let Some(page) = self.state.page.clone() {
            self.set_metadata(&page, cx);
        }
        if !self.unsaved(cx) {
            self.waiting_to_leave = false;
        }
        self.preview_links(cx);
        self.restore_creation(cx);
        self.finish_created_link(cx);
        cx.notify();
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.surface.focus_handle(cx), cx);
    }

    fn unsaved(&self, cx: &App) -> bool {
        // Read the current child state, not a deferred host notification.
        let surface = self.surface.read(cx);
        self.resolution.awaiting_queue()
            || surface.state().pending > 0
            || surface.state().held > 0
            || surface.has_unsubmitted_input()
            || self.links.creation_in_flight()
    }

    pub fn can_leave(&mut self, cx: &mut Context<Self>) -> bool {
        self.waiting_to_leave = self.unsaved(cx);
        if self.waiting_to_leave {
            cx.notify();
        }
        !self.waiting_to_leave
    }

    fn history(&mut self, redo: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.surface.update(cx, |surface, cx| {
            if redo {
                surface.redo(window, cx)
            } else {
                surface.undo(window, cx)
            }
        });
        self.focus(window, cx);
        self.surface_changed(cx);
    }

    fn move_block(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.surface
            .update(cx, |surface, cx| surface.move_current(down, window, cx));
        self.focus(window, cx);
        self.surface_changed(cx);
    }

    fn group_commands(&self, cx: &Context<Self>) -> Option<Div> {
        let surface = self.surface.read(cx);
        let range = surface.group_range()?;
        let view = surface.state().blocks.as_ref()?;
        let displayed = view.displayed;
        let heading = range.len() == 1
            && matches!(
                view.blocks[range.start].kind,
                nerveboard_live::BlockKind::Heading | nerveboard_live::BlockKind::Heading2
            );
        let button = |id: &'static str, label: &'static str, hint: &'static str, action| {
            Button::new(id)
                .small()
                .ghost()
                .label(label)
                .tooltip(hint)
                .on_click(cx.listener(move |editor, _, window, cx| {
                    editor.surface.update(cx, |s, cx| {
                        if s.state()
                            .blocks
                            .as_ref()
                            .is_some_and(|v| v.displayed == displayed)
                        {
                            s.group_action(action, window, cx);
                        }
                    });
                    editor.focus(window, cx);
                }))
        };
        Some(
            row()
                .flex_wrap()
                .gap_1()
                .child(caption(format!("Выбрано блоков: {}", range.len())))
                .when(heading, |this| {
                    this.child(button(
                        "group-section",
                        "Весь раздел",
                        "Выделить раздел (⌘⇧J)",
                        GroupAction::Section,
                    ))
                })
                .child(button(
                    "group-copy",
                    "Копировать",
                    "Копировать блоки (⌘C)",
                    GroupAction::Copy,
                ))
                .when(self.can_edit() && surface.group_writable(), |this| {
                    this.child(button(
                        "group-cut",
                        "Вырезать",
                        "Вырезать блоки (⌘X)",
                        GroupAction::Cut,
                    ))
                    .child(button(
                        "group-paste",
                        "Вставить ниже",
                        "Вставить после группы (⌘V)",
                        GroupAction::Paste,
                    ))
                    .child(button(
                        "group-duplicate",
                        "Дублировать",
                        "Дублировать блоки (⌘D)",
                        GroupAction::Duplicate,
                    ))
                    .child(button(
                        "group-delete",
                        "Удалить",
                        "Удалить блоки (Delete)",
                        GroupAction::Delete,
                    ))
                }),
        )
    }

    fn status(&self, cx: &App) -> Div {
        let surface = self.surface.read(cx);
        let state = surface.state();
        let (color, label) = if surface.has_unsubmitted_input() {
            (
                0x99600e,
                "UI-ввод не сохранён · черновик только в памяти".into(),
            )
        } else if state.held > 0 {
            (
                ERROR,
                format!("Правки удержаны: {} из {}", state.held, state.pending),
            )
        } else if !state.ready {
            (MUTED, "Ввод недоступен · подключение/остановка".into())
        } else if !state.connected {
            (
                0x99600e,
                format!("Нет связи · не отправлено {}", state.pending),
            )
        } else if state.pending > 0 {
            (MUTED, format!("Сохранение… ({})", state.pending))
        } else {
            (OK, "Синхронизировано".into())
        };
        let details = format!(
            "{} · {} · очередь {} · удержано {} · draft: {}",
            if state.ready {
                "Готов"
            } else {
                "Не готов"
            },
            if state.connected {
                "Есть связь"
            } else {
                "Нет связи"
            },
            state.pending,
            state.held,
            if state.draft_durable {
                "на диске"
            } else if state.draft.is_some() {
                "в памяти"
            } else {
                "нет"
            }
        );
        column()
            .gap_1()
            .child(
                caption(label.clone())
                    .id("note-sync-status")
                    .test_support()
                    .aria_label(label)
                    .text_color(rgb(color)),
            )
            .child(
                caption(details.clone())
                    .id("note-live-state")
                    .test_support()
                    .aria_label(details),
            )
    }
}

impl Focusable for Editor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.surface.focus_handle(cx)
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editable = self.can_edit();
        if !self.surface.read(cx).mutation_ready()
            && let Some(menu) = self.kind_menu.take()
            && menu.focus_handle(cx).is_focused(window)
        {
            self.focus(window, cx);
        }
        let surface = self.surface.read(cx);
        let (undo, redo, up, down) = (
            surface.can_undo(),
            surface.can_redo(),
            surface.can_move(false),
            surface.can_move(true),
        );
        let scroll = surface.scroll.clone();
        let ui_draft = surface.has_unsubmitted_input();
        let state = surface.state();
        let held = state.held > 0 || self.resolution.awaiting_queue();
        let show_error = !(self.resolution.awaiting_queue() || state.rejection.is_some());
        let group = self.group_commands(cx);
        let grouped = group.is_some();
        let toolbar =
            row()
                .w_full()
                .flex_wrap()
                .gap_2()
                .child(self.status(cx))
                .child(div().flex_1())
                .when_some(group, |this, commands| this.child(commands))
                .when(!grouped, |this| this.child(self.kind_picker(cx)))
                .when(editable && !grouped, |this| {
                    this.child(self.create_issue_button(cx))
                        .child(self.link_button(cx))
                })
                .when(editable, |this| {
                    this.child(
                        Button::new("undo")
                            .small()
                            .ghost()
                            .label("Отменить")
                            .tooltip("Отменить свою правку (⌘Z)")
                            .disabled(!undo)
                            .on_click(cx.listener(|editor, _, window, cx| {
                                editor.history(false, window, cx)
                            })),
                    )
                    .child(
                        Button::new("redo")
                            .small()
                            .ghost()
                            .label("Повторить")
                            .tooltip("Повторить свою правку (⌘⇧Z)")
                            .disabled(!redo)
                            .on_click(cx.listener(|editor, _, window, cx| {
                                editor.history(true, window, cx)
                            })),
                    )
                    .child(
                        Button::new("block-up")
                            .small()
                            .ghost()
                            .label(if grouped {
                                "Выше"
                            } else {
                                "Блок выше"
                            })
                            .tooltip("Переместить выше (⌥↑)")
                            .disabled(!up)
                            .on_click(cx.listener(|editor, _, window, cx| {
                                editor.move_block(false, window, cx)
                            })),
                    )
                    .child(
                        Button::new("block-down")
                            .small()
                            .ghost()
                            .label(if grouped {
                                "Ниже"
                            } else {
                                "Блок ниже"
                            })
                            .tooltip("Переместить ниже (⌥↓)")
                            .disabled(!down)
                            .on_click(cx.listener(|editor, _, window, cx| {
                                editor.move_block(true, window, cx)
                            })),
                    )
                })
                .when(!editable, |this| this.child(caption("Только чтение")));
        let body = column().size_full().min_h_0().min_w_0().max_w(px(920.)).gap_3().pt(px(24.)).pb(px(14.))
            .child(toolbar)
            .when_some(surface.group_error, |this, msg| this.child(warning(msg).id("group-refused").test_support()))
            .when(self.surface.read(cx).kind_refused, |this| this.child(warning("Тип не изменён. Проверьте блок и выберите тип заново.").id("block-kind-refused").test_support()))
            .when(self.surface.read(cx).bold_refused, |this| this.child(warning("Начертание не изменено. Проверьте выделение и доступ к заметке.").id("block-bold-refused").test_support()))
            .when(editable && self.links.picking, |this| this.child(self.picker(cx)))
            .when_some(self.issue_creation_message(), |this, msg| this.child(warning(msg)))
            .when_some(self.creation_actions(cx), |this, actions| this.child(actions))
            .when(self.waiting_to_leave, |this| this.child(warning("Перед уходом завершите ввод и дождитесь подтверждения правок. Для удержанной очереди выберите действие.")))
            .when_some(state.error.as_ref().filter(|_| show_error), |this, error| this.child(warning(error)))
            .when(ui_draft, |this| this.child(row().flex_wrap().gap_2().child(caption("UI-черновик (IME/непринятый ввод) только в памяти; это не черновик LiveNote."))
                .child(Button::new("copy-ui-draft").small().label("Скопировать UI-черновик").on_click(cx.listener(|editor, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(editor.surface.read(cx).copy_text()));
                })))
                .child(Button::new("reset-ui-draft").small().label("Вернуться к заметке").on_click(cx.listener(|editor, _, window, cx| {
                    editor.surface.update(cx, |surface, cx| surface.reset_input(window, cx));
                })))))
            .when_some(self.draft_panel(cx), |this, panel| this.child(panel))
            .child(row().gap_2()
                .child(div().id("note-title").test_support().aria_label(self.page.title.clone()).min_w_0().flex_1().text_size(px(31.)).font_weight(FontWeight::BOLD).child(self.page.title.clone()))
                .when(self.page.archived, |this| this.child(caption("В архиве").id("note-archived").test_support()))
                .when(editable, |this| this
                    .child(Button::new("note-rename").small().ghost().label("Переименовать").on_click(cx.listener(|editor, _, _, cx| { if editor.can_edit() { cx.emit(PageAction::Rename); } })))
                    .child(Button::new("note-archive").small().ghost().label("В архив").on_click(cx.listener(|editor, _, _, cx| { if editor.can_edit() { cx.emit(PageAction::Archive); } })))))
            .child(div().id("editor").test_support().aria_label("Текст заметки").flex_1().min_h_0().when(held, |this| this.min_h(px(72.))).w_full().overflow_y_scroll().track_scroll(&scroll)
                .on_action(cx.listener(|editor, _: &kind::ChooseKind, window, cx| editor.open_kind_menu(window, cx)))
                .child(self.surface.clone()))
            .child(self.linked_issues(cx))
            .when(state.ready, |this| this.child(caption(format!("Версия {}", state.revision))))
            .id("note-body").when(held, |this| this.overflow_y_scroll());
        row()
            .size_full()
            .min_h_0()
            .px(px(24.))
            .justify_center()
            .child(body)
    }
}
