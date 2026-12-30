use chrono::NaiveDate;
use gpui::{prelude::*, *};
use gpui_kit::{
    TestSupportExt,
    component::{
        Disableable,
        button::{Button, ButtonVariants},
        tooltip::Tooltip,
    },
};
use nerveboard_core::{Issue, Space};
use uuid::Uuid;

use super::{Desktop, Section, open_issues, section_header, studio_columns};
use crate::{tasks::date, ui::*};

pub(super) struct Project {
    back: FocusHandle,
    pub(super) tasks: FocusHandle,
}

impl Project {
    pub(super) fn back_button(&self, cx: &Context<Desktop>) -> Button {
        Button::new("project-back")
            .ghost()
            .icon(icon(Glyph::ChevronLeft, 16.))
            .label("В Студию")
            .track_focus(&self.back)
            .on_click(cx.listener(|app, _, window, cx| app.return_to_studio(window, cx)))
    }
}

// The shared snapshot already orders deadlines, including overdue ones, before undated tasks.
pub(super) fn upcoming(issues: &[Issue]) -> impl Iterator<Item = &Issue> {
    open_issues(issues)
        .take_while(|issue| date(issue.due_date.as_deref()).is_some())
        .take(8)
}

impl Desktop {
    pub(super) fn open_project(&mut self, id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy
            || self.section != Section::Studio
            || self.space.as_ref().map(|space| space.id) != Some(id)
            || self.studio.project.is_some()
            || self.studio.task_panel.is_some()
        {
            return;
        }
        let project = Project {
            back: cx.focus_handle(),
            tasks: cx.focus_handle(),
        };
        window.focus(&project.back, cx);
        self.studio.project = Some(project);
        self.load_studio(window, cx);
    }

    pub(in crate::shell) fn return_to_studio(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.studio.task_panel.is_some() || self.studio.project.take().is_none() {
            return;
        }
        if let Some(trigger) = self.studio.project_trigger.get() {
            window.focus(trigger, cx);
        }
        cx.notify();
    }

    pub(super) fn project_heading(
        &self,
        project: &Project,
        space: &Space,
        issues: &[Issue],
        cx: &Context<Self>,
    ) -> Div {
        let name = space.name.clone();
        let count = format!("Открытых задач · {}", open_issues(issues).count());
        let links = row()
            .gap_2()
            .child(
                div()
                    .id("project-count")
                    .test_support()
                    .aria_label(count.clone())
                    .text_color(rgb(MUTED))
                    .mr_2()
                    .child(count),
            )
            .child(
                Button::new("project-tasks")
                    .ghost()
                    .icon(icon(Glyph::SquareCheck, 16.))
                    .label("Задачи")
                    .track_focus(&project.tasks)
                    .disabled(self.busy)
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.switch(Section::Tasks, None, window, cx)
                    })),
            )
            .child(
                Button::new("project-board")
                    .ghost()
                    .icon(icon(Glyph::PanelsTopLeft, 16.))
                    .label("Доска")
                    .disabled(self.busy)
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.switch(Section::Board, None, window, cx)
                    })),
            );
        self.covered_heading().child(
            row()
                .relative()
                .w_full()
                .px(relative(0.04))
                .py_8()
                .gap_3()
                .child(
                    column()
                        .min_w_0()
                        .flex_1()
                        .gap_3()
                        .child(
                            div()
                                .id("project-title")
                                .test_support()
                                .aria_label(name.clone())
                                .line_clamp(3)
                                .text_ellipsis()
                                .text_size(px(42.))
                                .line_height(px(48.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .tooltip(move |window, cx| {
                                    Tooltip::new(name.clone()).max_w(px(360.)).build(window, cx)
                                })
                                .child(space.name.clone()),
                        )
                        .child(links),
                )
                .child(self.studio_cover_button(cx)),
        )
    }

    pub(super) fn project_columns(
        &self,
        issues: &[Issue],
        today: NaiveDate,
        cx: &Context<Self>,
    ) -> Div {
        let mut nearest = upcoming(issues).peekable();
        let pages = self.pages.iter().filter(|page| !page.archived);
        studio_columns()
            .flex_wrap()
            .gap_y_6()
            .child(
                column()
                    .flex_basis(px(455.))
                    .flex_grow(1.62)
                    .min_w_0()
                    .child(section_header("Ближайшие задачи"))
                    .when(nearest.peek().is_none(), |list| {
                        let text = "Нет открытых задач со сроком.";
                        list.child(
                            caption(text)
                                .id("project-empty-issues")
                                .test_support()
                                .aria_label(text)
                                .mt_4(),
                        )
                    })
                    .children(nearest.enumerate().map(|(index, issue)| {
                        self.studio
                            .issue_row(("project-issue", index), issue, today, cx)
                    })),
            )
            .child(
                column()
                    .flex_basis(px(280.))
                    .flex_grow_1()
                    .min_w_0()
                    .child(self.studio_pages(pages, cx)),
            )
    }
}
