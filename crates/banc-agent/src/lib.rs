//! Banc system service: installs, transfers, tunnel.
//!
//! Phase 1: the machine key, enrollment requested through the local
//! endpoint, the iroh connection to the server with its heartbeat, the
//! inventory (computer, OS, DaVinci Resolve).
//!
//! At rest the agent waits: on its local endpoint, on its connection to the
//! server, and on a 5-minute timer for the heartbeat. Nothing else runs.

pub mod backup;
pub mod changes;
pub mod collaborators;
pub mod control;
pub mod detect;
mod diagnostics;
pub mod enroll;
pub mod files;
pub mod install;
mod library;
pub mod local;
pub mod package;
pub mod packages;
pub mod project;
pub mod reload;
mod renders;
pub mod resolve_install;
pub mod state;
pub mod sync;
pub mod tunnel;
pub mod update;
pub mod volume;

use std::future::Future;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use anyhow::Context;
use banc_link::Discovery;
use banc_platform::local::LocalListener;
use banc_platform::logging::capture;
use banc_platform::secrets::SecretStore;
use banc_proto::enroll::EnrollResponse;
use banc_proto::keys::{Fingerprint, SecretKey};
use banc_proto::local::{AgentStatus, Connection as ConnectionState, Enrollment, TunnelState};
use banc_proto::machine::{Inventory, MachineRole, PersonRole, Storage};
use banc_proto::packages::WorkstationReport;
use iroh::endpoint::presets;
use iroh::{Endpoint, RelayUrl};
use tokio::sync::{watch, Notify};

use crate::install::{Fonts, Places};
use crate::state::{Enrolled, StateError};

/// Reads the inventory. Replaced in tests.
pub type InventorySource = Arc<dyn Fn() -> Inventory + Send + Sync>;

/// Whether DaVinci Resolve is running. Replaced in tests.
pub type ResolveOpen = Arc<dyn Fn() -> bool + Send + Sync>;

/// How long unfinished packages wait before the next look: a package held
/// back by an open Resolve goes in soon after Resolve closes.
pub const PACKAGE_RETRY: Duration = Duration::from_secs(300);

/// How long a replaced program must stay untouched before the agent restarts
/// on it: an installer may still be writing it.
const REPLACED_SETTLE: Duration = Duration::from_secs(10);

/// Whether the program on disk is another one than the one running.
fn is_replaced(started: SystemTime, on_disk: SystemTime, now: SystemTime) -> bool {
    started != on_disk
        && now
            .duration_since(on_disk)
            .is_ok_and(|age| age >= REPLACED_SETTLE)
}

fn modified(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// The folders of this machine that packages are installed to.
pub fn system_places() -> Result<Places, banc_platform::paths::PathError> {
    Ok(Places {
        resolve: banc_platform::paths::resolve_dirs()?,
        fonts: Fonts::System,
    })
}

/// The machine's real inventory. The computer name and the OS version are
/// read once; Resolve at every call, since it can be installed or updated
/// while the agent runs.
pub fn system_inventory() -> InventorySource {
    let hostname = banc_platform::machine::hostname();
    let os_version = banc_platform::machine::os_version();
    Arc::new(move || Inventory {
        hostname: hostname.clone(),
        os_version: os_version.clone(),
        resolve: banc_resolve::installed(),
        storage: None,
    })
}

pub struct Config {
    /// Where `agent.json` lives.
    pub state_dir: PathBuf,
    pub secrets: SecretStore,
    /// Local endpoint for the interface.
    pub socket: PathBuf,
    pub inventory: InventorySource,
    /// Where packages are installed.
    pub places: Places,
    pub resolve_open: ResolveOpen,
    /// Starts the installer of Resolve: [`install::launch_resolve`].
    pub launcher: resolve_install::Launcher,
    /// The Banc volume: the service opens project files under its folder
    /// and nowhere else.
    pub volume: Arc<dyn volume::Station>,
    /// See [`PACKAGE_RETRY`].
    pub package_retry: Duration,
    /// The automatic update, for a service that updates itself.
    pub update: Option<Arc<update::Monitor>>,
    /// The running program, for a service that the system restarts: an
    /// installation by hand replaces the files but not the running agent.
    pub program: Option<PathBuf>,
    /// The way to the shared library.
    pub tunnel: tunnel::Settings,
}

/// State shared by the local endpoint and the connection to the server.
pub struct Shared {
    state_dir: PathBuf,
    secrets: SecretStore,
    inventory: InventorySource,
    enrollment: watch::Sender<Option<(Enrolled, SecretKey)>>,
    connection: Mutex<ConnectionState>,
    enrolling: Mutex<bool>,
    places: Places,
    resolve_open: ResolveOpen,
    package_retry: Duration,
    /// Asks the package work to look at the manifest again.
    package_wake: Notify,
    /// The packages that someone else installed.
    detect: detect::Watch,
    /// Manual packages a person just confirmed.
    confirmed: Mutex<Vec<String>>,
    report: watch::Sender<Option<WorkstationReport>>,
    update: Option<Arc<update::Monitor>>,
    /// The program, and when it was written when this agent started.
    program: Option<(PathBuf, SystemTime)>,
    replaced: Notify,
    diagnostics: capture::Sender,
    files: Mutex<Option<Arc<files::Files>>>,
    tunnel: Mutex<TunnelState>,
    changes: changes::Changes,
    /// The notices of the render queue. They are about no project.
    render_notices: changes::Changes,
    /// The same for the news of this machine.
    news_notices: changes::Changes,
    volume: Arc<volume::Keeper>,
    resolve: resolve_install::Board,
    usage: reload::Usage,
}

/// Held during an enrollment.
pub struct EnrollmentGuard<'a>(&'a Shared);

