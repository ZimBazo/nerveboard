use super::*;
use crate::{Desktop, shell::Section};
use gpui::{Entity, Focusable, TestAppContext, VisualTestContext, size};
use gpui_kit::{base::Root, test::TestWindowExt};
use nerveboard_core::{Page, Role, User};

fn issue(space_id: Uuid, title: &str) -> Issue {
    Issue {
        id: Uuid::now_v7(),
        space_id,
        key: "DEV-1".into(),
        title: title.into(),
        status: IssueStatus::Todo,
        start_date: None,
        due_date: None,
        assignee: None,
        version: 1,
        archived: false,
    }
}

// Keep Tokio parked and deliver each space query explicitly, including late responses.
fn with_note(
    cx: &mut TestAppContext,
    role: Role,
    test: impl FnOnce(Entity<Desktop>, Issue, &mut VisualTestContext),
) {
    cx.update(gpui_kit::init);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let space = Space {
        id: Uuid::now_v7(),
        workspace_id: Uuid::now_v7(),
        name: "Проект".into(),
        role,
    };
    let linked = issue(space.id, "План встречи");
    let data = tempfile::Builder::new()
        .prefix("task-host-")
        .tempdir_in(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"))
        .unwrap();
    let mut desktop = None;
    let handle = cx.open_window(size(px(1240.), px(800.)), |window, cx| {
        let view = cx.new(|cx| {
            let mut app = Desktop::new(runtime.handle().clone(), window, cx);
            app.test_data_dir = Some(data.path().join("client-a"));
            app.user = Some(User {
                id: Uuid::now_v7(),
                email: "test@example.org".into(),
                display_name: "Тест".into(),
            });
            app.client = Some(Client::new("http://127.0.0.1:1").unwrap());
            let page = Page {
                id: Uuid::now_v7(),
                space_id: space.id,
                title: "Заметка".into(),
                revision: 1,
                archived: false,
            };
            app.set_space(Some(space), vec![page], window, cx);
            app
        });
        desktop = Some(view.clone());
        Root::new(view, window, cx)
    });
    let mut cx = VisualTestContext::from_window(handle.into(), cx);
    test(desktop.unwrap(), linked, &mut cx);
}

fn follow(app: &Entity<Desktop>, issue: &Issue, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let note = app.read(cx).editor.clone().unwrap();
        note.update(cx, |editor, cx| {
            editor.preview_test_link(issue.clone(), window, cx)
        });
        window.render_frame(cx);
        window.click(("note-task", 0usize), cx);
    });
}

#[gpui_kit::test]
fn project_follows_the_moved_task_and_falls_back_when_its_deadline_is_removed(
    cx: &mut TestAppContext,
) {
    with_note(cx, Role::Member, |app, mut linked, cx| {
        let first = ("project-issue", 0usize);
        let second = ("project-issue", 1usize);
        let mut other = issue(linked.space_id, "Второй срок");
        linked.due_date = Some("2027-01-01".into());
        other.due_date = Some("2027-01-02".into());
        cx.update(|window, cx| {
            window.click("nav-studio", cx);
            window.click("studio-project", cx);
            app.update(cx, |app, _| {
                app.studio
                    .preview_issues(linked.space_id, vec![linked.clone(), other]);
            });
            window.render_frame(cx);
            assert_eq!(window.find("project-back").focused(), Some(true));
            window.click(first, cx);
        });
        for (due, moved) in [(Some("2027-01-03"), true), (None, false)] {
            cx.update(|window, cx| {
                linked.version += 1;
                linked.due_date = due.map(str::to_owned);
                app.read(cx).studio.test_panel().update(cx, |panel, cx| {
                    panel.loaded(Ok(vec![linked.clone()]), window, cx);
                });
                window.render_frame(cx);
                window.press("escape", cx);
            });
            cx.update(|window, cx| {
                window.render_frame(cx);
                assert_eq!(
                    window.find("project-count").label(),
                    Some("Открытых задач · 2")
                );
                if moved {
                    assert!(window.find(second).label().unwrap().contains(&linked.title));
                    assert_eq!(window.find(second).focused(), Some(true));
                    window.click(second, cx);
                } else {
                    assert!(window.try_find(second).is_none());
                    assert_eq!(window.find("project-tasks").focused(), Some(true));
                    window.click("nav-studio", cx);
                    window.render_frame(cx);
                    assert_eq!(window.find("studio-project").focused(), Some(true));
                }
            });
        }
    });
}

