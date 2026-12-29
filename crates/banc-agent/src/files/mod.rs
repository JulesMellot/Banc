//! Team file transport. A service can serve only its own announced hashes.
//! The catalog never supplies a local path, command or relay URL.

mod backups;
mod cache;
mod check;
mod depot;
mod erase;
mod in_place;
mod local;
mod release;
mod sources;
mod traffic;
mod uplink;
#[cfg(feature = "viewers")]
mod viewers;

use std::collections::HashSet;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{ensure, Context};
use banc_blobs::transfer::{self, Served, TransferError};
use banc_blobs::{Entry, Hash, Store};
use banc_proto::control::read_frame;
use banc_proto::diagnostics::item_tag;
use banc_proto::direct::callable;
use banc_proto::keys::PublicKey;
use banc_proto::local::{Purpose, Ways};
use banc_proto::machine::MachineRole;
use banc_proto::project;
use banc_proto::services::{Reply, Request, Source, MAX_ADDRS, MAX_SIZE, PAGE};
use iroh::endpoint::{Connection, Incoming, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, RelayUrl};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::control::{relayed, Link};
use crate::state::Enrolled;
use crate::volume::Keeper;

use uplink::{Counter, Uplink};

pub(crate) use local::local_request;
pub use local::{fetch, publish};
pub(crate) use local::{hold, receive, send, SourceBusy};

const HANDSHAKE: Duration = Duration::from_secs(15);
const RETRY: Duration = Duration::from_secs(300);
const PARALLEL: usize = 4;
/// Connections taken at once, those to the Resolve of this machine included:
/// they are handed over as soon as they are known.
const INCOMING: usize = SERVED + 32;
/// Connections served at once. A receiver may ask for its files here and
/// elsewhere at the same time: more than its own [`PARALLEL`].
const SERVED: usize = 8;
/// Files asked at once over one connection.
const STREAMS: usize = 16;

pub(crate) struct Files {
    store: Store,
    endpoint: Endpoint,
    relay: Option<RelayUrl>,
    link: Arc<Link>,
    depot: bool,
    transfers: Lanes,
    volume: Arc<Keeper>,
    /// Hashing a rush reads the whole file: one at a time.
    hashing: Lanes,
    /// What a depot fetches: its two lists may name the same file.
    fetching: crate::Mutex<HashSet<Hash>>,
    /// Held while the catalog and the store are brought to say the same of a
    /// file: a peer that asks in between must not have it withdrawn, and a
    /// file being deleted must not be announced again.
    catalog: Mutex<()>,
    uplink: Uplink,
    sending: check::Sending,
    server: EndpointAddr,
    /// Folder of the server's backups, on a depot.
    backups: PathBuf,
    /// Orders to erase a project, on a depot.
    erasures: PathBuf,
    /// Whether this machine renders for the others.
    pub(crate) renders: crate::renders::Permission,
    /// Machines that sent wrong data for a file: not asked again for it
    /// while this agent runs.
    liars: crate::Mutex<HashSet<(PublicKey, Hash)>>,
    /// To reach the server, and its cache.
    team: Enrolled,
    filler: cache::Filler,
    ledger: traffic::Ledger,
    #[cfg(feature = "viewers")]
    viewers: viewers::Viewers,
}

/// Places for the work on files. Those that someone waits for, the proxies
/// first, have places of their own: a rush may take hours.
struct Lanes {
    first: Semaphore,
    others: Semaphore,
}

impl Lanes {
    fn new(places: usize) -> Self {
        Self {
            first: Semaphore::new(places),
            others: Semaphore::new(places),
        }
    }

    fn of(&self, first: bool) -> &Semaphore {
        if first {
            &self.first
        } else {
            &self.others
        }
    }

    /// Whether nobody holds one of these `places`.
    fn are_free(&self, places: usize) -> bool {
        [&self.first, &self.others]
            .iter()
            .all(|lane| lane.available_permits() == places)
    }
}

/// A file that a depot fetches, until it is dropped.
struct Fetching<'a>(&'a Files, Hash);

