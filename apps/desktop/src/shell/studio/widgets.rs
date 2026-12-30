use std::{cell::OnceCell, collections::BTreeSet};

use gpui::{prelude::*, *};
use gpui_kit::{
    TestSupportExt,
    base::Checkbox,
    component::{
        Disableable, Selectable,
        button::{Button, ButtonVariants},
    },
};
use serde::{Deserialize, Serialize};

use super::{
    Desktop,
    preferences::{Change, StudioFiles},
    studio_popover,
};
use crate::ui::*;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Widget {
    Progress,
    Dates,
    Load,
    Pages,
    Tasks,
}

impl Widget {
    const ALL: [Self; 5] = [
        Self::Progress,
        Self::Dates,
        Self::Load,
        Self::Pages,
        Self::Tasks,
    ];

    fn item(self) -> (&'static str, &'static str) {
        match self {
            Self::Progress => ("studio-widget-progress", "Ход проекта"),
            Self::Dates => ("studio-widget-dates", "Неделя"),
            Self::Load => ("studio-widget-load", "Загрузка"),
            Self::Pages => ("studio-widget-pages", "Продолжить"),
            Self::Tasks => ("studio-widget-tasks", "Задачи"),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "BTreeSet<Widget>")]
pub(super) struct Widgets(BTreeSet<Widget>);

impl Default for Widgets {
    fn default() -> Self {
        Self(Widget::ALL.into_iter().collect())
    }
}

impl TryFrom<BTreeSet<Widget>> for Widgets {
    type Error = &'static str;

    fn try_from(set: BTreeSet<Widget>) -> Result<Self, Self::Error> {
        if set.is_empty() {
            return Err("No visible Studio widgets");
        }
        Ok(Self(set))
    }
}

impl Widgets {
    pub(super) fn has(&self, widget: Widget) -> bool {
        self.0.contains(&widget)
    }

    pub(super) fn schedule(&self) -> bool {
        self.has(Widget::Dates) || self.has(Widget::Tasks)
    }

    pub(super) fn summary(&self) -> bool {
        self.has(Widget::Pages) || self.has(Widget::Progress) || self.has(Widget::Load)
    }

    fn locked(&self, widget: Widget) -> bool {
        self.0.len() == 1 && self.has(widget)
    }

    pub(super) fn toggled(&self, widget: Widget) -> Option<Self> {
        if self.locked(widget) {
            return None;
        }
        let mut next = self.clone();
        if !next.0.remove(&widget) {
            next.0.insert(widget);
        }
        Some(next)
    }

    fn next(&self, start: usize, reverse: bool) -> usize {
        let count = Widget::ALL.len();
        let step = if reverse { count - 1 } else { 1 };
        let mut index = (start + step) % count;
        // At most one item can be locked.
        if self.locked(Widget::ALL[index]) {
            index = (index + step) % count;
        }
        index
    }
}

#[derive(Default)]
pub(super) struct WidgetPicker {
    pub(super) menu: Option<WidgetMenu>,
    trigger: OnceCell<FocusHandle>,
}

pub(super) struct WidgetMenu {
    root: FocusHandle,
    items: [FocusHandle; Widget::ALL.len()],
    files: StudioFiles,
    _blur: Subscription,
}

impl Desktop {
    pub(super) fn studio_widgets_button(&self, cx: &Context<Self>) -> Div {
        let picker = &self.studio.widgets;
        let open = picker.menu.is_some();
        let label = "Настроить виджеты";
        column()
            .flex_none()
            .relative()
            .child(
                Button::new("studio-widgets")
                    .ghost()
                    .icon(icon(Glyph::SlidersHorizontal, 18.))
                    .accessibility_label(label)
                    .tooltip(label)
                    .track_focus(picker.trigger.get_or_init(|| cx.focus_handle()))
                    .aria_expanded(open)
                    .open(open)
                    .disabled(!self.can_customize_studio())
                    .when(!open, |button| {
                        button.on_click(
                            cx.listener(|app, _, window, cx| app.open_widget_menu(window, cx)),
                        )
                    }),
            )
            .when_some(picker.menu.as_ref(), |this, menu| {
                this.child(studio_popover(self.widget_menu(menu, cx)))
            })
    }

    fn open_widget_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(files) = self.studio_files() else {
            return;
        };
        self.studio.cover.menu = None;
        let root = cx.focus_handle();
        let items = Widget::ALL.map(|_| cx.focus_handle());
        let first = self
            .studio
            .preferences
            .widgets()
            .next(items.len() - 1, false);
        window.focus(&items[first], cx);
        let blur = cx.on_focus_out(&root, window, |app, _, _, cx| {
            app.studio.widgets.menu = None;
            cx.notify();
        });
        self.studio.widgets.menu = Some(WidgetMenu {
            root,
            items,
            files,
            _blur: blur,
        });
        cx.notify();
    }

