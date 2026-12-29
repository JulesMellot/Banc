//! Phase 1 end to end: a real server and a real agent in one process.
//!
//! The agent enrolls through its local endpoint, as the interface will ask
//! it to, connects to the server over iroh, reports its inventory, comes
//! back after a restart with its stored key, and stops when revoked.

#![cfg(test)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use banc_agent::install::{Fonts, Places};
use banc_agent::project::{self, IssueKind, Options, Report};
use banc_agent::{Config, InventorySource, ResolveOpen};
use banc_platform::fs::Space;
use banc_platform::paths::ResolveDirs;
use banc_platform::secrets::SecretStore;
use banc_proto::control;
use banc_proto::detect::{DetectEntry, DetectRule};
use banc_proto::folders::Layout;
use banc_proto::invite::{Invite, InviteToken};
use banc_proto::keys::{Fingerprint, SecretKey};
use banc_proto::local::{
    Connection, Creation, Holding, InviteInput, PlacedFile, Registration, Request, Response,
    VolumeState,
};
use banc_proto::machine::{Inventory, MachineRole, Os, PersonRole, ResolveEdition, ResolveInstall};
use banc_proto::manifest::{
    Manifest, Package, PackageBuild, PackageFile, PackageKind, Place, RequiredResolve,
    SignedManifest,
};
use banc_proto::packages::{Found, PackageState, WorkstationReport};
use banc_proto::project::{Project, Reply, ResolveLink, ResolveProject};
use banc_proto::template::{Color, ColorManagement, FrameRate, ProxyFormat, Template};
use banc_server::config::Config as ServerConfig;
use banc_server::server::{self, Running};
use banc_server::store;
use banc_session::sync::Conflicts;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

#[path = "agent/archive.rs"]
mod archive;
#[path = "agent/cache.rs"]
mod cache;
#[path = "agent/importable.rs"]
mod importable;
#[path = "agent/ingest.rs"]
mod ingest;
#[path = "agent/news.rs"]
mod news;
#[path = "agent/render_queue.rs"]
mod render_queue;
#[path = "agent/resolve.rs"]
mod resolve;
#[path = "agent/review.rs"]
mod review;
#[path = "agent/sources.rs"]
mod sources;
#[path = "agent/switchover.rs"]
mod switchover;

const NOW: i64 = 1_800_000_000;

async fn run_server(config: &ServerConfig, clock: &Arc<AtomicI64>) -> Running {
    try_run_server(config, clock).await.unwrap()
}

async fn try_run_server(config: &ServerConfig, clock: &Arc<AtomicI64>) -> anyhow::Result<Running> {
    // The last tasks of a stopped server release its UDP port a little later.
    // A real server is a new process.
    let port = config.iroh.listen;
    eventually("the port of the server is free", || {
        std::net::UdpSocket::bind(port).is_ok()
    })
    .await;
    let clock = clock.clone();
    let clock = Arc::new(move || clock.load(Ordering::Relaxed));
    server::start(config, clock).await
}

fn is_port_taken(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::AddrInUse)
    })
}

struct Server {
    dir: tempfile::TempDir,
    running: Running,
    admin_key: SecretKey,
    config: ServerConfig,
    clock: Arc<AtomicI64>,
}

impl Server {
    async fn start() -> Self {
        Self::start_with("").await
    }

    /// With more lines at the end of its configuration.
    async fn start_with(more: &str) -> Self {
        Self::start_asking("off", more).await
    }

    /// With services that tell the machines their address.
    async fn start_asking(discovery: &str, more: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        // The agent dials the address the server announces: pick the port
        // before starting.
        let port = std::net::UdpSocket::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let text = format!(
            "data_dir = '{}'\npublic_url = \"http://localhost:8080\"\n\
             [http]\nlisten = \"127.0.0.1:0\"\n\
             [iroh]\naddress_discovery = \"{discovery}\"\nlisten = \"127.0.0.1:{port}\"\npublic_addrs = [\"127.0.0.1:{port}\"]\n\
             [relay]\nenabled = false\n{more}",
            dir.path().join("data").display()
        );
        let config = ServerConfig::parse(&text, dir.path()).unwrap();
        let clock = Arc::new(AtomicI64::new(NOW));
        let running = run_server(&config, &clock).await;
        let admin_key = SecretKey::generate();
        {
            let mut db = running.state.db();
            store::create_admin(&db, "jules", "hash", NOW).unwrap();
            store::set_admin_key(&mut db, &admin_key.public(), 1, NOW).unwrap();
        }
        Self {
            dir,
            running,
            admin_key,
            config,
            clock,
        }
    }

    /// A pending invitation, as the admin would send it.
    fn invite(&self, token: u8) -> Invite {
        self.invite_for(token, MachineRole::Workstation)
    }

    fn invite_for(&self, token: u8, role: MachineRole) -> Invite {
        self.invite_person(token, role, PersonRole::Editor)
    }

    fn invite_person(&self, token: u8, role: MachineRole, person: PersonRole) -> Invite {
        let token = InviteToken::from_bytes([token; 32]);
        let new = store::NewInvite {
            token_hash: &banc_server::auth::token_hash(token.as_bytes()),
            user_name: "Léa",
            person_role: person,
            machine_role: role,
            admin_key: &self.admin_key.public(),
            created_by: 1,
        };
        store::create_invite(&self.running.state.db(), &new, NOW).unwrap();
        Invite {
            server: format!("http://{}", self.running.http_addr),
            token,
            fingerprint: Fingerprint::of(&self.admin_key.public()),
        }
    }

    fn machines(&self) -> Vec<store::MachineRow> {
        store::list_machines(&self.running.state.db()).unwrap()
    }
}

impl Server {
    /// A server as a hosting platform runs it: one HTTP port, carrying the
    /// API and the relay, and no direct iroh address given to the agents.
    async fn start_relay_only() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(AtomicI64::new(NOW));
        let mut tries = 0;
        let (config, running) = loop {
            // The public address holds the port, so it is chosen first. Another
            // test may take it before the server does.
            let port = std::net::TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap()
                .port();
            let text = format!(
                "data_dir = '{}'\npublic_url = \"http://localhost:{port}\"\n\
                 [http]\nlisten = \"127.0.0.1:{port}\"\n\
                 [iroh]\naddress_discovery = \"off\"\nlisten = \"127.0.0.1:0\"\n\
                 [relay]\nlisten = \"127.0.0.1:0\"\n",
                dir.path().join("data").display()
            );
            let config = ServerConfig::parse(&text, dir.path()).unwrap();
            match try_run_server(&config, &clock).await {
                Ok(running) => break (config, running),
                Err(error) if is_port_taken(&error) && tries < 10 => tries += 1,
                Err(error) => panic!("{error:#}"),
            }
        };
        let admin_key = SecretKey::generate();
        {
            let mut db = running.state.db();
            store::create_admin(&db, "jules", "hash", NOW).unwrap();
            store::set_admin_key(&mut db, &admin_key.public(), 1, NOW).unwrap();
        }
        Self {
            dir,
            running,
            admin_key,
            config,
            clock,
        }
    }
}

struct Agent {
    task: JoinHandle<anyhow::Result<()>>,
    stop: oneshot::Sender<()>,
    socket: PathBuf,
}

fn inventory() -> InventorySource {
    Arc::new(|| Inventory {
        hostname: "station-3".to_owned(),
        os_version: "Test OS 1".to_owned(),
        resolve: Some(ResolveInstall {
            edition: Some(ResolveEdition::Studio),
            version: "21.1".to_owned(),
        }),
        storage: None,
    })
}

fn places(dir: &Path) -> Places {
    let root = dir.join("machine");
    Places {
        resolve: ResolveDirs {
            ofx: root.join("ofx"),
            lut: root.join("lut"),
            fusion_templates: root.join("templates"),
            scripts: root.join("scripts"),
        },
        fonts: Fonts::Folder(root.join("fonts")),
    }
}

fn config(dir: &Path, resolve_open: ResolveOpen, program: Option<PathBuf>) -> Config {
    Config {
        state_dir: dir.join("state"),
        secrets: SecretStore::in_dir(dir.join("state/secrets")),
        socket: banc_platform::local::endpoint_in(dir, "agent"),
        inventory: inventory(),
        places: places(dir),
        resolve_open,
        launcher: Arc::new(|_, _, _| panic!("no installer of Resolve here")),
        volume: Arc::new(banc_agent::volume::Folder(dir.join("volume"))),
        package_retry: Duration::from_millis(200),
        update: None,
        program,
        tunnel: banc_agent::tunnel::Settings::default(),
    }
}

impl Agent {
    fn start(dir: &Path) -> Self {
        Self::start_with(dir, Arc::new(|| false))
    }

    fn start_with(dir: &Path, resolve_open: ResolveOpen) -> Self {
        Self::start_full(dir, resolve_open, None)
    }

    fn start_full(dir: &Path, resolve_open: ResolveOpen, program: Option<PathBuf>) -> Self {
        Self::run(config(dir, resolve_open, program))
    }

    fn run(config: Config) -> Self {
        let socket = config.socket.clone();
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(banc_agent::run(config, async {
            let _ = stopped.await;
        }));
        Self { task, stop, socket }
    }

