mod agenda;
mod cover;
mod preferences;
#[cfg(test)]
mod tests;
mod widgets;

use std::cell::OnceCell;

use chrono::{Datelike, Local, NaiveDate};
use gpui::{prelude::*, *};
use gpui_kit::{
    TestSupportExt,
    component::{Disableable, spinner::Spinner},
};
use nerveboard_core::{ApiError, Issue, IssueStatus, Page, Space};
use uuid::Uuid;

use super::Section;
use crate::{
    Desktop,
    dialogs::Form,
    tasks::{PanelEvent, Tasks},
    ui::*,
};
use agenda::Agenda;
use cover::CoverPicker;
use preferences::Preferences;
use widgets::{Widget, WidgetPicker};

#[derive(Default)]
pub(crate) struct Studio {
    state: State,
    agenda: Agenda,
    preferences: Preferences,
    cover: CoverPicker,
    widgets: WidgetPicker,
    recent: Vec<Uuid>,
    pub(super) task_panel: Option<Entity<Tasks>>,
    create_focus: OnceCell<FocusHandle>,
}

#[derive(Default)]
enum State {
    #[default]
    Closed,
    Loading {
        _task: Task<()>,
        pages_changed: bool,
    },
    Ready(Vec<Issue>),
    AccessChanged {
        denied: bool,
    },
    Failed(&'static str),
}

impl Studio {
    fn set_issues(&mut self, space_id: Uuid, mut issues: Vec<Issue>) {
        issues.retain(|issue| issue.space_id == space_id && !issue.archived);
        issues.sort_by_key(|issue| {
            let due = crate::tasks::date(issue.due_date.as_deref());
            (due.is_none(), due)
        });
        self.state = State::Ready(issues);
    }

    pub(super) fn close(&mut self) {
        // Dropping the GPUI task cancels delivery, including on re-entry to the same space.
        self.state = State::Closed;
        self.task_panel = None;
        self.preferences.loading = None;
        self.cover.menu = None;
        self.widgets.menu = None;
    }

    pub(super) fn page_changed(&mut self) {
        if let State::Loading { pages_changed, .. } = &mut self.state {
            *pages_changed = true;
        }
    }

    pub(super) fn remember(&mut self, page: &Page) {
        if !page.archived {
            self.recent.retain(|id| *id != page.id);
            self.recent.insert(0, page.id);
            self.recent.truncate(3);
        }
    }

    fn pages<'a>(&'a self, pages: &'a [Page]) -> impl Iterator<Item = &'a Page> {
        self.recent
            .iter()
            .filter_map(|id| pages.iter().find(|page| page.id == *id))
            .chain(pages.iter().filter(|page| !self.recent.contains(&page.id)))
            .filter(|page| !page.archived)
            .take(3)
    }
}

impl Desktop {
    pub(super) fn load_studio(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(client), Some(space)) = (self.client.clone(), self.space.clone()) else {
            return;
        };
        let id = space.id;
        let workspace = space.workspace_id;
        self.load_studio_preferences(cx);
        let job = self.runtime.spawn(async move {
            tokio::try_join!(
                client.issues(id),
                client.all_pages(id),
                client.spaces(workspace)
            )
        });
        let task = cx.spawn_in(window, async move |view, cx| {
            let result = job.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = view.update_in(cx, |app, window, cx| {
                app.studio_loaded(id, result, window, cx)
            });
        });
        self.studio.state = State::Loading {
            _task: task,
            pages_changed: false,
        };
        cx.notify();
    }

