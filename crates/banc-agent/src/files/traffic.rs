//! Tells the server how the files travel, for the admin: the bytes received
//! directly and through the relay, by content. In small batches, some time
//! after the transfers. Lost if the agent stops before: a figure, not an
//! account.

use std::time::Duration;

use banc_blobs::shares::Received;
use banc_blobs::Hash;
use banc_proto::cache::{Traffic, TRAFFIC_BATCH};
use banc_proto::services::{Reply, Request};
use tokio::sync::Notify;
use tokio::time::sleep;

use super::Files;
use crate::{lock, Mutex};

/// Contents waiting to be reported. Beyond, they are not counted.
const WAITING: usize = 4 * TRAFFIC_BATCH;
/// From a transfer to its report, for the next ones to join it.
const PAUSE: Duration = Duration::from_secs(if cfg!(debug_assertions) { 1 } else { 30 });
/// The server takes a few batches a second.
const BETWEEN: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct Ledger {
    waiting: Mutex<Vec<Traffic>>,
    news: Notify,
}

impl Ledger {
    /// What the cache gave is counted by the server.
    pub fn note(&self, hash: Hash, received: Received) {
        self.add(Traffic {
            hash,
            direct: received.direct,
            relayed: received.relayed,
        });
    }

    fn add(&self, new: Traffic) {
        if new.direct == 0 && new.relayed == 0 {
            return;
        }
        let mut waiting = lock(&self.waiting);
        if let Some(known) = waiting.iter_mut().find(|known| known.hash == new.hash) {
            known.direct = known.direct.saturating_add(new.direct);
            known.relayed = known.relayed.saturating_add(new.relayed);
        } else if waiting.len() < WAITING {
            waiting.push(new);
        }
        drop(waiting);
        self.news.notify_one();
    }

    fn batch(&self) -> Vec<Traffic> {
        let mut waiting = lock(&self.waiting);
        let count = waiting.len().min(TRAFFIC_BATCH);
        waiting.drain(..count).collect()
    }

    /// Back in line, without waking anyone.
    fn put_back(&self, entries: Vec<Traffic>) {
        let mut waiting = lock(&self.waiting);
        let room = WAITING.saturating_sub(waiting.len());
        waiting.extend(entries.into_iter().take(room));
    }
}

impl Files {
    /// Asleep until something was received.
    pub(super) async fn report_traffic(&self) {
        loop {
            self.ledger.news.notified().await;
            sleep(PAUSE).await;
            loop {
                let entries = self.ledger.batch();
                if entries.is_empty() {
                    break;
                }
                let request = Request::Traffic {
                    entries: entries.clone(),
                };
                match self.link.request(request).await {
                    Ok(Reply::Retry) => self.ledger.put_back(entries),
                    Ok(_) => {}
                    // With the next transfer, once the server is back.
                    Err(error) => {
                        tracing::debug!("the traffic was not reported: {error:#}");
                        self.ledger.put_back(entries);
                        break;
                    }
                }
                sleep(BETWEEN).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_content_takes_one_line_and_the_list_stays_short() {
        let ledger = Ledger::default();
        let direct = |bytes| Received {
            direct: bytes,
            ..Received::default()
        };
        ledger.note(Hash::of(b"a"), direct(3));
        ledger.note(Hash::of(b"a"), direct(4));
        ledger.note(Hash::of(b"nothing"), direct(0));
        ledger.note(
            Hash::of(b"cache"),
            Received {
                cache: 9,
                ..Received::default()
            },
        );
        assert_eq!(lock(&ledger.waiting).len(), 1);
        assert_eq!(lock(&ledger.waiting)[0].direct, 7);
        for i in 0..2 * WAITING {
            ledger.note(Hash::of(&i.to_le_bytes()), direct(1));
        }
        assert_eq!(lock(&ledger.waiting).len(), WAITING);
        assert_eq!(ledger.batch().len(), TRAFFIC_BATCH);
        assert_eq!(lock(&ledger.waiting).len(), WAITING - TRAFFIC_BATCH);
    }
}
