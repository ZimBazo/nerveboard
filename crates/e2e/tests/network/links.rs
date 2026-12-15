use anyhow::{Result, bail};
use nerveboard_core::{CreateIssue, IssueStatus, UpdateIssue};
use nerveboard_links::{referenced_issues, token};
use nerveboard_sync::Note;
use nerveboard_whiteboard::ShapeKind;

use super::{
    expect_error, issues::issue_card, login, pages::write_note, shared_space, with_server,
};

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
            assignee_id: None,
        };
        let issue = alice.create_issue(space.id, &draft).await?;
        assert_eq!(issue.space_id, space.id);
        assert_eq!(issue.status, draft.status);
        assert_eq!(issue.start_date, draft.start_date);
        assert_eq!(issue.due_date, draft.due_date);
        let card = issue_card(issue.id);
        assert_eq!(alice.add_shape(space.id, &card).await?, card);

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
        assert_eq!(before.page.id, page.id);
        assert_eq!(before.page.revision, 1);
        assert_eq!(Note::from_snapshot(&before.update)?.text(), links);
        assert_eq!(
            referenced_issues(&links, &bob.issues(space.id).await?),
            [&issue]
        );

        let edit = UpdateIssue {
            title: issue.title.clone(),
            status: IssueStatus::InProgress,
            start_date: Some("2027-01-03".into()),
            due_date: Some("2027-01-09".into()),
            assignee_id: Default::default(),
            version: issue.version,
        };
        let updated = alice.update_issue(issue.id, &edit).await?;
        assert_eq!(updated.id, issue.id);
        assert_eq!(updated.key, issue.key);
        assert_eq!(updated.version, issue.version + 1);
        assert_eq!(updated.status, edit.status);
        assert_eq!(updated.start_date, edit.start_date);
        assert_eq!(updated.due_date, edit.due_date);

        let reader = bob.me().await?;
        let origin = bob.server_url().to_owned();
        drop((alice, bob));
        let restarted = server.start().await?;
        assert_eq!(restarted.server_url(), origin);
        let session = login(&restarted, reader.email).await?;
        assert_eq!(session.user.id, reader.id);
        let reader = restarted.with_token(&session.token);
        let board = reader.board(space.id).await?;
        assert_eq!(board, [card]);
        let ShapeKind::Issue { issue_id, .. } = board[0].kind else {
            bail!("expected an issue card");
        };
        let target = reader.issue(issue_id).await?;
        assert_eq!(target, updated);
        let after = reader.page(page.id).await?;
        assert_eq!(after, before);
        let text = Note::from_snapshot(&after.update)?.text();
        assert_eq!(
            text,
            format!("[[issue:{}]] [[issue:{}]]", target.id, hidden.id)
        );
        let visible = reader.issues(space.id).await?;
        assert_eq!(referenced_issues(&text, &visible), [&target]);
        expect_error(reader.issue(hidden.id).await, "not_found");
        Ok(())
    })
    .await
}
