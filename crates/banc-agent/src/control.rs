//! The connection to the server, kept open while the agent runs.
//!
//! Hello with the inventory, then a heartbeat every interval asked by the
//! server, or a report when the inventory changed. Reconnects after a cut,
//! waiting longer each time, up to 5 minutes. Stops for good when the
//! server says the machine is revoked.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use banc_link::{Discovery, Links};
use banc_proto::collaborators::Team;
use banc_proto::control::{self, close, AgentMessage, FrameError, ServerMessage};
use banc_proto::direct::{self, Outside};
use banc_proto::keys::PublicKey;
use banc_proto::local::{self, Connection as ConnectionState, PeerWay, Ways};
use banc_proto::machine::Inventory;
use banc_proto::services::{Reply, Request};
use iroh::endpoint::{Connection, ConnectionError, Endpoint, RecvStream};
use iroh::{EndpointAddr, RelayUrl, Watcher};
use tokio::sync::{watch, Notify};

use crate::state::Enrolled;
use crate::{lock, Shared};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(300);
/// A connection that lasted this long resets the waiting time.
const STABLE: Duration = Duration::from_secs(60);

/// Several addresses change together, and an address is given back for an
/// instant when a direct path is tried again.
const MOVE_SETTLE: Duration = Duration::from_secs(1);

/// How a session with the server ended.
#[derive(Debug, PartialEq, Eq)]
enum End {
    Closed,
    Revoked,
}

/// The optional services of this enrollment only. Old tasks never inherit
/// a subsequent team's connection or access to its store.
#[derive(Default)]
pub struct Link {
    pub server: watch::Sender<Option<Connection>>,
    pub catalog: Notify,
    /// The same, for the light files of a depot.
    pub catalog_light: Notify,
    pub permissions: watch::Sender<()>,
    /// Whether the server opens tunnels to its database. Kept during a cut:
    /// Resolve may go on with its connections.
    pub tunnel: watch::Sender<bool>,
    /// Connected to a server that knows the requests about its backups and
    /// the checks of the files.
    pub backups: watch::Sender<bool>,
    /// A backup of the server may wait for this depot.
    pub backup_ready: Notify,
    /// Connected to a server that knows the orders to erase a project.
    pub erasures: watch::Sender<bool>,
    /// Such an order may wait for this depot.
    pub erase_ready: Notify,
    /// The server gives this machine its own address in the shared library.
    pub own_address: watch::Sender<bool>,
    /// The list of the team's workstations may have changed.
    pub collaborators: watch::Sender<()>,
    /// Resolve runs and may use the shared library.
    pub library_open: watch::Sender<bool>,
    /// The project of the shared library open here, by Resolve's identifier.
    pub project_open: watch::Sender<Option<String>>,
    /// How this machine is reached from outside.
    pub discovery: Discovery,
    /// The open connections, for how each one travels.
    pub links: Arc<Links<Purpose>>,
    /// Resolve has the shared library open: a direct path matters.
    pub library_used: watch::Sender<bool>,
    /// The names of the other workstations, to show.
    names: crate::Mutex<HashMap<PublicKey, String>>,
    /// What the server says of its own way out.
    server_outside: watch::Sender<Outside>,
    pub calls: crate::collaborators::Calls,
}

/// What an open connection is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Server,
    Peer(local::Purpose),
}

impl Link {
    pub fn new(discovery: Discovery) -> Self {
        Self {
            discovery,
            ..Self::default()
        }
    }

    /// A depot may have files to fetch.
    pub fn catalog_changed(&self) {
        self.catalog.notify_one();
        self.catalog_light.notify_one();
    }

    /// The way to the server, and those to other machines, as they are now.
    pub fn ways(&self) -> Ways {
        let there = *self.server_outside.borrow();
        let (mut server, mut peers) = (None, Vec::<PeerWay>::new());
        let server_key = self
            .server
            .borrow()
            .as_ref()
            .map(|server| server.remote_id());
        let all = self.links.list(
            self.discovery.outside(),
            self.discovery.is_searching(),
            |remote| {
                if Some(*remote) == server_key {
                    there
                } else {
                    Outside::Unknown
                }
            },
        );
        for link in all {
            let purpose = match link.kind {
                Purpose::Server => {
                    server = Some(link.way);
                    continue;
                }
                Purpose::Peer(purpose) => purpose,
            };
            // Several connections between two machines share their paths.
            let known = peers
                .iter()
                .any(|peer| peer.key == link.remote && peer.purpose == purpose);
            if !known {
                peers.push(PeerWay {
                    key: link.remote,
                    name: lock(&self.names).get(&link.remote).cloned(),
                    purpose,
                    way: link.way,
                });
            }
        }
        let tries = self.discovery.tries().map(|(made, next)| local::Tries {
            made,
            next_secs: next.as_secs(),
        });
        Ways {
            server,
            peers,
            tries,
            server_outside: there,
        }
    }

