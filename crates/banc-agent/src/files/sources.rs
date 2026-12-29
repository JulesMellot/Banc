//! One file from every machine that can give a part of it.
//!
//! [`banc_blobs::shares`] decides who gives what. This module connects to
//! the machines, tells how each one is really reached, and drops those that
//! fail. All of it runs in the task of the caller, and ends with it.

use std::collections::{HashSet, VecDeque};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use banc_blobs::shares::{Reach, SourceId};
use banc_blobs::transfer::{Download, TransferError, Turn};
use banc_blobs::{Entry, Hash};
use banc_proto::diagnostics::item_tag;
use banc_proto::keys::PublicKey;
use banc_proto::machine::MachineRole;
use banc_proto::services::{Reply, Request, Source, MAX_ADDRS};
use futures_util::stream::{FuturesUnordered, StreamExt};
use iroh::endpoint::{Connection, LocalTransportAddr};
use iroh::TransportAddr;
use tokio::sync::Notify;
use tokio::time::{sleep, timeout};

use super::{stalled, Files, SourceBusy, HANDSHAKE};

/// A smaller file has one source at a time.
const SEVERAL: u64 = 16 * 1024 * 1024;
/// Direct machines asked at once for one file.
const SOURCES: usize = 4;
/// The same, with those that wait for their turn.
const CONNECTED: usize = 8;
/// Between two looks at the paths and the speeds, during a transfer only.
const TICK: Duration = Duration::from_millis(500);
/// Time left to iroh to find a direct path before the relay counts.
const DIRECT: Duration = Duration::from_secs(2);
/// While a file comes through the relay, or a big one from few machines, how
/// often to look for better.
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// Sources remembered for having sent wrong data.
const LIARS: usize = 1024;

/// How the data of this connection really travels. `None`: not known yet.
pub(super) fn reach(connection: &Connection) -> Option<Reach> {
    let paths = connection.paths();
    let path = paths.iter().find(|path| path.is_selected())?;
    Some(match path.remote_addr() {
        TransportAddr::Ip(remote) => {
            let local = match path.local_addr() {
                LocalTransportAddr::Ip(local) => *local,
                _ => None,
            };
            if near(remote.ip(), local) {
                Reach::Near
            } else {
                Reach::Direct
            }
        }
        _ => Reach::Relayed,
    })
}

/// The path of a new connection, once iroh had time to find a direct one.
async fn settled(connection: &Connection) -> Reach {
    let started = Instant::now();
    loop {
        match reach(connection) {
            Some(found) if found != Reach::Relayed => return found,
            _ if started.elapsed() >= DIRECT => return Reach::Relayed,
            _ => sleep(Duration::from_millis(50)).await,
        }
    }
}

/// Whether an address is on the local network: a private one, or an IPv6
/// one that shares the network (/64) of this machine's own address.
fn near(remote: IpAddr, local: Option<IpAddr>) -> bool {
    let local = local.map(|local| local.to_canonical());
    match remote.to_canonical() {
        IpAddr::V4(ip) => {
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || local == Some(IpAddr::V4(ip))
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || matches!(local, Some(IpAddr::V6(local))
                    if local.segments()[..4] == ip.segments()[..4])
        }
    }
}

/// Which machine to call first. Only a guess from the addresses it gave:
/// the real path decides once connected.
fn order(peers: &mut [Source], mine: &[IpAddr]) {
    let neighbour = |peer: &Source| {
        peer.addresses.iter().any(|address| {
            mine.iter().any(|mine| match (mine, address.ip()) {
                (IpAddr::V4(a), IpAddr::V4(b)) => a.octets()[..3] == b.octets()[..3],
                (IpAddr::V6(a), IpAddr::V6(b)) => a.segments()[..4] == b.segments()[..4],
                _ => false,
            })
        })
    };
    peers.sort_by_key(|peer| {
        (
            peer.addresses.is_empty(),
            !neighbour(peer),
            peer.role != MachineRole::Depot,
        )
    });
}

struct Job {
    download: Download,
    item: u32,
    /// Something changed in the shares.
    wake: Notify,
    relayed: AtomicBool,
}

impl Job {
    async fn wait(&self) {
        tokio::select! {
            () = self.wake.notified() => {}
            () = sleep(TICK) => {}
        }
    }

    fn set_reach(&self, id: SourceId, reach: Option<Reach>) {
        self.download.shares().set_reach(id, reach);
        self.wake.notify_waiters();
    }
}

