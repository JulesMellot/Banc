//! Server side of the control channel (`banc_proto::control`).
//!
//! Only enrolled, non-revoked machines are served: the iroh handshake proves
//! the machine key, the database says whether it belongs to the team.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use banc_link::{Discovery, Links};
use banc_proto::control::{self, close, AgentMessage, ServerMessage, HEARTBEAT_INTERVAL};
use banc_proto::direct::{Outside, Way};
use banc_proto::keys::PublicKey;
use banc_proto::machine::PersonRole;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::library::{self, Library};
use crate::news::{self, Calls};
use crate::notices::{self, ProjectChanges};
use crate::state::AppState;
use crate::store;

/// Time allowed for the agent to open its stream and say hello.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);

/// A machine that misses three heartbeats in a row is disconnected.
const SILENCE_LIMIT: Duration = Duration::from_secs(HEARTBEAT_INTERVAL.as_secs() * 3);

/// The open control connections, by machine key.
#[derive(Default)]
pub struct Registry {
    connections: Mutex<HashMap<PublicKey, Session>>,
    /// How each of these connections travels.
    pub(crate) links: Arc<Links<()>>,
    /// How the server is reached from outside.
    pub(crate) discovery: Arc<Discovery>,
    pub(crate) catalog: watch::Sender<()>,
    permissions: watch::Sender<()>,
    pub(crate) projects: watch::Sender<ProjectChanges>,
    /// Told when renders wait for a machine.
    pub(crate) renders: watch::Sender<()>,
    /// Told when a backup of the server waits for the depots.
    pub(crate) backups: watch::Sender<()>,
    /// Told when an admin signed the deletion of an archived project.
    pub(crate) erasures: watch::Sender<()>,
    /// Told when the change of the version of Resolve went further.
    pub(crate) switchover: watch::Sender<()>,
    /// Told when an admin changed the role of a person.
    persons: watch::Sender<()>,
    /// The machines that have news.
    pub(crate) news: watch::Sender<Calls>,
}

#[derive(Debug)]
struct Session {
    connection: Connection,
    addresses: Option<Vec<SocketAddr>>,
    /// What the machine says of its own way out.
    outside: Outside,
}

impl Registry {
    /// The server keeps its address for itself until machines call, unlike
    /// the discovery of a workstation, which is the default one.
    pub fn new() -> Self {
        Self {
            discovery: Arc::new(Discovery::default().called()),
            ..Self::default()
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<PublicKey, Session>> {
        self.connections
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Records a connection. An older connection of the same machine is
    /// closed: an agent only keeps one.
    fn register(&self, key: PublicKey, connection: Connection) {
        self.links.follow((), false, &connection);
        if let Some(old) = self.lock().insert(
            key,
            Session {
                connection,
                addresses: None,
                outside: Outside::Unknown,
            },
        ) {
            old.connection
                .close(close::PROTOCOL.into(), b"replaced by a new connection");
        }
    }

    /// Forgets a connection, unless it has already been replaced.
    fn unregister(&self, key: &PublicKey, stable_id: usize) {
        let mut connections = self.lock();
        if connections
            .get(key)
            .is_some_and(|s| s.connection.stable_id() == stable_id)
        {
            connections.remove(key);
        }
    }

    pub fn is_connected(&self, key: &PublicKey) -> bool {
        self.lock().contains_key(key)
    }

    pub(crate) fn ready(
        &self,
        key: &PublicKey,
        session: usize,
        addresses: Vec<SocketAddr>,
        outside: Outside,
    ) -> bool {
        let mut connections = self.lock();
        let Some(current) = connections.get_mut(key) else {
            return false;
        };
        if current.connection.stable_id() != session {
            return false;
        }
        (current.addresses, current.outside) = (Some(addresses), outside);
        true
    }

    pub(crate) fn addresses(&self, key: &PublicKey) -> Option<Vec<SocketAddr>> {
        self.lock().get(key)?.addresses.clone()
    }

    /// The way to each connected machine now. `why` is seen from the server.
    pub fn ways(&self) -> HashMap<PublicKey, Way> {
        let outside: HashMap<_, _> = {
            let open = self.lock();
            open.iter().map(|(key, one)| (*key, one.outside)).collect()
        };
        let there = |key: &PublicKey| outside.get(key).copied().unwrap_or_default();
        let (here, searching) = (self.discovery.outside(), self.discovery.is_searching());
        let mut ways = HashMap::<PublicKey, Way>::new();
        for link in self.links.list(here, searching, there) {
            // The latest one, while a machine replaces its connection.
            let newer = ways
                .get(&link.remote)
                .is_none_or(|known| link.way.since_secs < known.since_secs);
            if newer {
                ways.insert(link.remote, link.way);
            }
        }
        ways
    }

    /// An admin changed something about a project: every workstation looks.
    pub(crate) fn project_changed(&self, project: i64) {
        // No machine has this number.
        self.projects
            .send_modify(|changes| changes.record(project, 0));
    }

    /// An admin changed the role of a person: each machine looks at its own.
    pub fn tell_persons(&self) {
        self.persons.send_replace(());
    }

    /// Told each time the access of a machine may have changed.
    pub(crate) fn permissions(&self) -> watch::Receiver<()> {
        self.permissions.subscribe()
    }

    /// Cuts the connection of a revoked machine.
    pub fn disconnect(&self, key: &PublicKey) {
        if let Some(connection) = self.lock().remove(key) {
            connection
                .connection
                .close(close::REVOKED.into(), b"machine revoked");
        }
        self.permissions.send_replace(());
    }

    pub fn close_all(&self) {
        for (_, connection) in self.lock().drain() {
            connection
                .connection
                .close(close::SHUTDOWN.into(), b"server shutting down");
        }
    }
}

#[derive(Clone)]
pub struct ControlProtocol {
    state: Arc<AppState>,
}

impl ControlProtocol {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }
}

impl std::fmt::Debug for ControlProtocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ControlProtocol")
    }
}