impl Drop for Fetching<'_> {
    fn drop(&mut self) {
        crate::lock(&self.0.fetching).remove(&self.1);
    }
}

/// What a connection is for.
enum Visit {
    /// The files, with its place among [`SERVED`].
    Files(OwnedSemaphorePermit),
    /// Between two Resolves.
    Resolve,
    /// Someone watches an export.
    #[cfg(feature = "viewers")]
    Viewer,
}

/// Accepts a connection. One for the files is refused without a place.
async fn welcome(incoming: Incoming, slots: &Arc<Semaphore>) -> Option<(Connection, Visit)> {
    let mut accepting = incoming.accept().ok()?;
    let visit = match accepting.alpn().await.ok()?.as_slice() {
        banc_tunnel::peer::ALPN => Visit::Resolve,
        #[cfg(feature = "viewers")]
        banc_proto::viewer::ALPN => Visit::Viewer,
        _ => Visit::Files(slots.clone().try_acquire_owned().ok()?),
    };
    Some((accepting.await.ok()?, visit))
}

impl Files {
    pub fn open(
        root: &Path,
        volume: Arc<Keeper>,
        endpoint: &Endpoint,
        team: &Enrolled,
        link: Arc<Link>,
    ) -> anyhow::Result<Self> {
        banc_platform::fs::ensure_private_dir(root)?;
        let opener = {
            let volume = volume.path().to_owned();
            Arc::new(move |place: &str| banc_platform::volume::open_file(&volume, place))
        };
        Ok(Self {
            store: Store::open_in_place(root.join("store"), opener)?,
            endpoint: endpoint.clone(),
            relay: team
                .server_info
                .relay_url
                .as_deref()
                .map(str::parse)
                .transpose()?,
            link,
            depot: team.machine_role == MachineRole::Depot,
            transfers: Lanes::new(PARALLEL),
            volume,
            hashing: Lanes::new(1),
            fetching: crate::Mutex::default(),
            catalog: Mutex::new(()),
            renders: crate::renders::Permission::new(root),
            sending: check::Sending::default(),
            server: crate::control::server_addr(team),
            backups: root.join("backups"),
            erasures: root.join("erasures"),
            uplink: Uplink::new(team.machine_role != MachineRole::Depot),
            liars: crate::Mutex::default(),
            team: team.clone(),
            filler: cache::Filler::default(),
            ledger: traffic::Ledger::default(),
            #[cfg(feature = "viewers")]
            viewers: viewers::Viewers::default(),
        })
    }

    pub async fn run(self: Arc<Self>) {
        tokio::select! {
            () = self.accept() => {}
            () = self.replicate(false), if self.depot => {}
            () = self.replicate(true), if self.depot => {}
            () = self.keep_backups(), if self.depot => {}
            () = self.check_files(), if self.depot => {}
            () = self.erase(), if self.depot => {}
            () = self.report_traffic() => {}
        }
    }

    async fn accept(self: &Arc<Self>) {
        let mut uploads = JoinSet::new();
        let slots = Arc::new(Semaphore::new(SERVED));
        loop {
            tokio::select! {
                Some(_) = uploads.join_next(), if !uploads.is_empty() => {}
                incoming = self.endpoint.accept() => {
                    let Some(incoming) = incoming else { return };
                    if uploads.len() >= INCOMING {
                        incoming.refuse();
                        continue;
                    }
                    let (files, slots) = (self.clone(), slots.clone());
                    uploads.spawn(async move {
                        let Ok(Some((connection, visit))) = timeout(HANDSHAKE, welcome(incoming, &slots)).await else { return };
                        let _slot = match visit {
                            Visit::Files(slot) => slot,
                            Visit::Resolve => return files.link.calls.take(connection),
                            #[cfg(feature = "viewers")]
                            Visit::Viewer => {
                                if let Err(error) = files.show(&connection).await {
                                    tracing::debug!("showing an export: {error:#}");
                                }
                                return;
                            }
                        };
                        let mut permissions = files.link.permissions.subscribe();
                        tokio::select! {
                            result = files.serve(&connection) => {
                                if let Err(error) = result {
                                    tracing::warn!(name: "peer_failed", "serving a peer: {error:#}");
                                }
                            }
                            _ = permissions.changed() => connection.close(1u32.into(), b"access changed"),
                            () = stalled(&connection, false) => connection.close(1u32.into(), b"stalled"),
                        }
                    });
                }
            }
        }
    }

