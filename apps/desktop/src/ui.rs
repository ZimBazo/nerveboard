use gpui::{prelude::*, *};
use gpui_kit::component::{
    Icon, Sizable, Theme, ThemeMode,
    button::{Button, ButtonVariants},
};
use nerveboard_core::Role;

pub use gpui_kit::assets::IconName as Glyph;

pub const PAPER: u32 = 0xffffff;
pub const PANEL: u32 = 0xf7f8fa;
pub const HOVER: u32 = 0xeceef3;
pub const LINE: u32 = 0xe3e5eb;
pub const INK: u32 = 0x1c202b;
pub const MUTED: u32 = 0x626978;
pub const ACCENT: u32 = 0x5145cd;
pub const TINT: u32 = 0xeae9ff;
pub const ERROR: u32 = 0xa72c30;
pub const OK: u32 = 0x117452;

pub fn init(cx: &mut App) {
    gpui_kit::component::set_locale("ru");
    Theme::change(ThemeMode::Light, None, cx);
    Theme::update(cx, |theme| {
        theme.radius = px(7.);
        let colors = &mut theme.colors;
        colors.background = rgb(PAPER).into();
        colors.foreground = rgb(INK).into();
        colors.muted_foreground = rgb(MUTED).into();
        colors.input = rgb(0xcdd1dc).into();
        colors.ring = rgb(0x7064dc).into();
        colors.primary = rgb(ACCENT).into();
        colors.primary_foreground = rgb(PAPER).into();
        colors.primary_hover = rgb(0x4236b2).into();
        colors.primary_active = rgb(0x362895).into();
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

pub fn icon(name: Glyph, size: f32) -> Icon {
    Icon::new(name).size(px(size)).flex_none()
}

pub fn icon_button(id: &'static str, glyph: Glyph, hint: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .icon(icon(glyph, 16.))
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
        .bg(rgb(0xd9eeea))
        .text_color(rgb(0x1a625d))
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
        .rounded(px(7.))
        .p_2()
        .bg(rgb(0xffefed))
        .text_color(rgb(ERROR))
        .text_size(px(13.))
        .child(icon(Glyph::CircleAlert, 16.))
        .child(div().flex_1().child(message.to_owned()))
}

pub fn role_label(role: Role) -> &'static str {
    match role {
        Role::Owner => "Владелец",
        Role::Admin => "Администратор",
        Role::Member => "Участник",
        Role::Viewer => "Читатель",
    }
}