impl ProtocolHandler for ControlProtocol {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        serve(&self.state, connection).await;
        Ok(())
    }
}

/// Why a control connection ended.
#[derive(Debug)]
enum End {
    /// The agent closed it, or the network dropped.
    Closed,
    /// Closed by the server with this code and reason.
    Refused(u32, &'static str),
}

async fn serve(state: &AppState, connection: Connection) {
    let key = connection.remote_id();
    let machine = match store::active_machine(&state.db(), &key) {
        Ok(Some(machine)) => machine,
        Ok(None) => {
            tracing::info!(name: "unknown_machine", key = %key.fmt_short(), "control connection refused: unknown machine");
            connection.close(close::UNKNOWN_MACHINE.into(), b"unknown machine");
            return;
        }
        Err(error) => {
            tracing::error!(name: "database_failed", "control connection: database error: {error:#}");
            connection.close(close::SHUTDOWN.into(), b"server error");
            return;
        }
    };

    // Before the welcome: what changes from now on is announced.
    let projects = state.connections.projects.subscribe();
    let seen = projects.borrow().latest();
    let news = state.connections.news.subscribe();
    let called = news.borrow().count();
    let notices = Notices::subscribe(state);
    match handshake(state, &connection, &machine).await {
        Ok((send, mut recv)) => {
            {
                let db = state.db();
                // Revocation may have raced the hello.
                if !matches!(store::active_machine(&db, &key), Ok(Some(_))) {
                    connection.close(close::REVOKED.into(), b"machine revoked");
                    return;
                }
                state.connections.register(key, connection.clone());
            }
            tracing::info!(name: "connected", machine = machine.id, name = %machine.name, "machine connected");
            let end = tokio::select! {
                end = follow(state, &mut recv, machine.id) => end,
                () = announce(send, notices, state, &machine, (projects, seen), (news, called)) => End::Closed,
                () = crate::catalog::serve(state, &connection) => End::Closed,
            };
            state.connections.unregister(&key, connection.stable_id());
            if let End::Refused(code, reason) = end {
                connection.close(code.into(), reason.as_bytes());
            }
            tracing::info!(name: "disconnected", machine = machine.id, ?end, "machine disconnected");
        }
        Err(End::Refused(code, reason)) => {
            tracing::info!(name: "handshake_failed", machine = machine.id, reason, "control handshake failed");
            connection.close(code.into(), reason.as_bytes());
        }
        Err(End::Closed) => {}
    }
}

/// The agent's stream and hello, then the server's welcome.
async fn handshake(
    state: &AppState,
    connection: &Connection,
    machine: &store::MachineRow,
) -> Result<(SendStream, RecvStream), End> {
    let machine_id = machine.id;
    let timed_out = End::Refused(close::PROTOCOL, "handshake timed out");
    let (mut send, mut recv) = tokio::time::timeout(HANDSHAKE_TIMEOUT, connection.accept_bi())
        .await
        .map_err(|_| End::Refused(close::PROTOCOL, "handshake timed out"))?
        .map_err(|_| End::Closed)?;
    let hello = tokio::time::timeout(HANDSHAKE_TIMEOUT, control::read_frame(&mut recv))
        .await
        .map_err(|_| timed_out)?;
    let (agent_version, inventory, numbered_folders) = match hello {
        Ok(Some(AgentMessage::Hello {
            agent_version,
            inventory,
            numbered_folders,
        })) => (agent_version, inventory, numbered_folders),
        Ok(None) => return Err(End::Closed),
        Ok(Some(_)) | Err(_) => return Err(End::Refused(close::PROTOCOL, "hello expected")),
    };
    let recorded = store::record_hello(
        &mut state.db(),
        machine_id,
        (&agent_version, numbered_folders),
        &inventory,
        state.now(),
    );
    if let Err(error) = recorded {
        tracing::error!(name: "hello_failed", machine = machine_id, "recording the hello: {error:#}");
        return Err(End::Refused(close::SHUTDOWN, "server error"));
    }
    let welcome = ServerMessage::Welcome {
        machine_id,
        heartbeat_secs: HEARTBEAT_INTERVAL.as_secs(),
        packages: true,
        services: true,
        tunnel: !machine.is_camera() && state.library.as_ref().is_some_and(Library::is_offered),
        backups: true,
        erasures: true,
        collaborators: true,
        discovery: state.discovery_hosts.clone(),
        person: Some(machine.person_role.to_string()),
    };
    control::write_frame(&mut send, &welcome)
        .await
        .map_err(|_| End::Closed)?;
    Ok((send, recv))
}

/// What a machine is told of. A subscription only tells what comes after it, so
/// all of them start before the welcome: a machine that was welcomed misses
/// nothing.
struct Notices {
    manifests: watch::Receiver<u64>,
    library: Option<watch::Receiver<bool>>,
    catalog: watch::Receiver<()>,
    permissions: watch::Receiver<()>,
    renders: watch::Receiver<()>,
    backups: watch::Receiver<()>,
    erasures: watch::Receiver<()>,
    switchover: watch::Receiver<()>,
    collaborators: watch::Receiver<()>,
    outside: watch::Receiver<Outside>,
    gathering: watch::Receiver<u64>,
}

impl Notices {
    fn subscribe(state: &AppState) -> Self {
        let registry = &state.connections;
        Self {
            manifests: state.manifest_version.subscribe(),
            library: state.library.as_ref().map(Library::subscribe),
            catalog: registry.catalog.subscribe(),
            permissions: registry.permissions.subscribe(),
            renders: registry.renders.subscribe(),
            backups: registry.backups.subscribe(),
            erasures: registry.erasures.subscribe(),
            switchover: registry.switchover.subscribe(),
            collaborators: state.collaborators.subscribe(),
            outside: registry.discovery.subscribe(),
            gathering: registry.discovery.gathering(),
        }
    }
}

/// Only notices. Each independent request travels on its own stream.
async fn announce(
    mut send: SendStream,
    notices: Notices,
    state: &AppState,
    machine: &store::MachineRow,
    (mut projects, mut seen): (watch::Receiver<ProjectChanges>, u64),
    (mut calls, mut called): (watch::Receiver<Calls>, u64),
) {
    let depot = machine.role == banc_proto::machine::MachineRole::Depot;
    let registry = &state.connections;
    // What the welcome said, and the role may have changed since.
    let mut told = machine.clone();
    let mut persons = registry.persons.subscribe();
    persons.mark_changed();
    let mut quiet_until = Instant::now();
    let Notices {
        mut manifests,
        mut library,
        mut catalog,
        mut permissions,
        mut renders,
        mut backups,
        mut erasures,
        mut switchover,
        mut collaborators,
        mut outside,
        mut gathering,
    } = notices;
    outside.mark_changed();
    loop {
        let notice = tokio::select! {
            _ = manifests.changed() => ServerMessage::ManifestPublished { version: *manifests.borrow_and_update() },
            _ = catalog.changed(), if depot => ServerMessage::CatalogChanged,
            _ = permissions.changed() => ServerMessage::PermissionsChanged,
            _ = renders.changed(), if !depot && !told.is_camera() => ServerMessage::RendersWaiting,
            _ = backups.changed(), if depot => ServerMessage::BackupReady,
            _ = erasures.changed(), if depot => ServerMessage::ErasureReady,
            _ = persons.changed(), if !depot => {
                let Some(role) = person_role(state, machine.id) else { continue };
                if role == told.person_role {
                    continue;
                }
                let was_camera = told.is_camera();
                told.person_role = role;
                let notice = ServerMessage::Person { role: role.to_string() };
                if control::write_frame(&mut send, &notice).await.is_err() {
                    return;
                }
                // The welcome kept the library from this machine. The other
                // way, a Resolve that is open keeps it until the next
                // connection: a project must not lose its database.
                let offered = state.library.as_ref().is_some_and(Library::is_offered);
                if !was_camera || !offered {
                    continue;
                }
                ServerMessage::LibraryAvailable
            }
            _ = switchover.changed(), if !depot => ServerMessage::SwitchoverChanged,
            _ = collaborators.changed(), if !depot => ServerMessage::CollaboratorsChanged,
            Some(count) = news::called(&mut calls, machine.id, called), if !depot => {
                called = count;
                ServerMessage::NewsWaiting
            }
            // The depot follows the catalog instead.
            changes = notices::next(&mut projects, seen, quiet_until), if !depot => {
                let Some(changes) = changes else { return };
                let news = changes.since(seen, machine.id);
                seen = changes.latest();
                quiet_until = Instant::now() + notices::QUIET;
                for project in news {
                    let beyond = crate::projects::is_beyond(&state.db(), machine.id, project);
                    if beyond.unwrap_or(true) {
                        continue;
                    }
                    let notice = ServerMessage::ProjectChanged { project };
                    if control::write_frame(&mut send, &notice).await.is_err() {
                        return;
                    }
                }
                continue;
            }
            _ = gathering.changed() => ServerMessage::CallsWanted,
            _ = outside.changed() => ServerMessage::Outside { outside: *outside.borrow_and_update() },
            () = library::became_available(&mut library), if !told.is_camera() => ServerMessage::LibraryAvailable,
        };
        if control::write_frame(&mut send, &notice).await.is_err() {
            return;
        }
    }
}

/// The role of a person now. `None` when the database does not say.
fn person_role(state: &AppState, machine: i64) -> Option<PersonRole> {
    store::person_role(&state.db(), machine)
        .inspect_err(
            |error| tracing::error!(name: "database_failed", "role of a person: {error:#}"),
        )
        .ok()
        .flatten()
}

/// Heartbeats and reports until the connection ends.
async fn follow(state: &AppState, recv: &mut RecvStream, machine_id: i64) -> End {
    loop {
        let message = match tokio::time::timeout(SILENCE_LIMIT, control::read_frame(recv)).await {
            Err(_) => return End::Refused(close::PROTOCOL, "no heartbeat"),
            Ok(Ok(Some(message))) => message,
            Ok(Ok(None)) => return End::Closed,
            Ok(Err(control::FrameError::Io(_))) => return End::Closed,
            Ok(Err(_)) => return End::Refused(close::PROTOCOL, "malformed message"),
        };
        let now = state.now();
        let result = match &message {
            AgentMessage::Heartbeat => store::touch_machine(&state.db(), machine_id, now),
            AgentMessage::Report { inventory } => {
                store::record_report(&mut state.db(), machine_id, inventory, now)
            }
            AgentMessage::Packages { report } => {
                store::record_packages(&state.db(), machine_id, report, now)
            }
            AgentMessage::Hello { .. } => return End::Refused(close::PROTOCOL, "second hello"),
        };
        if let Err(error) = result {
            tracing::error!(name: "report_failed",
                machine = machine_id,
                "recording a control message: {error:#}"
            );
        }
    }
}