    /// Keeps the names that the server gave with the list of the team.
    pub fn learn_names(&self, team: &Team) {
        let named = team.machines.iter().filter(|one| !one.name.is_empty());
        *lock(&self.names) = named.map(|one| (one.key, one.name.clone())).collect();
    }

    /// Follows a connection with another machine of the team.
    pub fn follow(&self, purpose: local::Purpose, connection: &Connection) {
        self.links.follow(Purpose::Peer(purpose), true, connection);
    }

    pub async fn request(&self, request: Request) -> anyhow::Result<Reply> {
        let connection = self
            .server
            .borrow()
            .clone()
            .ok_or_else(|| anyhow::anyhow!("team services offline"))?;
        let exchange = async {
            let (mut send, mut recv) = connection.open_bi().await?;
            control::write_frame(&mut send, &request).await?;
            send.finish()?;
            control::read_frame(&mut recv)
                .await?
                .ok_or_else(|| anyhow::anyhow!("no service reply"))
        };
        tokio::time::timeout(CONNECT_TIMEOUT, exchange).await?
    }
}

/// Keeps the connection up. Returns only when the machine is revoked.
pub async fn maintain(endpoint: &Endpoint, enrolled: &Enrolled, shared: &Arc<Shared>, link: &Link) {
    let addr = server_addr(enrolled);
    let mut wait = FIRST_RETRY;
    loop {
        shared.set_connection(ConnectionState::Connecting);
        let started = tokio::time::Instant::now();
        let result = session(endpoint, addr.clone(), shared, link).await;
        link.server.send_replace(None);
        link.backups.send_replace(false);
        link.erasures.send_replace(false);
        link.permissions.send_replace(());
        match result {
            Ok(End::Revoked) => {
                tracing::warn!(name: "machine_revoked", "the server no longer knows this machine: revoked");
                shared.set_connection(ConnectionState::Revoked);
                return;
            }
            Ok(End::Closed) => {
                tracing::info!(name: "connection_closed", "connection to the server closed")
            }
            Err(error) => {
                tracing::info!(name: "connection_failed", number = wait.as_secs(), "connection to the server failed: {error:#}")
            }
        }
        shared.set_connection(ConnectionState::Connecting);
        if started.elapsed() >= STABLE {
            wait = FIRST_RETRY;
        }
        tokio::time::sleep(wait).await;
        wait = next_wait(wait);
    }
}

pub fn relayed(connection: &Connection) -> bool {
    connection
        .paths()
        .iter()
        .any(|path| path.is_selected() && path.is_relay())
}

fn next_wait(wait: Duration) -> Duration {
    (wait * 2).min(LAST_RETRY)
}

/// The server's iroh address: its key, its relay, its direct addresses.
pub fn server_addr(enrolled: &Enrolled) -> EndpointAddr {
    let info = &enrolled.server_info;
    let mut addr = EndpointAddr::new(info.endpoint_id);
    if let Some(url) = info
        .relay_url
        .as_deref()
        .and_then(|url| RelayUrl::from_str(url).ok())
    {
        addr = addr.with_relay_url(url);
    }
    for socket in &info.direct_addrs {
        addr = addr.with_ip_addr(*socket);
    }
    addr
}

