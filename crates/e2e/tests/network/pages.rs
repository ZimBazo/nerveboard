use std::time::Duration;

use anyhow::{Context, Result, bail};
use nerveboard_client::{Client, PageSocket};
use nerveboard_core::{AddMember, ClientMessage, Role, ServerMessage, Snapshot, Space, Workspace};
use nerveboard_sync::Note;
use tokio::time::timeout;
use uuid::Uuid;

use super::{expect_error, login, register, shared_space, with_server};

async fn recv(socket: &mut PageSocket) -> Result<ServerMessage> {
    timeout(Duration::from_secs(5), socket.recv())
        .await
        .context("timed out waiting for a page message")?
}

pub(super) async fn open(client: &Client, page: Uuid) -> Result<(PageSocket, Snapshot)> {
    let mut socket = client.connect_page(page).await?;
    match recv(&mut socket).await? {
        ServerMessage::Snapshot { snapshot } => {
            assert_eq!(snapshot.page.id, page);
            Ok((socket, snapshot))
        }
        other => bail!("expected an initial snapshot, got {other:?}"),
    }
}

fn push(update: Option<Vec<u8>>) -> ClientMessage {
    ClientMessage::Push {
        change_id: Uuid::now_v7(),
        update: update.expect("edit should produce an update"),
    }
}

pub(super) async fn applied(
    socket: &mut PageSocket,
    expected_revision: i64,
) -> Result<ClientMessage> {
    match recv(socket).await? {
        ServerMessage::Applied {
            change_id,
            revision,
            update,
        } => {
            assert_eq!(revision, expected_revision);
            Ok(ClientMessage::Push { change_id, update })
        }
        other => bail!("expected Applied at revision {expected_revision}, got {other:?}"),
    }
}

pub(super) async fn write_note(client: &Client, page: Uuid, text: &str) -> Result<()> {
    let (mut socket, snapshot) = open(client, page).await?;
    let mut note = Note::from_snapshot(&snapshot.update)?;
    let change = push(note.edit(text)?);
    socket.send(&change).await?;
    assert_eq!(
        applied(&mut socket, snapshot.page.revision + 1).await?,
        change
    );
    Ok(())
}

