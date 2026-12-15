//! Два независимых редактора в одном окне. Сеть заменяют две очереди в памяти.
use std::{cell::RefCell, rc::Rc};

use gpdoc::{DocumentSource, Editor, EditorConfig, EditorSurface, EditorView, Node};
use gpdoc_plugin_collaboration::{
    Collaboration, CollaborationView, RelativeSelection, StateVector,
};
use gpdoc_plugin_collaboration_caret::{RemoteCaret, collaboration_carets};
use gpdoc_plugin_paragraph::paragraph;
use gpui_kit::{
    component::button::{Button, ButtonVariants},
    prelude::*,
    *,
};

const NAMES: [&str; 2] = ["Алиса", "Борис"];
const COLORS: [u32; 2] = [0x24685a, 0x8250ad];
type Cursor = Rc<RefCell<Option<RelativeSelection>>>;

fn config(other: usize, cursor: Cursor) -> EditorConfig {
    EditorConfig::builder()
        .plugin(paragraph())
        .plugin(collaboration_carets(move |session| {
            let Some(position) = cursor.borrow().clone() else {
                return Vec::new();
            };
            vec![RemoteCaret {
                client: other as u64,
                user: [("color".into(), format!("#{:06x}", COLORS[other]).into())]
                    .into_iter()
                    .collect(),
                selection: session.resolve_selection(&position),
            }]
        }))
        .build()
        .unwrap()
}

struct Replica {
    view: Entity<EditorView>,
    cursor: Cursor,
    outbox: Rc<RefCell<Vec<Vec<u8>>>>,
}

struct Pair {
    replicas: [Replica; 2],
    paused: bool,
}

