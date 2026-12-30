use gpui::{InteractiveText, SharedString, StyledText};
use gpui_kit::component::tooltip::Tooltip;

use super::*;

#[derive(Clone)]
struct DraggedIssue {
    id: Uuid,
    key: String,
    title: String,
}

impl Render for DraggedIssue {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w(px(216.))
            .p_3()
            .gap_1()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().ring)
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .shadow_md()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.key.clone()),
            )
            .child(
                div()
                    .text_sm()
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(self.title.clone()),
            )
    }
}

impl Tasks {
    pub(super) fn board(&self, today: NaiveDate, cx: &Context<Self>) -> impl IntoElement {
        let columns = div()
            .flex()
            .flex_none()
            .size_full()
            .min_w(px(720.))
            .gap_2()
            .px_3()
            .pt_3()
            .bg(cx.theme().muted)
            .children(STATUSES.into_iter().enumerate().map(|(i, status)| {
                let issues = self
                    .issues
                    .iter()
                    .filter(|row| !row.archived && row.status == status);
                let count = issues.clone().count();
                let color = status_color(&status, cx);
                let label = status_name(&status);
                let initial = status.to_owned();
                let target = status.to_owned();
                let interactive = self.can_write && !self.busy() && self.editor.is_none();
                let header = h_flex()
                    .flex_none()
                    .h(px(40.))
                    .gap_1p5()
                    .px_1()
                    .text_size(px(13.))
                    .child(status_mark(&status, cx))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(count.to_string()),
                    )
                    .child(div().flex_1())
                    .when(self.can_write, |row| {
                        row.child(
                            Button::new(("new-in-column", i))
                                .small()
                                .ghost()
                                .icon(IconName::Plus)
                                .accessibility_label(format!("Добавить в «{label}»"))
                                .tooltip(format!("Добавить в «{label}»"))
                                .disabled(!interactive)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.new_issue(initial.to_owned(), window, cx);
                                })),
                        )
                    });
                v_flex()
                    .id(("task-column", i))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .min_h_0()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .when(interactive, |column| {
                        column
                            .drag_over::<DraggedIssue>(move |style, _, _, _| {
                                style.bg(color.opacity(0.09)).border_color(color)
                            })
                            .on_drop(cx.listener(move |this, drag: &DraggedIssue, _, cx| {
                                this.move_issue(drag.id, target.to_owned(), cx);
                            }))
                    })
                    .child(header)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_h_0()
                            .gap_2()
                            .px_1()
                            .pb_2()
                            .children(issues.map(|issue| self.card(issue, today, cx)))
                            .when(count == 0, |column| {
                                column.child(div().mx_1().h_px().bg(cx.theme().border))
                            })
                            .overflow_y_scrollbar()
                            .id(("task-cards", i)),
                    )
            }));
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .id("task-board")
                    .size_full()
                    .flex()
                    .overflow_x_scroll()
                    .track_scroll(&self.board_scroll)
                    .child(columns),
            )
            .when(self.issues.iter().all(|issue| issue.archived), |area| {
                area.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(gpui::relative(0.4))
                        .text_center()
                        .text_color(cx.theme().muted_foreground)
                        .child(if self.can_write {
                            "Нажмите плюс в нужном столбце, чтобы создать первую задачу."
                        } else {
                            "Активных задач пока нет"
                        }),
                )
            })
            .horizontal_scrollbar(&self.board_scroll)
    }

    fn card(&self, issue: &Issue, today: NaiveDate, cx: &Context<Self>) -> impl IntoElement {
        let id = issue.id;
        let title = SharedString::from(issue.title.clone());
        let text = StyledText::new(title.clone());
        let layout = text.layout().clone();
        let label = InteractiveText::new("card-title", text).tooltip(move |_, window, cx| {
            (layout.text() != title.as_ref()).then(|| {
                Tooltip::new(title.clone())
                    .max_w(px(360.))
                    .build(window, cx)
            })
        });
        ui::control(id, assignee::issue_label(issue))
            .flex()
            .flex_col()
            .test_support()
            .tab_stop(!self.busy() && self.editor.is_none())
            .flex_none()
            .min_w_0()
            .gap_2()
            .p_3()
            .bg(cx.theme().background)
            .rounded(px(8.))
            .border_color(cx.theme().border)
            .hover(|card| card.border_color(cx.theme().muted_foreground))
            .active(|card| card.bg(cx.theme().selection))
            .on_click(cx.listener(move |this, _, window, cx| this.open_issue(id, window, cx)))
            .when(
                self.can_write && !self.busy() && self.editor.is_none(),
                |card| {
                    card.on_drag(
                        DraggedIssue {
                            id,
                            key: issue.key.clone(),
                            title: issue.title.clone(),
                        },
                        |drag, _, _, cx| cx.new(|_| drag.clone()),
                    )
                },
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .font_weight(FontWeight::MEDIUM)
                    .child(issue.key.clone()),
            )
            .child(
                div()
                    .line_clamp(3)
                    .text_ellipsis()
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label),
            )
            .children(date_label(issue, today, cx))
            .when_some(issue.assignee.as_ref(), |card, assignee| {
                card.child(assignee::assignee_line("kanban-assignee", assignee, cx))
            })
    }

    fn move_issue(&mut self, id: Uuid, status: IssueStatus, cx: &mut Context<Self>) {
        let Some(issue) = self.issues.iter().find(|issue| issue.id == id) else {
            return;
        };
        if issue.archived || issue.status == status || self.editor.is_some() {
            return;
        }
        let update = UpdateIssue {
            title: issue.title.clone(),
            status,
            start_date: issue.start_date.clone(),
            due_date: issue.due_date.clone(),
            assignee_id: IssueAssignment::Keep,
            version: issue.version,
        };
        self.request(Request::Update(id, update), cx);
    }
}