#[gpui_kit::test]
fn calendar_cancels_a_pending_link_and_returns_to_the_moved_task_without_losing_a_draft(
    cx: &mut TestAppContext,
) {
    with_note(cx, Role::Member, |app, linked, cx| {
        follow(&app, &linked, cx);
        let other = issue(linked.space_id, "Вторая задача");
        let row = ("studio-issue", 1usize);
        cx.update(|window, cx| {
            let tasks = app.read(cx).tasks.clone().unwrap();
            tasks.update(cx, |tasks, cx| {
                tasks.loaded(Ok(vec![linked.clone()]), window, cx)
            });
            window.render_frame(cx);
            window.input("!", cx);
            window.click("nav-studio", cx);
            app.update(cx, |app, _| {
                app.studio
                    .preview_issues(linked.space_id, vec![linked, other.clone()]);
            });
            window.click("studio-scope", cx);
            window.click(row, cx);
        });
        cx.update(|window, cx| {
            let pending = app.read(cx).studio.test_panel();
            window.press("escape", cx);
            pending.update(cx, |task, cx| {
                task.loaded(Ok(vec![other.clone()]), window, cx)
            });
            assert!(pending.read(cx).editor.is_none());
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("task-dismiss").is_none());
            assert_eq!(window.find(row).focused(), Some(true));
            window.click(row, cx);
        });
        cx.update(|window, cx| {
            let panel = app.read(cx).studio.test_panel();
            let updated = Issue {
                title: "Срочная задача".into(),
                due_date: Some("2027-03-10".into()),
                version: 2,
                ..other
            };
            panel.update(cx, |task, cx| task.loaded(Ok(vec![updated]), window, cx));
            window.render_frame(cx);
            assert_eq!(window.find("task-title").value(), Some("Срочная задача"));
            window.press("escape", cx);
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("task-dismiss").is_none());
            let first = window.find(("studio-issue", 0usize));
            assert!(first.label().unwrap().contains("Срочная задача"));
            assert_eq!(first.focused(), Some(true));
            window.click("studio-tasks", cx);
            assert!(window.find("task-title").value().unwrap().contains('!'));
            window.click("task-dismiss", cx);
            assert!(app.read(cx).section == Section::Tasks);
        });
    });
}

#[gpui_kit::test]
fn calendar_shows_the_server_version_after_cancelling_a_conflict(cx: &mut TestAppContext) {
    with_note(cx, Role::Member, |app, mut linked, cx| {
        let row = ("studio-issue", 0usize);
        cx.update(|window, cx| {
            window.click("nav-studio", cx);
            app.update(cx, |app, _| {
                app.studio
                    .preview_issues(linked.space_id, vec![linked.clone()]);
            });
            window.click("studio-scope", cx);
            window.click(row, cx);
        });
        cx.update(|window, cx| {
            let panel = app.read(cx).studio.test_panel();
            panel.update(cx, |task, cx| {
                task.loaded(Ok(vec![linked.clone()]), window, cx)
            });
            window.input("!", cx);
            window.click("task-save", cx);
            linked.title = "Правка коллеги".into();
            linked.version += 1;
            linked.status = IssueStatus::Done;
            panel.update(cx, |task, cx| {
                assert!(task.busy());
                task.state = State::Ready;
                task.conflict(linked, cx);
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.find("task-title").value().unwrap().contains('!'));
            assert!(window.try_find("task-rebase").is_some());
            window.click("task-dismiss", cx);
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("task-dismiss").is_none());
            assert!(window.try_find(row).is_none());
            assert_eq!(window.find("studio-scope").focused(), Some(true));
            assert!(
                window
                    .find("studio-progress")
                    .label()
                    .unwrap()
                    .contains("1 из 1")
            );
        });
    });
}

#[gpui_kit::test]
fn calendar_preserves_the_day_on_a_network_error_and_after_archiving_elsewhere(
    cx: &mut TestAppContext,
) {
    with_note(cx, Role::Viewer, |app, mut linked, cx| {
        let today = Local::now().date_naive();
        let day = (
            "studio-day",
            today.weekday().num_days_from_monday() as usize,
        );
        let row = ("studio-issue", 0usize);
        linked.due_date = Some(today.to_string());
        cx.update(|window, cx| {
            window.click("nav-studio", cx);
            app.update(cx, |app, _| {
                app.studio
                    .preview_issues(linked.space_id, vec![linked.clone()]);
            });
            window.click("studio-scope", cx);
            window.click(day, cx);
            window.click(row, cx);
        });
        cx.update(|window, cx| {
            app.read(cx).studio.test_panel().update(cx, |task, cx| {
                task.loaded(Err(anyhow::anyhow!("offline")), window, cx);
            });
            window.render_frame(cx);
            assert!(
                window
                    .find("task-error")
                    .label()
                    .unwrap()
                    .contains("подключение")
            );
            window.click("task-dismiss", cx);
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("task-dismiss").is_none());
            assert_eq!(window.find(row).focused(), Some(true));
            window.click(row, cx);
        });
        cx.update(|window, cx| {
            linked.archived = true;
            app.read(cx).studio.test_panel().update(cx, |task, cx| {
                task.loaded(Ok(vec![linked]), window, cx);
            });
            window.render_frame(cx);
            assert!(window.try_find("task-archived").is_some());
            assert!(window.try_find("task-save").is_none());
            window.click("task-dismiss", cx);
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("task-dismiss").is_none());
            assert_eq!(window.find(day).focused(), Some(true));
            assert!(window.try_find(row).is_none());
        });
    });
}