impl Pair {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cursors: [Cursor; 2] = Default::default();
        let configs = [config(1, cursors[1].clone()), config(0, cursors[0].clone())];
        let blocks = [
            "В пятницу запускаем доставку по центру города.",
            "Алиса проверит адреса на карте.",
            "Борис уточнит время выдачи заказов.",
        ]
        .map(|s| Node::textblock("paragraph", s));
        // Генерируем ID начальных операций один раз для обеих копий.
        let editor = Editor::from_document(&configs[0], blocks.to_vec()).unwrap();
        let alice = Collaboration::new(editor, "default").unwrap();
        let snapshot = alice.update_since(&StateVector::default()).unwrap();
        let bob = Collaboration::from_update(&configs[1], "default", &snapshot).unwrap();
        let replicas = [(0, alice), (1, bob)].map(|(i, session)| {
            let view = configs[i].open(DocumentSource::Empty, cx).unwrap();
            let outbox = Rc::new(RefCell::new(Vec::new()));
            let queue = outbox.clone();
            view.update(cx, |v, cx| {
                v.bind_collaboration(
                    session,
                    move |bytes| queue.borrow_mut().push(bytes),
                    window,
                    cx,
                )
                .unwrap();
            });
            cx.observe_in(&view, window, |this, _, window, cx| this.sync(window, cx))
                .detach();
            let handle = view.focus_handle(cx).tab_stop(true);
            cx.on_focus(&handle, window, Self::sync).detach();
            cx.on_blur(&handle, window, Self::sync).detach();
            Replica {
                view,
                cursor: cursors[i].clone(),
                outbox,
            }
        });
        if !gpui_kit::is_mobile() && window.viewport_size().width >= px(720.) {
            cx.focus_view(&replicas[0].view, window);
        }
        Self {
            replicas,
            paused: false,
        }
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (i, source) in self.replicas.iter().enumerate() {
            let target = &self.replicas[1 - i];
            if !self.paused {
                for update in source.outbox.take() {
                    target.view.update(cx, |v, cx| {
                        v.receive_collaboration_update(update, window, cx).unwrap();
                    });
                }
            }
            let focus = source.view.focus_handle(cx);
            // При переходе между двумя редакторами Android оставляет одну IME
            // открытой. Ей нужны текст и позиция курсора уже новой копии.
            if gpui_kit::is_mobile() && focus.is_focused(window) {
                window.notify_text_input_changed(&focus);
            }
            let caret = if !self.paused && focus.is_focused(window) {
                source
                    .view
                    .read(cx)
                    .collaboration()
                    .unwrap()
                    .relative_selection()
            } else {
                None
            };
            source.cursor.replace(caret);
        }
        cx.notify();
    }

    fn pane(&self, i: usize, window: &Window, cx: &App) -> Div {
        let view = &self.replicas[i].view;
        let focus = view.focus_handle(cx);
        let focused = focus.is_focused(window);
        let mobile = gpui_kit::is_mobile();
        // При первом фокусе GPUI сам показывает клавиатуру. Повторный запрос
        // нужен лишь после её закрытия без потери фокуса ввода.
        let reopen_keyboard = mobile
            && window.insets().ime.bottom == px(0.)
            && self
                .replicas
                .iter()
                .any(|replica| replica.view.focus_handle(cx).is_focused(window));
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(0xffffff))
            .rounded_lg()
            .border_1()
            .border_color(rgb(if focused { COLORS[i] } else { 0xdcded9 }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_5()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(0xe8eae5))
                    .text_sm()
                    .text_color(rgb(COLORS[i]))
                    .child(div().size(px(9.)).rounded_full().bg(rgb(COLORS[i])))
                    .child(NAMES[i])
                    .when(mobile, |row| {
                        row.px_3().py_1().child(div().flex_1()).child(
                            Button::new(("undo", i))
                                .ghost()
                                .h(px(40.))
                                .label("Отменить")
                                .on_click(move |_, window, cx| {
                                    // Действие gpdoc адресуем конкретной реплике.
                                    let undo = cx.build_action("gpdoc::Undo", None).unwrap();
                                    focus.dispatch_action(undo.as_ref(), window, cx);
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .when(reopen_keyboard, |area| {
                        area.on_mouse_down(MouseButton::Left, |_, window, _| {
                            window.request_virtual_keyboard();
                        })
                    })
                    .child(
                        EditorSurface::new(view)
                            .text_size(px(17.))
                            .line_height(px(28.))
                            .layout(|document| document.p(px(if mobile { 12. } else { 20. }))),
                    ),
            )
    }
}

impl Render for Pair {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let insets = window.insets();
        let keyboard = gpui_kit::is_mobile() && insets.ime.bottom > px(0.);
        let insets = insets.effective();
        let narrow = window.viewport_size().width < px(720.);
        let gap = if narrow { px(12.) } else { px(26.) };
        let pending: usize = self.replicas.iter().map(|r| r.outbox.borrow().len()).sum();
        let info = if self.paused {
            format!("Обмен на паузе. Правок в очереди — {pending}")
        } else {
            "Поставьте обмен на паузу и измените обе копии заметки.".to_owned()
        };
        let toggle = Button::new("sync")
            .outline()
            .when(gpui_kit::is_mobile(), |button| button.h(px(44.)))
            .label(if self.paused {
                "Объединить правки"
            } else {
                "Пауза обмена"
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.paused = !this.paused;
                this.sync(window, cx);
            }));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0xf5f6f2))
            .text_color(rgb(0x242e2a))
            .when(
                cfg!(any(target_family = "wasm", target_os = "android")),
                |ui| ui.font_family("Noto Sans"),
            )
            .pt(insets.top + gap)
            .pb(insets.bottom + gap)
            .pl(insets.left + gap)
            .pr(insets.right + gap)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .when(keyboard, |row| row.mb(gap))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .when(!keyboard, |title| title.text_lg().child("Nervboard"))
                            .when(keyboard, |title| {
                                title.text_sm().child(if self.paused {
                                    format!("В очереди: {pending}")
                                } else {
                                    "План доставки".to_owned()
                                })
                            }),
                    )
                    .child(toggle),
            )
            .when(!keyboard, |ui| {
                ui.child(
                    div()
                        .mt(gap)
                        .mb_1()
                        .text_2xl()
                        .font_weight(FontWeight::BOLD)
                        .child("План доставки"),
                )
                .child(
                    div()
                        .text_sm()
                        .mb(gap)
                        .text_color(rgb(0x536059))
                        .child(info),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .when(narrow, |row| row.flex_col())
                    .child(self.pane(0, window, cx))
                    .child(self.pane(1, window, cx)),
            )
    }
}

pub fn open(cx: &mut App) {
    // При инициализации Kit ищет системные шрифты. В AOSP и браузере может
    // не оказаться ни одного шрифта из резервного списка GPUI.
    #[cfg(any(target_family = "wasm", target_os = "android"))]
    cx.text_system()
        .add_fonts(vec![
            std::borrow::Cow::Borrowed(ttf_noto_sans::REGULAR),
            std::borrow::Cow::Borrowed(ttf_noto_sans::BOLD),
        ])
        .unwrap();
    gpui_kit::init(cx);
    gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
        window.set_window_title("Nervboard · Две копии заметки");
        cx.new(|cx| Pair::new(window, cx))
    })
    .detach_and_log_err(cx);
    cx.activate(true);
}
