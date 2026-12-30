use super::{
    Issue, IssueStatus, Page, State, Studio, SvgRenderer, Uuid, cover::Cover, open_issues,
    project::upcoming,
};
use std::sync::Arc;

#[test]
fn studio_covers_render_distinct_palettes_or_no_background() {
    let mut counts = Vec::new();
    for cover in [Cover::Spectrum, Cover::Prism, Cover::Silver] {
        let image = cover
            .image()
            .unwrap()
            .to_image_data(SvgRenderer::new(Arc::new(())))
            .unwrap();
        let bytes = image.as_bytes(0).unwrap();
        let pixels = bytes.as_chunks::<4>().0;
        assert!(pixels.iter().any(|px| px[3] > 60 && px[1] < 180));
        counts.push(
            pixels
                .iter()
                .filter(|px| px[3] > 60 && px[0].abs_diff(px[2]) > 24)
                .count(),
        );
    }
    assert!(counts[0] > 500 && counts[1] > 500 && counts[0] != counts[1]);
    assert_eq!(counts[2], 0);
    assert!(Cover::None.image().is_none());
}

#[test]
fn recent_notes_use_current_titles_and_skip_archived_or_missing_pages() {
    let space_id = Uuid::now_v7();
    let mut pages = ["Один", "Два", "Три", "Четыре", "Пять"].map(|title| Page {
        id: Uuid::now_v7(),
        space_id,
        title: title.into(),
        revision: 0,
        archived: false,
    });
    let mut studio = Studio::default();
    for index in [3, 4, 2, 3, 3] {
        studio.remember(&pages[index]);
    }
    pages[2].archived = true;
    pages[3].title = "Новая".into();
    let titles: Vec<_> = studio
        .pages(&pages[..4])
        .map(|page| page.title.as_str())
        .collect();
    assert_eq!(titles, ["Новая", "Один", "Два"]);
}

pub(super) fn issue(space_id: Uuid, due: Option<&str>) -> Issue {
    Issue {
        id: Uuid::now_v7(),
        space_id,
        title: "План".into(),
        key: "П-1".into(),
        version: 1,
        assignee: None,
        archived: false,
        status: IssueStatus::Todo,
        start_date: None,
        due_date: due.map(str::to_owned),
    }
}

#[test]
fn snapshot_filters_before_progress_and_orders_undated_tasks_last() {
    let space_id = Uuid::now_v7();
    let undated = issue(space_id, None);
    let done = Issue {
        status: IssueStatus::Done,
        ..issue(space_id, Some("2027-01-01"))
    };
    let first = issue(space_id, Some("2026-12-31"));
    let mut studio = Studio::default();
    studio.set_issues(
        space_id,
        vec![
            undated.clone(),
            done.clone(),
            first.clone(),
            Issue {
                archived: true,
                ..issue(space_id, None)
            },
            issue(Uuid::now_v7(), None),
        ],
    );
    let State::Ready(issues) = &studio.state else {
        panic!("No snapshot")
    };
    assert_eq!(issues, &[first, done, undated]);
    studio.close();
    assert!(matches!(studio.state, State::Closed));
}

#[test]
fn project_counts_all_open_tasks_but_shows_only_the_first_eight_deadlines() {
    let space = Uuid::now_v7();
    let mut studio = Studio::default();
    let mut rows = vec![
        Issue {
            start_date: Some("2026-12-01".into()),
            ..issue(space, None)
        },
        Issue {
            status: IssueStatus::Done,
            ..issue(space, Some("2026-12-01"))
        },
        Issue {
            archived: true,
            ..issue(space, Some("2026-12-02"))
        },
        issue(Uuid::now_v7(), Some("2026-12-03")),
    ];
    let overdue = issue(space, Some("2026-12-04"));
    rows.push(overdue.clone());
    studio.set_issues(space, rows);
    let State::Ready(rows) = &studio.state else {
        panic!("No snapshot")
    };
    assert_eq!(open_issues(rows).count(), 2);
    assert_eq!(upcoming(rows).collect::<Vec<_>>(), [&overdue]);

    let mut rows = rows.clone();
    for day in (1..=8).rev() {
        rows.push(issue(space, Some(&format!("2027-01-{day:02}"))));
    }
    studio.set_issues(space, rows);
    let State::Ready(rows) = &studio.state else {
        panic!("No snapshot")
    };
    let nearest: Vec<_> = upcoming(rows).collect();
    assert_eq!(open_issues(rows).count(), 10);
    assert_eq!(nearest.len(), 8);
    assert_eq!(nearest[0], &overdue);
    assert_eq!(nearest[7].due_date.as_deref(), Some("2027-01-07"));
}