#[gpui_kit::test]
fn calendar_retries_one_request_and_keeps_edits_when_the_original_was_saved(
    cx: &mut TestAppContext,
) {
    with_note(cx, Role::Member, |app, mut original, cx| {
        cx.update(|window, cx| {
            let tasks = app.update(cx, |app, cx| {
                let panel = cx.new(|cx| {
                    let mut tasks = Tasks::new(
                        app.client.clone().unwrap(),
                        app.space.as_ref().unwrap(),
                        app.runtime.clone(),
                    );
                    tasks.creation_panel(Some("2027-01-01".parse().unwrap()), None, window, cx);
                    tasks
                });
                app.tasks = Some(panel.clone());
                app.section = Section::Tasks;
                panel
            });
            window.render_frame(cx);
            window.input(&original.title, cx);
            window.click("task-save", cx);
            let Some(Panel::New(request)) = tasks.read(cx).panel else {
                panic!("Expected a creation request");
            };
            assert!(tasks.read(cx).busy());
            window.press("escape", cx);
            assert!(tasks.read(cx).editor.is_some());

            // The first response was lost. The writer changes the draft and retries.
            tasks.update(cx, |tasks, cx| {
                tasks.state = State::Ready;
                tasks.fail("сохранить задачу", anyhow::anyhow!("offline"));
                cx.notify();
            });
            window.render_frame(cx);
            window.click("task-title", cx);
            window.input("!", cx);
            let edited = window.find("task-title").value().unwrap().to_owned();
            assert!(edited.contains('!'));
            window.click("task-save", cx);
            assert!(tasks.read(cx).busy());
            assert!(matches!(tasks.read(cx).panel, Some(Panel::New(id)) if id == request));
            original.status = IssueStatus::Backlog;
            original.due_date = Some("2027-01-01".into());
            tasks.update(cx, |tasks, cx| {
                tasks.state = State::Ready;
                tasks.saved(original, cx);
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(window.find("task-title").value(), Some(edited.as_str()));
            assert_eq!(window.find("task-save").label(), Some("Сохранить"));
            assert!(
                window
                    .find("task-error")
                    .label()
                    .unwrap()
                    .contains("уже создана")
            );
        });
    });
}

#[gpui_kit::test]
fn note_opens_fresh_card_and_keeps_unsaved_edits(cx: &mut TestAppContext) {
    with_note(cx, Role::Member, |app, linked, cx| {
        let other = issue(linked.space_id, "Другая задача");
        follow(&app, &linked, cx);
        let tasks = cx.update(|window, cx| {
            let tasks = app.read(cx).tasks.clone().unwrap();
            tasks.update(cx, |tasks, cx| {
                tasks.loaded(Ok(vec![other.clone(), linked.clone()]), window, cx)
            });
            window.render_frame(cx);
            assert_eq!(
                window.find("task-title").value(),
                Some(linked.title.as_str())
            );
            assert_eq!(window.find("task-title").focused(), Some(true));
            window.click("nav-notes", cx);
            tasks
        });
        follow(&app, &linked, cx);
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("task-title").is_none());
            let fresh = Issue {
                title: "Новая версия".into(),
                version: 2,
                ..linked
            };
            tasks.update(cx, |tasks, cx| {
                tasks.loaded(Ok(vec![fresh, other.clone()]), window, cx)
            });
            window.render_frame(cx);
            assert_eq!(window.find("task-title").value(), Some("Новая версия"));
            assert_eq!(window.find("task-title").focused(), Some(true));
            window.input("!", cx);
            window.click("nav-notes", cx);
        });
        follow(&app, &other, cx);
        cx.update(|window, cx| {
            assert!(app.read(cx).section == Section::Notes);
            assert!(app.read(cx).error.is_some());
            window.click("nav-tasks", cx);
            assert!(window.find("task-title").value().unwrap().contains('!'));
            assert_eq!(window.find("task-title").focused(), Some(true));
            window.click("task-dismiss", cx);
        });
    });
}