    /// One request per stream, until the peer has no other.
    async fn serve(self: &Arc<Self>, connection: &Connection) -> anyhow::Result<()> {
        ensure!(
            connection.alpn() == transfer::ALPN,
            "unexpected file protocol"
        );
        let mut requests = JoinSet::new();
        let counter = Arc::new(Counter::default());
        let mut open = true;
        while open || !requests.is_empty() {
            tokio::select! {
                Some(served) = requests.join_next(), if !requests.is_empty() => {
                    if let Err(error) = served? {
                        tracing::warn!(name: "peer_failed", "serving a peer: {error:#}");
                    }
                }
                stream = connection.accept_bi(), if open && requests.len() < STREAMS => {
                    match stream {
                        Ok((send, recv)) => {
                            let (files, connection, counter) =
                                (self.clone(), connection.clone(), counter.clone());
                            requests.spawn(async move {
                                files.serve_file(&connection, counter, send, recv).await
                            });
                        }
                        // The peer is done. What it asked still ends here: a
                        // file found missing has to be withdrawn.
                        Err(_) => open = false,
                    }
                }
                () = tokio::time::sleep(HANDSHAKE), if requests.is_empty() => open = false,
            }
        }
        Ok(())
    }

    async fn serve_file(
        &self,
        connection: &Connection,
        counter: Arc<Counter>,
        mut send: SendStream,
        mut recv: RecvStream,
    ) -> anyhow::Result<()> {
        let request = timeout(HANDSHAKE, read_frame::<_, transfer::Request>(&mut recv))
            .await??
            .context("no request")?;
        let hash = request.hash;
        let item = item_tag(hash.as_bytes());
        let peer = connection.remote_id();
        if !matches!(
            self.link.request(Request::Authorize { peer, hash }).await?,
            Reply::Ok
        ) {
            tracing::warn!(name: "peer_refused", item, "unauthorized file request");
            connection.close(1u32.into(), b"refused");
            return Ok(());
        }
        self.link.follow(Purpose::Files, connection);
        let size = request.size;
        let started = Instant::now();
        // Thousands of them for a card: no line in the log for each.
        let proof = request.is_proof();
        if !proof {
            tracing::debug!(name: "upload_started", item, size, "serving a file");
        }
        let light = request.is_light();
        let turn = request.turn;
        if !light && self.uplink.is_busy() {
            tracing::debug!(item, size, "not while Resolve renders");
            transfer::refuse_for_now(&mut send).await?;
            let _ = timeout(HANDSHAKE, send.stopped()).await;
            return Ok(());
        }
        let result = {
            let _upload = (!light).then(|| self.sending.start());
            let mut paced = self
                .uplink
                .paced(connection, counter, (light, turn), &mut send);
            transfer::serve_request(&self.store, request, &mut paced).await
        };
        match &result {
            Ok(Served::Sent { .. }) if proof => {}
            Ok(Served::Sent { .. }) => {
                tracing::info!(name: "upload_finished", item, size, elapsed_ms = started.elapsed().as_millis() as u64,
                    relayed = relayed(connection), "served a file");
            }
            Err(TransferError::LocalCorrupt(_)) if self.depot => {
                tracing::error!(name: "file_damaged", item, size, "a file is damaged on this disk");
                self.report_damage(hash).await?;
            }
            Err(TransferError::LocalCorrupt(_)) | Ok(Served::NotFound { .. }) => {
                self.withdraw_if_gone(hash).await?;
            }
            // Asked again, it is told to look elsewhere.
            Err(TransferError::Io(_)) if !light && self.uplink.is_busy() => {
                tracing::debug!(item, size, "cut: Resolve renders");
                let _ = send.reset(0u32.into());
                return Ok(());
            }
            // The rest of its range comes from another machine.
            Err(TransferError::Io(error))
                if error.kind() == std::io::ErrorKind::ConnectionReset
                    && connection.close_reason().is_none() =>
            {
                tracing::debug!(item, size, "the receiver needs no more of this");
                return Ok(());
            }
            _ => {}
        }
        result?;
        // Do not drop the last connection handle before the final packet.
        let _ = timeout(HANDSHAKE, send.stopped()).await;
        Ok(())
    }

