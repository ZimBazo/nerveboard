use gpui::{prelude::*, *};
use gpui_kit::{
    TestSupportExt,
    component::{
        Disableable, Selectable, Sizable,
        button::{Button, ButtonVariants},
        menu::{PopupMenu, PopupMenuItem},
    },
};
use nerveboard_live::BlockKind::{self, *};

use super::Editor;
use crate::ui::column;

actions!(block_kind, [ChooseKind]);

const KINDS: [BlockKind; 7] = [
    Paragraph,
    Heading,
    Heading2,
    BulletedItem,
    NumberedItem,
    Checkbox(false),
    Checkbox(true),
];

fn labels(kind: BlockKind) -> (&'static str, &'static str) {
    match kind {
        Paragraph => ("Абзац", "Абзац"),
        Heading => ("Заголовок 1", "Заголовок 1"),
        Heading2 => ("Заголовок 2", "Заголовок 2"),
        BulletedItem => ("• Список", "Маркированный пункт"),
        NumberedItem => ("1. Список", "Нумерованный пункт"),
        Checkbox(false) => ("☐ Чекбокс", "Чекбокс: не выполнено"),
        Checkbox(true) => ("☑ Чекбокс", "Чекбокс: выполнено"),
    }
}

impl Editor {
    pub(super) fn kind_picker(&self, cx: &Context<Self>) -> Div {
        let surface = self.surface.read(cx);
        let current = surface.current_block();
        let open = self.kind_menu.is_some();
        let (short, name) = current
            .as_ref()
            .map_or(("Тип блока", "Нет блока"), |&(_, _, kind)| labels(kind));
        column()
            .flex_none()
            .child(
                Button::new("block-kind")
                    .ghost()
                    .small()
                    .w(px(126.))
                    .label(short)
                    .accessibility_label(format!("Тип блока: {name}"))
                    .aria_expanded(open)
                    .open(open)
                    .dropdown_caret(true)
                    .tooltip("Изменить тип текущего блока (⌘⇧K)")
                    .disabled(!surface.mutation_ready() || current.is_none())
                    // When open, the menu's outside press already dismisses it.
                    .when(!open, |button| {
                        button.on_click(
                            cx.listener(|editor, _, window, cx| editor.open_kind_menu(window, cx)),
                        )
                    }),
            )
            .when_some(self.kind_menu.clone(), |this, menu| {
                this.child(deferred(
                    anchored().snap_to_window_with_margin(px(8.)).child(menu),
                ))
            })
    }

    pub(super) fn open_kind_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let surface = self.surface.read(cx);
        if !surface.mutation_ready() {
            return;
        }
        let Some((displayed, block, current)) = surface.current_block() else {
            return;
        };
        let focus = surface.focus_handle(cx);
        // Capture the original target once. A poll may change the head while the menu is open.
        let items = KINDS.map(|kind| {
            let (_, label) = labels(kind);
            let block = block.clone();
            PopupMenuItem::element(move |_, _| {
                div()
                    .id(SharedString::from(format!("block-kind-{}", kind.encode())))
                    .test_support()
                    .aria_label(label)
                    .child(label)
            })
            .accessibility_label(label)
            .checked(kind == current)
            .on_click(cx.listener(move |editor, _, window, cx| {
                editor.surface.update(cx, |surface, cx| {
                    let _ = surface.set_kind(displayed, block.clone(), kind, window, cx);
                });
            }))
        });
        let menu = PopupMenu::build(window, cx, |menu, _, _| {
            let menu = menu
                .action_context(focus)
                .accessibility_label("Тип блока")
                .scrollable(true)
                .min_w(px(224.));
            items.into_iter().fold(menu, PopupMenu::item)
        });
        cx.subscribe(&menu, |editor, source, _: &DismissEvent, cx| {
            if editor.kind_menu.as_ref() == Some(&source) {
                editor.kind_menu = None;
                cx.notify();
            }
        })
        .detach();
        window.focus(&menu.focus_handle(cx), cx);
        self.kind_menu = Some(menu);
        self.surface
            .update(cx, |surface, _| surface.kind_refused = false);
        cx.notify();
    }
}