#[cfg(feature = "native-tests")]
mod navigation {
    use super::super::{
        ApiError, Desktop, Form, Issue, Page, PanelEvent, Section, Space, State, Studio, Tasks,
        Uuid, Widget, preferences::Change,
    };
    use gpui::{AppContext, Context, Entity, TestAppContext, Window, px, size};
    use gpui_kit::base::Root;
    use nerveboard_core::{Role, User};

    impl Studio {
        pub(crate) fn preview_issues(&mut self, space: Uuid, issues: Vec<Issue>) {
            // These task fixtures park Tokio and start with an empty profile.
            // Deliver its default preferences together with the issue snapshot.
            self.preferences.loading = None;
            self.set_issues(space, issues);
        }

        pub(crate) fn test_panel(&self) -> Entity<Tasks> {
            self.task_panel.clone().unwrap()
        }
    }

    // Keep Tokio parked and deliver the HTTP response explicitly.
    fn with_studio(
        cx: &mut TestAppContext,
        run: impl FnOnce(&mut Desktop, &mut Window, &mut Context<Desktop>),
        check: impl FnOnce(&Desktop),
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut view = None;
        let handle = cx.open_window(size(px(960.), px(640.)), |window, cx| {
            let app = cx.new(|cx| Desktop::new(runtime.handle().clone(), window, cx));
            view = Some(app.clone());
            Root::new(app, window, cx)
        });
        let app = view.unwrap();
        handle
            .update(cx, |_, window, cx| {
                app.update(cx, |app, cx| {
                    app.client =
                        Some(nerveboard_client::Client::new("http://127.0.0.1:1").unwrap());
                    app.space = Some(Space {
                        id: Uuid::now_v7(),
                        workspace_id: Uuid::now_v7(),
                        name: "Первый проект".into(),
                        role: Role::Member,
                    });
                    app.set_section(Section::Studio, cx);
                    app.load_studio(window, cx);
                    run(app, window, cx);
                });
            })
            .unwrap();
        cx.update(|cx| check(app.read(cx)));
    }

    #[gpui_kit::test]
    fn project_rechecks_membership_and_ignores_stale_navigation(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        with_studio(
            cx,
            |app, window, cx| {
                let space = app.space.clone().unwrap();
                let stale = super::issue(space.id, None);
                app.studio.preview_issues(space.id, vec![stale.clone()]);
                app.open_project(Uuid::now_v7(), window, cx);
                assert!(app.studio.project.is_none());
                app.open_project(space.id, window, cx);
                assert!(app.studio.project.is_some());
                assert!(matches!(app.studio.state, State::Loading { .. }));
                app.studio_loaded(space.id, Ok((vec![stale], vec![], vec![])), window, cx);
                assert!(matches!(
                    app.studio.state,
                    State::AccessChanged { denied: true }
                ));
                assert!(app.busy);
                app.set_space(None, vec![], window, cx);
                app.open_project(space.id, window, cx);
            },
            |app| {
                assert!(app.studio.project.is_none());
                assert!(matches!(app.studio.state, State::Closed));
            },
        );
    }

    #[gpui_kit::test]
    fn a_widget_click_from_the_previous_space_cannot_start_a_write(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        with_studio(
            cx,
            |app, window, cx| {
                app.user = Some(User {
                    id: Uuid::now_v7(),
                    display_name: "Ира".into(),
                    email: "ira@example.org".into(),
                });
                let old = app.studio_files().unwrap();
                let space = Space {
                    id: Uuid::now_v7(),
                    role: Role::Viewer,
                    ..app.space.clone().unwrap()
                };
                app.set_space(Some(space.clone()), vec![], window, cx);
                app.set_section(Section::Studio, cx);
                app.studio.set_issues(space.id, vec![]);
                assert!(app.can_customize_studio());
                let changed = app
                    .studio
                    .preferences
                    .widgets()
                    .toggled(Widget::Dates)
                    .unwrap();
                app.save_studio_preference(&old, Change::Widgets(changed), window, cx);
            },
            |app| {
                assert!(!app.busy);
                assert!(app.studio.preferences.widgets().has(Widget::Dates));
            },
        );
    }