    pub async fn project(&self, request: project::Request) -> anyhow::Result<project::Reply> {
        if let project::Request::Present { resolve, .. } = &request {
            self.link.project_open.send_if_modified(|open| {
                let changed = open != resolve;
                open.clone_from(resolve);
                changed
            });
        }
        match self.link.request(Request::Project { request }).await? {
            Reply::Project { reply } => Ok(reply),
            _ => anyhow::bail!("the server refused this machine"),
        }
    }

    /// See [`banc_proto::local::Request::Busy`].
    pub fn set_busy(&self, time: Duration) {
        self.uplink.set_busy(time);
    }

    /// See [`banc_proto::local::AgentStatus::to_depot`].
    pub fn to_depot(&self) -> u64 {
        self.uplink.to_depot()
    }

    /// See [`crate::control::Link::ways`].
    pub fn ways(&self) -> Ways {
        self.link.ways()
    }

    /// A request to the server that is not about files.
    pub async fn ask_server(&self, request: Request) -> anyhow::Result<Reply> {
        self.link.request(request).await
    }

    /// Tells the team that this machine lost a file, if it did. Without its
    /// record, the next synchronization checks a file of the volume again,
    /// and announces it if it is back.
    async fn withdraw_if_gone(&self, hash: Hash) -> anyhow::Result<()> {
        // One on a volume that is not there will be back with it. An empty
        // mount point is not the volume.
        if self.store.is_in_place(hash)? && !self.volume.is_there() {
            return Ok(());
        }
        let _catalog = self.catalog.lock().await;
        if self.store.forget(hash)? {
            tracing::warn!(name: "transfer_unavailable", item = item_tag(hash.as_bytes()), "local file no longer valid");
            self.link.request(Request::Withdraw { hash }).await?;
        }
        Ok(())
    }

    async fn announce(&self, hash: Hash, size: u64) -> anyhow::Result<()> {
        let request = Request::Announce { hash, size };
        ensure!(
            matches!(self.link.request(request).await?, Reply::Ok),
            "announcement refused"
        );
        tracing::info!(name: "file_published", item = item_tag(hash.as_bytes()), size, "file announced");
        Ok(())
    }

    /// Announces a file that the store holds, if it still does.
    async fn announce_held(&self, hash: Hash) -> anyhow::Result<Option<Entry>> {
        let _catalog = self.catalog.lock().await;
        let entry = self.store.entry(hash)?;
        if let Some(entry) = &entry {
            self.announce(entry.hash, entry.size).await?;
        }
        Ok(entry)
    }

    /// `first`: it goes before the files that nobody waits for, here and at
    /// the machines that send it.
    async fn obtain(&self, hash: Hash, first: bool) -> anyhow::Result<Entry> {
        let _slot = self.transfers.of(first).acquire().await?;
        if let Some(entry) = self.announce_held(hash).await? {
            return Ok(entry);
        }
        let damaged = self.store.known(hash)?.is_some_and(|known| known.damaged);
        let Reply::Sources {
            size,
            peers,
            cached,
        } = self.link.request(Request::Sources { hash }).await?
        else {
            anyhow::bail!("unknown file");
        };
        ensure!(size <= MAX_SIZE && peers.len() <= 32, "invalid source list");
        let mut permissions = self.link.permissions.subscribe();
        tokio::select! {
            entry = self.gather((hash, size), first, peers, cached) => entry?,
            _ = permissions.changed() => anyhow::bail!("access changed"),
        };
        let entry = self
            .announce_held(hash)
            .await?
            .context("the file received is gone")?;
        if damaged {
            tracing::info!(name: "file_repaired", item = item_tag(hash.as_bytes()), size, "a damaged file is good again");
        }
        Ok(entry)
    }