impl Drop for EnrollmentGuard<'_> {
    fn drop(&mut self) {
        *lock(&self.0.enrolling) = false;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Shared {
    fn new(
        config: &Config,
        enrolled: Option<(Enrolled, SecretKey)>,
        diagnostics: capture::Sender,
    ) -> Self {
        Self {
            state_dir: config.state_dir.clone(),
            secrets: config.secrets.clone(),
            inventory: config.inventory.clone(),
            enrollment: watch::Sender::new(enrolled),
            connection: Mutex::new(ConnectionState::Connecting),
            enrolling: Mutex::new(false),
            places: config.places.clone(),
            resolve_open: config.resolve_open.clone(),
            package_retry: config.package_retry,
            package_wake: Notify::new(),
            detect: detect::Watch::new(config.places.clone()),
            confirmed: Mutex::new(Vec::new()),
            report: watch::Sender::new(None),
            update: config.update.clone(),
            program: config
                .program
                .as_ref()
                .and_then(|path| Some((path.clone(), modified(path)?))),
            replaced: Notify::new(),
            diagnostics,
            files: Mutex::new(None),
            tunnel: Mutex::new(TunnelState::Off),
            changes: changes::Changes::default(),
            render_notices: changes::Changes::default(),
            news_notices: changes::Changes::default(),
            volume: Arc::new(volume::Keeper::new(
                config.volume.clone(),
                &config.state_dir,
            )),
            resolve: resolve_install::Board::new(config.launcher.clone()),
            usage: reload::Usage::default(),
        }
    }

    /// Ends the agent if its program was replaced. The system service
    /// manager starts the new one.
    pub fn restart_if_replaced(&self) {
        let Some((path, started)) = &self.program else {
            return;
        };
        if self.resolve.is_installing() {
            return;
        }
        if modified(path).is_some_and(|now| is_replaced(*started, now, SystemTime::now())) {
            self.replaced.notify_one();
        }
    }

    /// Looks for a new version now. `false` if this build does not update
    /// itself.
    pub fn check_update(&self) -> bool {
        self.update.as_ref().is_some_and(|monitor| {
            monitor.check_now();
            true
        })
    }

    /// Installs the latest version: a person agreed. `false` if this build
    /// does not update itself.
    pub fn install_update(&self) -> bool {
        self.update.as_ref().is_some_and(|monitor| {
            monitor.install_now();
            true
        })
    }

    /// Read again at each call. Another version of Resolve since the last
    /// one wakes the work that depends on it.
    pub fn inventory(&self) -> Inventory {
        let inventory = (self.inventory)();
        if self.resolve.has_changed(&inventory.resolve) {
            self.package_wake.notify_one();
        }
        inventory
    }

    /// What the server learns of this machine: the inventory, and the disk of
    /// its files.
    fn described(&self) -> Inventory {
        let depot = self
            .enrollment
            .borrow()
            .as_ref()
            .is_some_and(|(enrolled, _)| enrolled.machine_role == MachineRole::Depot);
        let storage = if depot {
            let space = banc_platform::fs::disk_space(&self.state_dir).ok();
            space.map(|space| Storage {
                missing: false,
                available: space.available,
                total: space.total,
            })
        } else {
            self.volume.storage()
        };
        Inventory {
            storage,
            ..self.inventory()
        }
    }

    pub fn enrolled(&self) -> Option<Enrolled> {
        self.enrollment
            .borrow()
            .as_ref()
            .map(|(enrolled, _)| enrolled.clone())
    }

    /// Whether a camera assistant works here: nothing of Resolve is asked.
    pub fn is_camera(&self) -> bool {
        self.enrolled().is_some_and(|enrolled| {
            enrolled.machine_role == MachineRole::Workstation
                && enrolled.person_role == PersonRole::Camera
        })
    }

    /// The role that the server gives to the person here, kept for the next
    /// start. It says what is shown and asked, and never deletes anything: it
    /// comes unsigned. An older server says nothing, and a later one may name
    /// a role that this version does not know: the last one stays.
    fn person_is(&self, role: Option<&str>) {
        let Some(role) = role.and_then(|role| role.parse::<PersonRole>().ok()) else {
            return;
        };
        let mut changed = None;
        // Without telling the watchers, who would connect again.
        self.enrollment.send_if_modified(|current| {
            if let Some((enrolled, _)) = current {
                if enrolled.person_role != role {
                    enrolled.person_role = role;
                    changed = Some(enrolled.clone());
                }
            }
            false
        });
        let Some(enrolled) = changed else { return };
        tracing::info!(name: "person_role_changed", "role of the person here: {role}");
        if let Err(error) = state::save(&self.state_dir, &enrolled) {
            // The server says it again at the next connection.
            tracing::warn!(name: "state_not_saved", "role not saved: {error}");
        }
        self.package_wake.notify_one();
    }

    pub fn set_connection(&self, state: ConnectionState) {
        *lock(&self.connection) = state;
    }

    /// Returns the previous state.
    fn set_tunnel(&self, state: TunnelState) -> TunnelState {
        std::mem::replace(&mut *lock(&self.tunnel), state)
    }

    /// Whether this machine can join a team: it belongs to none, or the
    /// server has confirmed that it was removed from its team.
    pub fn can_enroll(&self) -> bool {
        self.enrolled().is_none() || *lock(&self.connection) == ConnectionState::Revoked
    }

    /// Without the state of the volume, which means reading its disk.
    pub fn status(&self) -> AgentStatus {
        let connection = *lock(&self.connection);
        let files = lock(&self.files).clone();
        let ways = files.as_ref().map(|files| files.ways()).unwrap_or_default();
        AgentStatus {
            version: banc_proto::VERSION.to_owned(),
            enrollment: self.enrolled().map(|enrolled| Enrollment {
                server: enrolled.server,
                machine_id: enrolled.machine_id,
                name: enrolled.name,
                machine_role: enrolled.machine_role,
                person_role: enrolled.person_role,
                admin_fingerprint: Fingerprint::of(&enrolled.admin_key),
                connection,
            }),
            inventory: self.inventory(),
            packages: self.report.borrow().clone().map(|mut report| {
                report.resolve_installer = self.resolve.detailed();
                Box::new(report)
            }),
            update: self.update.as_ref().map(|monitor| monitor.status()),
            tunnel: *lock(&self.tunnel),
            latency_ms: ways.server.and_then(|way| way.latency_ms),
            ways: Some(Box::new(ways)),
            to_depot: files.map(|files| files.to_depot()),
            volume: banc_proto::local::VolumeStatus::default(),
        }
    }

    /// Looks again for the packages that someone else installed, on a
    /// thread of its own, and wakes the package work up if one of them was
    /// installed, updated or removed.
    fn detect_again(self: &Arc<Self>) {
        if !self.detect.is_idle() {
            let shared = self.clone();
            tokio::task::spawn_blocking(move || {
                if shared.detect.changed() {
                    shared.package_wake.notify_one();
                }
            });
        }
    }

    /// Records that a person followed a manual package's instructions.
    pub fn confirm_manual(&self, id: String) {
        lock(&self.confirmed).push(id);
        self.package_wake.notify_one();
    }

    /// `None` if another enrollment is running.
    pub fn begin_enrollment(&self) -> Option<EnrollmentGuard<'_>> {
        let mut enrolling = lock(&self.enrolling);
        if *enrolling {
            return None;
        }
        *enrolling = true;
        Some(EnrollmentGuard(self))
    }

    /// Stores the key, then the state, then starts the connection.
    pub fn complete_enrollment(
        &self,
        server: &str,
        name: &str,
        key: SecretKey,
        answer: EnrollResponse,
    ) -> Result<(), StateError> {
        let enrolled = Enrolled {
            server: server.to_owned(),
            machine_id: answer.machine_id,
            name: name.to_owned(),
            machine_role: answer.machine_role,
            person_role: answer.person_role,
            admin_key: answer.admin_key,
            server_info: answer.server,
        };
        state::save_key(&self.secrets, &key)?;
        state::save(&self.state_dir, &enrolled)?;
        tracing::info!(name: "enrolled",
            machine = enrolled.machine_id,
            server = %enrolled.server,
            admin_key = %Fingerprint::of(&enrolled.admin_key),
            "machine enrolled"
        );
        self.set_connection(ConnectionState::Connecting);
        self.enrollment.send_replace(Some((enrolled, key)));
        Ok(())
    }
}

