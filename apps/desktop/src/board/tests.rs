use gpui::{AppContext, Entity, TestAppContext, Window, div, point, prelude::*, px, size};
use gpui_kit::{base::Root, test::TestWindowExt};
use nerveboard_core::{Issue, IssueStatus, Role, Space};
use nerveboard_whiteboard::{Point, ShapeKind};
use uuid::Uuid;

use super::{Board, Client, SyncState, Tool};

struct Host(Entity<Board>);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .pl(px(220.))
            .pt(px(48.))
            .child(self.0.clone())
    }
}

#[gpui_kit::test]
fn draws_in_board_coordinates_and_erases_the_top_layer(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    // Leave Tokio parked so no requests run and the edits stay pending throughout the drag test.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let space = Space {
        id: Uuid::now_v7(),
        workspace_id: Uuid::now_v7(),
        name: "Дизайн".into(),
        role: Role::Member,
    };
    let task_id = Uuid::now_v7();
    let mut board = None;
    let handle = cx.open_window(size(px(1020.), px(720.)), |window, cx| {
        let client = Client::new("http://127.0.0.1:1").unwrap();
        let view = cx.new(|cx| {
            let mut board = Board::new(client, space, runtime.handle().clone(), window, cx);
            board.state = SyncState::Ready;
            board.issues.push(Issue {
                id: task_id,
                space_id: board.space.id,
                key: "DEV-1".into(),
                title: "Проверить макет".into(),
                status: IssueStatus::InProgress,
                start_date: None,
                due_date: None,
                assignee: None,
                version: 1,
                archived: false,
            });
            board
        });
        board = Some(view.clone());
        Root::new(cx.new(|_| Host(view)), window, cx)
    });
    let board = board.unwrap();
    let (opened, events) = std::sync::mpsc::channel();
    let _subscription = cx.update(|cx| {
        cx.subscribe(&board, move |_, event: &crate::shell::OpenIssue, _| {
            opened.send(event.0).unwrap();
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let canvas = window.find("board-surface").bounds();
        assert_eq!(canvas.left(), px(220.));
        assert!(canvas.top() > px(48.));
        window.click("pan", cx);
        let center = canvas.center();
        let shift = point(px(20.), px(-10.));
        window.drag(center, center + shift, cx);
        window.click("board-plus", cx);
        window.click("rectangle", cx);
        window.drag(center, center + point(px(100.), px(50.)), cx);
        let rectangle = board.read(cx).visible_shapes().next().unwrap();
        let ShapeKind::Rectangle { from, to } = rectangle.kind else {
            panic!("expected a rectangle")
        };
        assert_eq!(
            from,
            Point {
                x: (center.x - canvas.left() - shift.x).into(),
                y: (center.y - canvas.top() - shift.y).into()
            }
        );
        assert_eq!((to.x - from.x, to.y - from.y), (80., 40.));
        window.click("board-issue", cx);
        window.click(0usize, cx);
        assert!(board.read(cx).tool == Tool::Issue(task_id));
        window.click("board-surface", cx);
        assert_eq!(board.read(cx).visible_shapes().count(), 2);
        // Placement switched to pan. Dragging the card moves the camera only.
        window.drag(center, center + shift, cx);
        window.click("board-surface", cx);
        window.click("pen", cx);
        window.click("board-surface", cx);
        assert_eq!(board.read(cx).visible_shapes().count(), 2);
        window.click("eraser", cx);
        window.click("board-surface", cx);
        assert_eq!(board.read(cx).visible_shapes().count(), 1);
        assert!(matches!(
            board.read(cx).visible_shapes().next().unwrap().kind,
            ShapeKind::Rectangle { .. }
        ));
        window.click("ellipse", cx);
        window.drag(center, center - point(px(90.), px(60.)), cx);
        window.click("pen", cx);
        window.click(("board-color", 3usize), cx);
        window.drag(center, center + point(px(100.), px(100.)), cx);
        let shapes: Vec<_> = board.read(cx).visible_shapes().collect();
        assert!(matches!(shapes[1].kind, ShapeKind::Ellipse { .. }));
        assert!(matches!(&shapes[2].kind, ShapeKind::Stroke { points } if points.len() > 2));
        assert_ne!(shapes[0].color, shapes[2].color);
        let edit_count = board.read(cx).pending.len();
        board.update(cx, |board, cx| {
            board.space.role = Role::Viewer;
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("pen").is_none());
        window.drag(center, center - shift, cx);
        assert_eq!(board.read(cx).pending.len(), edit_count);
    })
    .unwrap();
    assert_eq!(events.try_iter().collect::<Vec<_>>(), [task_id, task_id]);
}