    async fn ask(&self, request: &Request) -> Response {
        for _ in 0..100 {
            if let Ok(mut stream) = banc_platform::local::connect(&self.socket).await {
                control::write_frame(&mut stream, request).await.unwrap();
                return control::read_frame(&mut stream).await.unwrap().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the agent does not answer");
    }

    async fn wait_connection(&self, expected: Connection) {
        for _ in 0..200 {
            if let Response::Status(status) = self.ask(&Request::Status).await {
                if status.enrollment.as_ref().map(|e| e.connection) == Some(expected) {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the agent never reached {expected:?}");
    }

    async fn wait_person(&self, expected: PersonRole) {
        for _ in 0..200 {
            if let Response::Status(status) = self.ask(&Request::Status).await {
                if status.enrollment.as_ref().map(|e| e.person_role) == Some(expected) {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the person never became {expected}");
    }

    async fn stop(self) {
        let _ = self.stop.send(());
        self.task.await.unwrap().unwrap();
    }
}

fn enroll_link(invite: &Invite) -> Request {
    Request::Enroll {
        invite: InviteInput::Link {
            link: invite.link(),
        },
        name: Some("Station 3".to_owned()),
    }
}

fn error_code(response: &Response) -> &str {
    match response {
        Response::Error { code, .. } => code,
        _ => "",
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn enroll_connect_restart_revoke() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = Agent::start(dir.path());

    let Response::Status(status) = agent.ask(&Request::Status).await else {
        panic!("status expected");
    };
    assert_eq!(status.enrollment, None);
    assert_eq!(status.inventory.hostname, "station-3");

    let invite = server.invite(1);
    let answer = agent.ask(&enroll_link(&invite)).await;
    let Response::Status(status) = answer else {
        panic!("enrollment refused: {answer:?}");
    };
    let enrollment = status.enrollment.unwrap();
    assert_eq!(enrollment.name, "Station 3");
    assert_eq!(enrollment.person_role, PersonRole::Editor);
    assert_eq!(enrollment.admin_fingerprint, invite.fingerprint);

    agent.wait_connection(Connection::Connected).await;
    let machines = server.machines();
    assert_eq!(machines.len(), 1);
    assert_eq!(machines[0].hostname.as_deref(), Some("station-3"));
    assert_eq!(machines[0].resolve.as_ref().unwrap().version, "21.1");
    let key = machines[0].public_key.parse().unwrap();
    assert!(server.running.state.connections.is_connected(&key));

    // Both sides say how the link travels.
    let Response::Status(status) = agent.ask(&Request::Status).await else {
        panic!("status expected");
    };
    let way = status.ways.unwrap().server.unwrap();
    assert_eq!((way.relayed, way.why), (false, None));
    let seen = server.running.state.connections.ways();
    assert!(seen.get(&key).is_some_and(|way| !way.relayed), "{seen:?}");

    // A second enrollment is refused.
    let again = agent.ask(&enroll_link(&server.invite(2))).await;
    assert_eq!(error_code(&again), "already_enrolled");

    // After a restart the agent comes back with its stored key.
    agent.stop().await;
    let agent = Agent::start(dir.path());
    agent.wait_connection(Connection::Connected).await;
    assert_eq!(server.machines().len(), 1);

    // Revocation: the agent learns it and stops trying.
    let id = server.machines()[0].id;
    let key = store::revoke_machine(&server.running.state.db(), id, 1, NOW)
        .unwrap()
        .unwrap();
    server.running.state.connections.disconnect(&key);
    agent.wait_connection(Connection::Revoked).await;

    agent.stop().await;
    server.running.shutdown().await.unwrap();
}

/// Enrolls a new agent, then revokes it. Returns the revoked machine's key.
async fn enrolled_then_revoked(server: &Server, agent: &Agent) -> String {
    let answer = agent.ask(&enroll_link(&server.invite(1))).await;
    assert!(matches!(answer, Response::Status(_)), "{answer:?}");
    agent.wait_connection(Connection::Connected).await;
    let machine = server.machines().remove(0);
    let key = store::revoke_machine(&server.running.state.db(), machine.id, 1, NOW)
        .unwrap()
        .unwrap();
    server.running.state.connections.disconnect(&key);
    agent.wait_connection(Connection::Revoked).await;
    machine.public_key
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revoked_machine_joins_again_with_a_new_invitation() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = Agent::start(dir.path());
    let old_key = enrolled_then_revoked(&server, &agent).await;

    let answer = agent.ask(&enroll_link(&server.invite(2))).await;
    assert!(matches!(answer, Response::Status(_)), "{answer:?}");
    agent.wait_connection(Connection::Connected).await;

    // A new identity: the revoked key stays revoked.
    let machines = server.machines();
    assert_eq!(machines.len(), 2);
    let active: Vec<_> = machines.iter().filter(|m| m.revoked_at.is_none()).collect();
    assert_eq!(active.len(), 1);
    assert_ne!(active[0].public_key, old_key);

    // Back in a team, a further enrollment is refused again.
    let again = agent.ask(&enroll_link(&server.invite(3))).await;
    assert_eq!(error_code(&again), "already_enrolled");

    // The new identity survives a restart.
    agent.stop().await;
    let agent = Agent::start(dir.path());
    agent.wait_connection(Connection::Connected).await;

    agent.stop().await;
    server.running.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_role_of_a_person_changes_without_a_new_connection() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = Agent::start(dir.path());
    let invite = server.invite_person(1, MachineRole::Workstation, PersonRole::Camera);
    let answer = agent.ask(&enroll_link(&invite)).await;
    assert!(matches!(answer, Response::Status(_)), "{answer:?}");
    agent.wait_connection(Connection::Connected).await;
    agent.wait_person(PersonRole::Camera).await;
    // An agent that comes back after an update put back still reads it.
    let file = || -> serde_json::Value {
        let text = std::fs::read(dir.path().join("state/agent.json")).unwrap();
        serde_json::from_slice(&text).unwrap()
    };
    assert_eq!(file()["person_role"], "editor");
    assert_eq!(file()["person_role_exact"], "camera");

    let state = server.running.state.clone();
    let machine = server.machines()[0].id;
    let change = |role| {
        let changed = store::change_person_role(&mut state.db(), machine, 1, role, NOW);
        assert!(changed.unwrap());
        state.connections.tell_persons();
    };
    let since =
        |status: banc_proto::local::AgentStatus| status.ways.unwrap().server.unwrap().since_secs;
    let Response::Status(before) = agent.ask(&Request::Status).await else {
        panic!("status expected");
    };
    change(PersonRole::Colorist);
    agent.wait_person(PersonRole::Colorist).await;
    let Response::Status(after) = agent.ask(&Request::Status).await else {
        panic!("status expected");
    };
    // The same connection: a new one would start from zero.
    assert!(since(after) >= since(before));
    // The status says it before the file is written.
    for _ in 0..200 {
        if file()["person_role"] == "colorist" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(file()["person_role"], "colorist");
    assert_eq!(file().get("person_role_exact"), None);

    // Changed while the workstation is off: it learns it when it comes back.
    agent.stop().await;
    change(PersonRole::Camera);
    let agent = Agent::start(dir.path());
    agent.wait_person(PersonRole::Camera).await;
    // Not for a machine that is no longer there.
    let gone = store::change_person_role(&mut state.db(), 99, 1, PersonRole::Editor, NOW);
    assert!(!gone.unwrap());

    agent.stop().await;
    server.running.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_machine_revoked_before_a_restart_can_still_join_again() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = Agent::start(dir.path());
    enrolled_then_revoked(&server, &agent).await;

    agent.stop().await;
    let agent = Agent::start(dir.path());
    agent.wait_connection(Connection::Revoked).await;

    let answer = agent.ask(&enroll_link(&server.invite(2))).await;
    assert!(matches!(answer, Response::Status(_)), "{answer:?}");
    agent.wait_connection(Connection::Connected).await;

    agent.stop().await;
    server.running.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopping_agent_answers_its_last_clients_then_disappears() {
    let dir = tempfile::tempdir().unwrap();
    // Each stop is one chance to catch a request that is dropped.
    for _ in 0..20 {
        let agent = Agent::start(dir.path());
        let socket = agent.socket.clone();
        agent.ask(&Request::Status).await;

        let mut clients = Vec::new();
        for _ in 0..3 {
            let mut stream = banc_platform::local::connect(&socket).await.unwrap();
            control::write_frame(&mut stream, &Request::Status)
                .await
                .unwrap();
            clients.push(stream);
        }
        let read = async {
            for mut stream in clients {
                let answer: Option<Response> = control::read_frame(&mut stream).await.unwrap();
                assert!(matches!(answer, Some(Response::Status(_))), "{answer:?}");
            }
        };
        tokio::join!(agent.stop(), read);
        assert!(banc_platform::local::connect(&socket).await.is_err());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_invitation_leaves_a_revoked_machine_as_it_was() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = Agent::start(dir.path());
    enrolled_then_revoked(&server, &agent).await;

    // An invitation nobody issued.
    let mut forged = server.invite(2);
    forged.token = InviteToken::from_bytes([9; 32]);
    let answer = agent.ask(&enroll_link(&forged)).await;
    assert!(matches!(answer, Response::Error { .. }), "{answer:?}");
    agent.wait_connection(Connection::Revoked).await;
    assert_eq!(server.machines().len(), 1);

    agent.stop().await;
    server.running.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connects_through_the_relay_on_the_http_port() {
    let server = Server::start_relay_only().await;
    assert!(server.running.state.server_info().direct_addrs.is_empty());
    let dir = tempfile::tempdir().unwrap();
    let agent = Agent::start(dir.path());

    let answer = agent.ask(&enroll_link(&server.invite(1))).await;
    assert!(matches!(answer, Response::Status(_)), "{answer:?}");
    agent.wait_connection(Connection::Connected).await;

    let key = server.machines()[0].public_key.parse().unwrap();
    assert!(server.running.state.connections.is_connected(&key));

    agent.stop().await;
    server.running.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn enrollment_refusals_leave_nothing_behind() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = Agent::start(dir.path());

    // Not a link.
    let request = Request::Enroll {
        invite: InviteInput::Link {
            link: "https://example.com".to_owned(),
        },
        name: None,
    };
    assert_eq!(error_code(&agent.ask(&request).await), "invalid_invite");

    // A token the server does not know.
    let mut unknown = server.invite(1);
    unknown.token = InviteToken::from_bytes([9; 32]);
    assert_eq!(
        error_code(&agent.ask(&enroll_link(&unknown)).await),
        "invite_unknown"
    );

    // A server whose admin key is not the invitation's: refused by the
    // agent even though the server accepted.
    let mut forged = server.invite(2);
    forged.fingerprint = Fingerprint::of(&SecretKey::generate().public());
    assert_eq!(
        error_code(&agent.ask(&enroll_link(&forged)).await),
        "admin_key_mismatch"
    );

    // The server cannot be reached.
    let mut offline = server.invite(3);
    offline.server = "http://127.0.0.1:9".to_owned();
    assert_eq!(
        error_code(&agent.ask(&enroll_link(&offline)).await),
        "server_unreachable"
    );

    let Response::Status(status) = agent.ask(&Request::Status).await else {
        panic!("status expected");
    };
    assert_eq!(status.enrollment, None);
    assert!(!dir.path().join("state/agent.json").exists());
    assert!(!dir.path().join("state/secrets/machine-key").exists());

    // An invitation from the right server still works.
    let answer = agent.ask(&enroll_link(&server.invite(4))).await;
    assert!(matches!(answer, Response::Status(_)), "{answer:?}");

    agent.stop().await;
    server.running.shutdown().await.unwrap();
}

// ---------------------------------------------------------------- phase 2

fn this_os() -> Os {
    banc_platform::machine::OS.parse().unwrap()
}

/// A zip archive, as an admin would upload it.
fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, content) in entries {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

impl Server {
    /// Puts a file in the package store.
    fn store_file(&self, name: &str, content: &[u8]) -> PackageFile {
        let blake3 = blake3::hash(content).to_hex().to_string();
        let dir = &self.running.state.packages_dir;
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(&blake3), content).unwrap();
        let row = store::PackageFileRow {
            blake3: blake3.clone(),
            name: name.to_owned(),
            size: content.len() as u64,
            uploaded_at: NOW,
        };
        store::add_package_file(&self.running.state.db(), &row, 1).unwrap();
        PackageFile {
            blake3,
            size: content.len() as u64,
            name: name.to_owned(),
        }
    }

    /// Signs and publishes a manifest, as the admin's application does.
    fn publish(&self, version: u64, resolve: Option<&str>, packages: Vec<Package>) {
        let manifest = Manifest {
            version,
            resolve: resolve.map(|version| RequiredResolve {
                version: version.to_owned(),
                ..RequiredResolve::default()
            }),
            resolve_next: None,
            packages,
            limits: banc_proto::manifest::Limits::default(),
        };
        self.send(
            version,
            &SignedManifest::sign(&self.admin_key, &manifest).unwrap(),
        );
    }

    fn send(&self, version: u64, signed: &SignedManifest) {
        store::publish_manifest(&mut self.running.state.db(), version, signed, Some(1), NOW)
            .unwrap();
        self.running.state.manifest_version.send_replace(version);
    }

    /// As a later version of Banc would: the first package has a rule that
    /// this one does not know, and could not sign.
    fn publish_with_unknown_rule(&self, version: u64, packages: Vec<Package>) {
        let mut manifest = serde_json::to_value(Manifest {
            version,
            resolve: None,
            resolve_next: None,
            packages,
            limits: Default::default(),
        })
        .unwrap();
        manifest["packages"][0]["builds"][0]["detect"] =
            serde_json::json!([{ "type": "later", "path": "/x" }]);
        let payload = manifest.to_string();
        let signature =
            banc_proto::keys::sign(&self.admin_key, "banc/manifest/1", payload.as_bytes());
        self.send(version, &SignedManifest { payload, signature });
    }

    fn report(&self) -> Option<WorkstationReport> {
        store::machine_packages(&self.running.state.db())
            .unwrap()
            .into_iter()
            .next()
            .map(|line| line.report)
    }

    async fn wait_report(&self, what: &str, done: impl Fn(&WorkstationReport) -> bool) {
        for _ in 0..400 {
            if self.report().is_some_and(|report| done(&report)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never happened: {what}, last report: {:?}", self.report());
    }
}

fn package(id: &str, kind: PackageKind, place: Option<Place>, file: PackageFile) -> Package {
    Package {
        id: id.to_owned(),
        version: "1.0".to_owned(),
        required: true,
        builds: vec![PackageBuild {
            os: this_os(),
            arch: None,
            kind,
            file: Some(file),
            place,
            args: Vec::new(),
            instructions: None,
            detect: Vec::new(),
        }],
    }
}

fn state_of(report: &WorkstationReport, id: &str) -> Option<PackageState> {
    report
        .packages
        .iter()
        .find(|package| package.id == id)
        .map(|package| package.state)
}

fn all_installed(report: &WorkstationReport, version: u64) -> bool {
    report.manifest_version == Some(version)
        && report
            .packages
            .iter()
            .all(|package| package.state == PackageState::Installed)
}

/// An enrolled and connected agent.
async fn joined(server: &Server, dir: &Path, resolve_open: ResolveOpen) -> Agent {
    let agent = Agent::start_with(dir, resolve_open);
    let answer = agent.ask(&enroll_link(&server.invite(9))).await;
    assert!(matches!(answer, Response::Status(_)), "{answer:?}");
    agent.wait_connection(Connection::Connected).await;
    agent
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_signed_manifest_installs_plugin_font_lut_and_preset() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = joined(&server, dir.path(), Arc::new(|| false)).await;
    let machine = dir.path().join("machine");

    let plugin = archive(&[("Glow.ofx.bundle/Contents/Info.plist", b"plist")]);
    let plugin = server.store_file("glow.zip", &plugin);
    let font = server.store_file("Inter.ttf", b"font");
    let lut = server.store_file("Team.cube", b"lut");
    let preset = server.store_file("Lower third.setting", b"preset");
    server.publish(
        1,
        None,
        vec![
            package("glow", PackageKind::Copy, Some(Place::Ofx), plugin),
            package("inter", PackageKind::Font, None, font),
            package("team-lut", PackageKind::Copy, Some(Place::Lut), lut),
            package(
                "lower-third",
                PackageKind::Copy,
                Some(Place::FusionTemplates),
                preset,
            ),
        ],
    );

    server
        .wait_report("everything installed", |report| {
            report.packages.len() == 4 && all_installed(report, 1)
        })
        .await;
    assert!(machine
        .join("ofx/Glow.ofx.bundle/Contents/Info.plist")
        .exists());
    assert_eq!(
        std::fs::read(machine.join("fonts/Inter.ttf")).unwrap(),
        b"font"
    );
    assert!(machine.join("lut/Team.cube").exists());
    assert!(machine.join("templates/Lower third.setting").exists());

    // The window sees the same state.
    let Response::Status(status) = agent.ask(&Request::Status).await else {
        panic!("status expected");
    };
    assert_eq!(status.packages.unwrap().packages.len(), 4);

    // A package dropped from the manifest goes away, the others stay.
    let kept = store::latest_manifest(&server.running.state.db())
        .unwrap()
        .unwrap();
    let kept: Manifest = serde_json::from_str(&kept.signed.payload).unwrap();
    let kept = kept
        .packages
        .into_iter()
        .filter(|package| package.id != "glow")
        .collect();
    server.publish(2, None, kept);
    server
        .wait_report("the plugin removed", |report| {
            report.packages.len() == 3 && all_installed(report, 2)
        })
        .await;
    for _ in 0..100 {
        if !machine.join("ofx/Glow.ofx.bundle").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!machine.join("ofx/Glow.ofx.bundle").exists());
    assert!(machine.join("fonts/Inter.ttf").exists());
    agent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_manifest_changed_in_the_server_database_is_refused() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = joined(&server, dir.path(), Arc::new(|| false)).await;
    let machine = dir.path().join("machine");

    let good = server.store_file("Good.cube", b"good");
    server.publish(
        1,
        None,
        vec![package("good", PackageKind::Copy, Some(Place::Lut), good)],
    );
    server
        .wait_report("the first manifest", |report| {
            report.packages.len() == 1 && all_installed(report, 1)
        })
        .await;

    // Someone with access to the server adds a package to the manifest.
    let evil = server.store_file("Evil.cube", b"evil");
    {
        let db = server.running.state.db();
        let latest = store::latest_manifest(&db).unwrap().unwrap();
        let mut manifest: Manifest = serde_json::from_str(&latest.signed.payload).unwrap();
        manifest
            .packages
            .push(package("evil", PackageKind::Copy, Some(Place::Lut), evil));
        manifest.version = 2;
        db.execute(
            "INSERT INTO manifests (version, payload, signature, published_at)
             VALUES (2, ?1, ?2, 0)",
            (
                serde_json::to_string(&manifest).unwrap(),
                serde_json::to_string(&latest.signed.signature).unwrap(),
            ),
        )
        .unwrap();
    }
    server.running.state.manifest_version.send_replace(2);

    server
        .wait_report("the refusal", |report| report.refused.is_some())
        .await;
    let report = server.report().unwrap();
    assert_eq!(
        report.manifest_version,
        Some(1),
        "the good one still applies"
    );
    assert_eq!(state_of(&report, "evil"), None);
    assert!(machine.join("lut/Good.cube").exists());
    assert!(!machine.join("lut/Evil.cube").exists());
    agent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_that_does_not_match_its_hash_is_refused() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = joined(&server, dir.path(), Arc::new(|| false)).await;
    let machine = dir.path().join("machine");

    let lut = server.store_file("Team.cube", b"the real lut");
    // The file is replaced on the server, with the same size.
    std::fs::write(
        server.running.state.packages_dir.join(&lut.blake3),
        b"a forged lut",
    )
    .unwrap();
    server.publish(
        1,
        None,
        vec![package(
            "team-lut",
            PackageKind::Copy,
            Some(Place::Lut),
            lut,
        )],
    );

    server
        .wait_report("the failure", |report| {
            state_of(report, "team-lut") == Some(PackageState::Failed)
        })
        .await;
    assert!(!machine.join("lut/Team.cube").exists());
    let downloads = dir.path().join("state/downloads");
    assert_eq!(std::fs::read_dir(downloads).unwrap().count(), 0, "deleted");
    agent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_is_installed_while_resolve_is_open() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let open = Arc::new(AtomicBool::new(true));
    let flag = open.clone();
    let agent = joined(
        &server,
        dir.path(),
        Arc::new(move || flag.load(Ordering::SeqCst)),
    )
    .await;
    let installed = dir.path().join("machine/lut/Team.cube");

    let lut = server.store_file("Team.cube", b"lut");
    server.publish(
        1,
        Some("21.1"),
        vec![package(
            "team-lut",
            PackageKind::Copy,
            Some(Place::Lut),
            lut,
        )],
    );
    server
        .wait_report("the package waiting", |report| {
            state_of(report, "team-lut") == Some(PackageState::Pending)
        })
        .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!installed.exists(), "Resolve is open");
    assert!(
        !server.report().unwrap().can_open_projects(),
        "the package is required"
    );

    open.store(false, Ordering::SeqCst);
    server
        .wait_report("the package installed", |report| {
            state_of(report, "team-lut") == Some(PackageState::Installed)
        })
        .await;
    assert!(installed.exists());
    assert!(
        server.report().unwrap().can_open_projects(),
        "right version"
    );
    agent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_wrong_resolve_version_closes_projects() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = joined(&server, dir.path(), Arc::new(|| false)).await;

    server.publish(1, Some("22.0"), Vec::new());
    server
        .wait_report("the mismatch", |report| report.resolve_mismatch)
        .await;
    let report = server.report().unwrap();
    assert!(!report.can_open_projects());
    assert_eq!(report.resolve_required.as_deref(), Some("22.0"));
    agent.stop().await;
}

/// It is told at once, with the disk: the last word of the agent replaces all
/// that the server knew of the machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_resolve_is_told_with_the_disk() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let installed = Arc::new(std::sync::Mutex::new("21.1"));
    let mut config = config(dir.path(), Arc::new(|| false), None);
    let (now, before) = (installed.clone(), config.inventory.clone());
    config.inventory = Arc::new(move || {
        let mut inventory = before();
        inventory.resolve.as_mut().unwrap().version = (*now.lock().unwrap()).to_owned();
        inventory
    });
    let agent = Agent::run(config);
    let answer = agent.ask(&enroll_link(&server.invite(9))).await;
    assert!(matches!(answer, Response::Status(_)), "{answer:?}");
    agent.wait_connection(Connection::Connected).await;
    std::fs::create_dir(dir.path().join("volume")).unwrap();
    let prepare = Request::PrepareVolume {
        disk: None,
        create: Creation::Preferred,
    };
    let prepared = agent.ask(&prepare).await;
    assert!(matches!(prepared, Response::Volume { .. }), "{prepared:?}");

    *installed.lock().unwrap() = "22.0";
    server.publish(1, Some("22.0"), Vec::new());
    server
        .wait_report("the new version", |report| {
            report.resolve_required.as_deref() == Some("22.0")
        })
        .await;
    // Sent before this report, on the same stream.
    let machines = server.machines();
    assert_eq!(machines[0].resolve.as_ref().unwrap().version, "22.0");
    let state = &server.running.state;
    let safety = banc_server::safety::look(&state.db(), state.now(), None).unwrap();
    let storage = safety.machines[0].storage;
    assert!(storage.is_some_and(|storage| storage.total > 0));
    agent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_manual_package_waits_for_a_person() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = joined(&server, dir.path(), Arc::new(|| false)).await;

    let manual = Package {
        id: "licence".to_owned(),
        version: "1.0".to_owned(),
        required: true,
        builds: vec![PackageBuild {
            os: this_os(),
            arch: None,
            kind: PackageKind::Manual,
            file: None,
            place: None,
            args: Vec::new(),
            instructions: Some("Ask the admin for the dongle.".to_owned()),
            detect: Vec::new(),
        }],
    };
    server.publish(1, None, vec![manual]);
    server
        .wait_report("the instructions", |report| {
            state_of(report, "licence") == Some(PackageState::Manual)
        })
        .await;

    let confirm = Request::ConfirmManual {
        id: "licence".to_owned(),
    };
    assert!(matches!(agent.ask(&confirm).await, Response::Status(_)));
    server
        .wait_report("the confirmation", |report| {
            state_of(report, "licence") == Some(PackageState::Installed)
        })
        .await;
    agent.stop().await;
}

/// A plugin as a person would have installed it.
fn plugin_by_hand(machine: &Path, version: &str) -> PathBuf {
    let bundle = machine.join("ofx/Glow.ofx.bundle");
    std::fs::create_dir_all(bundle.join("Contents")).unwrap();
    std::fs::write(
        bundle.join("Contents/Info.plist"),
        format!("<key>CFBundleShortVersionString</key><string>{version}</string>"),
    )
    .unwrap();
    bundle
}

fn glow_rule() -> Vec<DetectEntry> {
    vec![DetectEntry::Rule(DetectRule::OfxBundle {
        name: "Glow.ofx.bundle".to_owned(),
        version: Some("1.0".to_owned()),
    })]
}

fn found_of(report: &WorkstationReport, id: &str) -> Option<Found> {
    report.packages.iter().find(|p| p.id == id)?.found
}

/// Wakes the package work up, as a heartbeat does when something moved.
async fn wake(agent: &Agent) {
    let id = "nothing".to_owned();
    let answer = agent.ask(&Request::ConfirmManual { id }).await;
    assert!(matches!(answer, Response::Status(_)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugin_installed_by_hand_is_present_instead_of_a_conflict() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = joined(&server, dir.path(), Arc::new(|| false)).await;
    let bundle = plugin_by_hand(&dir.path().join("machine"), "1.0.2");

    let ours = archive(&[("Glow.ofx.bundle/Contents/ours", b"ours")]);
    let file = server.store_file("glow.zip", &ours);
    let mut glow = package("glow", PackageKind::Copy, Some(Place::Ofx), file);
    server.publish(1, None, vec![glow.clone()]);
    server
        .wait_report("the conflict without rules", |report| {
            state_of(report, "glow") == Some(PackageState::Failed)
        })
        .await;
    assert!(!server.report().unwrap().can_open_projects());

    // A rule of a later version changes nothing, nor for the other packages.
    let lut = server.store_file("Team.cube", b"lut");
    let lut = package("team-lut", PackageKind::Copy, Some(Place::Lut), lut);
    server.publish_with_unknown_rule(2, vec![glow.clone(), lut]);
    server
        .wait_report("the rest of the manifest", |report| {
            state_of(report, "team-lut") == Some(PackageState::Installed)
                && state_of(report, "glow") == Some(PackageState::Failed)
        })
        .await;

    glow.builds[0].detect = glow_rule();
    server.publish(3, None, vec![glow.clone()]);
    server
        .wait_report("the plugin recognized", |report| {
            all_installed(report, 3) && found_of(report, "glow") == Some(Found::Right)
        })
        .await;
    assert!(server.report().unwrap().can_open_projects());
    assert!(!bundle.join("Contents/ours").exists(), "left alone");

    // Dropped from the manifest, it is still theirs.
    server.publish(4, None, Vec::new());
    server
        .wait_report("the empty manifest", |report| all_installed(report, 4))
        .await;
    assert!(bundle.join("Contents/Info.plist").exists());

    // Another version is said as such, and not replaced either.
    plugin_by_hand(&dir.path().join("machine"), "3.0");
    server.publish(5, None, vec![glow]);
    server
        .wait_report("the other version", |report| {
            state_of(report, "glow") == Some(PackageState::Failed)
                && found_of(report, "glow") == Some(Found::OtherVersion)
        })
        .await;
    assert!(!server.report().unwrap().can_open_projects());
    assert!(!bundle.join("Contents/ours").exists());

    // The person removes it: Banc installs its own, whose record then counts.
    std::fs::remove_dir_all(&bundle).unwrap();
    server
        .wait_report("the package installed by Banc", |report| {
            all_installed(report, 5) && found_of(report, "glow").is_none()
        })
        .await;
    assert!(bundle.join("Contents/ours").exists());
    agent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_manual_package_with_rules_is_seen_without_a_word() {
    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = joined(&server, dir.path(), Arc::new(|| false)).await;

    let file = server.store_file("unused", b"x");
    let mut glow = package("glow", PackageKind::Manual, None, file);
    glow.builds[0].file = None;
    glow.builds[0].instructions = Some("Install Glow 1.0.".to_owned());
    glow.builds[0].detect = glow_rule();
    server.publish(1, None, vec![glow]);
    let waiting = |report: &WorkstationReport| {
        state_of(report, "glow") == Some(PackageState::Manual)
            && found_of(report, "glow") == Some(Found::Missing)
    };
    server.wait_report("the instructions", waiting).await;

    // Said to be done, but it is not there.
    let id = "glow".to_owned();
    agent.ask(&Request::ConfirmManual { id }).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(waiting(&server.report().unwrap()));

    let bundle = plugin_by_hand(&dir.path().join("machine"), "1.0");
    wake(&agent).await;
    server
        .wait_report("the plugin recognized", |report| all_installed(report, 1))
        .await;
    assert!(server.report().unwrap().can_open_projects());

    std::fs::remove_dir_all(bundle).unwrap();
    wake(&agent).await;
    server.wait_report("the removal", waiting).await;
    agent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_replaced_by_hand_stops_so_that_the_new_one_starts() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("banc-agent");
    std::fs::write(&program, b"old").unwrap();
    let agent = Agent::start_full(dir.path(), Arc::new(|| false), Some(program.clone()));
    assert!(matches!(
        agent.ask(&Request::Status).await,
        Response::Status(_)
    ));
    assert!(!agent.task.is_finished(), "nothing was replaced");

    // Installed a while ago, as a dragged application keeps its date.
    std::fs::write(&program, b"new").unwrap();
    let date = std::time::SystemTime::now() - Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&program)
        .unwrap()
        .set_modified(date)
        .unwrap();
    assert!(matches!(
        agent.ask(&Request::Status).await,
        Response::Status(_)
    ));
    let ended = tokio::time::timeout(Duration::from_secs(10), agent.task)
        .await
        .expect("the agent keeps running on its old program")
        .unwrap();
    assert!(ended.is_err(), "the service manager restarts a failure");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_build_that_does_not_update_itself_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let agent = Agent::start(dir.path());
    let answer = agent.ask(&Request::CheckUpdate).await;
    assert_eq!(error_code(&answer), "updates_unavailable");
    let Response::Status(status) = agent.ask(&Request::Status).await else {
        panic!("status expected");
    };
    assert_eq!(status.update, None);
    agent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn published_file_survives_its_author_and_the_depot_restarting() {
    tokio::time::timeout(Duration::from_secs(45), async {
        let server = Server::start().await;
        let dir = tempfile::tempdir().unwrap();
        let author = Agent::start(&dir.path().join("a"));
        let depot_dir = dir.path().join("d");
        let depot = Agent::start(&depot_dir);
        let reader = Agent::start(&dir.path().join("b"));
        for (i, (agent, role)) in [
            (&author, MachineRole::Workstation),
            (&depot, MachineRole::Depot),
            (&reader, MachineRole::Workstation),
        ]
        .into_iter()
        .enumerate()
        {
            let invite = server.invite_for(i as u8 + 1, role);
            let result = agent.ask(&enroll_link(&invite)).await;
            assert!(matches!(result, Response::Status(_)), "{result:?}");
            agent.wait_connection(Connection::Connected).await;
        }
        let source = dir.path().join("private-name.mov");
        let data = vec![45u8; 1_000_123];
        std::fs::write(&source, &data).unwrap();
        let hash = banc_agent::files::publish(&author.socket, &source)
            .await
            .unwrap();
        assert_eq!(hash, banc_blobs::Hash::of(&data));
        let state = &server.running.state;
        for _ in 0..200 {
            if banc_server::catalog::summary(&state.db()).unwrap().at_depot == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let summary = banc_server::catalog::summary(&state.db()).unwrap();
        assert_eq!(summary.files, 1);
        assert_eq!(summary.bytes, data.len() as u64);
        assert_eq!(summary.at_depot, 1);
        assert_eq!(summary.single_copy, 0);
        author.stop().await;
        depot.stop().await;
        let depot = Agent::start(&depot_dir);
        depot.wait_connection(Connection::Connected).await;
        let dest = dir.path().join("received");
        banc_agent::files::fetch(&reader.socket, hash, &dest)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        std::fs::write(&dest, b"edited").unwrap();
        assert!(banc_agent::files::fetch(&reader.socket, hash, &dest)
            .await
            .is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"edited");
        let missing = dir.path().join("unknown");
        assert!(banc_agent::files::fetch(
            &reader.socket,
            banc_blobs::Hash::of(b"unknown"),
            &missing
        )
        .await
        .is_err());
        assert!(!missing.exists());
        reader.stop().await;
        depot.stop().await;
        server.running.shutdown().await.unwrap();
    })
    .await
    .unwrap();
}

/// The disk of Paul is pulled out, and its empty mount point stays. Nothing
/// is forgotten, nothing is created, and everything goes on when it is back.
#[tokio::test(flavor = "multi_thread")]
async fn an_unplugged_disk_is_not_an_empty_volume() {
    tokio::time::timeout(Duration::from_secs(120), async {
        let mut studio = Studio::open().await;
        studio.write(0, "Audio/music.wav", b"music");
        // As the window does.
        let find = |create| Request::PrepareVolume { disk: None, create };
        let prepared = studio.agents[0].ask(&find(Creation::Preferred)).await;
        assert!(matches!(prepared, Response::Volume { .. }), "{prepared:?}");
        assert_eq!(counts(&studio.sync(0, false).await), (1, 0, 0));
        studio.wait_depot(1).await;
        // The depot told how full its disk is when it connected. The volumes
        // came later: they go with the next heartbeat.
        {
            let state = &studio.server.running.state;
            let safety = banc_server::safety::look(&state.db(), state.now(), None).unwrap();
            let known = |storage: banc_proto::machine::Storage| storage.total > 0;
            let found: Vec<_> = safety
                .machines
                .iter()
                .map(|m| m.storage.map(known))
                .collect();
            assert_eq!(found, [None, None, Some(true)]);
            assert_eq!((safety.total.files, safety.total.copies), (1, [0, 0, 1, 0]));
        }
        studio.stop_depot().await;

        let (volume, away) = (studio.volume(0), studio.dir.path().join("away"));
        std::fs::rename(&volume, &away).unwrap();
        std::fs::create_dir(&volume).unwrap();
        for create in [Creation::Preferred, Creation::OnlyDisk, Creation::Never] {
            let answer = studio.agents[0].ask(&find(create)).await;
            assert!(
                matches!(&answer, Response::Error { code, .. } if code == "volume_missing"),
                "{answer:?}"
            );
        }
        let state = |status| match status {
            Response::Status(status) => status.volume.state,
            other => panic!("{other:?}"),
        };
        let seen = state(studio.agents[0].ask(&Request::Status).await);
        assert_eq!(seen, VolumeState::Missing);
        // Léa asks for the file, which only Paul has with the depot off.
        let hash = banc_blobs::Hash::of(b"music");
        let wanted = studio.dir.path().join("wanted.wav");
        let refused = banc_agent::files::fetch(&studio.agents[1].socket, hash, &wanted).await;
        assert!(refused.is_err());
        assert_eq!(std::fs::read_dir(&volume).unwrap().count(), 0);

        std::fs::remove_dir(&volume).unwrap();
        std::fs::rename(&away, &volume).unwrap();
        let seen = state(studio.agents[0].ask(&Request::Status).await);
        assert_eq!(seen, VolumeState::Ready);
        // Without a synchronization: the service never forgot the file.
        banc_agent::files::fetch(&studio.agents[1].socket, hash, &wanted)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&wanted).unwrap(), b"music");
        assert_eq!(counts(&studio.sync(0, false).await), (0, 0, 0));
        assert_eq!(studio.read(0, "Audio/music.wav"), b"music");
        studio.close().await;
    })
    .await
    .unwrap();
}

#[path = "agent/backups.rs"]
mod backups;
#[path = "agent/clips.rs"]
mod clips;
#[path = "agent/command.rs"]
mod command;
#[path = "agent/consolidate.rs"]
mod consolidate;
#[path = "agent/existing.rs"]
mod existing;
#[path = "agent/folders.rs"]
mod folders;
#[path = "agent/free.rs"]
mod free;
#[path = "agent/keep.rs"]
mod keep;
#[path = "agent/media.rs"]
mod media;
#[path = "agent/notes.rs"]
mod notes;
#[path = "agent/renders.rs"]
mod renders;

fn make_classic(server: &Server) {
    let db = server.running.state.db();
    db.execute("UPDATE projects SET layout = 'classic'", [])
        .unwrap();
}

/// Two workstations with a volume each, and the depot.
struct Studio {
    server: Server,
    dir: tempfile::TempDir,
    /// Paul, Léa, then the depot.
    agents: Vec<Agent>,
    project: Project,
}

impl Studio {
    async fn open() -> Self {
        Self::open_on(Server::start().await).await
    }

    async fn open_on(server: Server) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut agents = Vec::new();
        for (token, name, role) in [
            (1, "paul", MachineRole::Workstation),
            (2, "lea", MachineRole::Workstation),
            (3, "nas", MachineRole::Depot),
        ] {
            let agent = Agent::start(&dir.path().join(name));
            let invite = server.invite_for(token, role);
            let result = agent.ask(&enroll_link(&invite)).await;
            assert!(matches!(result, Response::Status(_)), "{result:?}");
            agent.wait_connection(Connection::Connected).await;
            std::fs::create_dir(dir.path().join(name).join("volume")).unwrap();
            agents.push(agent);
        }
        let mut project = project::create(&agents[0].socket, "Film", None)
            .await
            .unwrap();
        assert_eq!(project.layout, Layout::Numbered);
        // As an older Banc made it: `folders.rs` has the tests of the others.
        make_classic(&server);
        project.layout = Layout::Classic;
        Self {
            server,
            dir,
            agents,
            project,
        }
    }

    fn volume(&self, who: usize) -> PathBuf {
        self.dir.path().join(["paul", "lea"][who]).join("volume")
    }

    fn file(&self, who: usize, path: &str) -> PathBuf {
        self.volume(who).join("Film").join(path)
    }

    fn write(&self, who: usize, path: &str, content: &[u8]) {
        let path = self.file(who, path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    fn read(&self, who: usize, path: &str) -> Vec<u8> {
        std::fs::read(self.file(who, path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    async fn sync(&self, who: usize, originals: bool) -> Report {
        let options = Options {
            originals,
            settle: Duration::from_millis(20),
            quiet: Duration::from_millis(20),
            offload: free::closed(),
            disk: |_| {
                Ok(Space {
                    available: 1 << 50,
                    total: 1 << 50,
                })
            },
            ..Options::default()
        };
        let socket = &self.agents[who].socket;
        let volume = self.volume(who);
        project::sync(socket, &volume, &self.project, &options, |_| {})
            .await
            .unwrap()
    }

    /// Turns the depot off. `Agent::start` on [`Studio::depot`] turns it on.
    async fn stop_depot(&mut self) {
        self.agents.pop().unwrap().stop().await;
    }

    /// For as long as the depot receives files: a slow machine is not an
    /// error, a depot that stops before the end is.
    async fn wait_depot(&self, files: i64) {
        let state = &self.server.running.state;
        let started = std::time::Instant::now();
        let mut held = 0;
        let mut idle = 0;
        while idle < 200 {
            let now = banc_server::catalog::summary(&state.db()).unwrap().at_depot;
            if now == files {
                return;
            }
            idle = if now == held { idle + 1 } else { 0 };
            held = now;
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let elapsed = started.elapsed();
        panic!("the depot stopped at {held} of {files} files, after {elapsed:?}");
    }

    fn depot(&self) -> PathBuf {
        self.dir.path().join("nas")
    }

    /// Everything the machine of `who` keeps outside the volume.
    fn state(&self, who: usize) -> PathBuf {
        self.dir.path().join(["paul", "lea"][who]).join("state")
    }

    /// The private copies of the service, by content.
    fn copies(&self, who: usize) -> Vec<Vec<u8>> {
        let identities = self.state(who).join("identities");
        std::fs::read_dir(identities)
            .unwrap()
            .flat_map(|identity| {
                std::fs::read_dir(identity.unwrap().path().join("store/data")).unwrap()
            })
            .map(|file| std::fs::read(file.unwrap().path()).unwrap())
            .collect()
    }

    async fn register(&self, who: usize, path: &str, content: &[u8]) -> Response {
        let request = Request::Register {
            file: PlacedFile {
                project: "Film".to_owned(),
                path: path.to_owned(),
                hash: banc_blobs::Hash::of(content),
            },
            size: content.len() as u64,
            replaces: None,
        };
        self.agents[who].ask(&request).await
    }

    async fn close(self) {
        for agent in self.agents {
            agent.stop().await;
        }
        self.server.running.shutdown().await.unwrap();
    }
}

fn counts(report: &Report) -> (usize, usize, usize) {
    assert_eq!(report.issues, [], "{report:?}");
    (report.published, report.received, report.on_demand)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_project_is_the_same_on_two_workstations() {
    let studio = Studio::open().await;
    let rush = "Rushes/D01/CamA/A001.mov";
    let proxy = "Rushes/D01/CamA/Proxy/A001.mov";
    let big = vec![7u8; 300_000];
    studio.write(0, rush, &big);
    studio.write(0, proxy, b"proxy");
    studio.write(0, "Audio/Été.wav", b"same");
    studio.write(0, "Media/copy.wav", b"same");
    studio.write(0, "Audio/empty.wav", b"");
    studio.write(0, "Audio/.DS_Store", b"clutter");
    assert_eq!(counts(&studio.sync(0, false).await), (5, 0, 0));
    assert_eq!(counts(&studio.sync(0, false).await), (0, 0, 0));

    // Automatic files arrive, the rush waits for a request.
    let report = studio.sync(1, false).await;
    assert_eq!(counts(&report), (0, 4, 1));
    assert_eq!(report.on_demand_bytes, big.len() as u64);
    assert!(!studio.file(1, rush).exists());
    assert!(studio.file(1, "Exports").is_dir());
    for (path, content) in [
        (proxy, &b"proxy"[..]),
        ("Audio/Été.wav", b"same"),
        ("Media/copy.wav", b"same"),
        ("Audio/empty.wav", b""),
    ] {
        assert_eq!(studio.read(1, path), content, "{path}");
    }
    // Two paths with the same content stay two files.
    studio.write(1, "Audio/Été.wav", b"changed");
    assert_eq!(studio.read(1, "Media/copy.wav"), b"same");

    assert_eq!(counts(&studio.sync(1, true).await), (1, 1, 0));
    assert_eq!(studio.read(1, rush), big);
    assert_eq!(counts(&studio.sync(0, false).await), (0, 1, 0));
    assert_eq!(studio.read(0, "Audio/Été.wav"), b"changed");

    // What a synchronization works with does not stay behind.
    assert!(!studio.file(1, ".banc/tmp").exists());
    let projects = project::list(&studio.agents[1].socket).await.unwrap();
    assert_eq!((projects.len(), projects[0].files), (1, 5));
    studio.close().await;
}

fn size_of(path: &Path) -> u64 {
    let metadata = std::fs::symlink_metadata(path).unwrap();
    if !metadata.is_dir() {
        return metadata.len();
    }
    std::fs::read_dir(path)
        .unwrap()
        .map(|entry| size_of(&entry.unwrap().path()))
        .sum()
}

/// Another content under the same size and date, as a failing disk does.
fn damage(path: &Path) {
    let modified = path.metadata().unwrap().modified().unwrap();
    let mut content = std::fs::read(path).unwrap();
    content[0] ^= 1;
    std::fs::write(path, content).unwrap();
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(modified).unwrap();
}

/// Two people press "Ouvrir dans Resolve" on a project that Resolve does not
/// have yet.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn one_workstation_at_a_time_creates_the_project_of_resolve() {
    let studio = Studio::open().await;
    let settings = Template {
        width: 3840,
        height: 2160,
        frame_rate: FrameRate::F25,
        color: ColorManagement::DavinciYrgb,
        proxy: ProxyFormat::default(),
        details: Color::default(),
        scaling: None,
    };
    {
        let mut db = studio.server.running.state.db();
        banc_server::templates::save(&mut db, 1, "UHD 25p", &settings, NOW)
            .unwrap()
            .unwrap();
    }
    let paul = &studio.agents[0].socket;
    let templates = project::templates(paul).await.unwrap();
    assert_eq!(templates[0].name, "UHD 25p");
    let error = project::create(paul, "Clip", Some(99)).await.unwrap_err();
    assert_eq!(error.code, "template_unknown");
    let project = project::create(paul, "Clip", Some(templates[0].id))
        .await
        .unwrap()
        .id;

    let ask = async |who: usize, request| {
        let answer = studio.agents[who].ask(&Request::Project { request }).await;
        let Response::Project {
            reply: Reply::Resolve { link, template },
        } = answer
        else {
            panic!("{answer:?}");
        };
        assert_eq!(template, Some(settings));
        link
    };
    let open = banc_proto::project::Request::OpenInResolve { project };
    assert_eq!(ask(0, open.clone()).await, ResolveLink::Create);
    let waiting = ask(1, open.clone()).await;
    assert!(matches!(waiting, ResolveLink::Creating { .. }));

    let made = |id: &str| ResolveProject {
        id: id.to_owned(),
        name: "Clip".to_owned(),
    };
    let link = |id| banc_proto::project::Request::LinkResolve {
        project,
        resolve: made(id),
    };
    let first = ResolveLink::Linked {
        project: made("first"),
    };
    assert_eq!(ask(0, link("first")).await, first);
    // Created all the same: the first one stays, and Léa learns it.
    assert_eq!(ask(1, link("second")).await, first);
    assert_eq!(ask(1, open).await, first);

    // Who has it open, told by one and seen by the other.
    let present = async |who: usize, request| {
        let answer = studio.agents[who].ask(&Request::Project { request }).await;
        let Response::Project {
            reply: Reply::Presence { present, .. },
        } = answer
        else {
            panic!("{answer:?}");
        };
        present
            .into_iter()
            .map(|one| one.project)
            .collect::<Vec<_>>()
    };
    let says = |id: Option<&str>| banc_proto::project::Request::Present {
        resolve: id.map(str::to_owned),
        library: None,
    };
    let look = banc_proto::project::Request::Presence;
    assert_eq!(present(0, says(Some("first"))).await, [project]);
    assert_eq!(present(1, look.clone()).await, [project]);
    assert!(present(0, says(None)).await.is_empty());
    assert!(present(1, look).await.is_empty());
    let Response::Status(status) = studio.agents[0].ask(&Request::Status).await else {
        panic!("status expected");
    };
    assert!(status.latency_ms.is_some_and(|ms| ms < 1000));
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_synchronized_project_takes_its_own_size() {
    let studio = Studio::open().await;
    let rush: Vec<u8> = (0..8_000_000u32)
        .map(|i| (i * 31 + i / 997) as u8)
        .collect();
    let rush_path = "Rushes/D01/CamA/A001.mov";
    studio.write(0, rush_path, &rush);
    studio.write(0, "Audio/a.wav", &rush[..4_000_000]);
    assert_eq!(counts(&studio.sync(0, true).await), (2, 0, 0));
    assert_eq!(counts(&studio.sync(1, true).await), (0, 2, 0));
    for who in [0, 1] {
        let used = size_of(&studio.state(who)) + size_of(&studio.volume(who));
        assert!((12_000_000..12_120_000).contains(&used), "{used}");
        assert!(studio.copies(who).is_empty());
    }
    assert_eq!(studio.read(1, rush_path), rush);
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_file_damaged_on_disk_is_reported_and_not_served() {
    let mut studio = Studio::open().await;
    studio.stop_depot().await;
    let rush = "Rushes/D01/CamA/A001.mov";
    studio.write(0, rush, b"a rush");
    assert_eq!(counts(&studio.sync(0, false).await), (1, 0, 0));
    damage(&studio.file(0, rush));

    let report = studio.sync(1, true).await;
    assert_eq!(report.received, 0);
    assert_eq!(report.issues[0].kind, IssueKind::Failed);
    assert!(!studio.file(1, rush).exists());
    // Paul's service noticed: his next synchronizations say so.
    for _ in 0..2 {
        let report = studio.sync(0, false).await;
        assert_eq!(report.published, 0);
        assert_eq!(report.issues.len(), 1, "{report:?}");
        assert_eq!(report.issues[0].kind, IssueKind::Damaged);
    }
    // Repaired, it is shared again without anything else to do.
    studio.write(0, rush, b"a rush");
    assert_eq!(counts(&studio.sync(0, false).await), (0, 0, 0));
    assert_eq!(counts(&studio.sync(1, true).await), (0, 1, 0));
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_service_only_opens_project_files() {
    let studio = Studio::open().await;
    let secret = studio.dir.path().join("secret.wav");
    std::fs::write(&secret, b"secret").unwrap();
    studio.write(0, "Audio/a.wav", b"a");
    std::fs::hard_link(&secret, studio.file(0, "Audio/linked.wav")).unwrap();
    for path in [
        "Audio/linked.wav",
        "Audio/missing.wav",
        "Audio",
        "../../../secret.wav",
        ".banc/index.json",
        secret.to_str().unwrap(),
    ] {
        let answer = studio.register(0, path, b"secret").await;
        let Response::Registered { registration } = &answer else {
            panic!("{path}: {answer:?}");
        };
        assert!(
            matches!(
                registration,
                Registration::Refused { .. } | Registration::Different
            ),
            "{path}: {registration:?}"
        );
    }
    // Someone who does not know the content gets nothing shared.
    let answer = studio.register(0, "Audio/a.wav", b"b").await;
    let registration = Registration::Different;
    assert_eq!(answer, Response::Registered { registration });
    let summary = banc_server::catalog::summary(&studio.server.running.state.db()).unwrap();
    assert_eq!(summary.files, 0);
    studio.close().await;
}

/// The private copies of an older version leave the same way as the one of a
/// hard link that becomes an ordinary file.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_private_copy_goes_only_once_the_project_file_is_verified() {
    let mut studio = Studio::open().await;
    studio.stop_depot().await;
    let (good, bad) = ("Rushes/D01/A001.mov", "Rushes/D01/A002.mov");
    for (path, content) in [(good, b"good rush"), (bad, b"lost rush")] {
        studio.write(0, path, content);
        let link = studio.dir.path().join(content[0].to_string());
        std::fs::hard_link(studio.file(0, path), link).unwrap();
    }
    // Shared all the same, from a copy.
    assert_eq!(counts(&studio.sync(0, false).await), (2, 0, 0));
    assert_eq!(studio.copies(0).len(), 2);
    assert_eq!(counts(&studio.sync(0, false).await), (0, 0, 0));
    assert_eq!(studio.copies(0).len(), 2);

    for content in [b"good rush", b"lost rush"] {
        std::fs::remove_file(studio.dir.path().join(content[0].to_string())).unwrap();
    }
    damage(&studio.file(0, bad));
    let report = studio.sync(0, false).await;
    assert_eq!(report.issues.len(), 1, "{report:?}");
    assert_eq!(
        (report.issues[0].path.as_str(), report.issues[0].kind),
        (bad, IssueKind::Damaged)
    );
    assert_eq!(studio.copies(0), [b"lost rush"]);
    // Both still reach the others, with the published content.
    assert_eq!(counts(&studio.sync(1, true).await), (0, 2, 0));
    assert_eq!(studio.read(1, good), b"good rush");
    assert_eq!(studio.read(1, bad), b"lost rush");
    let hashes = [b"good rush", b"lost rush"].map(|content| banc_blobs::Hash::of(content));
    let request = Request::Held {
        hashes: hashes.to_vec(),
    };
    let holdings = vec![Holding::InPlace, Holding::Copy];
    assert_eq!(
        studio.agents[0].ask(&request).await,
        Response::Held { holdings }
    );
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_revision_replaced_while_the_depot_is_off_still_reaches_it() {
    let mut studio = Studio::open().await;
    studio.stop_depot().await;
    let logo = "Graphics/logo.png";
    studio.write(0, logo, b"first");
    studio.sync(0, false).await;
    studio.sync(1, false).await;
    studio.write(1, logo, b"second");
    assert_eq!(counts(&studio.sync(1, false).await), (1, 0, 0));
    assert_eq!(counts(&studio.sync(0, false).await), (0, 1, 0));
    assert_eq!(studio.read(0, logo), b"second");
    assert_eq!(studio.copies(0), [b"first"]);

    let depot = Agent::start(&studio.depot());
    studio.wait_depot(2).await;
    // The depot has the second one: replacing it costs nothing here.
    studio.write(1, logo, b"third");
    studio.sync(1, false).await;
    assert_eq!(counts(&studio.sync(0, false).await), (0, 1, 0));
    assert_eq!(studio.copies(0), [b"first"]);
    depot.stop().await;
    studio.close().await;
}

/// A version made on a workstation comes back on the other, through the real
/// agents and server. Resolve is the fake one.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_version_goes_from_a_workstation_to_the_other() {
    use banc_resolve::bridge::{Leave, Opening, Order, Target, Watch};
    use banc_resolve::fake::{FakeBridge, Timeline};
    use banc_session::presence::team_library;
    use banc_session::versions::{self, Answer, Step, Workstation};

    let studio = Studio::open().await;
    let mut desks = Vec::new();
    for who in [0, 1] {
        studio.sync(who, false).await;
        let link = br#"{"id":"film","name":"Film","shared":true}"#;
        studio.write(who, ".banc/resolve.json", link);
        let mut bridge = FakeBridge::default();
        let film = bridge.world.open_new("film", "Film");
        if who == 0 {
            film.current_timeline = Some("t1".to_owned());
            film.timelines.push(Timeline {
                id: "t1".to_owned(),
                name: "Montage".to_owned(),
                items: Vec::new(),
            });
        }
        let socket = studio.agents[who].socket.clone();
        let agent = env!("CARGO_BIN_EXE_banc-agent").into();
        let desk = Workstation::new(socket, agent, Box::new(bridge));
        desks.push((desk, studio.volume(who)));
    }
    let (mut lea, lea_volume) = desks.pop().unwrap();
    let (mut paul, paul_volume) = desks.pop().unwrap();
    let work = move || {
        let mut ask = |step| versions::answer(&mut paul, &paul_volume, "Film", step);
        let publish = |comment: &str| Step::Publish {
            comment: comment.to_owned(),
        };
        assert_eq!(ask(publish("Vu")), Answer::Published { number: 1 });
        assert_eq!(ask(publish("")), Answer::Unchanged { number: 1 });

        let mut ask = |step| versions::answer(&mut lea, &lea_volume, "Film", step);
        let Answer::Listed { versions, more, .. } = ask(Step::List { before: None }) else {
            panic!("a list");
        };
        assert_eq!((versions.len(), more), (1, false));
        assert_eq!(versions[0].comment, "Vu");
        let name = "Film (version 1)".to_owned();
        let restored = Answer::Restored { name: name.clone() };
        assert_eq!(ask(Step::Restore { number: 1 }), restored);
        let order = Order {
            library: team_library(),
            target: Target::New { name },
            leave: Leave::Agreed,
        };
        let opened = lea.bridge.open(&order).unwrap();
        assert!(matches!(opened, Opening::Opened { created: false, .. }));
        let watch = Watch {
            timeline: true,
            ..Watch::default()
        };
        let timeline = lea.bridge.observe(&watch).unwrap().timeline;
        assert_eq!(timeline.unwrap().name, "Montage");
    };
    tokio::task::spawn_blocking(work).await.unwrap();
    studio.close().await;
}

/// Runs `banc-agent project`, with a list of paths on its standard input.
async fn project_with_list(
    studio: &Studio,
    args: &[&str],
    list: &[impl serde::Serialize],
) -> Vec<serde_json::Value> {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_banc-agent"));
    command
        .arg("--socket")
        .arg(&studio.agents[1].socket)
        .arg("project")
        .args(args)
        .arg("--volume")
        .arg(studio.volume(1))
        .args(["--", "Film"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped());
    let list = serde_json::to_vec(list).unwrap();
    tokio::task::spawn_blocking(move || {
        let mut child = command.spawn().unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), &list).unwrap();
        let output = child.wait_with_output().unwrap();
        let lines = String::from_utf8(output.stdout).unwrap();
        let lines = lines
            .lines()
            .map(|line| serde_json::from_str(line).unwrap());
        lines.collect()
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn only_the_originals_of_a_timeline_are_fetched() {
    let mut studio = Studio::open().await;
    let rushes = ["A001", "A002", "A003"].map(|name| format!("Rushes/D01/CamA/{name}.mov"));
    for (rush, size) in rushes.iter().zip([1_000, 2_000, 3_000]) {
        studio.write(0, rush, &vec![size as u8; size]);
    }
    studio.sync(0, false).await;
    studio.wait_depot(3).await;

    // Imported on a Mac and on a PC, among more clips than a Windows command
    // line can hold.
    let mut used = vec![
        "/Volumes/Banc/Film/Rushes/D01/CamA/A001.mov".to_owned(),
        r"B:\Film\Rushes\D01\CamA\A002.mov".to_owned(),
        "/Users/lea/Downloads/logo.mov".to_owned(),
    ];
    used.extend((0..2_000).map(|n| format!("/Volumes/Banc/Film/Rushes/D01/never/{n}.mov")));
    let lines = project_with_list(&studio, &["originals"], &used).await;
    let plan = &lines[0]["plan"];
    assert_eq!(plan["files"], serde_json::json!(rushes[..2]), "{lines:?}");
    assert_eq!((&plan["bytes"], &plan["here"]), (&3_000.into(), &0.into()));
    assert_eq!(plan["fits"], true);
    assert_eq!(plan["outside"], serde_json::json!(used[2..3]));
    assert_eq!(plan["unpublished"], serde_json::json!(used[3..]));
    assert!(!studio.file(1, "Rushes").exists(), "only looked");

    // Nobody has the second one any more: the first one comes all the same.
    studio.stop_depot().await;
    std::fs::remove_file(studio.file(0, &rushes[1])).unwrap();
    let mut listed = rushes[..2].to_vec();
    listed.push("Rushes/unknown.mov".to_owned());
    let lines = project_with_list(&studio, &["sync", "--listed"], &listed).await;
    let report = &lines.last().unwrap()["report"];
    assert_eq!(
        (&report["received"], &report["on_demand"]),
        (&1.into(), &1.into())
    );
    let issues = report["issues"].as_array().unwrap();
    let mut missing: Vec<_> = issues.iter().map(|issue| &issue["path"]).collect();
    missing.sort_by_key(|path| path.as_str());
    assert_eq!(missing, [rushes[1].as_str(), "Rushes/unknown.mov"]);
    assert_eq!(studio.read(1, &rushes[0]).len(), 1_000);
    assert!(!studio.file(1, &rushes[2]).exists());

    // What is here is not counted again.
    let lines = project_with_list(&studio, &["originals"], &used[..2]).await;
    let plan = &lines[0]["plan"];
    assert_eq!((&plan["bytes"], &plan["here"]), (&2_000.into(), &1.into()));

    let out = ["../Film/a.mov".to_owned()];
    let lines = project_with_list(&studio, &["sync", "--listed"], &out).await;
    assert_eq!(lines[0]["code"], "bad_request", "{lines:?}");
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn originals_too_large_for_the_disk_are_refused_before_the_download() {
    let studio = Studio::open().await;
    let rush = "Rushes/D01/CamA/A001.mov".to_owned();
    studio.write(0, &rush, b"rush");
    studio.sync(0, false).await;
    // The size only comes from the list of the server.
    studio
        .server
        .running
        .state
        .db()
        .execute("UPDATE blobs SET size = 1125899906842624", [])
        .unwrap();
    let used = ["/Volumes/Banc/Film/Rushes/D01/CamA/A001.mov".to_owned()];
    let lines = project_with_list(&studio, &["originals"], &used).await;
    assert_eq!(lines[0]["plan"]["fits"], false, "{lines:?}");
    let lines = project_with_list(&studio, &["sync", "--listed"], &[rush]).await;
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0]["code"], "project_no_space");
    studio.close().await;
}

/// What the window runs, and the lines it reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_command_line_answers_in_json_lines() {
    let studio = Studio::open().await;
    studio.write(0, "Audio/a.wav", b"a");
    let run = |args: &[&str]| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_banc-agent"));
        command
            .arg("--socket")
            .arg(&studio.agents[0].socket)
            .arg("project")
            .args(args);
        async move {
            let output = tokio::task::spawn_blocking(move || command.output().unwrap())
                .await
                .unwrap();
            let lines: Vec<serde_json::Value> = String::from_utf8(output.stdout)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            (output.status.success(), lines)
        }
    };
    let volume = studio.volume(0);
    let volume = volume.to_str().unwrap();
    let (ok, lines) = run(&["sync", "--volume", volume, "--", "film"]).await;
    assert!(ok, "{lines:?}");
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["type"], "progress");
    assert_eq!(lines[0]["progress"]["path"], "Audio/a.wav");
    assert_eq!(lines[1]["report"]["published"], 1);
    let (ok, lines) = run(&["list"]).await;
    assert!(ok);
    assert_eq!(lines[0]["projects"][0]["name"], "Film");
    let (ok, lines) = run(&["sync", "--volume", volume, "unknown"]).await;
    assert!(!ok);
    assert_eq!(lines[0]["code"], "project_unknown");
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn two_concurrent_changes_give_two_files_everywhere() {
    let studio = Studio::open().await;
    let logo = "Graphics/logo.png";
    studio.write(0, logo, b"first");
    studio.sync(0, false).await;
    studio.sync(1, false).await;
    studio.write(0, logo, b"from paul");
    studio.write(1, logo, b"from lea!");
    assert_eq!(counts(&studio.sync(0, false).await), (1, 0, 0));
    let report = studio.sync(1, false).await;
    assert_eq!(counts(&report), (1, 1, 0));
    assert_eq!(report.conflicts.len(), 1);
    assert_eq!(report.conflicts[0].path, logo);
    let kept = &report.conflicts[0].kept_as;
    assert_eq!(counts(&studio.sync(0, false).await), (0, 1, 0));
    for who in [0, 1] {
        assert_eq!(studio.read(who, logo), b"from paul");
        assert_eq!(studio.read(who, kept), b"from lea!");
    }
    studio.close().await;
}

/// The acceptance test of lot 3.7, then what happens to a retired file on a
/// workstation that has it, on one that was away, and in a timeline.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_replaced_logo_is_restored_then_retired() {
    use banc_proto::project::{Reply, Request as Ask};
    let studio = Studio::open().await;
    let logo = "Graphics/logo.png";
    studio.write(0, logo, b"first");
    studio.sync(0, false).await;
    studio.sync(1, false).await;
    studio.write(1, logo, b"second");
    assert_eq!(counts(&studio.sync(1, false).await), (1, 0, 0));
    studio.wait_depot(2).await;
    assert_eq!(counts(&studio.sync(0, false).await), (0, 1, 0));

    let film = studio.project.clone();
    let lea = studio.agents[1].socket.clone();
    let restored = project::restore(&lea, &film, logo, 1, 2).await.unwrap();
    assert_eq!(restored, (logo.to_owned(), 3));
    for who in [1, 0] {
        assert_eq!(counts(&studio.sync(who, false).await), (0, 1, 0));
        assert_eq!(studio.read(who, logo), b"first");
    }
    let error = project::restore(&lea, &film, logo, 9, 3).await.unwrap_err();
    assert_eq!(error.code, "project_file_unknown");

    // Her disk is unplugged: nothing starts.
    let away = studio.dir.path().join("unplugged");
    std::fs::rename(studio.volume(1), &away).unwrap();
    let error = project::restore(&lea, &film, logo, 2, 3).await.unwrap_err();
    assert_eq!(error.code, "volume_missing");
    std::fs::rename(&away, studio.volume(1)).unwrap();

    // Paul is away: he has the third revision when the fourth is retired.
    studio.write(1, logo, b"fourth");
    studio.sync(1, false).await;
    studio.wait_depot(3).await;
    let retire = |retired| Request::Project {
        request: Ask::Retire {
            project: film.id,
            path: logo.to_owned(),
            revision: 4,
            retired,
        },
    };
    let answer = studio.agents[1].ask(&retire(true)).await;
    let committed = Response::Project {
        reply: Reply::Committed {
            path: logo.to_owned(),
            revision: 4,
        },
    };
    assert_eq!(answer, committed);
    for (who, content) in [(0, &b"first"[..]), (1, b"fourth")] {
        for _ in 0..2 {
            assert_eq!(counts(&studio.sync(who, false).await), (0, 0, 0));
            assert_eq!(studio.read(who, logo), content);
        }
    }
    // The same without its index, as after a new installation.
    std::fs::remove_file(studio.file(0, ".banc/index.json")).unwrap();
    studio.sync(0, false).await;
    assert_eq!(counts(&studio.sync(0, false).await), (0, 0, 0));
    assert_eq!(studio.read(0, logo), b"first");

    // Deleted there, it does not come back, and a timeline names it.
    std::fs::remove_file(studio.file(1, logo)).unwrap();
    assert_eq!(counts(&studio.sync(1, false).await), (0, 0, 0));
    assert!(!studio.file(1, logo).exists());
    let used = [format!("/Volumes/Banc/Film/{logo}")];
    let lines = project_with_list(&studio, &["originals"], &used).await;
    let plan = &lines[0]["plan"];
    assert_eq!(plan["retired"], serde_json::json!([logo]));
    assert_eq!(plan["files"], serde_json::json!([]));

    // Used again: everyone has the last revision.
    assert_eq!(studio.agents[1].ask(&retire(false)).await, committed);
    for who in [0, 1] {
        assert_eq!(counts(&studio.sync(who, false).await), (0, 1, 0));
        assert_eq!(studio.read(who, logo), b"fourth");
    }

    // Changed after it was retired: this is work, and the team gets it.
    studio.agents[1].ask(&retire(true)).await;
    studio.write(0, logo, b"fifth");
    assert_eq!(counts(&studio.sync(0, false).await), (1, 0, 0));
    assert_eq!(counts(&studio.sync(1, false).await), (0, 1, 0));
    assert_eq!(studio.read(1, logo), b"fifth");
    studio.close().await;
}

/// The depot is off and the only workstation that had the content lost it.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_content_that_nobody_has_is_not_restored() {
    let mut studio = Studio::open().await;
    studio.stop_depot().await;
    let logo = "Graphics/logo.png";
    studio.write(0, logo, b"first");
    studio.sync(0, false).await;
    studio.write(0, logo, b"second");
    studio.sync(0, false).await;
    studio.sync(1, false).await;
    let paul = &studio.agents[0].socket;
    let restored = project::restore(paul, &studio.project, logo, 1, 2).await;
    assert_eq!(restored.unwrap_err().code, "project_content_missing");
    let mine = project::list(paul).await.unwrap();
    assert_eq!(mine[0].files, 1);
    for who in [0, 1] {
        assert_eq!(counts(&studio.sync(who, false).await), (0, 0, 0));
        assert_eq!(studio.read(who, logo), b"second");
    }
    studio.close().await;
}

/// The session helper of a workstation, with a Resolve that the test opens
/// and closes.
struct Helper {
    resolve: Arc<AtomicBool>,
    conflicts: Conflicts,
    task: JoinHandle<()>,
}

impl Helper {
    fn start(studio: &Studio, who: usize) -> Self {
        let conflicts = Conflicts::default();
        let resolve = Arc::new(AtomicBool::new(false));
        let mut settings = banc_session::sync::Settings::new(
            studio.agents[who].socket.clone(),
            Some(studio.volume(who)),
            env!("CARGO_BIN_EXE_banc-agent").into(),
            conflicts.clone(),
        );
        settings.check = Duration::from_millis(50);
        let running = resolve.clone();
        settings.resolve = Arc::new(move || Some(running.load(Ordering::SeqCst)));
        Self {
            resolve,
            conflicts,
            task: tokio::spawn(banc_session::sync::run(settings)),
        }
    }

    fn resolve(&self, open: bool) {
        self.resolve.store(open, Ordering::SeqCst);
    }
}

impl Studio {
    async fn close_with(self, helpers: [Helper; 2]) {
        for helper in helpers {
            helper.task.abort();
        }
        self.close().await;
    }
}

async fn eventually(what: &str, done: impl Fn() -> bool) {
    for _ in 0..600 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never happened: {what}");
}

/// The project on both workstations, and their session helpers.
async fn two_helpers() -> (Studio, Helper, Helper) {
    let studio = Studio::open().await;
    studio.sync(0, false).await;
    studio.sync(1, false).await;
    let (paul, lea) = (Helper::start(&studio, 0), Helper::start(&studio, 1));
    (studio, paul, lea)
}

impl Studio {
    fn has(&self, who: usize, path: &str, content: &[u8]) -> bool {
        std::fs::read(self.file(who, path)).is_ok_and(|read| read == content)
    }

    /// What the window reads about the last synchronization.
    fn last_sync(&self, who: usize) -> serde_json::Value {
        serde_json::from_slice(&self.read(who, ".banc/last.json")).unwrap()
    }
}

/// Nobody runs a command: Resolve opens and closes, and the files follow.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn files_follow_while_resolve_is_open() {
    let (studio, paul, lea) = two_helpers().await;
    // Léa works. Paul opens Resolve with a new file: it reaches her through
    // a notice, long before the next round.
    lea.resolve(true);
    studio.write(0, "Audio/opening.wav", b"opening");
    studio.write(0, "Exports/v1.mov", b"may still be rendering");
    paul.resolve(true);
    eventually("the first file", || {
        studio.has(1, "Audio/opening.wav", b"opening")
    })
    .await;
    eventually("the record of Paul", || {
        studio.last_sync(0)["report"]["issues"][0]["kind"] == "busy"
    })
    .await;
    let waiting = &studio.last_sync(0)["report"]["issues"][0]["path"];
    assert_eq!(waiting, "Exports/v1.mov");

    // What Paul did since goes out when he closes Resolve.
    studio.write(0, "Audio/closing.wav", b"closing");
    paul.resolve(false);
    eventually("the last file", || {
        studio.has(1, "Audio/closing.wav", b"closing")
    })
    .await;
    studio.close_with([paul, lea]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_conflict_without_a_command_is_announced() {
    let (studio, paul, lea) = two_helpers().await;
    let logo = "Graphics/logo.png";
    studio.write(0, logo, b"from paul");
    studio.sync(0, false).await;
    studio.write(1, logo, b"from lea!");
    lea.resolve(true);
    eventually("the conflict", || lea.conflicts.waiting() == [logo]).await;
    assert!(studio.has(1, logo, b"from paul"));
    assert_eq!(studio.last_sync(1)["conflicts"][0]["path"], logo);
    lea.conflicts.clear();
    assert!(lea.conflicts.waiting().is_empty());
    studio.close_with([paul, lea]).await;
}

/// Resolve stays closed everywhere. The notice of the server is enough, and
/// without one nothing is looked at.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn files_arrive_while_resolve_is_closed() {
    let (studio, paul, lea) = two_helpers().await;
    studio.write(0, "Audio/away.wav", b"away");
    studio.sync(0, false).await;
    eventually("the file of the notice", || {
        studio.has(1, "Audio/away.wav", b"away")
    })
    .await;
    // At rest again: a file added by hand waits for the next occasion.
    tokio::time::sleep(Duration::from_secs(4)).await;
    studio.write(1, "Audio/quiet.wav", b"quiet");
    tokio::time::sleep(Duration::from_secs(8)).await;
    assert!(!studio.file(0, "Audio/quiet.wav").exists());
    lea.resolve(true);
    eventually("the file added at rest", || {
        studio.has(0, "Audio/quiet.wav", b"quiet")
    })
    .await;
    studio.close_with([paul, lea]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn waiting_for_a_change_ends_with_the_change_or_with_the_agent() {
    let studio = Studio::open().await;
    let lea = &studio.agents[1];
    let Response::Changes { position, projects } =
        lea.ask(&Request::NextChange { after: None }).await
    else {
        panic!("a position expected");
    };
    assert_eq!(projects, None);
    let wait = Request::NextChange {
        after: Some(position),
    };
    studio.write(0, "Audio/a.wav", b"a");
    let (answer, _) = tokio::join!(lea.ask(&wait), studio.sync(0, false));
    let Response::Changes { position, projects } = answer else {
        panic!("{answer:?}");
    };
    assert_eq!(projects, Some(vec![studio.project.id]));

    // The author hears nothing of its own work. A stopping agent does not
    // wait for those who wait.
    let socket = lea.socket.clone();
    let waiting = tokio::spawn(async move {
        let mut stream = banc_platform::local::connect(&socket).await.unwrap();
        let wait = Request::NextChange {
            after: Some(position),
        };
        control::write_frame(&mut stream, &wait).await.unwrap();
        control::read_frame::<_, Response>(&mut stream).await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!waiting.is_finished());
    studio.close().await;
    // An agent that waited for them would have cut them without an answer.
    assert!(matches!(
        waiting.await.unwrap(),
        Ok(Some(Response::Changes { .. }))
    ));

    let dir = tempfile::tempdir().unwrap();
    let alone = Agent::start(dir.path());
    let answer = alone.ask(&Request::NextChange { after: None }).await;
    assert_eq!(error_code(&answer), "not_enrolled");
    alone.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_damaged_rush_and_a_foreign_folder_are_reported_not_shared() {
    let studio = Studio::open().await;
    let rush = "Rushes/D01/CamA/A001.mov";
    studio.write(0, rush, b"rush");
    studio.sync(0, false).await;
    // Paul has no second copy any more: the good one is on the depot.
    studio.wait_depot(1).await;
    studio.write(0, rush, b"damaged");
    studio.write(0, "Audio/nul.wav", b"x");
    let report = studio.sync(0, false).await;
    let mut kinds: Vec<_> = report
        .issues
        .iter()
        .map(|issue| (issue.path.as_str(), issue.kind))
        .collect();
    kinds.sort_by_key(|(path, _)| path.to_owned());
    assert_eq!(
        kinds,
        [
            ("Audio/nul.wav", IssueKind::BadName),
            (rush, IssueKind::Damaged)
        ]
    );
    assert_eq!(report.published, 0);
    studio.sync(1, true).await;
    assert_eq!(studio.read(1, rush), b"rush");

    // The folder of another project, on a server with the same numbers.
    let mut other = studio.project.clone();
    other.uid = "other".to_owned();
    let socket = &studio.agents[0].socket;
    let options = Options::default();
    let error = project::sync(socket, &studio.volume(0), &other, &options, |_| {})
        .await
        .unwrap_err();
    assert_eq!(error.code, "project_folder_taken");
    let unplugged = studio.dir.path().join("unplugged");
    let error = project::sync(socket, &unplugged, &studio.project, &options, |_| {})
        .await
        .unwrap_err();
    assert_eq!(error.code, "volume_missing");
    assert!(!unplugged.exists());
    let error = project::create(socket, "FILM", None).await.unwrap_err();
    assert_eq!(error.code, "project_name_taken");
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn window_diagnostics_reach_the_vps_through_the_agent_and_relay() {
    use banc_platform::logging::capture::{self, Record};
    use banc_proto::diagnostics::{Code, Event};

    let server = Server::start_relay_only().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = Agent::start(dir.path());
    agent.ask(&enroll_link(&server.invite(1))).await;
    agent.wait_connection(Connection::Connected).await;
    let event: Event = serde_json::from_str(
        r#"{"component":"window","code":"window_opened","level":"debug",
        "build":[1,2,3],"line":1,"at_ms":2,"run":3,"seq":4,"dropped":0}"#,
    )
    .unwrap();
    let (tx, rx) = capture::channel();
    tx.send(Record {
        machine: None,
        event,
    })
    .await
    .unwrap();
    drop(tx);
    capture::forward(rx, agent.socket.clone()).await;
    let state = &server.running.state;
    let mut received = false;
    for _ in 0..100 {
        let journal = banc_server::diagnostics::read(state, &Default::default()).unwrap();
        if let Some(row) = journal.events.first() {
            assert_eq!(row.machine_id, Some(server.machines()[0].id));
            assert_eq!(row.event.code, Code::WindowOpened);
            received = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(received);
    agent.stop().await;
    server.running.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn offline_diagnostics_survive_both_processes_restarting() {
    use banc_platform::logging::capture::{self, Record};
    use banc_proto::diagnostics::Event;

    let server = Server::start().await;
    let dir = tempfile::tempdir().unwrap();
    let agent = Agent::start(dir.path());
    agent.ask(&enroll_link(&server.invite(1))).await;
    agent.wait_connection(Connection::Connected).await;
    let machine = server.machines().remove(0);
    let addr = server.running.iroh_addrs()[0];
    let path = server.dir.path().join("data");
    let config = ServerConfig::parse(
        &format!("data_dir = '{}'\npublic_url = \"http://localhost:8080\"\n[http]\nlisten = \"127.0.0.1:0\"\n\
                  [iroh]\naddress_discovery = \"off\"\nlisten = \"{addr}\"\npublic_addrs = [\"{addr}\"]\n[relay]\nenabled = false\n", path.display()),
        server.dir.path()).unwrap();
    server.running.shutdown().await.unwrap();
    agent.wait_connection(Connection::Connecting).await;
    let event: Event = serde_json::from_str(
        r#"{"component":"session","code":"restart_failed","level":"error",
        "build":[1,2,3],"line":2,"at_ms":200,"run":54,"seq":1,"dropped":0}"#,
    )
    .unwrap();
    let (tx, rx) = capture::channel();
    tx.send(Record {
        machine: None,
        event,
    })
    .await
    .unwrap();
    drop(tx);
    capture::forward(rx, agent.socket.clone()).await;
    let outbox = dir
        .path()
        .join("state/identities")
        .join(&machine.public_key)
        .join("diagnostics.json");
    // Stop immediately after local acceptance, without waiting for a save.
    agent.stop().await;
    assert!(outbox.is_file());
    let running = server::start(&config, Arc::new(|| NOW)).await.unwrap();
    let agent = Agent::start(dir.path());
    agent.wait_connection(Connection::Connected).await;
    for _ in 0..100 {
        if std::fs::read(&outbox).is_ok_and(|bytes| bytes == b"[]") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(std::fs::read(&outbox).unwrap(), b"[]");
    let journal = banc_server::diagnostics::read(&running.state, &Default::default()).unwrap();
    assert_eq!(journal.events.len(), 1);
    assert_eq!(journal.events[0].event, event);
    assert_eq!(journal.events[0].machine_id, Some(machine.id));
    agent.stop().await;
    running.shutdown().await.unwrap();
}
