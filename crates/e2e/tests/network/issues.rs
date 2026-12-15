use anyhow::Result;
use nerveboard_core::{CreateIssue, IssueStatus, Role, UpdateIssue};
use nerveboard_whiteboard::{Point, Shape, ShapeKind};
use uuid::Uuid;

use super::{expect_error, shared_space, with_server};

pub(super) fn issue_card(issue_id: Uuid) -> Shape {
    Shape {
        id: Uuid::now_v7(),
        color: 0x117733,
        width: 2.0,
        kind: ShapeKind::Issue {
            at: Point { x: 20.0, y: 30.0 },
            issue_id,
        },
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn concurrent_issue_creation_retries_share_one_task_and_key() -> Result<()> {
    with_server(async |server| {
        let (alice, bob, space) = shared_space(&server.start().await?).await?;
        let request = Uuid::now_v7();
        let draft = CreateIssue {
            title: "Plan delivery".into(),
            status: IssueStatus::Todo,
            start_date: None,
            due_date: None,
        };
        let (first, retry) = tokio::try_join!(
            alice.create_issue_once(space.id, request, &draft),
            alice.create_issue_once(space.id, request, &draft),
        )?;
        assert_eq!(retry, first);
        assert_eq!(bob.issues(space.id).await?, [first.clone()]);
        assert_eq!(first.key, "DEL-1");

        let bob_issue = bob.create_issue_once(space.id, request, &draft).await?;
        assert_ne!(bob_issue.id, first.id);
        assert_eq!(bob_issue.key, "DEL-2");
        let bob_user = bob.me().await?;
        alice
            .change_space_role(space.id, bob_user.id, Role::Viewer)
            .await?;
        expect_error(
            bob.create_issue_once(space.id, request, &draft).await,
            "forbidden",
        );
        assert_eq!(alice.create_issue(space.id, &draft).await?.key, "DEL-3");
        Ok(())
    })
    .await
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn issue_versions_and_independent_board_objects() -> Result<()> {
    with_server(async |server| {
        let (alice, bob, space) = shared_space(&server.start().await?).await?;
        let issue = alice
            .create_issue(
                space.id,
                &CreateIssue {
                    title: "Launch".into(),
                    status: IssueStatus::Todo,
                    start_date: Some("2026-12-15".into()),
                    due_date: None,
                },
            )
            .await?;
        assert_eq!(bob.issues(space.id).await?, std::slice::from_ref(&issue));

        let card = issue_card(issue.id);
        let rectangle = Shape {
            id: Uuid::now_v7(),
            color: 0x2255ee,
            width: 3.0,
            kind: ShapeKind::Rectangle {
                from: Point { x: -10.0, y: 0.0 },
                to: Point { x: 250.0, y: 120.0 },
            },
        };
        let other = alice.create_space(space.workspace_id, "Other").await?;
        expect_error(alice.add_shape(other.id, &card).await, "not_found");
        assert!(alice.board(other.id).await?.is_empty());

        tokio::try_join!(
            alice.add_shape(space.id, &card),
            bob.add_shape(space.id, &rectangle)
        )?;
        alice.add_shape(space.id, &card).await?;
        let objects = bob.board(space.id).await?;
        assert_eq!(objects.len(), 2);
        assert!(objects.contains(&rectangle) && objects.contains(&card));

        let change = UpdateIssue {
            title: issue.title.clone(),
            status: IssueStatus::InProgress,
            start_date: issue.start_date.clone(),
            due_date: Some("2026-12-18".into()),
            version: issue.version,
        };
        let updated = bob.update_issue(issue.id, &change).await?;
        assert_eq!(updated.id, issue.id);
        assert_eq!(updated.version, issue.version + 1);
        assert_eq!(updated.status, change.status);
        assert_eq!(updated.due_date, change.due_date);
        let stale = UpdateIssue {
            status: IssueStatus::Done,
            ..change
        };
        expect_error(
            alice.update_issue(issue.id, &stale).await,
            "version_conflict",
        );
        assert_eq!(alice.issue(issue.id).await?, updated);
        assert_eq!(alice.board(space.id).await?, objects);

        alice.delete_shape(space.id, card.id).await?;
        expect_error(alice.add_shape(space.id, &card).await, "shape_conflict");
        assert_eq!(bob.board(space.id).await?, [rectangle]);
        assert_eq!(bob.issues(space.id).await?, [updated]);
        Ok(())
    })
    .await
}