    fn studio_loaded(
        &mut self,
        id: Uuid,
        result: anyhow::Result<(Vec<Issue>, Vec<Page>, Vec<Space>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(space) = self.space.as_ref() else {
            return;
        };
        if self.section != Section::Studio || space.id != id {
            return;
        }
        match result {
            Ok((issues, mut pages, spaces)) if spaces.contains(space) => {
                // Renames and archiving do not advance the document revision.
                // A live event can arrive after the pages query but before the other two.
                if matches!(
                    self.studio.state,
                    State::Loading {
                        pages_changed: true,
                        ..
                    }
                ) {
                    return self.load_studio(window, cx);
                }
                pages.retain(|page| page.space_id == id);
                self.pages = pages;
                self.studio.set_issues(id, issues);
            }
            Ok((_, _, spaces)) => {
                self.studio.state = State::AccessChanged {
                    denied: !spaces.iter().any(|s| s.id == id),
                };
            }
            Err(error) => {
                let code = error.downcast_ref::<ApiError>().map(|e| e.code.as_str());
                self.studio.state = match code {
                    Some("forbidden" | "not_found") => State::AccessChanged { denied: true },
                    Some("unauthorized") => State::Failed("Войдите в аккаунт заново."),
                    _ => State::Failed(
                        "Не удалось загрузить Студию. Проверьте подключение и обновите страницу.",
                    ),
                };
            }
        }
        self.refresh_studio_access(window, cx);
        cx.notify();
    }

    pub(crate) fn refresh_studio_access(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (State::AccessChanged { denied }, Some(space)) = (&self.studio.state, &self.space)
        else {
            return;
        };
        // An open form must keep its original destination until it closes.
        if self.dialog.is_none() && self.settings.is_none() && self.studio.task_panel.is_none() {
            self.reload_navigation(
                Some(space.workspace_id),
                Some(space.id),
                *denied,
                window,
                cx,
            );
        }
    }

    fn studio_task(&mut self, id: Option<Uuid>, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(client), Some(space), Some(user)) = (&self.client, &self.space, &self.user)
        else {
            return;
        };
        if self.busy
            || (id.is_none() && !space.role.can_write())
            || self.studio.task_panel.is_some()
            || !matches!(self.studio.state, State::Ready(_))
        {
            return;
        }
        self.studio.agenda.last_issue = id.map(|id| (id, cx.focus_handle()));
        // Keep any unsaved edits in the Tasks section independent of this modal.
        let panel = cx.new(|cx| {
            let mut tasks = Tasks::new(client.clone(), space, self.runtime.clone());
            if let Some(id) = id {
                tasks.issue_panel(id, window, cx);
            } else {
                let (due, assignee) = self.studio.agenda.defaults(user);
                tasks.creation_panel(due, assignee, window, cx);
            }
            tasks
        });
        cx.subscribe_in(&panel, window, Self::studio_task_event)
            .detach();
        self.studio.task_panel = Some(panel);
        cx.notify();
    }