/// The place of a source in the shares, given back however it ends.
struct Seat<'a> {
    job: &'a Job,
    id: SourceId,
}

impl Drop for Seat<'_> {
    fn drop(&mut self) {
        self.job.download.shares().leave(self.id, Instant::now());
        self.job.wake.notify_waiters();
    }
}

/// Counts what arrived, however the download ends.
struct Tally<'a> {
    files: &'a Files,
    hash: Hash,
    job: &'a Job,
}

impl Drop for Tally<'_> {
    fn drop(&mut self) {
        let received = self.job.download.shares().received();
        self.files.ledger.note(self.hash, received);
    }
}

impl Files {
    /// The cache of the server, as a source.
    fn cache(&self) -> Source {
        let info = &self.team.server_info;
        Source {
            key: info.endpoint_id,
            // It has none: only the order of the calls looks at it.
            role: MachineRole::Workstation,
            addresses: info.direct_addrs.iter().copied().take(MAX_ADDRS).collect(),
        }
    }

    fn is_cache(&self, source: &Source) -> bool {
        source.key == self.team.server_info.endpoint_id
    }

    /// What a source is worth on this connection. The cache is at the same
    /// place, whatever the way to it.
    fn reach(&self, source: &Source, connection: &Connection) -> Option<Reach> {
        if self.is_cache(source) {
            return Some(Reach::Cache);
        }
        reach(connection)
    }

    /// Downloads a file, or the rest of it, from these machines and, with
    /// `cached`, from the cache of the server.
    pub(super) async fn gather(
        &self,
        (hash, size): (Hash, u64),
        first: bool,
        peers: Vec<Source>,
        cached: bool,
    ) -> anyhow::Result<Entry> {
        let started = Instant::now();
        let turn = Turn {
            first,
            depot: self.depot,
        };
        let job = Job {
            download: Download::begin(&self.store, hash, size)?.with_turn(turn),
            item: item_tag(hash.as_bytes()),
            wake: Notify::new(),
            relayed: AtomicBool::new(false),
        };
        let tally = Tally {
            files: self,
            hash,
            job: &job,
        };
        let wanted = if size < SEVERAL { 1 } else { SOURCES };
        let mut waiting = VecDeque::new();
        // Not to call, now or ever, and those that failed once.
        let (mut called, mut failed) = (HashSet::new(), HashSet::new());
        self.queue(hash, peers, cached, &called, &mut waiting);
        let mut working = FuturesUnordered::new();
        let mut asking = FuturesUnordered::new();
        let mut gave = false;
        // A machine that has the file and sends nothing while it renders.
        let mut busy = false;
        let mut look = Instant::now() + LOOK_AGAIN;
        tracing::debug!(name: "download_started", item = job.item, size, "receiving a file");
        while !job.download.shares().is_done() {
            loop {
                let direct = job.download.shares().direct(Instant::now());
                if working.len() >= CONNECTED || direct >= wanted {
                    break;
                }
                // The server is not even called while a machine answers
                // directly.
                let Some(source) =
                    waiting.pop_front_if(|source| direct == 0 || !self.is_cache(source))
                else {
                    break;
                };
                called.insert(source.key);
                let id = job.download.shares().join(Instant::now());
                working.push(self.work(Seat { job: &job, id }, source));
            }
            let on_vps = job.download.shares().on_vps();
            let again = working.is_empty() && gave;
            // A big file from a machine on a shoot: the depot may have it all
            // by now, and its line is the better one.
            let alone = wanted > 1 && job.download.shares().direct(Instant::now()) < wanted;
            let late = (on_vps || alone) && waiting.is_empty() && Instant::now() >= look;
            if asking.is_empty() && (again || late) {
                // Machines may have come back, or got the file meanwhile.
                gave = false;
                look = Instant::now() + LOOK_AGAIN;
                asking.push(self.link.request(Request::Sources { hash }));
            }
            if working.is_empty() && asking.is_empty() {
                job.download.save().await?;
                if busy {
                    return Err(SourceBusy.into());
                }
                anyhow::bail!("no available source");
            }
            tokio::select! {
                Some((key, given, ended)) = working.next() => {
                    gave |= given > 0;
                    let Err(error) = ended else { continue };
                    if let Some(TransferError::Busy) = error.downcast_ref() {
                        // Neither a failure nor a reason to distrust it.
                        tracing::debug!(item = job.item, "a source renders");
                        busy = true;
                        called.remove(&key);
                        continue;
                    }
                    let fault = match error.downcast_ref::<TransferError>() {
                        Some(TransferError::Corrupt) => "hash_mismatch",
                        Some(TransferError::NotFound) => "missing",
                        Some(TransferError::Store(_)) => "io",
                        _ => "network",
                    };
                    if failed.insert(key) {
                        tracing::warn!(name: "download_failed", item = job.item, size, fault, "source failed: {error:#}");
                    } else {
                        tracing::debug!(item = job.item, "source failed again: {error:#}");
                    }
                    match error.downcast_ref::<TransferError>() {
                        // This disk, not that machine.
                        Some(TransferError::Store(_)) => return Err(error),
                        Some(TransferError::Corrupt) => {
                            let mut liars = crate::lock(&self.liars);
                            if liars.len() >= LIARS {
                                liars.clear();
                            }
                            liars.insert((key, hash));
                        }
                        Some(TransferError::NotFound) => {}
                        // It may come back.
                        _ => {
                            called.remove(&key);
                        }
                    }
                }
                Some(reply) = asking.next() => {
                    if let Ok(Reply::Sources { peers, cached, .. }) = reply {
                        self.queue(hash, peers, cached, &called, &mut waiting);
                    }
                }
                () = job.wait() => {}
            }
        }
        drop(working);
        drop(tally);
        let relayed = job.relayed.load(Ordering::Relaxed);
        let entry = job.download.finish().await?;
        tracing::info!(name: "download_finished", item = job.item, size, elapsed_ms = started.elapsed().as_millis() as u64,
            relayed, "verified a file");
        Ok(entry)
    }

