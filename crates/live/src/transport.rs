use std::{collections::VecDeque, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use nerveboard_client::Client;
use nerveboard_core::{ApiError, ClientMessage, ServerMessage, Snapshot};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep, sleep_until, timeout, timeout_at},
};
use uuid::Uuid;

const RETRY_MIN: Duration = Duration::from_millis(250);
const RETRY_MAX: Duration = Duration::from_secs(8);
const TIMEOUT: Duration = Duration::from_secs(15);
// Allow fast typing over high-latency links while limiting work on a stale socket.
const WINDOW: usize = 16;

pub(super) enum Event {
    Snapshot(Snapshot),
    Remote { revision: i64, update: Vec<u8> },
    Confirmed(i64),
    Offline(String),
    Stopped(String),
}

pub(super) async fn run(
    client: Client,
    page_id: Uuid,
    mut changes: mpsc::UnboundedReceiver<ClientMessage>,
    events: mpsc::Sender<Event>,
) {
    let mut unconfirmed = VecDeque::new();
    let mut delay = RETRY_MIN;
    loop {
        let start = Instant::now();
        let result = session(&client, page_id, &mut changes, &events, &mut unconfirmed).await;
        let Err(error) = result else { return };
        if permanent(&error) {
            let _ = events.send(Event::Stopped(error.to_string())).await;
            return;
        }
        if events
            .send(Event::Offline(error.to_string()))
            .await
            .is_err()
        {
            return;
        }
        if start.elapsed() >= RETRY_MAX {
            delay = RETRY_MIN;
        }
        sleep(delay).await;
        delay = (delay * 2).min(RETRY_MAX);
    }
}

fn permanent(error: &anyhow::Error) -> bool {
    if let Some(api) = error.downcast_ref::<ApiError>() {
        return !matches!(
            api.code.as_str(),
            "unavailable" | "internal_error" | "rate_limited"
        );
    }
    // A proxy can reject the HTTP upgrade without an API error body.
    matches!(
        error.root_cause().to_string().split_whitespace().nth(1),
        Some("401" | "403" | "404")
    )
}

async fn session(
    client: &Client,
    page_id: Uuid,
    changes: &mut mpsc::UnboundedReceiver<ClientMessage>,
    events: &mpsc::Sender<Event>,
    unconfirmed: &mut VecDeque<ClientMessage>,
) -> Result<()> {
    let mut socket = timeout(TIMEOUT, client.connect_page(page_id))
        .await
        .context("Connection timed out")??;
    match timeout(TIMEOUT, socket.recv())
        .await
        .context("Snapshot timed out")??
    {
        ServerMessage::Snapshot { snapshot } => {
            ensure!(
                snapshot.page.id == page_id,
                "Received snapshot of a different page"
            );
            events.send(Event::Snapshot(snapshot)).await?;
        }
        ServerMessage::Error { error } => return Err(error.into()),
        ServerMessage::Applied { .. } => bail!("Expected an initial snapshot"),
    }

    // A snapshot may already include some of these edits. Only their own
    // change IDs can confirm them. Replay the exact same deltas in order.
    let mut deadline = Instant::now() + TIMEOUT;
    for push in unconfirmed.iter() {
        timeout_at(deadline, socket.send(push))
            .await
            .context("Send timed out")??;
    }
    loop {
        tokio::select! {
            next = changes.recv(), if unconfirmed.len() < WINDOW => {
                let Some(push) = next else { return Ok(()) };
                if unconfirmed.is_empty() {
                    deadline = Instant::now() + TIMEOUT;
                }
                // Save before sending, including on a partial socket write.
                unconfirmed.push_back(push);
                let push = unconfirmed.back().unwrap();
                timeout_at(deadline, socket.send(push)).await.context("Send timed out")??;
            }
            message = socket.recv() => match message? {
                ServerMessage::Applied { change_id, revision, update } => {
                    let index = unconfirmed.iter().position(|ClientMessage::Push { change_id: id, .. }| *id == change_id);
                    let event = if let Some(index) = index {
                        unconfirmed.remove(index);
                        if index == 0 {
                            deadline = Instant::now() + TIMEOUT;
                        }
                        Event::Confirmed(revision)
                    } else {
                        Event::Remote { revision, update }
                    };
                    events.send(event).await?;
                }
                ServerMessage::Error { error } => return Err(error.into()),
                ServerMessage::Snapshot { snapshot } => {
                    ensure!(snapshot.page.id == page_id, "Received snapshot of a different page");
                    events.send(Event::Snapshot(snapshot)).await?;
                }
            },
            _ = sleep_until(deadline), if !unconfirmed.is_empty() => bail!("Change acknowledgement timed out"),
        }
    }
}
