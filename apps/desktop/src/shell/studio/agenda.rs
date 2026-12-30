use std::cell::OnceCell;

use chrono::{Datelike, Duration, NaiveDate};
use gpui::{prelude::*, *};
use gpui_kit::{
    TestSupportExt,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
        tooltip::Tooltip,
    },
};
use nerveboard_core::{Issue, IssueAssignee, IssueStatus, User};
use uuid::Uuid;

use super::{
    Desktop, Section, Studio, section_header,
    widgets::{Widget, Widgets},
};
use crate::{
    tasks::{self, date, short_date},
    ui::*,
};

#[derive(Default)]
pub(super) struct Agenda {
    team: bool,
    week: Option<NaiveDate>,
    pub(super) selected: Option<NaiveDate>,
    fallback_focus: OnceCell<FocusHandle>,
}

fn monday(date: NaiveDate) -> NaiveDate {
    date - Duration::days(date.weekday().num_days_from_monday() as i64)
}

pub(super) fn weekday(day: NaiveDate) -> &'static str {
    [
        "понедельник",
        "вторник",
        "среда",
        "четверг",
        "пятница",
        "суббота",
        "воскресенье",
    ][day.weekday().num_days_from_monday() as usize]
}

fn planned(issue: &Issue, day: NaiveDate) -> bool {
    match (
        date(issue.start_date.as_deref()),
        date(issue.due_date.as_deref()),
    ) {
        (Some(start), Some(end)) => (start..=end).contains(&day),
        (Some(single), None) | (None, Some(single)) => single == day,
        _ => false,
    }
}

impl Agenda {
    pub(super) fn apply_widgets(&mut self, widgets: &Widgets) {
        if !widgets.has(Widget::Dates) {
            self.selected = None;
        }
    }

    pub(super) fn defaults(&self, user: &User) -> (Option<NaiveDate>, Option<IssueAssignee>) {
        let assignee = (!self.team).then(|| IssueAssignee {
            id: user.id,
            display_name: user.display_name.clone(),
        });
        (self.selected, assignee)
    }

    fn includes(&self, issue: &Issue, user: Uuid) -> bool {
        issue.status != IssueStatus::Done && (self.team || issue.assignee_id() == Some(user))
    }

    pub(super) fn return_focus<'a>(
        &'a self,
        issues: &[Issue],
        user: Uuid,
        id: Uuid,
        trigger: &'a FocusHandle,
    ) -> Option<&'a FocusHandle> {
        // The task can move to a different row or leave the filtered list altogether.
        if issues.iter().any(|issue| {
            issue.id == id
                && self.includes(issue, user)
                && self.selected.is_none_or(|day| planned(issue, day))
        }) {
            Some(trigger)
        } else {
            self.fallback_focus.get()
        }
    }

    fn change_week(&mut self, week: Option<NaiveDate>) {
        self.week = week;
        self.selected = None;
    }
}

impl Studio {
    pub(super) fn agenda_view(
        &self,
        issues: &[Issue],
        user: Uuid,
        today: NaiveDate,
        writable: bool,
        cx: &Context<Desktop>,
    ) -> Div {
        let agenda = &self.agenda;
        let widgets = self.preferences.widgets();
        let mut active: Vec<_> = issues
            .iter()
            .filter(|issue| agenda.includes(issue, user))
            .collect();
        let title = if agenda.team {
            "Задачи команды"
        } else {
            "Мои задачи"
        };
        let scope = if agenda.team {
            "Мои задачи"
        } else {
            "Вся команда"
        };
        // Hide the day filter while a week change is being written. A failed
        // write restores both the calendar and its previous selection.
        let dates = widgets.has(Widget::Dates);
        let selected = agenda.selected.filter(|_| dates);
        let schedule = column()
            .min_w_0()
            .flex_1()
            .child(
                section_header(title).child(
                    Button::new("studio-scope")
                        .ghost()
                        .small()
                        .label(scope)
                        .when(selected.is_none(), |button| {
                            button.track_focus(
                                agenda.fallback_focus.get_or_init(|| cx.focus_handle()),
                            )
                        })
                        .icon(icon(
                            if agenda.team {
                                Glyph::User
                            } else {
                                Glyph::Users
                            },
                            15.,
                        ))
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.studio.agenda.team = !app.studio.agenda.team;
                            cx.notify();
                        })),
                ),
            )
            .when(dates, |schedule| {
                schedule.child(agenda.calendar(&active, today, cx))
            });
        if !widgets.has(Widget::Tasks) && selected.is_none() {
            return schedule;
        }
        let mut label = "Все даты".to_owned();
        if let Some(day) = selected {
            active.retain(|issue| planned(issue, day));
            label = short_date(day, today.year());
        }
        schedule
            .child(
                row()
                    .mt_3()
                    .h(px(42.))
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        caption(format!("{label} · {}", active.len()))
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .when(writable, |row| {
                        row.child(
                            Button::new("studio-new-task")
                                .ghost()
                                .small()
                                .icon(icon(Glyph::Plus, 14.))
                                .label("Новая задача")
                                .track_focus(self.create_focus.get_or_init(|| cx.focus_handle()))
                                .on_click(cx.listener(|app, _, window, cx| {
                                    app.studio_task(None, window, cx)
                                })),
                        )
                    })
                    .child(
                        Button::new("studio-tasks")
                            .ghost()
                            .small()
                            .label("Все задачи")
                            .icon(icon(Glyph::ArrowUpRight, 14.))
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.switch(Section::Tasks, None, window, cx)
                            })),
                    ),
            )
            .when(active.is_empty(), |this| {
                let text = if selected.is_some() {
                    "На этот день открытых задач нет."
                } else if !agenda.team && issues.iter().any(|i| i.status != IssueStatus::Done) {
                    "У вас нет открытых задач. Посмотрите задачи команды."
                } else {
                    "Открытых задач пока нет."
                };
                this.child(
                    div()
                        .id("studio-empty-issues")
                        .test_support()
                        .aria_label(text)
                        .mt_4()
                        .text_color(rgb(MUTED))
                        .child(text),
                )
            })
            .children(
                active.into_iter().enumerate().map(|(index, issue)| {
                    self.issue_row(("studio-issue", index), issue, today, cx)
                }),
            )
    }
}

