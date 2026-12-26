//! How each open link travels, since when, and how fast it answers now.
//!
//! iroh reports each change of path: nothing is looked at in between.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use banc_proto::direct::{why, Outside, Way};
use futures_util::StreamExt;
use iroh::endpoint::{Connection, WeakConnectionHandle};
use iroh::EndpointId;
use tokio::sync::watch;

/// Whether the path in use is relayed, and its round trip. It is the one that
/// iroh chose, or the only one left: iroh chooses for a machine and not for a
/// connection, so one that lost its direct path has none chosen as long as
/// another connection keeps its own.
fn in_use(connection: &Connection) -> Option<(bool, Duration)> {
    let paths = connection.paths();
    let chosen = paths.iter().find(|path| path.is_selected());
    let path = chosen.or_else(|| paths.iter().next().filter(|_| paths.len() == 1))?;
    Some((path.is_relay(), path.rtt()))
}

/// `None`: not known now.
fn relayed(connection: &Connection) -> Option<bool> {
    in_use(connection).map(|(relayed, _)| relayed)
}

fn latency_ms(connection: &Connection) -> Option<u32> {
    let (_, rtt) = in_use(connection)?;
    u32::try_from(rtt.as_millis()).ok()
}

struct Link<K> {
    kind: K,
    wanted: bool,
    connection: WeakConnectionHandle,
    remote: EndpointId,
    relayed: bool,
    since: Instant,
}

/// One of the open links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tracked<K> {
    pub kind: K,
    pub remote: EndpointId,
    pub way: Way,
}

/// What [`crate::Discovery`] needs to know, without the links themselves.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Count {
    /// Links through the relay now.
    pub relayed: usize,
    /// Links that are only open while they are of use.
    pub wanted: usize,
    /// Links that opened on the relay or fell to it, since the start.
    pub falls: u64,
}

/// The open links of a machine. `K` says what each one is for.
pub struct Links<K> {
    open: Mutex<HashMap<u64, Link<K>>>,
    next: AtomicU64,
    count: watch::Sender<Count>,
}

impl<K> Default for Links<K> {
    fn default() -> Self {
        Self {
            open: Mutex::default(),
            next: AtomicU64::new(0),
            count: watch::Sender::default(),
        }
    }
}

impl<K: Copy + PartialEq + Send + 'static> Links<K> {
    fn open(&self) -> MutexGuard<'_, HashMap<u64, Link<K>>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn count(&self) -> watch::Receiver<Count> {
        self.count.subscribe()
    }

    /// The machines reached through the relay alone, and since when.
    pub(crate) fn relayed(&self) -> HashMap<EndpointId, Duration> {
        let open = self.open();
        let mut relayed = HashMap::new();
        for link in open.values().filter(|link| link.relayed) {
            let since = link.since.elapsed();
            let known = relayed.entry(link.remote).or_insert(since);
            *known = since.max(*known);
        }
        for link in open.values().filter(|link| !link.relayed) {
            relayed.remove(&link.remote);
        }
        relayed
    }

    /// Follows a connection until it closes, without keeping it open. A
    /// `wanted` one is only open while it is of use, unlike the one that a
    /// machine keeps with its server. Following one twice changes nothing.
    pub fn follow(self: &Arc<Self>, kind: K, wanted: bool, connection: &Connection) {
        let known = self.open().values().any(|link| {
            let same = |open: Connection| open.stable_id() == connection.stable_id();
            link.kind == kind && link.connection.upgrade().is_some_and(same)
        });
        if known {
            return;
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        // Before the first look, so that no change is missed.
        let mut events = connection.path_events();
        // A new connection starts on the relay, or on a direct path when
        // there is one already.
        let first = relayed(connection).unwrap_or(true);
        self.open().insert(
            id,
            Link {
                kind,
                wanted,
                connection: connection.weak_handle(),
                remote: connection.remote_id(),
                relayed: first,
                since: Instant::now(),
            },
        );
        self.recount(first);
        let links = Arc::downgrade(self);
        tokio::spawn(async move {
            while events.next().await.is_some() {
                let Some(links) = links.upgrade() else {
                    return;
                };
                links.look(id);
            }
            if let Some(links) = links.upgrade() {
                links.open().remove(&id);
                links.recount(false);
            }
        });
    }

    fn look(&self, id: u64) {
        let fell = {
            let mut open = self.open();
            let Some(link) = open.get_mut(&id) else {
                return;
            };
            let Some(connection) = link.connection.upgrade() else {
                return;
            };
            let Some(now) = relayed(&connection).filter(|now| *now != link.relayed) else {
                return;
            };
            link.relayed = now;
            let elapsed_ms = link.since.elapsed().as_millis() as u64;
            link.since = Instant::now();
            tracing::info!(name: "link_moved", relayed = now, elapsed_ms, "a link changed its way");
            now
        };
        self.recount(fell);
    }

    fn recount(&self, fell: bool) {
        let (relayed, wanted) = {
            let open = self.open();
            let count =
                |which: fn(&Link<K>) -> bool| open.values().filter(|link| which(link)).count();
            (count(|link| link.relayed), count(|link| link.wanted))
        };
        self.count.send_if_modified(|count| {
            let before = *count;
            (count.relayed, count.wanted) = (relayed, wanted);
            count.falls += u64::from(fell);
            *count != before
        });
    }

    /// The links open now. `here` and `searching` are of this machine, and
    /// `there` tells what is known of the other one.
    pub fn list(
        &self,
        here: Outside,
        searching: bool,
        there: impl Fn(&EndpointId) -> Outside,
    ) -> Vec<Tracked<K>> {
        self.open()
            .values()
            .filter_map(|link| {
                let connection = link.connection.upgrade()?;
                if connection.close_reason().is_some() {
                    return None;
                }
                Some(Tracked {
                    kind: link.kind,
                    remote: link.remote,
                    way: Way {
                        relayed: link.relayed,
                        since_secs: link.since.elapsed().as_secs(),
                        latency_ms: latency_ms(&connection),
                        why: link
                            .relayed
                            .then(|| why(here, there(&link.remote), searching)),
                    },
                })
            })
            .collect()
    }
}
