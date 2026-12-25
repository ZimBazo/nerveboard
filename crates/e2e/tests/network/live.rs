use std::{path::Path, time::Duration};

use anyhow::{Result, ensure};
use nerveboard_client::Client;
use nerveboard_core::{CreateIssue, IssueStatus};
use nerveboard_live::{BlockAccess, BlockCommand, LiveNote, LiveState};
use nerveboard_outbox::{Outbox, Scope};
use nerveboard_sync::blocks::{Block, Kind};
use tokio::{
    runtime::Handle,
    time::{Instant, sleep},
};
use uuid::Uuid;

use super::{shared_space, with_server};

pub(super) async fn scope(client: &Client, page_id: Uuid) -> Result<Scope> {
    Ok(Scope {
        server: client.server_url().to_owned(),
        user_id: client.me().await?.id,
        page_id,
    })
}

pub(super) fn open(client: Client, scope: &Scope, path: &Path, access: BlockAccess) -> LiveNote {
    LiveNote::open_blocks_persistent(
        client,
        &Handle::current(),
        access,
        scope.clone(),
        path.to_owned(),
    )
}

pub(super) async fn wait_for<const N: usize>(
    notes: [&LiveNote; N],
    revisions: [i64; N],
) -> Result<[LiveState; N]> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let states = notes.map(LiveNote::state);
        if states.iter().zip(revisions).all(|(s, revision)| {
            s.ready
                && s.connected
                && s.pending == 0
                && s.held == 0
                && s.error.is_none()
                && s.blocks.is_some()
                && s.revision == revision
        }) {
            return Ok(states);
        }
        ensure!(
            Instant::now() < deadline,
            "timed out at revisions {revisions:?}: {states:?}"
        );
        sleep(Duration::from_millis(10)).await;
    }
}

pub(super) fn assert_blocks(state: &LiveState, expected: &[(&str, &str)]) {
    let blocks: Vec<_> = expected
        .iter()
        .map(|(id, text)| Block {
            id: (*id).into(),
            kind: Kind::Paragraph,
            number: None,
            text: (*text).into(),
            tasks: vec![],
            bold: vec![],
        })
        .collect();
    assert_eq!(state.blocks.as_ref().unwrap().blocks.as_ref(), blocks);
}

pub(super) fn command(note: &LiveNote, command: BlockCommand) -> Result<LiveState> {
    let state = note.state();
    note.command(state.blocks.as_ref().unwrap().displayed, command)
}