async fn expect_socket_error(socket: &mut PageSocket, code: &str) -> Result<()> {
    match recv(socket).await? {
        ServerMessage::Error { error } => assert_eq!(error.code, code),
        other => bail!("expected socket error {code}, got {other:?}"),
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn rename_and_archive_update_open_notes_without_changing_their_text() -> Result<()> {
    with_server(async |server| {
        let (alice, bob, space) = shared_space(&server.start().await?).await?;
        let page = alice.create_page(space.id, "Plan").await?;
        let (mut writer, initial) = open(&alice, page.id).await?;
        let mut note = Note::from_snapshot(&initial.update)?;
        let original = push(note.edit("Сохранённое решение")?);
        writer.send(&original).await?;
        assert_eq!(applied(&mut writer, 1).await?, original);
        alice
            .change_space_role(space.id, bob.me().await?.id, Role::Viewer)
            .await?;
        let (mut reader, before) = open(&bob, page.id).await?;

        expect_error(bob.rename_page(page.id, "Forbidden").await, "forbidden");
        expect_error(bob.archive_page(page.id).await, "forbidden");
        let renamed = alice.rename_page(page.id, "Decisions").await?;
        assert_eq!(renamed.title, "Decisions");
        assert_eq!(renamed.revision, before.page.revision);
        let metadata = |page| ServerMessage::Snapshot {
            snapshot: Snapshot {
                page,
                update: vec![],
            },
        };
        assert_eq!(recv(&mut reader).await?, metadata(renamed.clone()));
        assert_eq!(recv(&mut writer).await?, metadata(renamed));

        let archived = alice.archive_page(page.id).await?;
        assert!(archived.archived);
        assert_eq!(alice.archive_page(page.id).await?, archived);
        assert_eq!(recv(&mut reader).await?, metadata(archived.clone()));
        assert_eq!(recv(&mut writer).await?, metadata(archived.clone()));
        assert!(bob.pages(space.id).await?.is_empty());
        assert_eq!(
            bob.all_pages(space.id).await?,
            std::slice::from_ref(&archived)
        );
        assert_eq!(
            bob.page(page.id).await?,
            Snapshot {
                page: archived,
                update: before.update
            }
        );
        expect_error(
            alice.rename_page(page.id, "Archived rename").await,
            "page_archived",
        );

        writer.send(&original).await?;
        assert_eq!(applied(&mut writer, 1).await?, original);
        writer
            .send(&push(note.edit("Не должна сохраниться")?))
            .await?;
        expect_socket_error(&mut writer, "page_archived").await?;
        assert_eq!(alice.page(page.id).await?.page.revision, 1);
        Ok(())
    })
    .await
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn concurrent_edits_undo_and_retry_survive_restart() -> Result<()> {
    with_server(async |server| {
        let (alice, bob, space) = shared_space(&server.start().await?).await?;
        let page = alice.create_page(space.id, "План").await?;
        let (mut a, initial) = open(&alice, page.id).await?;
        let (mut b, other) = open(&bob, page.id).await?;
        assert_eq!(initial, other);
        assert_eq!(initial.page, page);
        assert!(initial.update.is_empty());

        // Both edits are based on revision zero, before either peer sees a reply.
        let mut left = Note::from_snapshot(&initial.update)?;
        let mut right = Note::from_snapshot(&other.update)?;
        let first = push(left.edit("А")?);
        let second = push(right.edit("Б")?);
        tokio::try_join!(a.send(&first), b.send(&second))?;

        let mut alice_revision = None;
        for revision in 1..=2 {
            let (to_alice, to_bob) =
                tokio::try_join!(applied(&mut a, revision), applied(&mut b, revision))?;
            assert_eq!(to_alice, to_bob);
            if to_bob == first {
                assert!(alice_revision.replace(revision).is_none());
                let ClientMessage::Push { update, .. } = to_bob;
                right.apply(&update)?;
            } else {
                assert_eq!(to_alice, second);
                let ClientMessage::Push { update, .. } = to_alice;
                left.apply(&update)?;
            }
        }
        assert_eq!(left.text(), right.text());
        assert!(matches!(left.text().as_str(), "АБ" | "БА"));
        let merged = bob.page(page.id).await?;
        assert_eq!(merged.page.revision, 2);
        assert_eq!(Note::from_snapshot(&merged.update)?.text(), left.text());

        let undo = push(left.undo()?);
        a.send(&undo).await?;
        assert_eq!(applied(&mut a, 3).await?, undo);
        let remote = applied(&mut b, 3).await?;
        assert_eq!(remote, undo);
        let ClientMessage::Push { update, .. } = remote;
        right.apply(&update)?;
        assert_eq!(left.text(), "Б");
        assert_eq!(right.text(), "Б");
        drop((a, b, alice, bob));

        // A new router, pool, client and replica can recover using only PostgreSQL.
        let restarted = server.start().await?;
        let session = login(&restarted, "alice@example.org".into()).await?;
        let fresh = restarted.with_token(&session.token);
        let (mut socket, snapshot) = open(&fresh, page.id).await?;
        assert_eq!(snapshot.page.revision, 3);
        assert_eq!(Note::from_snapshot(&snapshot.update)?.text(), "Б");

        // Retrying an old push acknowledges its original revision, even after undo.
        socket.send(&first).await?;
        assert_eq!(applied(&mut socket, alice_revision.unwrap()).await?, first);
        assert_eq!(fresh.page(page.id).await?, snapshot);
        Ok(())
    })
    .await
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn access_requires_space_membership_and_a_live_session() -> Result<()> {
    with_server(async |server| {
        let client = server.start().await?;
        let alice = client.with_token(&register(&client, "Alice").await?.token);
        let bob = register(&client, "Bob").await?;
        let session = login(&client, bob.user.email.clone()).await?;
        assert_eq!(session.user, bob.user);
        let viewer = client.with_token(&session.token);
        let workspace = alice.create_workspace("Company").await?;
        let space = alice.create_space(workspace.id, "Delivery").await?;
        let page = alice.create_page(space.id, "Meeting").await?;
        assert!(viewer.workspaces().await?.is_empty());
        expect_error(viewer.page(page.id).await, "not_found");
        expect_error(viewer.connect_page(page.id).await, "forbidden");

        let mut grant = AddMember {
            email: bob.user.email.clone(),
            role: Role::Member,
        };
        expect_error(
            alice.add_space_member(space.id, &grant).await,
            "user_not_found",
        );
        alice.add_workspace_member(workspace.id, &grant).await?;
        assert_eq!(
            viewer.workspaces().await?,
            [Workspace {
                role: Role::Member,
                ..workspace
            }]
        );
        assert!(viewer.spaces(workspace.id).await?.is_empty());
        expect_error(viewer.page(page.id).await, "not_found");
        expect_error(viewer.connect_page(page.id).await, "forbidden");

        grant.role = Role::Viewer;
        alice.add_space_member(space.id, &grant).await?;
        assert_eq!(
            viewer.spaces(workspace.id).await?,
            [Space {
                role: Role::Viewer,
                ..space
            }]
        );
        assert_eq!(viewer.pages(space.id).await?, std::slice::from_ref(&page));
        expect_error(viewer.create_page(space.id, "Draft").await, "forbidden");
        let (mut socket, snapshot) = open(&viewer, page.id).await?;
        assert_eq!(snapshot, viewer.page(page.id).await?);
        let change = push(Note::new().edit("Read only")?);
        socket.send(&change).await?;
        expect_socket_error(&mut socket, "forbidden").await?;
        assert_eq!(alice.page(page.id).await?, snapshot);

        let (mut author, _) = open(&alice, page.id).await?;
        let mut note = Note::new();
        let visible = push(note.edit("Meeting")?);
        author.send(&visible).await?;
        assert_eq!(applied(&mut socket, 1).await?, visible);

        viewer.logout().await?;
        expect_error(viewer.me().await, "unauthorized");
        expect_error(viewer.connect_page(page.id).await, "unauthorized");
        author.send(&push(note.edit("Meeting update")?)).await?;
        expect_socket_error(&mut socket, "unauthorized").await?;
        assert_eq!(client.with_token(&bob.token).me().await?, bob.user);
        Ok(())
    })
    .await
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn open_editor_loses_write_then_read_access() -> Result<()> {
    with_server(async |server| {
        let (alice, bob, space) = shared_space(&server.start().await?).await?;
        let user = bob.me().await?;
        let page = alice.create_page(space.id, "Release").await?;
        let (mut owner, initial) = open(&alice, page.id).await?;
        let (mut editor, snapshot) = open(&bob, page.id).await?;
        let mut left = Note::from_snapshot(&initial.update)?;
        let mut right = Note::from_snapshot(&snapshot.update)?;

        let first = push(right.edit("Draft")?);
        editor.send(&first).await?;
        assert_eq!(applied(&mut editor, 1).await?, first);
        let received = applied(&mut owner, 1).await?;
        assert_eq!(received, first);
        let ClientMessage::Push { update, .. } = received;
        left.apply(&update)?;
        let saved = alice.page(page.id).await?;
        assert_eq!(saved.page.revision, 1);
        assert_eq!(Note::from_snapshot(&saved.update)?.text(), "Draft");

        let viewer = alice
            .change_space_role(space.id, user.id, Role::Viewer)
            .await?;
        assert_eq!(viewer.user, user);
        assert_eq!(viewer.role, Role::Viewer);
        let members = alice.space_members(space.id).await?;
        assert!(members.contains(&viewer));
        expect_error(
            bob.change_space_role(space.id, user.id, Role::Member).await,
            "forbidden",
        );
        assert_eq!(alice.space_members(space.id).await?, members);

        // The same socket is now read-only, including edits based on the last valid revision.
        editor.send(&push(right.edit("Draft by Bob")?)).await?;
        expect_socket_error(&mut editor, "forbidden").await?;
        assert_eq!(alice.page(page.id).await?, saved);
        let visible = push(left.edit("Reviewed")?);
        owner.send(&visible).await?;
        assert_eq!(applied(&mut owner, 2).await?, visible);
        assert_eq!(applied(&mut editor, 2).await?, visible);
        assert_eq!(bob.page(page.id).await?.page.revision, 2);

        alice.remove_space_member(space.id, user.id).await?;
        let private = push(left.edit("Published")?);
        owner.send(&private).await?;
        assert_eq!(applied(&mut owner, 3).await?, private);
        expect_socket_error(&mut editor, "forbidden").await?;
        let next = timeout(Duration::from_secs(5), editor.recv())
            .await
            .context("subscription stayed open after access was revoked")?;
        assert!(
            next.is_err(),
            "unexpected message after revocation: {next:?}"
        );
        expect_error(bob.page(page.id).await, "not_found");
        expect_error(bob.connect_page(page.id).await, "forbidden");
        assert!(bob.spaces(space.workspace_id).await?.is_empty());
        Ok(())
    })
    .await
}