    async fn connect(&self, source: &Source, relay: bool) -> anyhow::Result<Connection> {
        let mut addr = EndpointAddr::new(source.key);
        for address in self.addresses(source) {
            addr = addr.with_ip_addr(address);
        }
        if let Some(url) = self.relay.as_ref().filter(|_| relay) {
            addr = addr.with_relay_url(url.clone());
        }
        let wait = if !relay && self.relay.is_some() {
            Duration::from_secs(2)
        } else {
            HANDSHAKE
        };
        let connection = timeout(wait, self.endpoint.connect(addr, transfer::ALPN)).await??;
        self.link.follow(Purpose::Files, &connection);
        Ok(connection)
    }

    /// Where a source may be called, whatever it or the server says.
    fn addresses(&self, source: &Source) -> Vec<SocketAddr> {
        if source.key == self.team.server_info.endpoint_id {
            // Known from the enrollment.
            return source.addresses.clone();
        }
        let mine: Vec<_> = self.endpoint.addr().ip_addrs().map(|a| a.ip()).collect();
        callable(&source.addresses, &mine)
    }

    /// Whether this source can be tried this way.
    fn reachable(&self, source: &Source, relay: bool) -> bool {
        source.key != self.endpoint.id()
            && source.addresses.len() <= MAX_ADDRS
            && if relay {
                self.relay.is_some()
            } else {
                !self.addresses(source).is_empty()
            }
    }

    /// Catch up at connection and on notices. Only unfinished work retries.
    ///
    /// `light`: only the proxies and the media files, beside the list of
    /// everything. An editor starts with the proxies of a card while its
    /// rushes still travel.
    async fn replicate(&self, light: bool) {
        let changed = if light {
            &self.link.catalog_light
        } else {
            &self.link.catalog
        };
        loop {
            changed.notified().await;
            loop {
                match self.catch_up(light).await {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(error) => tracing::warn!(name: "depot_failed", "depot sync: {error:#}"),
                }
                if self.link.server.borrow().is_none() {
                    break;
                }
                tokio::select! {
                    () = changed.notified() => {}
                    () = tokio::time::sleep(RETRY) => {}
                }
            }
        }
    }

    /// `None` if the other list already does it.
    fn fetching(&self, hash: Hash) -> Option<Fetching<'_>> {
        crate::lock(&self.fetching)
            .insert(hash)
            .then(|| Fetching(self, hash))
    }

    async fn catch_up(&self, light: bool) -> anyhow::Result<bool> {
        let mut complete = true;
        let mut after = 0;
        loop {
            let request = Request::Missing { after, light };
            let Reply::Missing { files, light: only } = self.link.request(request).await? else {
                anyhow::bail!("catalog unavailable");
            };
            if light && !only {
                // An older server: the other list has everything.
                return Ok(true);
            }
            let count = files.len();
            ensure!(count <= PAGE, "oversized catalog page");
            for (id, hash) in files {
                ensure!(id > after, "invalid catalog cursor");
                after = id;
                let Some(_fetching) = self.fetching(hash) else {
                    continue;
                };
                if let Err(error) = self.obtain(hash, light).await {
                    complete = false;
                    tracing::warn!(name: "depot_failed", item = item_tag(hash.as_bytes()), "replication pending: {error:#}");
                }
            }
            if count < PAGE {
                return Ok(complete);
            }
        }
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0))
}

/// A large transfer may run for hours. Limit inactivity instead of duration.
async fn stalled(connection: &Connection, receiving: bool) {
    let progress = || {
        let stats = connection.stats();
        if receiving {
            stats.frame_rx.stream
        } else {
            stats.frame_tx.stream
        }
    };
    let mut previous = progress();
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let current = progress();
        if current == previous {
            return;
        }
        previous = current;
    }
}
