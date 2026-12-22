//! A small durable outbox per machine identity. Replay is safe: the server
//! acknowledges a batch only after committing its unique event IDs.

use std::collections::VecDeque;
use std::path::Path;
use std::time::Duration;

use banc_platform::logging::capture::Receiver;
use banc_proto::diagnostics::{Event, BATCH};
use banc_proto::services::{Reply, Request};
use tokio::time::Instant;

use crate::control::Link;

const LIMIT: usize = 512;

#[derive(Default)]
struct Queue(VecDeque<Event>);

impl Queue {
    fn load(path: &Path) -> Self {
        let saved = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<VecDeque<Event>>(&bytes).ok());
        Self(
            saved
                .filter(|events| events.len() <= LIMIT)
                .unwrap_or_default(),
        )
    }

    fn push(&mut self, mut event: Event) {
        if self.0.len() == LIMIT {
            if let Some(old) = self.0.pop_front() {
                event.dropped = event.dropped.saturating_add(old.dropped).saturating_add(1);
            }
        }
        self.0.push_back(event);
    }

    async fn save(&self, path: &Path) {
        let path = path.to_owned();
        let data = serde_json::to_vec(&self.0);
        let saved =
            tokio::task::spawn_blocking(move || banc_platform::fs::write_private(&path, &data?))
                .await;
        if !matches!(saved, Ok(Ok(()))) {
            // Keep the in-memory queue, and never feed a storage failure back into it.
            tracing::warn!(target: "diagnostic_store", "cannot persist the diagnostic queue");
        }
    }
}

pub async fn run(
    link: &Link,
    rx: &mut Receiver,
    path: &Path,
    mut stop: tokio::sync::oneshot::Receiver<()>,
) {
    let mut connections = link.server.subscribe();
    let mut queue = Queue::load(path);
    let mut batch = Vec::new();
    let mut retry = Instant::now();
    loop {
        let server = connections.borrow_and_update().clone();
        tokio::select! {
            _ = &mut stop => break,
            _ = connections.changed() => { retry = Instant::now(); }
            count = rx.recv_many(&mut batch, BATCH) => {
                if count == 0 { return; }
                for record in batch.drain(..) { queue.push(record.event); }
                queue.save(path).await;
            }
            _ = tokio::time::sleep_until(retry), if server.is_some() && !queue.0.is_empty() => {
                let events: Vec<_> = queue.0.iter().take(BATCH).copied().collect();
                let count = events.len();
                let reply = tokio::select! {
                    _ = &mut stop => break,
                    reply = link.request(Request::Diagnostics { events }) => reply,
                };
                match reply {
                    Ok(Reply::Ok) => {
                        queue.0.drain(..count);
                        queue.save(path).await;
                        retry = Instant::now() + Duration::from_millis(300);
                    }
                    _ => retry = Instant::now() + Duration::from_secs(5),
                }
            }
        }
    }
    // Never wait for the VPS during shutdown. If an acknowledgement was
    // in flight, it is safe to send the same events on the next launch.
    rx.close();
    while let Some(record) = rx.recv().await {
        queue.push(record.event);
    }
    queue.save(path).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn restart_keeps_bounded_pending_events_with_loss_count() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pending.json");
        let mut queue = Queue::load(&path);
        let mut event: Event = serde_json::from_str(
            r#"{"component":"agent","level":"debug","code":"connected",
            "build":[1,2,3],"line":21,"at_ms":0,"run":1,"seq":0,"dropped":0}"#,
        )
        .unwrap();
        for seq in 0..=LIMIT {
            event.seq = seq as u32;
            queue.push(event);
        }
        queue.save(&path).await;
        let pending = Queue::load(&path).0;
        assert_eq!(pending.len(), LIMIT);
        assert_eq!(pending[0].seq, 1);
        assert_eq!(pending.back().unwrap().dropped, 1);
    }
}
