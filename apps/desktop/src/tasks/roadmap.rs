use super::*;
use chrono::Duration;
use gpui::relative;

const DETAILS: f32 = 300.;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Schedule {
    Marker(NaiveDate),
    Period(NaiveDate, NaiveDate),
}

impl Schedule {
    fn from_dates(start: Option<NaiveDate>, due: Option<NaiveDate>) -> Option<Self> {
        match (start, due) {
            (Some(start), Some(due)) => Some(Self::Period(start, due)),
            (Some(day), None) | (None, Some(day)) => Some(Self::Marker(day)),
            (None, None) => None,
        }
    }

    fn bounds(self) -> (NaiveDate, NaiveDate) {
        match self {
            Self::Marker(day) => (day, day),
            Self::Period(start, due) => (start, due),
        }
    }
}

// The grid is independent of the number of days, even for multi-year projects.
struct Scale {
    origin: NaiveDate,
    step: i64,
    ticks: i64,
}

impl Scale {
    fn new((start, end): (NaiveDate, NaiveDate)) -> Self {
        let monday = start - Duration::days(start.weekday().num_days_from_monday().into());
        let days = (end - monday).num_days() + 1;
        let mut step = 7;
        while days > 11 * step {
            step *= 2;
        }
        let ticks = ((days + step - 1) / step + 1).max(8);
        Self {
            origin: monday,
            step,
            ticks,
        }
    }

    fn position(&self, day: NaiveDate) -> f32 {
        (day - self.origin).num_days() as f32 / (self.ticks * self.step) as f32
    }

    fn day_center(&self, day: NaiveDate) -> f32 {
        self.position(day) + 0.5 / (self.ticks * self.step) as f32
    }

    fn bar(&self, start: NaiveDate, due: NaiveDate) -> (f32, f32) {
        let left = self.position(start);
        let right = self.position(due + Duration::days(1));
        (left, right - left)
    }

    fn mark(&self, schedule: Schedule, color: Hsla) -> Div {
        match schedule {
            Schedule::Marker(day) => div()
                .absolute()
                .left(relative(self.day_center(day)))
                .ml(px(-5.))
                .top(relative(0.5))
                .mt(px(-5.))
                .size(px(10.))
                .rounded_full()
                .bg(color),
            Schedule::Period(start, due) => {
                let (left, width) = self.bar(start, due);
                div()
                    .absolute()
                    .top(relative(0.5))
                    .mt(px(-6.))
                    .h(px(12.))
                    .left(relative(left))
                    .w(relative(width))
                    .min_w(px(6.))
                    .rounded(px(3.))
                    .bg(color)
            }
        }
    }

    fn grid(&self, today: NaiveDate, header: bool, cx: &App) -> Div {
        let now = self.position(today);
        h_flex()
            .relative()
            .h_full()
            .flex_1()
            .items_stretch()
            .children((0..self.ticks).map(|i| {
                let day = self.origin + Duration::days(i * self.step);
                let current = (day..day + Duration::days(self.step)).contains(&today);
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_center()
                    .pl_2()
                    .border_l_1()
                    .border_color(cx.theme().border.opacity(0.66))
                    .when(current, |cell| cell.bg(cx.theme().primary.opacity(0.045)))
                    .when(header, |cell| {
                        cell.text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .when(current, |cell| {
                                cell.text_color(cx.theme().primary)
                                    .font_weight(FontWeight::SEMIBOLD)
                            })
                            .child(short_date(day, day.year()))
                            .child(div().text_size(px(11.)).child(day.year().to_string()))
                    })
            }))
            .when((0.0..1.0).contains(&now) && !header, |grid| {
                grid.child(
                    div()
                        .absolute()
                        .left(relative(now))
                        .top_0()
                        .bottom_0()
                        .w(px(1.))
                        .bg(cx.theme().primary.opacity(0.6)),
                )
            })
    }
}

