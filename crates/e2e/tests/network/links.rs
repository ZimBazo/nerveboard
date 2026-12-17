use anyhow::{Result, bail};
use nerveboard_core::{AddMember, CreateIssue, IssueStatus, Role, UpdateIssue};
use nerveboard_links::{referenced_issues, token};
use nerveboard_sync::Note;
use nerveboard_whiteboard::ShapeKind;

use super::{
    expect_error, issues::issue_card, login, pages::write_note, register, shared_space, with_server,
};

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn archived_issue_links_require_current_space_membership() -> Result<()> {
    with_server(async |server| {
        let client = server.start().await?;
        let (alice, bob, space) = shared_space(&client).await?;
        let bob_id = bob.me().await?.id;
        alice
            .change_space_role(space.id, bob_id, Role::Viewer)
            .await?;
        let outsider = register(&client, "Outsider").await?;
        alice
            .add_workspace_member(
                space.workspace_id,
                &AddMember {
                    email: outsider.user.email,
                    role: Role::Member,
                },
            )
            .await?;
        let outsider = client.with_token(&outsider.token);
        let draft = CreateIssue {
            title: "Launch".into(),
            status: IssueStatus::Todo,
            start_date: None,
            due_date: None,
            assignee_id: None,
        };
        let issue = alice.create_issue(space.id, &draft).await?;
        let card = issue_card(issue.id);
        alice.add_shape(space.id, &card).await?;
        let page = alice.create_page(space.id, "Plan").await?;
        write_note(&alice, page.id, &token(issue.id)).await?;
        let before = bob.page(page.id).await?;
        assert_eq!(bob.issue(issue.id).await?, issue);
        expect_error(
            bob.archive_issue(issue.id, issue.version).await,
            "forbidden",
        );
        expect_error(
            outsider.archive_issue(issue.id, issue.version).await,
            "not_found",
        );

        let archived = alice.archive_issue(issue.id, issue.version).await?;
        assert!(archived.archived);
        assert_eq!(archived.version, issue.version + 1);
        assert_eq!(
            alice.archive_issue(issue.id, issue.version).await?,
            archived
        );
        assert_eq!(bob.issue(issue.id).await?, archived);
        assert!(bob.issues(space.id).await?.is_empty());
        let all = bob.all_issues(space.id).await?;
        assert_eq!(all, std::slice::from_ref(&archived));
        assert_eq!(
            referenced_issues(&Note::from_snapshot(&before.update)?.text(), &all),
            [&archived]
        );
        assert_eq!(bob.page(page.id).await?, before);
        assert_eq!(bob.board(space.id).await?, std::slice::from_ref(&card));
        assert_eq!(alice.add_shape(space.id, &card).await?, card);
        expect_error(
            alice.add_shape(space.id, &issue_card(issue.id)).await,
            "issue_archived",
        );
        let edit = UpdateIssue {
            title: draft.title,
            status: draft.status,
            start_date: None,
            due_date: None,
            assignee_id: Default::default(),
            version: archived.version,
        };
        expect_error(
            alice.update_issue(issue.id, &edit).await,
            "version_conflict",
        );

        expect_error(outsider.issue(issue.id).await, "not_found");
        expect_error(outsider.all_issues(space.id).await, "forbidden");
        alice.remove_space_member(space.id, bob_id).await?;
        expect_error(bob.issue(issue.id).await, "not_found");
        expect_error(bob.all_issues(space.id).await, "forbidden");
        Ok(())
    })
    .await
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