impl Agenda {
    fn calendar(&self, active: &[&Issue], today: NaiveDate, cx: &Context<Desktop>) -> Div {
        let start = self
            .week
            .unwrap_or_else(|| monday(self.selected.unwrap_or(today)));
        let end = start + Duration::days(6);
        let label = format!(
            "{} – {}",
            short_date(start, today.year()),
            short_date(end, today.year())
        );
        column()
            .gap_3()
            .pt_3()
            .child(
                row()
                    .gap_2()
                    .child(
                        icon_button("studio-previous", Glyph::ChevronLeft, "Предыдущая неделя")
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.studio
                                    .agenda
                                    .change_week(Some(start - Duration::weeks(1)));
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(label),
                    )
                    .child(
                        icon_button("studio-next", Glyph::ChevronRight, "Следующая неделя")
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.studio
                                    .agenda
                                    .change_week(Some(start + Duration::weeks(1)));
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("studio-today")
                            .small()
                            .ghost()
                            .label("Сегодня")
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.studio.agenda.change_week(None);
                                cx.notify();
                            })),
                    ),
            )
            .child(row().gap_1().children(
                (0..7).map(|i| self.day_button(start + Duration::days(i), active, today, cx)),
            ))
    }

    fn day_button(
        &self,
        day: NaiveDate,
        active: &[&Issue],
        today: NaiveDate,
        cx: &Context<Desktop>,
    ) -> impl IntoElement + use<> {
        let index = day.weekday().num_days_from_monday() as usize;
        let name = ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"][index];
        let count = active.iter().filter(|issue| planned(issue, day)).count();
        let selected = self.selected == Some(day);
        let label = format!(
            "{}, {}. В плане задач — {count}",
            weekday(day),
            short_date(day, today.year())
        );
        control(("studio-day", index), label.clone())
            .test_support()
            .aria_selected(selected)
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_center()
            .gap_2()
            .h(px(94.))
            .rounded(px(8.))
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .when(day == today, |this| {
                this.bg(rgb(PANEL)).border_color(rgb(0xb0b0bb))
            })
            .when(selected, |this| {
                this.bg(rgb(ACCENT))
                    .text_color(rgb(PAPER))
                    .track_focus(self.fallback_focus.get_or_init(|| cx.focus_handle()))
            })
            .when(!selected, |this| this.hover(|s| s.bg(rgb(HOVER))))
            .focus_visible(|s| s.border_color(rgb(0x2772ce)))
            .child(
                div()
                    .text_size(px(13.))
                    .when(day == today, |s| s.underline())
                    .child(name),
            )
            .child(
                div()
                    .text_size(px(30.))
                    .line_height(px(34.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(day.day().to_string()),
            )
            .child(row().gap(px(2.)).children((0..5).map(|i| {
                let tint = match (i < count, selected) {
                    (true, true) => PAPER,
                    (true, false) => 0x2764b8,
                    (false, true) => MUTED,
                    (false, false) => 0xd7d7dc,
                };
                div().rounded(px(1.)).w(px(5.)).h(px(4.)).bg(rgb(tint))
            })))
            .on_click(cx.listener(move |app, _, _, cx| {
                app.studio.agenda.selected = (!selected).then_some(day);
                cx.notify();
            }))
    }
}

impl Studio {
    pub(super) fn issue_row(
        &self,
        row_id: (&'static str, usize),
        issue: &Issue,
        today: NaiveDate,
        cx: &Context<Desktop>,
    ) -> impl IntoElement + use<> {
        let id = issue.id;
        let target = self.last_issue.as_ref().filter(|(last, _)| *last == id);
        let due = date(issue.due_date.as_deref());
        let overdue = due.is_some_and(|day| day < today);
        let when = match (due, date(issue.start_date.as_deref())) {
            (Some(day), _) if overdue => format!("Просрочено · {}", short_date(day, today.year())),
            (Some(day), _) => short_date(day, today.year()),
            (_, Some(day)) => format!("С {}", short_date(day, today.year())),
            _ => "Без срока".to_owned(),
        };
        let status = tasks::status_name(&issue.status);
        let label = format!("{} · {status} · {when}", tasks::issue_label(issue));
        control(row_id, label.clone())
            .test_support()
            .when_some(target, |row, (_, focus)| row.track_focus(focus))
            .flex()
            .items_center()
            .gap_3()
            .h(px(65.))
            .min_w_0()
            .px_1()
            .border_0()
            .border_b_1()
            .border_color(rgb(LINE))
            .focus_visible(|s| s.bg(rgb(TINT)))
            .hover(|s| s.bg(rgb(PANEL)))
            .tooltip(move |window, cx| {
                Tooltip::new(label.clone())
                    .max_w(px(360.))
                    .build(window, cx)
            })
            .child(tasks::status_mark(&issue.status, cx))
            .child(
                column()
                    .min_w_0()
                    .flex_1()
                    .gap_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(issue.title.clone()),
                    )
                    .child(caption(format!("{} · {status}", issue.key)).truncate()),
            )
            .child(caption(when).when(overdue, |s| {
                s.text_color(rgb(ERROR)).font_weight(FontWeight::SEMIBOLD)
            }))
            .when_some(issue.assignee.as_ref(), |row, who| {
                row.child(avatar(&who.display_name, 22.))
            })
            .on_click(cx.listener(move |app, _, window, cx| app.studio_task(Some(id), window, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::issue;
    use super::{Agenda, Duration, IssueStatus, NaiveDate, Uuid, monday, planned};
    use nerveboard_core::{IssueAssignee, User};

    #[test]
    fn draft_uses_the_selected_day_and_personal_scope_independently() {
        let me = User {
            id: Uuid::now_v7(),
            display_name: "Ира".into(),
            email: "ira@example.org".into(),
        };
        let day = "2027-01-01".parse::<NaiveDate>().unwrap();
        let mut agenda = Agenda::default();
        let (due, who) = agenda.defaults(&me);
        assert_eq!(due, None);
        let who = who.unwrap();
        assert_eq!(who.id, me.id);
        assert_eq!(who.display_name, me.display_name);
        agenda.selected = Some(day);
        assert_eq!(agenda.defaults(&me), (Some(day), Some(who)));
        agenda.team = true;
        assert_eq!(agenda.defaults(&me), (Some(day), None));
        agenda.change_week(Some(monday(day) - Duration::weeks(1)));
        assert_eq!(agenda.defaults(&me), (None, None));
    }

    #[test]
    fn agenda_matches_current_user_or_team_but_never_done() {
        let member = Uuid::now_v7();
        let mut task = issue(Uuid::now_v7(), None);
        let mut agenda = Agenda::default();
        assert!(!agenda.includes(&task, member));
        task.assignee = Some(IssueAssignee {
            id: member,
            display_name: "Алина".into(),
        });
        assert!(agenda.includes(&task, member));
        assert!(!agenda.includes(&task, Uuid::now_v7()));
        agenda.team = true;
        assert!(agenda.includes(&task, Uuid::now_v7()));
        task.status = IssueStatus::Done;
        assert!(!agenda.includes(&task, member));
    }

    #[test]
    fn full_ranges_single_dates_and_week_boundary() {
        let day = "2027-01-01".parse::<NaiveDate>().unwrap();
        let start = day - Duration::days(1);
        let end = day + Duration::days(1);
        assert_eq!(monday(day).to_string(), "2026-12-28");
        assert_eq!(monday(end + Duration::days(2)).to_string(), "2027-01-04");
        let mut task = issue(Uuid::now_v7(), Some("2027-01-02"));
        assert!(planned(&task, end));
        assert!(!planned(&task, day));
        task.start_date = Some(start.to_string());
        for date in [start, day, end] {
            assert!(planned(&task, date));
        }
        assert!(!planned(&task, end + Duration::days(1)));
        task.due_date = None;
        assert!(planned(&task, start));
        assert!(!planned(&task, day));
        task.start_date = None;
        assert!(!planned(&task, start));
    }
}
