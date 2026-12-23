//! Team file transport. A service can serve only its own announced hashes.
//! The catalog never supplies a local path, command or relay URL.

mod depot;
mod in_place;
mod local;
mod release;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{ensure, Context};
use banc_blobs::transfer::{self, Served, TransferError};
use banc_blobs::{Entry, Hash, Store};
use banc_proto::control::read_frame;
use banc_proto::diagnostics::item_tag;
use banc_proto::machine::MachineRole;
use banc_proto::project;
use banc_proto::services::{Reply, Request, Source, MAX_ADDRS, MAX_SIZE, PAGE};
use iroh::endpoint::{RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, RelayUrl};
use tokio::sync::{Mutex, Semaphore};
use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::control::{relayed, Link};
use crate::state::Enrolled;
use crate::volume::Keeper;

pub(crate) use local::local_request;
pub use local::{fetch, publish};
pub(crate) use local::{hold, receive, send};

const HANDSHAKE: Duration = Duration::from_secs(15);
const RETRY: Duration = Duration::from_secs(300);
const PARALLEL: usize = 4;
/// Files asked at once over one connection.
const STREAMS: usize = 16;

pub(crate) struct Files {
    store: Store,
    endpoint: Endpoint,
    relay: Option<RelayUrl>,
    link: Arc<Link>,
    depot: bool,
    transfers: Semaphore,
    volume: Arc<Keeper>,
    /// Hashing a rush reads the whole file: one at a time.
    hashing: Semaphore,
    /// Held from the announcement of a file in place to its record: a peer
    /// that asks in between must not have it withdrawn.
    catalog: Mutex<()>,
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
            transfers: Semaphore::new(PARALLEL),
            volume,
            hashing: Semaphore::new(1),
            catalog: Mutex::new(()),
        })
    }

    pub async fn run(self: Arc<Self>) {
        tokio::select! {
            () = self.accept() => {}
            () = self.replicate(), if self.depot => {}
        }
    }

    async fn accept(self: &Arc<Self>) {
        let mut uploads = JoinSet::new();
        loop {
            tokio::select! {
                Some(_) = uploads.join_next(), if !uploads.is_empty() => {}
                incoming = self.endpoint.accept() => {
                    let Some(incoming) = incoming else { return };
                    if uploads.len() >= PARALLEL {
                        incoming.refuse();
                        continue;
                    }
                    let files = self.clone();
                    uploads.spawn(async move {
                        let Ok(Ok(connection)) = timeout(HANDSHAKE, incoming).await else { return };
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
    async fn serve(
        self: &Arc<Self>,
        connection: &iroh::endpoint::Connection,
    ) -> anyhow::Result<()> {
        ensure!(
            connection.alpn() == transfer::ALPN,
            "unexpected file protocol"
        );
        let mut requests = JoinSet::new();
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
                            let (files, connection) = (self.clone(), connection.clone());
                            requests.spawn(async move {
                                files.serve_file(&connection, send, recv).await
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
        connection: &iroh::endpoint::Connection,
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
        let size = request.size;
        let started = Instant::now();
        // Thousands of them for a card: no line in the log for each.
        let proof = request.is_proof();
        if !proof {
            tracing::debug!(name: "upload_started", item, size, "serving a file");
        }
        let result = transfer::serve_request(&self.store, request, &mut send).await;
        match &result {
            Ok(Served::Sent { .. }) if proof => {}
            Ok(Served::Sent { .. }) => {
                tracing::info!(name: "upload_finished", item, size, elapsed_ms = started.elapsed().as_millis() as u64,
                    relayed = relayed(connection), "served a file");
            }
            Err(TransferError::LocalCorrupt(_)) | Ok(Served::NotFound { .. }) => {
                self.withdraw_if_gone(hash).await?;
            }
            _ => {}
        }
        result?;
        // Do not drop the last connection handle before the final packet.
        let _ = timeout(HANDSHAKE, send.stopped()).await;
        Ok(())
    }

    pub async fn project(&self, request: project::Request) -> anyhow::Result<project::Reply> {
        match self.link.request(Request::Project { request }).await? {
            Reply::Project { reply } => Ok(reply),
            _ => anyhow::bail!("the server refused this machine"),
        }
    }

    /// See [`crate::control::latency_ms`].
    pub fn latency_ms(&self) -> Option<u32> {
        crate::control::latency_ms(self.link.server.borrow().as_ref()?)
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

    async fn obtain(&self, hash: Hash) -> anyhow::Result<Entry> {
        let _slot = self.transfers.acquire().await?;
        if let Some(entry) = self.store.entry(hash)? {
            self.announce(entry.hash, entry.size).await?;
            return Ok(entry);
        }
        let Reply::Sources { size, mut peers } =
            self.link.request(Request::Sources { hash }).await?
        else {
            anyhow::bail!("unknown file");
        };
        ensure!(size <= MAX_SIZE && peers.len() <= 32, "invalid source list");
        let item = item_tag(hash.as_bytes());
        // Direct candidates first. A failed transfer leaves verified ranges
        // in the store, so the next peer picks up where the first stopped.
        peers.sort_by_key(|peer| (peer.addresses.is_empty(), peer.role != MachineRole::Depot));
        for relay in [false, true] {
            for source in &peers {
                if !self.reachable(source, relay) {
                    continue;
                }
                let mut permissions = self.link.permissions.subscribe();
                let result = tokio::select! {
                    result = self.download(source, relay, hash, size) => result,
                    _ = permissions.changed() => anyhow::bail!("access changed"),
                };
                match result {
                    Ok(entry) => {
                        self.announce(entry.hash, entry.size).await?;
                        return Ok(entry);
                    }
                    Err(error) => {
                        let fault = match error.downcast_ref::<TransferError>() {
                            Some(TransferError::Corrupt) => "hash_mismatch",
                            Some(TransferError::NotFound) => "missing",
                            Some(TransferError::Store(_)) => "io",
                            _ => "network",
                        };
                        tracing::warn!(name: "download_failed", item, size, fault, "source failed: {error:#}");
                    }
                }
            }
        }
        anyhow::bail!("no available source")
    }

    async fn connect(
        &self,
        source: &Source,
        relay: bool,
    ) -> anyhow::Result<iroh::endpoint::Connection> {
        let mut addr = EndpointAddr::new(source.key);
        for address in &source.addresses {
            addr = addr.with_ip_addr(*address);
        }
        if let Some(url) = self.relay.as_ref().filter(|_| relay) {
            addr = addr.with_relay_url(url.clone());
        }
        let wait = if !relay && self.relay.is_some() {
            Duration::from_secs(2)
        } else {
            HANDSHAKE
        };
        Ok(timeout(wait, self.endpoint.connect(addr, transfer::ALPN)).await??)
    }

    /// Whether this source can be tried this way.
    fn reachable(&self, source: &Source, relay: bool) -> bool {
        source.key != self.endpoint.id()
            && source.addresses.len() <= MAX_ADDRS
            && if relay {
                self.relay.is_some()
            } else {
                !source.addresses.is_empty()
            }
    }

    async fn download(
        &self,
        source: &Source,
        relay: bool,
        hash: Hash,
        size: u64,
    ) -> anyhow::Result<Entry> {
        let item = item_tag(hash.as_bytes());
        let started = Instant::now();
        let connection = self.connect(source, relay).await?;
        let (mut send, mut recv) = timeout(HANDSHAKE, connection.open_bi()).await??;
        tracing::debug!(name: "download_started", item, size, relayed = relayed(&connection), "receiving a file");
        let entry = tokio::select! {
            entry = transfer::download(&self.store, hash, size, &mut send, &mut recv) => entry?,
            () = stalled(&connection, true) => anyhow::bail!("stalled download"),
        };
        tracing::info!(name: "download_finished", item, size, elapsed_ms = started.elapsed().as_millis() as u64,
            relayed = relayed(&connection), "verified a file");
        Ok(entry)
    }

    /// Catch up at connection and on notices. Only unfinished work retries.
    async fn replicate(&self) {
        loop {
            self.link.catalog.notified().await;
            loop {
                match self.catch_up().await {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(error) => tracing::warn!(name: "depot_failed", "depot sync: {error:#}"),
                }
                if self.link.server.borrow().is_none() {
                    break;
                }
                tokio::select! {
                    () = self.link.catalog.notified() => {}
                    () = tokio::time::sleep(RETRY) => {}
                }
            }
        }
    }

    async fn catch_up(&self) -> anyhow::Result<bool> {
        let mut complete = true;
        let mut after = 0;
        loop {
            let Reply::Missing { files } = self.link.request(Request::Missing { after }).await?
            else {
                anyhow::bail!("catalog unavailable");
            };
            let count = files.len();
            ensure!(count <= PAGE, "oversized catalog page");
            for (id, hash) in files {
                ensure!(id > after, "invalid catalog cursor");
                after = id;
                if let Err(error) = self.obtain(hash).await {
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

/// A large transfer may run for hours. Limit inactivity instead of duration.
async fn stalled(connection: &iroh::endpoint::Connection, receiving: bool) {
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