    /// Adds the machines worth a call, the best guess first, and the cache
    /// last.
    fn queue(
        &self,
        hash: Hash,
        mut peers: Vec<Source>,
        cached: bool,
        called: &HashSet<PublicKey>,
        waiting: &mut VecDeque<Source>,
    ) {
        let cache;
        {
            let liars = crate::lock(&self.liars);
            let worth = |peer: &Source| {
                (self.reachable(peer, false) || self.reachable(peer, true))
                    && !called.contains(&peer.key)
                    && !liars.contains(&(peer.key, hash))
            };
            // A machine of the team never has the key of the server.
            peers.retain(|peer| !self.is_cache(peer) && worth(peer));
            cache = Some(self.cache()).filter(|cache| cached && worth(cache));
        }
        let mine: Vec<_> = self.endpoint.addr().ip_addrs().map(|a| a.ip()).collect();
        order(&mut peers, &mine);
        waiting.extend(peers.into_iter().chain(cache));
    }

    /// One source, until the file is complete or the source fails. Returns
    /// how much it gave.
    async fn work(&self, seat: Seat<'_>, source: Source) -> (PublicKey, u64, anyhow::Result<()>) {
        let (job, id) = (seat.job, seat.id);
        let mut given = 0;
        loop {
            let ended = self.work_once(job, id, &source).await;
            // A failure to connect may leave a range asked to nobody.
            job.download.shares().release(id, Instant::now());
            let now = job.download.shares().given(id);
            let lost = matches!(&ended, Err(error) if !matches!(
                error.downcast_ref(),
                Some(
                    TransferError::Busy
                        | TransferError::Corrupt
                        | TransferError::NotFound
                        | TransferError::Store(_)
                )
            ));
            // A connection lost after it was of use deserves another one.
            if lost && now > given {
                given = now;
                tracing::debug!(item = job.item, "calling a source again");
                continue;
            }
            return (source.key, now, ended);
        }
    }

    async fn work_once(&self, job: &Job, id: SourceId, source: &Source) -> anyhow::Result<()> {
        let mut connection = Some(self.call(job, id, source).await?);
        let mut called = Instant::now();
        loop {
            let claimed = {
                let mut shares = job.download.shares();
                if shares.is_done() {
                    return Ok(());
                }
                shares.claim(id, Instant::now())
            };
            let Some(ranges) = claimed else {
                if !job.download.shares().may_work(id, Instant::now()) {
                    // Not its turn: its places are for others.
                    connection = None;
                }
                job.wait().await;
                // It may have become direct since.
                let better = job.download.shares().is_waiting_for_vps(id);
                if better && called.elapsed() >= LOOK_AGAIN {
                    connection = Some(self.call(job, id, source).await?);
                    called = Instant::now();
                }
                continue;
            };
            let open = match connection.take().filter(|c| c.close_reason().is_none()) {
                Some(open) => open,
                None => self.call(job, id, source).await?,
            };
            let reach = self.reach(source, &open);
            if reach.is_some() {
                job.set_reach(id, reach);
            }
            let (mut send, mut recv) = timeout(HANDSHAKE, open.open_bi()).await??;
            let before = job.download.shares().given(id);
            let mut next = None;
            tokio::select! {
                received = job.download.receive(id, &ranges, &mut send, &mut recv) => received?,
                () = stalled(&open, true) => anyhow::bail!("stalled download"),
                better = self.told_to_stop(job, id, source, &open) => next = better,
            }
            if job.download.shares().given(id) > before
                && self.reach(source, &open) == Some(Reach::Relayed)
            {
                job.relayed.store(true, Ordering::Relaxed);
            }
            job.wake.notify_waiters();
            connection = next.or(Some(open));
        }
    }