    #[gpui_kit::test]
    fn calendar_ignores_stale_panels_and_waits_for_dismissal_after_denial(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        with_studio(
            cx,
            |app, window, cx| {
                app.user = Some(User {
                    id: Uuid::now_v7(),
                    display_name: "Ира".into(),
                    email: "ira@example.org".into(),
                });
                let id = app.space.as_ref().unwrap().id;
                app.studio.set_issues(id, vec![]);
                app.space.as_mut().unwrap().role = Role::Viewer;
                app.studio_task(None, window, cx);
                assert!(app.studio.task_panel.is_none());
                app.space.as_mut().unwrap().role = Role::Member;
                app.studio_task(None, window, cx);
                let old = app.studio.task_panel.clone().unwrap();
                app.studio_task_event(&old, &PanelEvent::Closed, window, cx);
                app.studio_task(None, window, cx);
                let current = app.studio.task_panel.clone().unwrap();
                let task = super::issue(id, Some("2027-01-01"));
                let saved = PanelEvent::Changed(task.clone());
                app.studio_task_event(&old, &saved, window, cx);
                app.studio_task_event(&old, &PanelEvent::Closed, window, cx);
                assert!(matches!(&app.studio.state, State::Ready(rows) if rows.is_empty()));
                assert_eq!(app.studio.task_panel.as_ref(), Some(&current));
                for _ in 0..2 {
                    app.studio_task_event(&current, &saved, window, cx);
                }
                assert!(
                    matches!(&app.studio.state, State::Ready(rows) if rows == std::slice::from_ref(&task))
                );
                app.studio_task_event(&current, &PanelEvent::AccessDenied, window, cx);
                app.refresh_studio_access(window, cx);
                assert!(matches!(
                    app.studio.state,
                    State::AccessChanged { denied: true }
                ));
                assert!(!app.busy);
                app.studio_task_event(&current, &saved, window, cx);
                assert!(matches!(app.studio.state, State::Loading { .. }));
                assert!(!app.busy);
                app.studio_task_event(&current, &PanelEvent::AccessDenied, window, cx);
                app.studio_task_event(&current, &PanelEvent::Closed, window, cx);
            },
            |app| assert!(app.busy && app.studio.task_panel.is_none()),
        );
    }

    #[gpui_kit::test]
    fn access_change_waits_for_the_page_form_to_close(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        for denied in [false, true] {
            with_studio(
                cx,
                |app, window, cx| {
                    let space = app.space.clone().unwrap();
                    app.show_form(Form::Page, window, cx);
                    let result = if denied {
                        Err(ApiError {
                            code: "forbidden".into(),
                            message: String::new(),
                        }
                        .into())
                    } else {
                        let changed = Space {
                            role: Role::Viewer,
                            ..space.clone()
                        };
                        Ok((vec![], vec![], vec![changed]))
                    };
                    app.studio_loaded(space.id, result, window, cx);
                    assert!(
                        matches!(app.studio.state, State::AccessChanged { denied: d } if d == denied)
                    );
                    assert!(app.dialog.is_some());
                    assert!(!app.busy);
                    assert_eq!(app.space.as_ref(), Some(&space));
                    app.dismiss(window, cx);
                },
                |app| assert!(app.busy),
            );
        }
    }

    #[gpui_kit::test]
    fn late_snapshot_cannot_undo_live_page_changes(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        with_studio(
            cx,
            |app, window, cx| {
                let space = app.space.clone().unwrap();
                let old = Page {
                    id: Uuid::now_v7(),
                    space_id: space.id,
                    title: "План".into(),
                    revision: 1,
                    archived: false,
                };
                app.pages = vec![old.clone()];
                let new = Page {
                    title: "Итоги".into(),
                    archived: true,
                    ..old.clone()
                };
                app.remember_page(&new);
                app.studio_loaded(
                    space.id,
                    Ok((vec![], vec![old], vec![space.clone()])),
                    window,
                    cx,
                );
                assert_eq!(app.pages.as_slice(), std::slice::from_ref(&new));
                assert!(matches!(
                    app.studio.state,
                    State::Loading {
                        pages_changed: false,
                        ..
                    }
                ));
                app.studio_loaded(space.id, Ok((vec![], vec![new], vec![space])), window, cx);
            },
            |app| assert!(matches!(app.studio.state, State::Ready(_))),
        );
    }
}