/// Runs the agent until `shutdown` completes.
pub async fn run(config: Config, shutdown: impl Future<Output = ()>) -> anyhow::Result<()> {
    run_with_diagnostics(config, capture::channel(), shutdown).await
}

pub async fn run_with_diagnostics(
    config: Config,
    (tx, rx): (capture::Sender, capture::Receiver),
    shutdown: impl Future<Output = ()>,
) -> anyhow::Result<()> {
    let enrolled = load(&config)?;
    if enrolled.is_none() {
        tracing::info!(name: "waiting_for_invite", "not enrolled yet, waiting for an invitation");
    }
    let shared = Arc::new(Shared::new(&config, enrolled, tx));
    // Before the first answer, so that nobody takes the volume of an older
    // version for a missing one.
    let volume = shared.volume.clone();
    tokio::task::spawn_blocking(move || volume.start()).await?;
    if let Some(program) = config.program.clone() {
        let shared = shared.clone();
        tokio::spawn(async move { reload::run(shared, &program).await });
    }
    let mut replaced = false;
    let stop = async {
        tokio::select! {
            () = shutdown => {}
            () = shared.replaced.notified() => replaced = true,
        }
    };
    serve(&config, shared.clone(), rx, stop).await?;
    if replaced {
        // An error: every service manager restarts a program that failed.
        anyhow::bail!("the program was replaced, restarting on the new version");
    }
    Ok(())
}

