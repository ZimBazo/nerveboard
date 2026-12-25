use anyhow::{Result, bail};
use nerveboard_client::Client;
use nerveboard_core::{AddMember, CreateIssue, IssueStatus, Role, Snapshot, UpdateIssue};
use nerveboard_live::BlockAccess;
use nerveboard_outbox::Outbox;
use nerveboard_sync::blocks::{Block, Editor, Kind, Note};
use nerveboard_whiteboard::ShapeKind;
use uuid::Uuid;

use super::{
    expect_error, issues::issue_card, live, login, pages, register, shared_space, with_server,
};

async fn write_tasks(client: &Client, page: Uuid, tasks: &[Uuid]) -> Result<()> {
    let (mut socket, snapshot) = pages::open(client, page).await?;
    let mut editor = Editor::new(Note::from_snapshot(&snapshot.update)?, 1)?;
    for (at, task) in tasks.iter().enumerate() {
        let change = pages::push(editor.insert_task("p", at as u64, *task)?);
        socket.send(&change).await?;
        assert_eq!(
            pages::applied(&mut socket, snapshot.page.revision + at as i64 + 1).await?,
            change
        );
    }
    Ok(())
}

fn assert_tasks(snapshot: &Snapshot, tasks: &[Uuid]) -> Result<()> {
    assert_eq!(
        Note::from_snapshot(&snapshot.update)?.blocks()?,
        [Block {
            id: "p".into(),
            kind: Kind::Paragraph,
            number: None,
            text: "\u{fffc}".repeat(tasks.len()),
            tasks: tasks
                .iter()
                .enumerate()
                .map(|(at, id)| (at as u64, *id))
                .collect(),
            bold: vec![],
        }]
    );
    Ok(())
}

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
        write_tasks(&alice, page.id, &[issue.id]).await?;
        let before = bob.page(page.id).await?;
        assert_tasks(&before, &[issue.id])?;
        let profile = tempfile::tempdir()?;
        let path = profile.path().join("reader.sqlite3");
        let scope = live::scope(&bob, page.id).await?;
        let reader = live::open(bob.clone(), &scope, &path, BlockAccess::ReadOnly);
        let [displayed] = live::wait_for([&reader], [1]).await?;
        assert_eq!(
            displayed.blocks.as_ref().unwrap().blocks.as_ref(),
            Note::from_snapshot(&before.update)?.blocks()?
        );
        assert!(live::insert(&reader, "p", 0, "forbidden").is_err());
        assert_eq!(reader.state(), displayed);
        assert!(
            Outbox::open(&path)?
                .restore_local(&scope)?
                .changes
                .is_empty()
        );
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
        let linked = Note::from_snapshot(&before.update)?
            .block("p")?
            .unwrap()
            .tasks[0]
            .1;
        assert_eq!(linked, archived.id);
        assert_eq!(all.iter().find(|task| task.id == linked), Some(&archived));
        assert_eq!(bob.page(page.id).await?, before);
        assert_eq!(reader.state().blocks, displayed.blocks);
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
        drop(reader);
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

        // Both embedded UUIDs are visible, but only one task is accessible.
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
        write_tasks(&alice, page.id, &[issue.id, hidden.id]).await?;
        let before = bob.page(page.id).await?;
        assert_eq!(before.page.id, page.id);
        assert_eq!(before.page.revision, 2);
        assert_tasks(&before, &[issue.id, hidden.id])?;
        assert_eq!(bob.issues(space.id).await?, std::slice::from_ref(&issue));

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
        assert_tasks(&after, &[target.id, hidden.id])?;
        let links = Note::from_snapshot(&after.update)?
            .block("p")?
            .unwrap()
            .tasks;
        assert_eq!(links[0].1, issue_id);
        let visible = reader.issues(space.id).await?;
        assert_eq!(
            visible.iter().find(|task| task.id == links[0].1),
            Some(&target)
        );
        assert!(!visible.iter().any(|task| task.id == links[1].1));
        expect_error(reader.issue(hidden.id).await, "not_found");
        Ok(())
    })
    .await
}