async fn session(
    endpoint: &Endpoint,
    addr: EndpointAddr,
    shared: &Arc<Shared>,
    link: &Link,
) -> anyhow::Result<End> {
    let connection = tokio::time::timeout(CONNECT_TIMEOUT, endpoint.connect(addr, control::ALPN))
        .await
        .map_err(|_| anyhow::anyhow!("timed out"))??;
    link.links.follow(Purpose::Server, false, &connection);
    let mut inventory = shared.described();
    record_resolve(&inventory);
    let hello = AgentMessage::Hello {
        agent_version: banc_proto::VERSION.to_owned(),
        inventory: inventory.clone(),
        numbered_folders: true,
    };
    let opened = async {
        let (mut send, recv) = connection.open_bi().await?;
        control::write_frame(&mut send, &hello).await?;
        anyhow::Ok((send, recv))
    }
    .await;
    let (mut send, mut recv) = match opened {
        Ok(streams) => streams,
        Err(error) => return closed_or(&connection, error),
    };
    let welcome = tokio::select! {
        welcome = tokio::time::timeout(CONNECT_TIMEOUT, control::read_frame::<_, ServerMessage>(&mut recv)) => welcome,
        reason = connection.closed() => return Ok(end_of(&reason)),
    };
    let (heartbeat, delivers_packages, services, tunnel, backups, erasures, collaborators) =
        match welcome {
            Ok(Ok(Some(ServerMessage::Welcome {
                heartbeat_secs,
                machine_id,
                packages,
                services,
                tunnel,
                backups,
                erasures,
                collaborators,
                discovery,
                person,
            }))) => {
                shared.person_is(person.as_deref());
                tracing::info!(name: "connected", machine = machine_id, relayed = relayed(&connection), "connected to the server");
                match direct::hosts(&discovery) {
                    Ok(hosts) => link.discovery.set_hosts(hosts),
                    Err(error) => {
                        tracing::warn!(name: "discovery_refused", "services of address discovery ignored: {error}");
                    }
                }
                (
                    Duration::from_secs(heartbeat_secs.clamp(10, 3600)),
                    packages,
                    services,
                    tunnel,
                    backups,
                    erasures,
                    collaborators,
                )
            }
            Ok(Ok(Some(_))) => anyhow::bail!("welcome expected"),
            Ok(Ok(None)) => return Ok(end_of(&connection.closed().await)),
            Ok(Err(error)) => return closed_or(&connection, error.into()),
            Err(_) => anyhow::bail!("no welcome from the server"),
        };
    // Before the tunnel: its connections depend on it.
    link.own_address.send_replace(collaborators);
    link.tunnel
        .send_if_modified(|offered| std::mem::replace(offered, tunnel) != tunnel);
    let mut registered = None;
    if services {
        link.server.send_replace(Some(connection.clone()));
        let place = Place::now(endpoint, link);
        if place.tell(link).await {
            registered = Some(place);
            link.catalog_changed();
            if backups {
                link.backups.send_replace(true);
                link.backup_ready.notify_one();
            }
            if erasures {
                link.erasures.send_replace(true);
                link.erase_ready.notify_one();
            }
            link.collaborators.send_replace(());
            shared.changes.any();
            shared.render_notices.any();
            shared.news_notices.any();
        } else {
            tracing::warn!(name: "transfer_unavailable", "could not register file service");
        }
    }
    shared.set_connection(ConnectionState::Connected);

    let mut ticker = tokio::time::interval(heartbeat);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The first tick is immediate: the hello already counts.
    ticker.tick().await;
    // Connected: the manifest may have changed while the agent was away.
    shared.package_wake.notify_one();
    let mut reports = shared.report.subscribe();
    reports.mark_changed();
    let notices = listen(&mut recv, shared, link);
    tokio::pin!(notices);
    let calls = follow_calls(link, registered.is_some());
    let moves = follow_moves(endpoint, link, registered);
    tokio::pin!(moves, calls);
    loop {
        tokio::select! {
            () = &mut moves => {}
            () = &mut calls => {}
            _ = ticker.tick() => {
                let current = shared.described().settled(&inventory);
                if current.resolve != inventory.resolve { record_resolve(&current); }
                let message = next_message(&inventory, &current);
                inventory = current;
                shared.detect_again();
                control::write_frame(&mut send, &message).await?;
            }
            changed = reports.changed(), if delivers_packages => {
                changed?;
                let report = reports.borrow_and_update().clone();
                // Another Resolve changes the report: the server needs to
                // know which one before it opens the library.
                let current = shared.described().settled(&inventory);
                if current.resolve != inventory.resolve {
                    record_resolve(&current);
                    let message = next_message(&inventory, &current);
                    inventory = current;
                    control::write_frame(&mut send, &message).await?;
                }
                if let Some(report) = report {
                    control::write_frame(&mut send, &AgentMessage::Packages { report }).await?;
                }
            }
            () = &mut notices => return Ok(end_of(&connection.closed().await)),
            reason = connection.closed() => return Ok(end_of(&reason)),
        }
    }
}

/// Where the others may call this machine.
#[derive(Clone, PartialEq, Eq)]
struct Place {
    addresses: Vec<SocketAddr>,
    outside: Outside,
}

impl Place {
    fn now(endpoint: &Endpoint, link: &Link) -> Self {
        Self {
            addresses: direct::announced(endpoint.addr().ip_addrs().copied()),
            outside: link.discovery.outside(),
        }
    }

    async fn tell(&self, link: &Link) -> bool {
        let request = Request::Ready {
            addresses: self.addresses.clone(),
            outside: self.outside,
        };
        matches!(link.request(request).await, Ok(Reply::Ok))
    }
}

/// Tells the server each time this machine tries for a direct link, which
/// takes both. Never ends.
async fn follow_calls(link: &Link, registered: bool) {
    let mut calls = link.discovery.calls();
    while registered && calls.changed().await.is_ok() {
        // An older server refuses, and there is nothing else to do.
        let _ = link.request(Request::Calling).await;
    }
    std::future::pending().await
}