async fn serve(
    config: &Config,
    shared: Arc<Shared>,
    mut rx: capture::Receiver,
    shutdown: impl Future<Output = ()>,
) -> anyhow::Result<()> {
    let listener = LocalListener::bind(&config.socket)
        .with_context(|| format!("listening on {}", config.socket.display()))?;
    let (stop_local, local_stopped) = tokio::sync::oneshot::channel();
    let local = tokio::spawn(local::serve(listener, shared.clone(), local_stopped));

    tokio::pin!(shutdown);
    let mut receiver = shared.enrollment.subscribe();
    let mut endpoint = None;
    let result = loop {
        let current = receiver.borrow_and_update().clone();
        let Some((enrolled, key)) = current else {
            tokio::select! {
                changed = receiver.changed() => {
                    if changed.is_err() {
                        break Ok(());
                    }
                    continue;
                }
                () = &mut shutdown => break Ok(()),
            }
        };
        let (bound, discovery) = match bind(key, &enrolled).await {
            Ok(bound) => bound,
            Err(error) => break Err(error),
        };
        endpoint = Some(bound.clone());
        let root = config
            .state_dir
            .join("identities")
            .join(bound.id().to_string());
        let pending = root.join("diagnostics.json");
        let link = Arc::new(control::Link::new(discovery));
        let files = files::Files::open(
            &root,
            shared.volume.clone(),
            &bound,
            &enrolled,
            link.clone(),
        )
        .inspect_err(
            |error| tracing::error!(name: "storage_failed", "opening file store: {error:#}"),
        )
        .ok()
        .map(Arc::new);
        *lock(&shared.files) = files.clone();
        let services = async {
            if let Some(files) = files {
                files.run().await;
            }
            std::future::pending::<()>().await;
        };
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let mut journal = Box::pin(diagnostics::run(&link, &mut rx, &pending, stopped));
        tokio::select! {
            () = sync::run(&bound, &enrolled, &shared), if enrolled.machine_role != MachineRole::Depot => {
                // Never ends by itself.
                break Ok(());
            }
            () = resolve_install::run(&bound, &enrolled, &shared), if enrolled.machine_role != MachineRole::Depot => {
                // Never ends by itself.
                break Ok(());
            }
            () = update::depot::follow(&shared, &link), if enrolled.machine_role == MachineRole::Depot => {}
            () = services => break Ok(()),
            () = tunnel::run(&bound, &enrolled, &shared, &link, &config.tunnel), if enrolled.machine_role != MachineRole::Depot => {
                // Never ends by itself.
                break Ok(());
            }
            () = collaborators::run(&bound, relay_url(&enrolled), &config.state_dir, &link, config.tunnel.check), if enrolled.machine_role != MachineRole::Depot => {
                // Never ends by itself.
                break Ok(());
            }
            () = link.discovery.keep(&bound, &link.links, link.library_used.subscribe()) => {
                // Never ends by itself.
                break Ok(());
            }
            () = &mut journal => break Ok(()),
            () = control::maintain(&bound, &enrolled, &shared, &link) => {
                drop(journal);
                *lock(&shared.files) = None;
                shared.set_tunnel(TunnelState::Off);
                collaborators::clean(&config.state_dir).await;
                // Revoked: nothing left to do until a new invitation.
                tokio::select! {
                    changed = receiver.changed() => {
                        bound.close().await;
                        endpoint = None;
                        // Keep events from the previous identity out of the
                        // new team, even when a helper is still writing.
                        for _ in 0..rx.len() {
                            let _ = rx.try_recv();
                        }
                        if changed.is_err() {
                            break Ok(());
                        }
                    }
                    () = &mut shutdown => break Ok(()),
                }
            }
            () = &mut shutdown => {
                tracing::info!(name: "stopping", "stopping agent");
                let _ = stop.send(());
                journal.await;
                break Ok(());
            }
        }
    };
    collaborators::clean(&config.state_dir).await;
    // The agent only ends once its endpoint is gone: a client must not reach
    // an agent that will never answer.
    let _ = stop_local.send(());
    let _ = local.await;
    banc_platform::local::released(&config.socket).await;
    if let Some(endpoint) = endpoint {
        endpoint.close().await;
    }
    result
}