pub(super) fn insert(note: &LiveNote, block: &str, at: u64, text: &str) -> Result<LiveState> {
    let state = note.state();
    let displayed = state.blocks.as_ref().unwrap().displayed;
    let at = note
        .block_selection(displayed, (block.into(), at), (block.into(), at))?
        .head;
    note.command(
        displayed,
        BlockCommand::Insert {
            at,
            text: text.into(),
        },
    )
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn live_editors_converge_after_split_move_peer_input_undo_redo_and_switching_pages()
-> Result<()> {
    with_server(async |server| {
        let (alice, bob, space) = shared_space(&server.start().await?).await?;
        let page = alice.create_page(space.id, "Delivery").await?;
        let other = alice.create_page(space.id, "Meeting").await?;
        let data = tempfile::tempdir()?;
        let left_path = data.path().join("alice/outbox.sqlite3");
        let right_path = data.path().join("bob/outbox.sqlite3");
        let left_scope = scope(&alice, page.id).await?;
        let right_scope = scope(&bob, page.id).await?;
        let left = open(alice, &left_scope, &left_path, BlockAccess::ReadWrite);
        let right = open(
            bob.clone(),
            &right_scope,
            &right_path,
            BlockAccess::ReadWrite,
        );
        let initial = wait_for([&left, &right], [0; 2]).await?;
        for state in &initial {
            assert_blocks(state, &[("p", "")]);
            assert!(!state.blocks.as_ref().unwrap().can_undo);
        }
        insert(&left, "p", 0, "План доставки")?;
        let states = wait_for([&left, &right], [1; 2]).await?;
        assert!(!states[1].blocks.as_ref().unwrap().can_undo);

        let displayed = states[0].blocks.as_ref().unwrap().displayed;
        let at = left
            .block_selection(displayed, ("p".into(), 4), ("p".into(), 4))?
            .head;
        left.command(displayed, BlockCommand::Split { at })?;
        // No await: Bob still types in the unsplit source.
        insert(&right, "p", 13, "!")?;
        let states = wait_for([&left, &right], [3; 2]).await?;
        let tail = states[0].blocks.as_ref().unwrap().blocks[1].id.clone();
        for state in &states {
            assert_blocks(state, &[("p", "План"), (&tail, " доставки!")]);
        }

        command(
            &left,
            BlockCommand::MoveBefore {
                block: tail.clone(),
                before: Some("p".into()),
            },
        )?;
        insert(&right, &tail, 0, "🚲")?;
        let states = wait_for([&left, &right], [5; 2]).await?;
        for state in &states {
            assert_blocks(state, &[(&tail, "🚲 доставки!"), ("p", "План")]);
        }
        command(&left, BlockCommand::Undo)?;
        let states = wait_for([&left, &right], [6; 2]).await?;
        for state in &states {
            assert_blocks(state, &[("p", "План"), (&tail, "🚲 доставки!")]);
        }
        assert!(states[0].blocks.as_ref().unwrap().can_redo);
        command(&right, BlockCommand::Undo)?;
        let states = wait_for([&left, &right], [7; 2]).await?;
        for state in &states {
            assert_blocks(state, &[("p", "План"), (&tail, " доставки!")]);
        }
        assert!(states.iter().all(|s| s.blocks.as_ref().unwrap().can_redo));
        command(&left, BlockCommand::Redo)?;
        command(&right, BlockCommand::Redo)?;
        let states = wait_for([&left, &right], [9; 2]).await?;
        for state in &states {
            assert_blocks(state, &[(&tail, "🚲 доставки!"), ("p", "План")]);
        }
        assert!(
            states.iter().all(
                |s| s.blocks.as_ref().unwrap().can_undo && !s.blocks.as_ref().unwrap().can_redo
            )
        );
        // Undo both structural steps without undoing either author's text.
        command(&left, BlockCommand::Undo)?;
        let states = wait_for([&left, &right], [10; 2]).await?;
        for state in &states {
            assert_blocks(state, &[("p", "План"), (&tail, "🚲 доставки!")]);
        }
        command(&left, BlockCommand::Undo)?;
        let states = wait_for([&left, &right], [11; 2]).await?;
        for state in &states {
            assert_blocks(state, &[("p", "План🚲 доставки!")]);
        }
        assert!(states[0].blocks.as_ref().unwrap().can_redo);
        command(&left, BlockCommand::Redo)?;
        let states = wait_for([&left, &right], [12; 2]).await?;
        for state in &states {
            assert_blocks(state, &[("p", "План"), (&tail, "🚲 доставки!")]);
        }
        command(&left, BlockCommand::Redo)?;
        let states = wait_for([&left, &right], [13; 2]).await?;
        for state in &states {
            assert_blocks(state, &[(&tail, "🚲 доставки!"), ("p", "План")]);
        }

        drop(right);
        let meeting_scope = scope(&bob, other.id).await?;
        let meeting = open(
            bob.clone(),
            &meeting_scope,
            &right_path,
            BlockAccess::ReadWrite,
        );
        wait_for([&meeting], [0]).await?;
        insert(&meeting, "p", 0, "Встреча")?;
        insert(&left, "p", 4, "!")?;
        let states = wait_for([&left, &meeting], [14, 1]).await?;
        assert_blocks(&states[0], &[(&tail, "🚲 доставки!"), ("p", "План!")]);
        assert_blocks(&states[1], &[("p", "Встреча")]);
        drop(meeting);
        let reopened = open(bob, &right_scope, &right_path, BlockAccess::ReadWrite);
        let states = wait_for([&left, &reopened], [14; 2]).await?;
        assert_eq!(
            states[0].blocks.as_ref().unwrap().blocks,
            states[1].blocks.as_ref().unwrap().blocks
        );
        let fresh = states[1].blocks.as_ref().unwrap();
        assert!(!fresh.can_undo && !fresh.can_redo && fresh.selection.is_none());
        for (path, scope) in [
            (&left_path, &left_scope),
            (&right_path, &right_scope),
            (&right_path, &meeting_scope),
        ] {
            assert!(Outbox::open(path)?.restore_local(scope)?.changes.is_empty());
        }
        Ok(())
    })
    .await
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn rich_block_paste_and_group_move_keep_peer_input_after_reopen() -> Result<()> {
    use BlockCommand::{
        InsertTask, MoveBlocksBefore, PasteBefore, Redo, SetBold, SetKind, Split, Undo,
    };

    with_server(async |server| {
        let (alice, bob, space) = shared_space(&server.start().await?).await?;
        let page = alice.create_page(space.id, "Plan").await?;
        let issue = alice
            .create_issue(
                space.id,
                &CreateIssue {
                    title: "Delivery".into(),
                    status: IssueStatus::Todo,
                    start_date: None,
                    due_date: None,
                    assignee_id: None,
                },
            )
            .await?;
        let data = tempfile::tempdir()?;
        let left_path = data.path().join("alice/outbox.sqlite3");
        let right_path = data.path().join("bob/outbox.sqlite3");
        let left_scope = scope(&alice, page.id).await?;
        let right_scope = scope(&bob, page.id).await?;
        let access = BlockAccess::ReadWrite;
        let open_pair = || {
            [
                open(alice.clone(), &left_scope, &left_path, access),
                open(bob.clone(), &right_scope, &right_path, access),
            ]
        };
        let [left, right] = open_pair();
        wait_for([&left, &right], [0; 2]).await?;
        let typed = insert(&left, "p", 0, "План🚲")?.blocks.unwrap();
        let split = left.block_selection(typed.displayed, ("p".into(), 4), ("p".into(), 4))?;
        command(&left, Split { at: split.head })?;
        let kind = SetKind {
            block: "p".into(),
            kind: Kind::Heading,
        };
        let heading = command(&left, kind)?.blocks.unwrap();
        let selection =
            left.block_selection(heading.displayed, ("p".into(), 0), ("p".into(), 4))?;
        let bold = SetBold {
            selection,
            enabled: true,
        };
        let styled = command(&left, bold)?.blocks.unwrap();
        let end = (styled.blocks[1].id.clone(), 2);
        let at = left
            .block_selection(styled.displayed, end.clone(), end)?
            .head;
        command(&left, InsertTask { at, task: issue.id })?;
        let [seed, _] = wait_for([&left, &right], [5; 2]).await?;
        let source = seed.blocks.unwrap().blocks;
        assert_eq!(source[0].kind, Kind::Heading);
        assert_eq!(source[0].bold.as_slice(), std::slice::from_ref(&(0..4)));
        assert_eq!(source[1].tasks, [(2, issue.id)]);

        let pasted = command(
            &left,
            PasteBefore {
                blocks: source.to_vec(),
                before: None,
            },
        )?;
        assert_eq!(pasted.pending, 1);
        let mut expected = source.to_vec();
        let mut ids = Vec::new();
        for (original, copy) in source.iter().zip(&pasted.blocks.unwrap().blocks[2..]) {
            assert!(source.iter().all(|b| b.id != copy.id));
            ids.push(copy.id.clone());
            expected.push(Block {
                id: copy.id.clone(),
                ..original.clone()
            });
        }
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
        let check = async |revision, rows: &[Block]| -> Result<()> {
            for state in wait_for([&left, &right], [revision; 2]).await? {
                assert_eq!(state.blocks.unwrap().blocks.as_ref(), rows);
            }
            Ok(())
        };
        check(6, &expected).await?;
        // No await: the peer edits the copied task row at its old location.
        command(
            &left,
            MoveBlocksBefore {
                blocks: ids,
                before: Some("p".into()),
            },
        )?;
        insert(&right, &expected[3].id, 3, "!")?;
        expected[3].text.push('!');
        let mut moved = expected.clone();
        moved.rotate_left(2);
        check(8, &moved).await?;
        command(&left, Undo)?;
        check(9, &expected).await?;
        command(&left, Undo)?;
        check(10, &source).await?;
        command(&left, Redo)?;
        check(11, &expected).await?;
        command(&left, Redo)?;
        check(12, &moved).await?;

        drop((left, right));
        let [left, right] = open_pair();
        for state in wait_for([&left, &right], [12; 2]).await? {
            let fresh = state.blocks.unwrap();
            assert_eq!(fresh.blocks.as_ref(), moved);
            assert!(!fresh.can_undo && !fresh.can_redo && fresh.selection.is_none());
        }
        for (path, scope) in [(&left_path, &left_scope), (&right_path, &right_scope)] {
            assert!(Outbox::open(path)?.restore_local(scope)?.changes.is_empty());
        }
        assert_eq!(bob.issues(space.id).await?, [issue]);
        Ok(())
    })
    .await
}
