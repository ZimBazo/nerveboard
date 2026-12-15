use std::time::Duration;

use anyhow::{Result, ensure};
use nerveboard_live::LiveNote;
use tokio::{
    runtime::Handle,
    time::{Instant, sleep},
};

use super::{shared_space, with_server};

pub(super) async fn wait_for<const N: usize>(
    notes: [&LiveNote; N],
    expected: [(&str, i64); N],
) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let states = notes.map(LiveNote::state);
        ensure!(
            states.iter().all(|s| s.error.is_none()),
            "live sync failed: {states:?}"
        );
        if states.iter().zip(expected).all(|(s, (text, revision))| {
            s.ready && s.connected && s.pending == 0 && s.text == text && s.revision == revision
        }) {
            return Ok(());
        }
        ensure!(
            Instant::now() < deadline,
            "timed out waiting for {expected:?}, got {states:?}"
        );
        sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL via TEST_DATABASE_URL"]
async fn live_editors_converge_after_typing_undo_and_switching_pages() -> Result<()> {
    with_server(async |server| {
        let (alice, bob, space) = shared_space(&server.start().await?).await?;
        let page = alice.create_page(space.id, "Delivery").await?;
        let other = alice.create_page(space.id, "Meeting").await?;
        let runtime = Handle::current();
        let left = LiveNote::open(alice, page.id, &runtime);
        let right = LiveNote::open(bob.clone(), page.id, &runtime);
        wait_for([&left, &right], [("", 0); 2]).await?;
        left.edit("План".into())?;
        wait_for([&left, &right], [("План", 1); 2]).await?;

        // Type on both replicas without waiting for each keystroke to round-trip.
        left.edit("🚲 План".into())?;
        right.edit("План д".into())?;
        right.edit("План доставки".into())?;
        wait_for([&left, &right], [("🚲 План доставки", 4); 2]).await?;
        left.undo()?;
        wait_for([&left, &right], [("План доставки", 5); 2]).await?;

        drop(right);
        let meeting = LiveNote::open(bob.clone(), other.id, &runtime);
        wait_for([&left, &meeting], [("План доставки", 5), ("", 0)]).await?;
        meeting.edit("Встреча".into())?;
        left.edit("План доставки!".into())?;
        wait_for([&left, &meeting], [("План доставки!", 6), ("Встреча", 1)]).await?;

        drop(meeting);
        let reopened = LiveNote::open(bob, page.id, &runtime);
        wait_for([&left, &reopened], [("План доставки!", 6); 2]).await
    })
    .await
}