    fn widget_menu(&self, menu: &WidgetMenu, cx: &Context<Self>) -> impl IntoElement + use<> {
        let visible = self.studio.preferences.widgets();
        column()
            .id("studio-widgets-menu")
            .test_support()
            .role(gpui::Role::Group)
            .aria_label("Виджеты")
            .track_focus(&menu.root)
            .occlude()
            .w(px(222.))
            .p_1()
            .bg(rgb(PAPER))
            .rounded_md()
            .border_1()
            .border_color(rgb(LINE))
            .shadow_md()
            .capture_key_down(cx.listener(Self::widget_key))
            .on_mouse_down_out(cx.listener(|app, _, window, cx| app.close_widget_menu(window, cx)))
            .child(div().px_2().py_1().text_color(rgb(MUTED)).child("Виджеты"))
            .children(Widget::ALL.into_iter().enumerate().map(|(index, widget)| {
                let (id, label) = widget.item();
                let checked = visible.has(widget);
                let locked = visible.locked(widget);
                let focus = menu.items[index].clone();
                let toggle = cx.listener(move |app, _: &ClickEvent, window, cx| {
                    let Some(menu) = &app.studio.widgets.menu else {
                        return;
                    };
                    if menu.items[index] != focus {
                        return;
                    }
                    let Some(next) = app.studio.preferences.widgets().toggled(widget) else {
                        return;
                    };
                    let files = menu.files.clone();
                    window.focus(&focus, cx);
                    app.save_studio_preference(&files, Change::Widgets(next), window, cx);
                });
                Checkbox::new(id)
                    .accessibility_label(label)
                    .checked(checked)
                    .disabled(locked)
                    .track_focus(&menu.items[index])
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_2()
                    .h(px(38.))
                    .rounded_md()
                    .border_1()
                    .border_color(transparent_black())
                    .when(locked, |item| {
                        item.text_color(rgb(MUTED))
                            .aria_description("Оставьте хотя бы один виджет")
                    })
                    .when(!locked, |item| {
                        item.cursor_pointer().hover(|style| style.bg(rgb(HOVER)))
                    })
                    .focus_visible(|style| style.bg(rgb(TINT)).border_color(rgb(ACCENT)))
                    .child(
                        row()
                            .size(px(16.))
                            .justify_center()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(rgb(MUTED))
                            .when(checked, |mark| {
                                mark.bg(rgb(if locked { MUTED } else { ACCENT }))
                                    .child(icon(Glyph::Check, 14.).text_color(rgb(PAPER)))
                            }),
                    )
                    .child(label)
                    .on_change(move |_, event, window, cx| toggle(event, window, cx))
            }))
    }

    fn widget_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &self.studio.widgets.menu else {
            return;
        };
        if event.keystroke.modifiers.modified() {
            return;
        }
        let visible = self.studio.preferences.widgets();
        let current = menu.items.iter().position(|item| item.is_focused(window));
        let last = menu.items.len() - 1;
        let next = match event.keystroke.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                self.close_widget_menu(window, cx);
                return;
            }
            "home" => visible.next(last, false),
            "end" => visible.next(0, true),
            "up" => visible.next(current.unwrap_or(0), true),
            "down" => visible.next(current.unwrap_or(last), false),
            _ => return,
        };
        cx.stop_propagation();
        window.focus(&menu.items[next], cx);
    }

    fn close_widget_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.studio.widgets.menu = None;
        if let Some(trigger) = self.studio.widgets.trigger.get() {
            window.focus(trigger, cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Widget, Widgets};

    #[test]
    fn every_nonempty_combination_has_a_column_and_cannot_hide_the_last_widget() {
        let all = Widget::ALL;
        for mask in 1..(1 << all.len()) {
            let mut widgets = Widgets::default();
            for (index, widget) in all.into_iter().enumerate() {
                if mask & (1 << index) == 0 {
                    widgets = widgets.toggled(widget).unwrap();
                }
            }
            assert_eq!(widgets.schedule(), mask & 0b10010 != 0);
            assert_eq!(widgets.summary(), mask & 0b01101 != 0);
            for (index, widget) in all.into_iter().enumerate() {
                assert_eq!(widgets.has(widget), mask & (1 << index) != 0);
                assert_eq!(widgets.toggled(widget).is_none(), mask == 1 << index);
                for reverse in [false, true] {
                    let next = widgets.next(index, reverse);
                    assert_ne!(next, index);
                    assert!(!widgets.locked(all[next]));
                }
            }
            let json = serde_json::to_vec(&widgets).unwrap();
            assert_eq!(serde_json::from_slice::<Widgets>(&json).unwrap(), widgets);
        }
    }
}
