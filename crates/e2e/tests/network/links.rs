use anyhow::{Context, Result, bail};
use nerveboard_client::Client;
use nerveboard_core::{
    ClientMessage, CreateIssue, IssueStatus, LoginRequest, ServerMessage, UpdateIssue,
};
use nerveboard_links::{referenced_issues, token};
use nerveboard_sync::Note;
use nerveboard_whiteboard::{Point, Shape, ShapeKind};
use uuid::Uuid;

use super::{PASSWORD, expect_error, shared_space, with_server};

async fn write_note(client: &Client, page: Uuid, text: &str) -> Result<()> {
    let mut socket = client.connect_page(page).await?;
    let ServerMessage::Snapshot { snapshot } = socket.recv().await? else {
        bail!("expected initial snapshot");
    };
    let mut note = Note::from_snapshot(&snapshot.update)?;
    let change_id = Uuid::now_v7();
    socket
        .send(&ClientMessage::Push {
            change_id,
            update: note.edit(text)?.context("expected a note edit")?,
        })
        .await?;
    match socket.recv().await? {
        ServerMessage::Applied { change_id: id, .. } if id == change_id => Ok(()),
        other => bail!("expected acknowledgement for the note links, got {other:?}"),
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn card_and_note_resolve_rescheduled_issue_after_restart() -> Result<()> {
    with_server(async |server| {
        let (alice, bob, space) = shared_space(&server.start().await?).await?;
        let draft = CreateIssue {
            title: "Launch".into(),
            status: IssueStatus::Todo,
            start_date: Some("2026-12-15".into()),
            due_date: Some("2026-12-20".into()),
        };
        let issue = alice.create_issue(space.id, &draft).await?;
        assert_eq!(issue.start_date, draft.start_date);
        assert_eq!(issue.due_date, draft.due_date);
        let card = Shape {
            id: Uuid::now_v7(),
            color: 0x117733,
            width: 2.0,
            kind: ShapeKind::Issue {
                at: Point { x: 20.0, y: 30.0 },
                issue_id: issue.id,
            },
        };
        alice.add_shape(space.id, &card).await?;

        // The reader can see both tokens but only one issue in this space.
        let private = alice.create_space(space.workspace_id, "Private").await?;
        let hidden = alice
            .create_issue(
                private.id,
                &CreateIssue {
                    title: "Budget".into(),
                    ..draft
                },
            )
            .await?;
        let page = alice.create_page(space.id, "Plan").await?;
        let links = format!("{} {}", token(issue.id), token(hidden.id));
        write_note(&alice, page.id, &links).await?;
        let before = bob.page(page.id).await?;
        let text = Note::from_snapshot(&before.update)?.text();
        assert_eq!(
            text,
            format!("[[issue:{}]] [[issue:{}]]", issue.id, hidden.id)
        );
        assert_eq!(
            referenced_issues(&text, &bob.issues(space.id).await?),
            [&issue]
        );

        let edit = UpdateIssue {
            title: issue.title.clone(),
            status: IssueStatus::InProgress,
            start_date: Some("2027-01-03".into()),
            due_date: Some("2027-01-09".into()),
            version: issue.version,
        };
        let updated = alice.update_issue(issue.id, &edit).await?;
        assert_eq!(updated.id, issue.id);
        assert_eq!(updated.key, issue.key);
        assert_eq!(updated.version, issue.version + 1);
        assert_eq!(updated.status, edit.status);
        assert_eq!(updated.start_date, edit.start_date);
        assert_eq!(updated.due_date, edit.due_date);

        let login = LoginRequest {
            email: bob.me().await?.email,
            password: PASSWORD.into(),
        };
        let restarted = server.start().await?;
        let reader = restarted.with_token(&restarted.login(&login).await?.token);
        let board = reader.board(space.id).await?;
        assert_eq!(board, [card]);
        let ShapeKind::Issue { issue_id, .. } = board[0].kind else {
            bail!("expected an issue card");
        };
        let target = reader.issue(issue_id).await?;
        assert_eq!(target, updated);
        let after = reader.page(page.id).await?;
        assert_eq!(after, before);
        let visible = reader.issues(space.id).await?;
        assert_eq!(referenced_issues(&text, &visible), [&target]);
        expect_error(reader.issue(hidden.id).await, "not_found");
        Ok(())
    })
    .await
}