    /// Returns when the source has to stop: its range went to another one, or
    /// a better source is there. The better one may be the same machine, now
    /// reached directly: then over the connection returned.
    async fn told_to_stop(
        &self,
        job: &Job,
        id: SourceId,
        source: &Source,
        connection: &Connection,
    ) -> Option<Connection> {
        let mut looked = Instant::now();
        loop {
            sleep(TICK).await;
            let reach = self.reach(source, connection);
            if reach == Some(Reach::Relayed) {
                job.relayed.store(true, Ordering::Relaxed);
            }
            {
                let mut shares = job.download.shares();
                if reach.is_some() {
                    shares.set_reach(id, reach);
                }
                if !shares.may_go_on(id, Instant::now()) {
                    return None;
                }
            }
            // iroh looks for a direct path by itself, but rarely.
            if reach == Some(Reach::Relayed) && looked.elapsed() >= LOOK_AGAIN {
                looked = Instant::now();
                if let Some(direct) = self.call_directly(source).await {
                    tracing::debug!(item = job.item, "back to a direct path");
                    return Some(direct);
                }
            }
        }
    }

    pub(super) async fn call_directly(&self, source: &Source) -> Option<Connection> {
        if !self.reachable(source, false) {
            return None;
        }
        let connection = self.connect(source, false).await.ok()?;
        (settled(&connection).await != Reach::Relayed).then_some(connection)
    }

    /// Connects by every way at once, and looks at the one iroh settles on.
    async fn call(&self, job: &Job, id: SourceId, source: &Source) -> anyhow::Result<Connection> {
        let connection = self.connect(source, self.relay.is_some()).await?;
        let found = match self.is_cache(source) {
            true => Reach::Cache,
            false => settled(&connection).await,
        };
        job.set_reach(id, Some(found));
        Ok(connection)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_network_is_known_from_the_addresses() {
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        for (remote, local, expected) in [
            ("192.168.1.20", "192.168.1.4", true),
            ("10.2.0.9", "10.2.7.4", true),
            ("::ffff:192.168.1.20", "192.168.1.4", true),
            ("127.0.0.1", "127.0.0.1", true),
            ("169.254.3.4", "169.254.9.9", true),
            ("81.2.69.142", "192.168.1.4", false),
            ("100.64.0.7", "192.168.1.4", false),
            ("fe80::1", "fe80::2", true),
            ("fd00:1::1", "fd00:2::2", true),
            ("2a01:cb00:1:2::5", "2a01:cb00:1:2::9", true),
            ("2a01:cb00:1:3::5", "2a01:cb00:1:2::9", false),
        ] {
            assert_eq!(near(ip(remote), Some(ip(local))), expected, "{remote}");
        }
        assert!(near(ip("192.168.1.20"), None));
        assert!(!near(ip("2a01:cb00:1:2::5"), None));
    }

    #[test]
    fn neighbours_are_called_first_then_the_depot() {
        let peer = |address: &str, role| Source {
            key: banc_proto::keys::SecretKey::generate().public(),
            role,
            addresses: match address {
                "" => vec![],
                address => vec![address.parse().unwrap()],
            },
        };
        let mut peers = vec![
            peer("", MachineRole::Depot),
            peer("81.2.69.142:1", MachineRole::Workstation),
            peer("81.2.69.143:1", MachineRole::Depot),
            peer("192.168.1.20:1", MachineRole::Workstation),
        ];
        let expected = [3, 2, 1, 0].map(|i: usize| peers[i].key);
        order(&mut peers, &["192.168.1.4".parse().unwrap()]);
        assert_eq!(peers.iter().map(|p| p.key).collect::<Vec<_>>(), expected);
    }
}
