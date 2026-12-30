use std::{
    cell::OnceCell,
    sync::{Arc, LazyLock},
};

use gpui::{prelude::*, *};
use gpui_kit::{
    TestSupportExt,
    component::{
        Disableable, Selectable, Side,
        button::{Button, ButtonVariants},
        menu::{PopupMenu, PopupMenuItem},
    },
};
use serde::{Deserialize, Serialize};

use super::{Desktop, preferences::Change, studio_popover};
use crate::ui::*;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Cover {
    #[default]
    Spectrum,
    Prism,
    Silver,
    None,
}

impl Cover {
    fn name(self) -> &'static str {
        match self {
            Self::Spectrum => "Спектр",
            Self::Prism => "Призма",
            Self::Silver => "Серебро",
            Self::None => "Без фона",
        }
    }

    // Static light variants of studioBackground() in the V7 prototype.
    pub(super) fn image(self) -> Option<Arc<Image>> {
        fn png(data: &[u8]) -> Arc<Image> {
            Arc::new(Image::from_bytes(ImageFormat::Png, data.to_vec()))
        }
        static SPECTRUM: LazyLock<Arc<Image>> =
            LazyLock::new(|| png(include_bytes!("spectrum.png")));
        static PRISM: LazyLock<Arc<Image>> = LazyLock::new(|| png(include_bytes!("prism.png")));
        static SILVER: LazyLock<Arc<Image>> = LazyLock::new(|| png(include_bytes!("silver.png")));
        match self {
            Self::Spectrum => Some(SPECTRUM.clone()),
            Self::Prism => Some(PRISM.clone()),
            Self::Silver => Some(SILVER.clone()),
            Self::None => None,
        }
    }

    fn sample(self) -> Div {
        let sample = row()
            .justify_center()
            .w(px(44.))
            .h(px(26.))
            .rounded(px(5.))
            .overflow_hidden()
            .bg(rgb(PAPER))
            .border_1()
            .border_color(rgb(LINE));
        match self.image() {
            Some(cover) => sample.child(img(cover).size_full().object_fit(ObjectFit::Cover)),
            None => sample.child(icon(Glyph::Slash, 18.)),
        }
    }
}

#[derive(Default)]
pub(super) struct CoverPicker {
    pub(super) menu: Option<Entity<PopupMenu>>,
    trigger: OnceCell<FocusHandle>,
}

impl Desktop {
    pub(super) fn studio_cover_button(&self, cx: &Context<Self>) -> Div {
        let picker = &self.studio.cover;
        let open = picker.menu.is_some();
        let label = format!("Обложка Студии · {}", self.studio.preferences.cover.name());
        column()
            .flex_none()
            .relative()
            .child(
                Button::new("studio-cover")
                    .ghost()
                    .icon(icon(Glyph::Palette, 18.))
                    .accessibility_label(label.clone())
                    .tooltip(label)
                    .track_focus(picker.trigger.get_or_init(|| cx.focus_handle()))
                    .aria_expanded(open)
                    .open(open)
                    .disabled(!self.can_customize_studio())
                    .when(!open, |button| {
                        button.on_click(
                            cx.listener(|app, _, window, cx| app.open_cover_menu(window, cx)),
                        )
                    }),
            )
            .when_some(picker.menu.clone(), |this, menu| {
                this.child(studio_popover(menu))
            })
    }

    fn open_cover_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = &self.studio.cover;
        let (Some(trigger), Some(file)) = (picker.trigger.get(), self.studio_files()) else {
            return;
        };
        let items = [
            ("studio-cover-spectrum", Cover::Spectrum),
            ("studio-cover-prism", Cover::Prism),
            ("studio-cover-silver", Cover::Silver),
            ("studio-cover-none", Cover::None),
        ]
        .map(|(id, cover)| {
            let file = file.clone();
            let selected = cover == self.studio.preferences.cover;
            PopupMenuItem::element(move |_, _| {
                row()
                    .id(id)
                    .test_support()
                    .aria_label(cover.name())
                    .aria_selected(selected)
                    .flex_1()
                    .gap_3()
                    .py_2()
                    .child(cover.sample())
                    .child(cover.name())
            })
            .accessibility_label(cover.name())
            .checked(selected)
            .on_click(cx.listener(move |app, _, window, cx| {
                if app.studio.cover.menu.is_some() {
                    app.save_studio_preference(&file, Change::Cover(cover), window, cx);
                }
            }))
        });
        let menu = PopupMenu::build(window, cx, |menu, _, _| {
            let menu = menu
                .action_context(trigger.clone())
                .accessibility_label("Обложка Студии")
                .label("Обложка Студии")
                .check_side(Side::Right)
                .min_w(px(222.));
            items.into_iter().fold(menu, PopupMenu::item)
        });
        cx.subscribe(&menu, |app, source, _: &DismissEvent, cx| {
            if app.studio.cover.menu.as_ref() == Some(&source) {
                app.studio.cover.menu = None;
                cx.notify();
            }
        })
        .detach();
        self.studio.widgets.menu = None;
        window.focus(&menu.focus_handle(cx), cx);
        self.studio.cover.menu = Some(menu);
        cx.notify();
    }
}
