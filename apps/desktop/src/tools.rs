mod bot;
mod mods;

use gpui::{App, Div, FontWeight, SharedString, Window, div, prelude::*, px};
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
        clipboard::Clipboard,
        h_flex,
        scroll::ScrollableElement,
        spinner::Spinner,
        v_flex,
    },
};
use nerveboard_client::Client;
use nerveboard_core::{ApiError, Space};
use tokio::{runtime::Handle, task::JoinHandle};

use self::{bot::Assistant, mods::Catalog};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    NervBot,
    Mods,
}

pub(crate) struct Tools {
    profile: crate::profile::Profile,
    client: Client,
    space: Space,
    runtime: Handle,
    tab: Tab,
    assistant: Assistant,
    catalog: Catalog,
    generation: u64,
}

impl Tools {
    pub(crate) fn new(
        profile: crate::profile::Profile,
        client: Client,
        space: Space,
        runtime: Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let assistant = Assistant::new(profile.clone(), &runtime, window, cx);
        Self {
            profile,
            client,
            space,
            runtime,
            tab: Tab::NervBot,
            assistant,
            catalog: Catalog::Unloaded,
            generation: 0,
        }
    }

    // Only the weak handle for the space that started the work can receive its result.
    fn receive<T: Send + 'static>(
        task: JoinHandle<anyhow::Result<T>>,
        window: &mut Window,
        cx: &mut Context<Self>,
        finish: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = view.update_in(cx, |this, window, cx| {
                finish(this, result, window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn toolbar(&self, cx: &Context<Self>) -> Div {
        let tabs = [
            (Tab::NervBot, "NervBot", IconName::Bot),
            (Tab::Mods, "Моды", IconName::Puzzle),
        ];
        h_flex()
            .flex_none()
            .gap_1()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .children(tabs.into_iter().map(|(tab, label, icon)| {
                Button::new(label)
                    .small()
                    .ghost()
                    .icon(Icon::new(icon))
                    .label(label)
                    .selected(self.tab == tab)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.tab = tab;
                        if tab == Tab::Mods && matches!(this.catalog, Catalog::Unloaded) {
                            this.reload_mods(window, cx);
                        }
                        cx.notify();
                    }))
            }))
            .child(div().flex_1())
            .when(self.tab == Tab::Mods, |bar| {
                bar.child(self.refresh_button(cx))
            })
    }
}

impl Render for Tools {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (id, content) = match self.tab {
            Tab::NervBot => ("nervbot-scroll", self.bot_panel(cx)),
            Tab::Mods => ("mods-scroll", self.mods_panel(cx)),
        };
        v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_size(px(14.))
            .child(self.toolbar(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .child(content.w_full().max_w(px(808.)).flex_none().p_6())
                    .overflow_y_scrollbar()
                    .id(id),
            )
    }
}

fn heading(text: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(text.into())
}

fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(19.))
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

fn problem(message: impl Into<SharedString>, cx: &App) -> Div {
    h_flex()
        .items_start()
        .gap_2()
        .rounded(cx.theme().radius)
        .p_3()
        .bg(cx.theme().danger.opacity(0.08))
        .child(
            Icon::new(IconName::CircleAlert)
                .small()
                .text_color(cx.theme().danger),
        )
        .child(div().flex_1().min_w_0().child(message.into()))
}

fn output(id: &'static str, title: &'static str, text: &SharedString) -> Div {
    v_flex()
        .gap_1()
        .child(
            h_flex().gap_2().child(heading(title)).child(
                Clipboard::new(id)
                    .tooltip("Скопировать текст")
                    .accessibility_label("Скопировать текст")
                    .value(text.clone()),
            ),
        )
        .child(div().line_height(px(22.)).child(text.clone()))
}

fn error_text(error: &anyhow::Error) -> SharedString {
    if let Some(api) = error.downcast_ref::<ApiError>() {
        return match api.code.as_str() {
            "unauthorized" => "Сеанс завершён. Войдите заново.".into(),
            "forbidden" => "Недостаточно прав в этом пространстве.".into(),
            "conflict" | "version_conflict" => {
                "Задача уже изменилась. Запросите новое предложение.".into()
            }
            _ => api.message.clone().into(),
        };
    }
    if error.is::<tokio::task::JoinError>() {
        return "Фоновая операция прервана.".into();
    }
    let message = error.to_string();
    if message.contains("sending request") || message.contains("timed out") {
        return "Сервер недоступен. Проверьте подключение.".into();
    }
    message.into()
}
