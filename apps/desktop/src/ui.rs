use gpui::{prelude::*, *};
use gpui_kit::component::{
    Icon, Selectable, Sizable, Theme, ThemeMode,
    button::{Button, ButtonVariants},
};
use nerveboard_core::Role;

pub use gpui_kit::assets::IconName as Glyph;

pub const PAPER: u32 = 0xffffff;
pub const PANEL: u32 = 0xf7f7f8;
pub const HOVER: u32 = 0xeeeeef;
pub const LINE: u32 = 0xe0e0e4;
pub const INK: u32 = 0x202027;
pub const MUTED: u32 = 0x585861;
pub const ACCENT: u32 = 0x343441;
pub const TINT: u32 = 0xe2e2e7;
pub const ERROR: u32 = 0x9d322a;
pub const OK: u32 = 0x146451;
pub const SCRIM: u32 = 0x17171e48;

pub fn init(cx: &mut App) {
    gpui_kit::component::set_locale("ru");
    Theme::change(ThemeMode::Light, None, cx);
    Theme::update(cx, |theme| {
        theme.radius = px(6.);
        theme.radius_lg = px(12.);
        theme.shadow = false;
        let colors = &mut theme.colors;
        colors.background = rgb(PAPER).into();
        colors.foreground = rgb(INK).into();
        colors.border = rgb(LINE).into();
        colors.muted = rgb(PANEL).into();
        colors.muted_foreground = rgb(MUTED).into();
        colors.input = rgb(0xc4c4cb).into();
        colors.ring = rgb(ACCENT).into();
        colors.accent = rgb(HOVER).into();
        colors.accent_foreground = colors.foreground;
        colors.secondary = colors.muted;
        colors.secondary_foreground = colors.foreground;
        colors.selection = rgb(TINT).into();
        colors.secondary_active = colors.selection;
        colors.list = colors.background;
        colors.list_hover = colors.accent;
        colors.list_active = colors.selection;
        colors.list_active_border = colors.ring;
        colors.popover = colors.background;
        colors.popover_foreground = colors.foreground;
        colors.danger = rgb(ERROR).into();
        colors.success = rgb(OK).into();
        colors.warning = rgb(0x8d5a19).into();
        colors.info = rgb(0x335b98).into();
        colors.primary = rgb(ACCENT).into();
        colors.primary_foreground = rgb(PAPER).into();
        colors.primary_hover = rgb(0x24242d).into();
        colors.primary_active = rgb(0x121217).into();
        colors.link = colors.primary;
        colors.link_hover = colors.primary_hover;
        colors.button = colors.background;
        colors.button_foreground = colors.foreground;
        colors.button_hover = colors.muted;
        colors.button_active = colors.accent;
        colors.button_primary = colors.primary;
        colors.button_primary_foreground = colors.primary_foreground;
        colors.button_primary_hover = colors.primary_hover;
        colors.button_primary_active = colors.primary_active;
    });
}

pub fn row() -> Div {
    div().flex().items_center()
}

pub fn column() -> Div {
    div().flex().flex_col()
}

pub fn toolbar() -> Div {
    row()
        .w_full()
        .flex_none()
        .flex_wrap()
        .min_h(px(52.))
        .px(px(20.))
        .py(px(8.))
        .gap(px(8.))
        .border_b_1()
        .border_color(rgb(LINE))
}

pub fn control(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .tab_index(0)
        .cursor_pointer()
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|style| style.border_color(rgb(ACCENT)))
}

pub fn icon(name: Glyph, size: f32) -> Icon {
    Icon::new(name).size(px(size)).flex_none()
}

pub fn tab(id: impl Into<ElementId>, label: &'static str, selected: bool) -> Button {
    Button::new(id)
        .small()
        .ghost()
        .h(px(28.))
        .label(label)
        .selected(selected)
        .aria_selected(selected)
        .when(selected, |item| {
            item.bg(rgb(TINT))
                .text_color(rgb(ACCENT))
                .font_weight(FontWeight::SEMIBOLD)
        })
}

pub fn icon_button(id: &'static str, glyph: Glyph, hint: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .icon(icon(glyph, 16.))
        .accessibility_label(hint)
        .tooltip(hint)
}

pub fn logo(size: f32) -> Div {
    let mark = Icon::default().data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><path fill="white" d="M3 26V7l6-3v19zm20 2V9l6-3v19zm-12-24 10 9v14L11 18z"/></svg>"#);
    row()
        .size(px(size))
        .rounded(px(size * 0.26))
        .flex_none()
        .justify_center()
        .bg(rgb(ACCENT))
        .text_color(rgb(PAPER))
        .child(mark.size(px(size * 0.76)))
}

pub fn avatar(name: &str, size: f32) -> Div {
    let letters = name
        .split_whitespace()
        .take(2)
        .filter_map(|w| w.chars().next())
        .flat_map(char::to_uppercase)
        .collect::<String>();
    row()
        .justify_center()
        .size(px(size))
        .flex_none()
        .rounded_full()
        .bg(rgb(TINT))
        .text_color(rgb(ACCENT))
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(size * 0.39))
        .child(letters)
}

pub fn caption(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(MUTED))
        .child(text.into())
}

pub fn warning(message: &str) -> Div {
    row()
        .w_full()
        .gap_2()
        .rounded(px(6.))
        .p_3()
        .bg(rgb(0xffefed))
        .text_color(rgb(ERROR))
        .text_size(px(13.))
        .child(icon(Glyph::CircleAlert, 16.))
        .child(div().min_w_0().flex_1().child(message.to_owned()))
}

pub fn role_label(role: Role) -> &'static str {
    match role {
        Role::Owner => "Владелец",
        Role::Admin => "Администратор",
        Role::Member => "Участник",
        Role::Viewer => "Читатель",
    }
}