impl Tasks {
    pub(super) fn roadmap(&self, today: NaiveDate, cx: &Context<Self>) -> impl IntoElement {
        let mut scheduled = Vec::new();
        let mut pending = Vec::new();
        for issue in self.issues.iter().filter(|issue| !issue.archived) {
            let start = date(issue.start_date.as_deref());
            let due = date(issue.due_date.as_deref());
            if let Some(schedule) = Schedule::from_dates(start, due) {
                scheduled.push((issue, schedule));
            } else {
                pending.push(issue);
            }
        }
        scheduled.sort_by_key(|(_, schedule)| schedule.bounds());
        let scale = scheduled
            .iter()
            .map(|(_, schedule)| schedule.bounds())
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
            .map(Scale::new);
        let section = |label: &'static str, count: usize| {
            h_flex()
                .flex_none()
                .w(px(DETAILS))
                .gap_2()
                .px_5()
                .text_sm()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(count.to_string()),
                )
        };
        let mut rows = v_flex().flex_1().min_h_0().pb_3();
        let mut table = v_flex().h_full().min_w_0();
        if let Some(scale) = scale {
            table = table.min_w(px(DETAILS + scale.ticks as f32 * 64.)).child(
                h_flex()
                    .flex_none()
                    .h(px(50.))
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().muted)
                    .child(section("По датам", scheduled.len()))
                    .child(scale.grid(today, true, cx)),
            );
            rows = rows.children(scheduled.into_iter().map(|(issue, schedule)| {
                let mark = scale.mark(schedule, status_color(&issue.status, cx));
                self.roadmap_row(issue, today, cx)
                    .child(scale.grid(today, false, cx).child(mark))
            }));
        }
        if !pending.is_empty() {
            rows = rows
                .child(
                    section("Без сроков", pending.len())
                        .w_full()
                        .h(px(44.))
                        .bg(cx.theme().muted)
                        .border_b_1()
                        .border_color(cx.theme().border),
                )
                .children(
                    pending
                        .into_iter()
                        .map(|issue| self.roadmap_row(issue, today, cx)),
                );
        }
        if self.issues.iter().all(|issue| issue.archived) {
            rows = rows.child(
                v_flex()
                    .flex_1()
                    .justify_center()
                    .gap_2()
                    .items_center()
                    .text_color(cx.theme().muted_foreground)
                    .child(if self.can_write {
                        "Создайте задачу и укажите дату начала или срок."
                    } else {
                        "Активных задач пока нет"
                    }),
            );
        }
        v_flex()
            .flex_1()
            .min_h_0()
            .child(table.child(rows.overflow_y_scrollbar()))
            .overflow_x_scrollbar()
    }

    pub(super) fn archive_view(&self, today: NaiveDate, cx: &Context<Self>) -> impl IntoElement {
        v_flex()
            .id("tasks-archive-list")
            .flex_1()
            .min_h_0()
            .when(self.issues.iter().all(|issue| !issue.archived), |empty| {
                empty.child(
                    h_flex()
                        .flex_1()
                        .justify_center()
                        .text_color(cx.theme().muted_foreground)
                        .child("Архив задач пуст"),
                )
            })
            .children(
                self.issues
                    .iter()
                    .filter(|issue| issue.archived)
                    .map(|issue| self.roadmap_row(issue, today, cx)),
            )
            .overflow_y_scrollbar()
    }

    fn roadmap_row(
        &self,
        issue: &Issue,
        today: NaiveDate,
        cx: &Context<Self>,
    ) -> impl IntoElement + ParentElement {
        let id = issue.id;
        ui::control(id, assignee::issue_label(issue))
            .flex()
            .items_center()
            .test_support()
            .tab_stop(!self.busy() && self.editor.is_none())
            .h(px(if issue.assignee.is_some() { 84. } else { 64. }))
            .flex_none()
            .border_0()
            .border_b_1()
            .border_color(cx.theme().border)
            .focus_visible(|row| row.border_color(cx.theme().ring).bg(cx.theme().selection))
            .hover(|row| row.bg(cx.theme().muted))
            .active(|row| row.bg(cx.theme().selection))
            .on_click(cx.listener(move |this, _, window, cx| this.open_issue(id, window, cx)))
            .child(
                v_flex()
                    .px_5()
                    .gap_1()
                    .min_w_0()
                    .when(
                        !issue.archived && (issue.due_date.is_some() || issue.start_date.is_some()),
                        |details| details.flex_none().w(px(DETAILS)),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(status_mark(&issue.status, cx))
                            .child(issue.key.clone())
                            .children(date_label(issue, today, cx)),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(issue.title.clone()),
                    )
                    .when_some(issue.assignee.as_ref(), |row, assignee| {
                        row.child(assignee::assignee_line("roadmap-assignee", assignee, cx))
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lone_dates_mark_the_center_of_their_day_and_periods_include_the_due_date() {
        let start = "2028-02-28".parse().unwrap();
        let end = "2028-03-01".parse().unwrap();
        assert_eq!(Schedule::from_dates(None, None), None);
        assert_eq!(
            Schedule::from_dates(Some(start), None),
            Some(Schedule::Marker(start))
        );
        assert_eq!(
            Schedule::from_dates(None, Some(end)),
            Some(Schedule::Marker(end))
        );
        assert_eq!(
            Schedule::from_dates(Some(start), Some(start)),
            Some(Schedule::Period(start, start))
        );
        let scale = Scale::new((start, end));
        let (left, width) = scale.bar(start, end);
        // Monday to Wednesday across leap day, on the eight-week grid.
        assert_eq!(left, 0.);
        assert!((width - 3. / 56.).abs() < f32::EPSILON);
        assert!((scale.day_center(start) - 0.5 / 56.).abs() < f32::EPSILON);
        assert!((scale.day_center(end) - 2.5 / 56.).abs() < f32::EPSILON);
    }

    #[test]
    fn the_full_server_date_range_fits_on_a_bounded_grid() {
        let start = "0001-01-01".parse().unwrap();
        let end = "9999-12-31".parse().unwrap();
        let scale = Scale::new((start, end));
        let (left, width) = scale.bar(start, end);
        assert!(scale.ticks <= 12);
        assert!(left >= 0. && width > 0. && left + width <= 1.);
    }
}