    fn studio_task_event(
        &mut self,
        source: &Entity<Tasks>,
        event: &PanelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.studio.task_panel.as_ref() != Some(source) {
            return;
        }
        match event {
            PanelEvent::Changed(issue) => {
                if self.space.as_ref().map(|space| space.id) != Some(issue.space_id) {
                    return;
                }
                if let State::Ready(issues) = &mut self.studio.state {
                    let mut issues = std::mem::take(issues);
                    if let Some(row) = issues.iter_mut().find(|row| row.id == issue.id) {
                        *row = issue.clone();
                    } else {
                        issues.push(issue.clone());
                    }
                    self.studio.set_issues(issue.space_id, issues);
                } else {
                    // A retry can succeed after access was restored. Recheck the role and list.
                    self.load_studio(window, cx);
                }
            }
            PanelEvent::Role(role) => {
                if self.space.as_ref().is_some_and(|space| space.role != *role) {
                    self.studio.state = State::AccessChanged { denied: false };
                }
            }
            PanelEvent::AccessDenied => {
                self.studio.state = State::AccessChanged { denied: true };
            }
            PanelEvent::Closed => {
                self.studio.task_panel = None;
                self.refresh_studio_access(window, cx);
                if let (State::Ready(issues), Some(user)) = (&self.studio.state, &self.user)
                    && let Some(trigger) = self
                        .studio
                        .agenda
                        .return_focus(issues, user.id)
                        .or_else(|| self.studio.create_focus.get())
                {
                    window.focus(trigger, cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn studio_view(&self, cx: &Context<Self>) -> AnyElement {
        let today = Local::now().date_naive();
        let create_focus = self
            .space
            .as_ref()
            .filter(|space| space.role.can_write())
            .map(|_| self.studio.create_focus.get_or_init(|| cx.focus_handle()));
        let loading = matches!(self.studio.state, State::Loading { .. });
        let prefs = &self.studio.preferences;
        let widgets = prefs.widgets();
        let toolbar = toolbar()
            .child(icon(Glyph::Layers, 16.))
            .child(div().font_weight(FontWeight::MEDIUM).child("Студия"))
            .child(div().flex_1())
            .child(
                icon_button("studio-refresh", Glyph::RefreshCw, "Обновить Студию")
                    .disabled(self.busy || loading)
                    .on_click(cx.listener(|app, _, window, cx| app.load_studio(window, cx))),
            );
        let mut content = column()
            .id("studio-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .items_center()
            .child(self.studio_heading(today, cx))
            .children(
                [
                    ("studio-cover-error", prefs.cover_error),
                    ("studio-widgets-error", prefs.widgets_error),
                ]
                .into_iter()
                .filter_map(|(id, error)| {
                    let message = error?;
                    Some(
                        div()
                            .w_full()
                            .px_6()
                            .child(warning(message).id(id).test_support().aria_label(message)),
                    )
                }),
            );
        content = match (&self.studio.state, &self.user) {
            (State::Ready(issues), Some(user)) if prefs.loading.is_none() => content.child(
                div()
                    .flex()
                    .flex_none()
                    .w_full()
                    .max_w(px(1380.))
                    .px(relative(0.04))
                    .gap_x(relative(0.045))
                    .pb_8()
                    .when(widgets.schedule(), |body| {
                        body.child(self.studio.agenda.render(
                            issues,
                            user.id,
                            today,
                            create_focus,
                            widgets,
                            cx,
                        ))
                    })
                    .when(widgets.summary(), |body| {
                        body.child(
                            column()
                                .flex_none()
                                .w(if widgets.schedule() {
                                    relative(0.34)
                                } else {
                                    relative(1.)
                                })
                                .min_w_0()
                                .gap_6()
                                .when(widgets.has(Widget::Pages), |column| {
                                    column.child(self.studio_pages(cx))
                                })
                                .when(widgets.has(Widget::Progress), |column| {
                                    column.child(progress(issues, cx))
                                })
                                .when(widgets.has(Widget::Load), |column| {
                                    column.child(workload(issues))
                                }),
                        )
                    }),
            ),
            (State::AccessChanged { .. }, _) => content.child(
                div()
                    .w_full()
                    .px_6()
                    .child(warning("Доступ изменился. Обновите список пространств.")),
            ),
            (State::Failed(message), _) => {
                content.child(div().w_full().px_6().child(warning(message)))
            }
            _ => content.child(row().gap_2().child(Spinner::new()).child("Загрузка…")),
        };
        column()
            .size_full()
            .child(toolbar)
            .child(content)
            .into_any_element()
    }

    fn studio_heading(&self, today: NaiveDate, cx: &Context<Self>) -> Div {
        const MONTHS: [&str; 12] = [
            "января",
            "февраля",
            "марта",
            "апреля",
            "мая",
            "июня",
            "июля",
            "августа",
            "сентября",
            "октября",
            "ноября",
            "декабря",
        ];
        let date = format!("{} {}", today.day(), MONTHS[today.month0() as usize]);
        let weekday = agenda::weekday(today);
        row()
            .relative()
            .flex_none()
            .w_full()
            .max_w(px(1380.))
            .h(px(128.))
            .when_some(self.studio.preferences.cover.image(), |heading, cover| {
                heading.child(
                    img(cover)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Fill),
                )
            })
            .child(
                row()
                    .relative()
                    .w_full()
                    .px(relative(0.04))
                    .gap_3()
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(42.))
                            .line_height(px(52.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(date),
                    )
                    .child(div().flex_none().text_color(rgb(MUTED)).child(weekday))
                    .child(div().flex_1())
                    .when_some(self.space.as_ref(), |row, space| {
                        row.child(
                            control("studio-board", format!("Открыть доску · {}", space.name))
                                .test_support()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .max_w(relative(0.25))
                                .rounded_md()
                                .p_2()
                                .hover(|s| s.bg(rgb(HOVER)))
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.switch(Section::Board, None, window, cx)
                                }))
                                .child(icon(Glyph::PanelsTopLeft, 16.))
                                .child(div().min_w_0().truncate().child(space.name.clone()))
                                .child(icon(Glyph::ArrowUpRight, 14.)),
                        )
                    })
                    .child(
                        row()
                            .flex_none()
                            .gap_1()
                            .child(self.studio_cover_button(cx))
                            .child(self.studio_widgets_button(cx)),
                    ),
            )
    }

    fn studio_pages(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let mut pages = self.studio.pages(&self.pages).peekable();
        let writable = self
            .space
            .as_ref()
            .is_some_and(|space| space.role.can_write());
        column()
            .id("studio-pages")
            .test_support()
            .aria_label("Продолжить")
            .child(section_header("Продолжить").when(writable, |this| {
                this.child(self.form_button("studio-new-page", Form::Page, cx))
            }))
            .when(pages.peek().is_none(), |this| {
                this.child(caption("Здесь пока нет заметок.").mt_4())
            })
            .children(pages.enumerate().map(|(index, page)| {
                let page = page.clone();
                let recent = self.studio.recent.contains(&page.id);
                control(("studio-page", index), page.title.clone())
                    .test_support()
                    .flex()
                    .items_center()
                    .gap_3()
                    .h(px(68.))
                    .px_1()
                    .min_w_0()
                    .border_0()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .focus_visible(|s| s.bg(rgb(TINT)))
                    .hover(|s| s.bg(rgb(PANEL)))
                    .child(
                        row()
                            .justify_center()
                            .w(px(50.))
                            .h(px(38.))
                            .flex_none()
                            .rounded_md()
                            .bg(rgb(PANEL))
                            .border_1()
                            .border_color(rgb(LINE))
                            .child(icon(Glyph::FileText, 19.).text_color(rgb(MUTED))),
                    )
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(page.title.clone()),
                            )
                            .child(caption(if recent {
                                "Недавно открыта"
                            } else {
                                "Заметка"
                            })),
                    )
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.open_page(page.clone(), window, cx)
                    }))
            }))
    }
}