/// Tells the server each time this machine is reached elsewhere. Never ends.
/// `said` is `None` for a server that does not want to know.
async fn follow_moves(endpoint: &Endpoint, link: &Link, said: Option<Place>) {
    let Some(mut said) = said else {
        return std::future::pending().await;
    };
    let mut addresses = endpoint.watch_addr();
    let mut outside = link.discovery.subscribe();
    // Something may have changed since.
    outside.mark_changed();
    loop {
        tokio::select! {
            Ok(_) = addresses.updated() => {}
            Ok(()) = outside.changed() => {}
            else => return std::future::pending().await,
        }
        tokio::time::sleep(MOVE_SETTLE).await;
        let now = Place::now(endpoint, link);
        if now != said && now.tell(link).await {
            said = now;
        }
    }
}

/// Follows what the server announces, until its side of the stream ends. A
/// message this version does not know is skipped.
async fn listen(recv: &mut RecvStream, shared: &Shared, link: &Link) {
    loop {
        match control::read_frame::<_, ServerMessage>(recv).await {
            Ok(Some(ServerMessage::ManifestPublished { version })) => {
                tracing::info!(name: "manifest_available", version, "a new manifest is available");
                shared.package_wake.notify_one();
            }
            Ok(Some(ServerMessage::SwitchoverChanged)) => shared.package_wake.notify_one(),
            Ok(Some(ServerMessage::CatalogChanged)) => link.catalog_changed(),
            Ok(Some(ServerMessage::BackupReady)) => link.backup_ready.notify_one(),
            Ok(Some(ServerMessage::ErasureReady)) => link.erase_ready.notify_one(),
            Ok(Some(ServerMessage::PermissionsChanged)) => {
                link.permissions.send_replace(());
            }
            Ok(Some(ServerMessage::ProjectChanged { project })) => shared.changes.project(project),
            Ok(Some(ServerMessage::LibraryAvailable)) => {
                link.tunnel.send_replace(true);
            }
            Ok(Some(ServerMessage::RendersWaiting)) => shared.render_notices.any(),
            Ok(Some(ServerMessage::CollaboratorsChanged)) => {
                link.collaborators.send_replace(());
            }
            Ok(Some(ServerMessage::Outside { outside })) => {
                link.server_outside.send_replace(outside);
            }
            Ok(Some(ServerMessage::CallsWanted)) => link.discovery.call(),
            Ok(Some(ServerMessage::Person { role })) => shared.person_is(Some(&role)),
            Ok(Some(ServerMessage::NewsWaiting)) => shared.news_notices.any(),
            Ok(Some(_)) | Err(FrameError::Json(_)) => {}
            Ok(None) | Err(_) => return,
        }
    }
}

fn record_resolve(inventory: &Inventory) {
    if inventory.resolve.is_some() {
        tracing::debug!(name: "resolve_detected", "Resolve detected");
    } else {
        tracing::debug!(name: "resolve_missing", "Resolve not detected");
    }
}

/// A report when something changed, a heartbeat otherwise.
fn next_message(previous: &Inventory, current: &Inventory) -> AgentMessage {
    if previous == current {
        AgentMessage::Heartbeat
    } else {
        AgentMessage::Report {
            inventory: current.clone(),
        }
    }
}

/// A step failed because the server closed the connection, which a revoked
/// machine learns while its hello is still on the way: the server's reason
/// decides, not the failed step.
fn closed_or(connection: &Connection, error: anyhow::Error) -> anyhow::Result<End> {
    match connection.close_reason() {
        Some(reason) => Ok(end_of(&reason)),
        None => Err(error),
    }
}

fn end_of(reason: &ConnectionError) -> End {
    match reason {
        ConnectionError::ApplicationClosed(closed) => {
            let code = closed.error_code.into_inner();
            if code == u64::from(close::REVOKED) || code == u64::from(close::UNKNOWN_MACHINE) {
                End::Revoked
            } else {
                End::Closed
            }
        }
        _ => End::Closed,
    }
}

#[cfg(test)]
mod tests {
    use banc_proto::machine::{ResolveEdition, ResolveInstall};

    use super::*;

    #[test]
    fn waiting_time_doubles_up_to_five_minutes() {
        let mut wait = FIRST_RETRY;
        let mut waits = Vec::new();
        for _ in 0..12 {
            waits.push(wait.as_secs());
            wait = next_wait(wait);
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 64, 128, 256, 300, 300, 300]);
    }

    #[test]
    fn report_only_when_the_inventory_changes() {
        let before = Inventory::default();
        assert_eq!(next_message(&before, &before), AgentMessage::Heartbeat);
        let after = Inventory {
            resolve: Some(ResolveInstall {
                edition: Some(ResolveEdition::Studio),
                version: "21.1".to_owned(),
            }),
            ..Inventory::default()
        };
        assert_eq!(
            next_message(&before, &after),
            AgentMessage::Report {
                inventory: after.clone()
            }
        );
    }
}
