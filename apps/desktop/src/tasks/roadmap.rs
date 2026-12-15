use super::*;
use chrono::Duration;
use gpui::relative;

const DETAILS: f32 = 272.;

#[derive(Clone, Copy)]
struct Span {
    start: NaiveDate,
    end: NaiveDate,
}

impl Span {
    fn from_dates(start: Option<NaiveDate>, due: Option<NaiveDate>) -> Option<Self> {
        Some(Self {
            start: start.or(due)?,
            end: due.or(start)?,
        })
    }
}

// The grid is independent of the number of days, even for multi-year projects.
struct Scale {
    origin: NaiveDate,
    step: i64,
    ticks: i64,
}

impl Scale {
    fn new(range: Span) -> Self {
        let monday =
            range.start - Duration::days(range.start.weekday().num_days_from_monday().into());
        let days = (range.end - monday).num_days() + 1;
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

    fn bar(&self, span: Span) -> (f32, f32) {
        let left = self.position(span.start);
        let right = self.position(span.end + Duration::days(1));
        (left, right - left)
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
                            .when(current, |cell| cell.text_color(cx.theme().primary))
                            .child(short_date(day, day.year()))
                            .child(div().text_size(px(10.)).child(day.year().to_string()))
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
        for issue in &self.issues {
            let start = date(issue.start_date.as_deref());
            let due = date(issue.due_date.as_deref());
            if let Some(span) = Span::from_dates(start, due) {
                scheduled.push((issue, span));
            } else {
                pending.push(issue);
            }
        }
        scheduled.sort_by_key(|(_, span)| (span.start, span.end));
        let scale = scheduled
            .iter()
            .map(|(_, span)| *span)
            .reduce(|a, b| Span {
                start: a.start.min(b.start),
                end: a.end.max(b.end),
            })
            .map(Scale::new);
        let section = |label: &'static str, count: usize| {
            h_flex()
                .flex_none()
                .w(px(DETAILS))
                .gap_2()
                .px_4()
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
                    .bg(cx.theme().muted.opacity(0.4))
                    .child(section("По датам", scheduled.len()))
                    .child(scale.grid(today, true, cx)),
            );
            rows = rows.children(scheduled.into_iter().map(|(issue, span)| {
                let (left, width) = scale.bar(span);
                let color = status_color(&issue.status, cx);
                self.roadmap_row(issue, today, cx).child(
                    scale.grid(today, false, cx).child(
                        div()
                            .absolute()
                            .top(px(19.))
                            .h(px(20.))
                            .left(relative(left))
                            .w(relative(width))
                            .min_w(px(6.))
                            .rounded(px(4.))
                            .bg(color.opacity(0.3))
                            .border_l_2()
                            .border_color(color),
                    ),
                )
            }));
        }
        if !pending.is_empty() {
            rows = rows
                .child(
                    section("Без сроков", pending.len())
                        .w_full()
                        .h(px(44.))
                        .bg(cx.theme().muted.opacity(0.4))
                        .border_b_1()
                        .border_color(cx.theme().border),
                )
                .children(
                    pending
                        .into_iter()
                        .map(|issue| self.roadmap_row(issue, today, cx)),
                );
        }
        if self.issues.is_empty() {
            rows = rows.child(
                v_flex()
                    .p_5()
                    .gap_2()
                    .items_center()
                    .text_color(cx.theme().muted_foreground)
                    .child(Icon::new(IconName::Calendar).large())
                    .child("Пока нет задач")
                    .when(self.can_write, |empty| {
                        empty.child("Создайте задачу и укажите дату начала или срок.")
                    }),
            );
        }
        v_flex()
            .flex_1()
            .min_h_0()
            .child(table.child(rows.overflow_y_scrollbar()))
            .overflow_x_scrollbar()
    }

    fn roadmap_row(
        &self,
        issue: &Issue,
        today: NaiveDate,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let id = issue.id;
        let hover = cx.theme().muted.opacity(0.6);
        h_flex()
            .id(id)
            .h(px(58.))
            .flex_none()
            .border_b_1()
            .border_color(cx.theme().border)
            .cursor_pointer()
            .hover(move |row| row.bg(hover))
            .on_click(cx.listener(move |this, _, window, cx| this.open_issue(id, window, cx)))
            .child(
                v_flex()
                    .px_4()
                    .gap_1()
                    .min_w_0()
                    .when(
                        issue.due_date.is_some() || issue.start_date.is_some(),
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
                    .child(div().truncate().child(issue.title.clone())),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_date_fills_one_day_and_ranges_include_the_due_date() {
        let start = "2028-02-28".parse().unwrap();
        let end = "2028-03-01".parse().unwrap();
        let full = Span::from_dates(Some(start), Some(end)).unwrap();
        let scale = Scale::new(full);
        let (_, width) = scale.bar(full);
        let (first, one_day) = scale.bar(Span::from_dates(Some(start), None).unwrap());
        let (last, last_day) = scale.bar(Span::from_dates(None, Some(end)).unwrap());
        assert!(Span::from_dates(None, None).is_none());
        assert!(one_day > 0. && (one_day - last_day).abs() < f32::EPSILON);
        assert!((width - 3. * one_day).abs() < f32::EPSILON);
        assert!((first + width - last - last_day).abs() < f32::EPSILON);
    }

    #[test]
    fn the_full_server_date_range_fits_on_a_bounded_grid() {
        let full = Span {
            start: "0001-01-01".parse().unwrap(),
            end: "9999-12-31".parse().unwrap(),
        };
        let scale = Scale::new(full);
        let (left, width) = scale.bar(full);
        assert!(scale.ticks <= 12);
        assert!(left >= 0. && width > 0. && left + width <= 1.);
    }
}