fn studio_popover(menu: impl IntoElement) -> Div {
    let popup = anchored()
        .anchor(Anchor::TopRight)
        .snap_to_window_with_margin(px(8.))
        .child(menu);
    div()
        .absolute()
        .top_full()
        .right_0()
        .mt_1()
        .size_0()
        .child(deferred(popup))
}

fn section_header(label: &'static str) -> Div {
    row()
        .justify_between()
        .h(px(46.))
        .border_b_1()
        .border_color(rgb(LINE))
        .child(
            div()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(label),
        )
}

fn meter(value: usize, total: usize) -> Div {
    let fraction = value as f32 / total.max(1) as f32;
    div()
        .h(px(5.))
        .flex_1()
        .bg(rgb(LINE))
        .child(div().h_full().w(relative(fraction)).bg(rgb(ACCENT)))
}

fn progress(issues: &[Issue], cx: &Context<Desktop>) -> impl IntoElement {
    let done = issues
        .iter()
        .filter(|issue| issue.status == IssueStatus::Done)
        .count();
    let counts = format!("{done} из {} готово", issues.len());
    control(
        "studio-progress",
        format!("Ход проекта · {counts}. Открыть задачи"),
    )
    .test_support()
    .flex()
    .flex_col()
    .gap_3()
    .rounded_md()
    .py_2()
    .hover(|s| s.bg(rgb(PANEL)))
    .child(
        row()
            .flex_wrap()
            .gap_1()
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Ход проекта"))
            .child(icon(Glyph::ArrowUpRight, 14.))
            .child(div().flex_1())
            .child(caption(counts)),
    )
    .child(row().child(meter(done, issues.len())))
    .on_click(cx.listener(|app, _, window, cx| app.switch(Section::Tasks, None, window, cx)))
}

fn workload(issues: &[Issue]) -> impl IntoElement + use<> {
    let mut counts = std::collections::HashMap::new();
    for issue in issues
        .iter()
        .filter(|issue| issue.status != IssueStatus::Done)
    {
        let name = issue
            .assignee
            .as_ref()
            .map_or("Без исполнителя", |who| &who.display_name);
        counts.entry(issue.assignee_id()).or_insert((name, 0)).1 += 1;
    }
    let mut people: Vec<_> = counts.into_values().collect();
    people.sort_by_key(|&(name, n)| (std::cmp::Reverse(n), name));
    let max = people.first().map_or(0, |&(_, n)| n);
    column()
        .id("studio-load")
        .test_support()
        .aria_label("Загрузка")
        .gap_3()
        .child(div().font_weight(FontWeight::SEMIBOLD).child("Загрузка"))
        .when(people.is_empty(), |column| {
            let text = "Открытых задач пока нет.";
            column.child(
                caption(text)
                    .id("studio-empty-load")
                    .test_support()
                    .aria_label(text),
            )
        })
        .children(people.into_iter().map(|(name, n)| {
            row()
                .gap_3()
                .child(caption(name.to_owned()).w(relative(0.44)).truncate())
                .child(meter(n, max))
                .child(caption(n.to_string()))
        }))
}