#[gpui_kit::test]
fn readonly_token_opens_viewer_and_late_load_does_not_steal_focus(cx: &mut TestAppContext) {
    with_note(cx, Role::Viewer, |app, linked, cx| {
        follow(&app, &linked, cx);
        let tasks = cx.update(|window, cx| {
            let tasks = app.read(cx).tasks.clone().unwrap();
            window.click("nav-notes", cx);
            tasks.update(cx, |tasks, cx| {
                tasks.loaded(Ok(vec![linked.clone()]), window, cx)
            });
            assert!(
                app.read(cx)
                    .editor
                    .as_ref()
                    .unwrap()
                    .focus_handle(cx)
                    .is_focused(window)
            );
            assert!(tasks.read(cx).editor.is_none());
            tasks
        });
        follow(&app, &linked, cx);
        cx.update(|window, cx| {
            tasks.update(cx, |tasks, cx| {
                tasks.loaded(Ok(vec![linked.clone()]), window, cx)
            });
            window.render_frame(cx);
            assert!(window.try_find("task-title").is_none());
            assert!(window.try_find("task-save").is_none());
            assert_eq!(window.find("task-dismiss").label(), Some("Закрыть"));
            window.press("escape", cx);
            assert!(window.try_find("task-dismiss").is_none());
            window.click("nav-notes", cx);
        });
        follow(&app, &linked, cx);
        cx.update(|window, cx| {
            tasks.update(cx, |tasks, cx| tasks.loaded(Ok(vec![linked]), window, cx));
            window.render_frame(cx);
            window.press("tab", cx);
            assert_eq!(window.find("task-dismiss").focused(), Some(true));
            window.click("task-dismiss", cx);
        });
    });
}

#[gpui_kit::test]
fn failed_or_foreign_link_is_not_replayed_by_refresh(cx: &mut TestAppContext) {
    with_note(cx, Role::Member, |app, linked, cx| {
        let foreign = Issue {
            space_id: Uuid::now_v7(),
            ..linked.clone()
        };
        for (result, reason) in [
            (Ok(vec![foreign]), "недоступна"),
            (Err(anyhow::anyhow!("offline")), "подключение"),
        ] {
            follow(&app, &linked, cx);
            cx.update(|window, cx| {
                let tasks = app.read(cx).tasks.clone().unwrap();
                tasks.update(cx, |tasks, cx| tasks.loaded(result, window, cx));
                assert!(tasks.read(cx).issues.is_empty());
                assert!(tasks.read(cx).editor.is_none());
                assert!(tasks.read(cx).error.as_deref().unwrap().contains(reason));
                window.click("tasks-reload", cx);
                tasks.update(cx, |tasks, cx| {
                    tasks.loaded(Ok(vec![linked.clone()]), window, cx)
                });
                assert!(tasks.read(cx).error.is_none());
                assert_eq!(tasks.read(cx).issues, std::slice::from_ref(&linked));
                assert!(tasks.read(cx).editor.is_none());
                window.click("nav-notes", cx);
            });
        }
    });
}

#[gpui_kit::test]
fn leaving_space_invalidates_an_outstanding_link(cx: &mut TestAppContext) {
    with_note(cx, Role::Member, |app, linked, cx| {
        follow(&app, &linked, cx);
        cx.update(|window, cx| {
            let old_tasks = app.read(cx).tasks.clone().unwrap();
            app.update(cx, |app, cx| {
                let mut space = app.space.clone().unwrap();
                space.id = Uuid::now_v7();
                let mut page = app.pages[0].clone();
                page.id = Uuid::now_v7();
                page.space_id = space.id;
                app.set_space(Some(space), vec![page], window, cx);
            });
            let note = app.read(cx).editor.clone().unwrap();
            old_tasks.update(cx, |tasks, cx| tasks.loaded(Ok(vec![linked]), window, cx));
            assert!(app.read(cx).tasks.is_none());
            assert!(old_tasks.read(cx).editor.is_none());
            assert!(note.focus_handle(cx).is_focused(window));
        });
    });
}

#[gpui_kit::test]
fn changing_space_cancels_a_link_before_navigation_finishes(cx: &mut TestAppContext) {
    with_note(cx, Role::Member, |app, linked, cx| {
        follow(&app, &linked, cx);
        cx.update(|window, cx| {
            let tasks = app.read(cx).tasks.clone().unwrap();
            app.update(cx, |app, cx| {
                let workspace = app.space.as_ref().unwrap().workspace_id;
                app.reload(Some(workspace), Some(Uuid::now_v7()), window, cx);
            });
            tasks.update(cx, |tasks, cx| tasks.loaded(Ok(vec![linked]), window, cx));
            assert!(tasks.read(cx).editor.is_none());
        });
    });
}