/// The enrollment and key on disk. A state without its key is ignored: the
/// machine enrolls again.
fn load(config: &Config) -> anyhow::Result<Option<(Enrolled, SecretKey)>> {
    let Some(enrolled) = state::load(&config.state_dir)? else {
        return Ok(None);
    };
    match state::load_key(&config.secrets)? {
        Some(key) => {
            tracing::info!(name: "enrollment_loaded", machine = enrolled.machine_id, server = %enrolled.server, "enrolled");
            Ok(Some((enrolled, key)))
        }
        None => {
            tracing::error!(name: "machine_key_missing", "enrollment found without its machine key: enroll again");
            Ok(None)
        }
    }
}

/// The relay of the team. [`bind`] refuses an address that is not one.
fn relay_url(enrolled: &Enrolled) -> Option<RelayUrl> {
    let url = enrolled.server_info.relay_url.as_deref()?;
    RelayUrl::from_str(url).ok()
}

/// The machine's iroh endpoint, with the team's relay as home relay.
async fn bind(key: SecretKey, enrolled: &Enrolled) -> anyhow::Result<(Endpoint, Discovery)> {
    let relay = enrolled
        .server_info
        .relay_url
        .as_deref()
        .map(RelayUrl::from_str)
        .transpose()
        .context("relay URL from the server")?;
    let discovery = Discovery::new(relay);
    let mut protocols = vec![banc_blobs::transfer::ALPN.to_vec()];
    if enrolled.machine_role != MachineRole::Depot {
        protocols.push(banc_tunnel::peer::ALPN.to_vec());
    }
    #[cfg(feature = "viewers")]
    if enrolled.machine_role == MachineRole::Depot {
        protocols.push(banc_proto::viewer::ALPN.to_vec());
    }
    let endpoint = discovery
        .configure(Endpoint::builder(presets::Minimal))
        .secret_key(key)
        .alpns(protocols)
        .bind()
        .await
        .context("starting the iroh endpoint")?;
    Ok((endpoint, discovery))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_program_is_noticed_once_it_is_settled() {
        let started = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let written = started + Duration::from_secs(500);
        assert!(!is_replaced(started, started, written), "the same program");
        assert!(
            !is_replaced(started, written, written),
            "still being written"
        );
        assert!(is_replaced(started, written, written + REPLACED_SETTLE));
        let older = started - Duration::from_secs(500);
        assert!(
            is_replaced(started, older, started),
            "a downgrade by hand counts too"
        );
    }
}
