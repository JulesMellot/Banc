//! The way to the shared library end to end: a real server, real agents and
//! a TCP server in the place of PostgreSQL, which CI does not have.

#![cfg(test)]

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use banc_agent::install::{Fonts, Places};
use banc_agent::{tunnel, Config};
use banc_platform::paths::ResolveDirs;
use banc_platform::secrets::SecretStore;
use banc_proto::control;
use banc_proto::invite::{Invite, InviteToken};
use banc_proto::keys::{Fingerprint, SecretKey};
use banc_proto::local::{Connection, InviteInput, Request, Response, TunnelState};
use banc_proto::machine::{Inventory, MachineRole, PersonRole};
use banc_server::config::Config as ServerConfig;
use banc_server::server::{self, Running};
use banc_server::store;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const NOW: i64 = 1_800_000_000;
const GREETING: &[u8] = b"library:";

/// Stands in for PostgreSQL: waits for the client to speak, greets it, then
/// sends back what it gets.
struct Database {
    address: SocketAddr,
    open: Arc<AtomicUsize>,
}

struct Counted(Arc<AtomicUsize>);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Database {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let open = Arc::new(AtomicUsize::new(0));
        let counter = open.clone();
        tokio::spawn(async move {
            while let Ok((mut tcp, _)) = listener.accept().await {
                counter.fetch_add(1, Ordering::SeqCst);
                let counted = Counted(counter.clone());
                tokio::spawn(async move {
                    let _counted = counted;
                    let (mut read, mut write) = tcp.split();
                    let mut first = [0];
                    if read.read_exact(&mut first).await.is_ok() {
                        let _ = write.write_all(GREETING).await;
                        let _ = write.write_all(&first).await;
                        let _ = tokio::io::copy(&mut read, &mut write).await;
                    }
                });
            }
        });
        Self { address, open }
    }

    async fn wait_open(&self, expected: usize) {
        until(&format!("{expected} connections to the database"), || {
            self.open.load(Ordering::SeqCst) == expected
        })
        .await;
    }
}

async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..400 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("never: {what}");
}

/// The configuration stays the same when the server starts again.
struct Server {
    dir: tempfile::TempDir,
    config: ServerConfig,
    running: Running,
    admin_key: SecretKey,
}

impl Server {
    async fn start(postgres: Option<SocketAddr>, relay_only: bool) -> Self {
        Self::with_password(postgres, relay_only, false).await
    }

    /// With `password`, the library waits for [`Server::password_file`].
    async fn with_password(postgres: Option<SocketAddr>, relay_only: bool, password: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let http = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let (http_port, udp_port) = (
            http.local_addr().unwrap().port(),
            udp.local_addr().unwrap().port(),
        );
        drop((http, udp));
        let public_addrs = if relay_only {
            String::new()
        } else {
            format!("\"127.0.0.1:{udp_port}\"")
        };
        let collaboration = postgres.map_or(String::new(), |address| {
            let file = if password {
                "password_file = \"password\"\n"
            } else {
                ""
            };
            format!("[collaboration]\npostgres = \"{address}\"\n{file}")
        });
        let text = format!(
            "data_dir = '{}'\npublic_url = \"http://localhost:{http_port}\"\n\
             [http]\nlisten = \"127.0.0.1:{http_port}\"\n\
             [iroh]\naddress_discovery = \"off\"\nlisten = \"127.0.0.1:{udp_port}\"\npublic_addrs = [{public_addrs}]\n\
             [relay]\nenabled = {relay_only}\nlisten = \"127.0.0.1:0\"\n{collaboration}",
            dir.path().join("data").display()
        );
        let config = ServerConfig::parse(&text, dir.path()).unwrap();
        let running = server::start(&config, Arc::new(|| NOW)).await.unwrap();
        let admin_key = SecretKey::generate();
        {
            let mut db = running.state.db();
            store::create_admin(&db, "jules", "hash", NOW).unwrap();
            store::set_admin_key(&mut db, &admin_key.public(), 1, NOW).unwrap();
        }
        Self {
            dir,
            config,
            running,
            admin_key,
        }
    }

    fn password_file(&self) -> PathBuf {
        self.dir.path().join("password")
    }

    async fn restart(self) -> Self {
        self.running.shutdown().await.unwrap();
        // The last tasks of the old server release its UDP port a little
        // later. A real server is a new process.
        for _ in 0..100 {
            if let Ok(running) = server::start(&self.config, Arc::new(|| NOW)).await {
                return Self { running, ..self };
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the server does not start again");
    }

    fn join_link(&self, token: u8, role: MachineRole) -> String {
        let token = InviteToken::from_bytes([token; 32]);
        let new = store::NewInvite {
            token_hash: &banc_server::auth::token_hash(token.as_bytes()),
            user_name: "Léa",
            person_role: PersonRole::Editor,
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
        .link()
    }

    /// As the web admin does it.
    fn revoke(&self, name: &str) {
        let machine = store::list_machines(&self.running.state.db())
            .unwrap()
            .into_iter()
            .find(|machine| machine.name == name)
            .unwrap();
        let key = store::revoke_machine(&self.running.state.db(), machine.id, 1, NOW)
            .unwrap()
            .unwrap();
        self.running.state.connections.disconnect(&key);
    }

    async fn stop(self) {
        self.running.shutdown().await.unwrap();
        drop(self.dir);
    }
}

struct Agent {
    _dir: tempfile::TempDir,
    task: JoinHandle<anyhow::Result<()>>,
    stop: oneshot::Sender<()>,
    socket: PathBuf,
    library: SocketAddr,
    resolve: Arc<AtomicBool>,
}

fn places(root: &Path) -> Places {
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

impl Agent {
    /// Joins the team under `name`, with Resolve closed.
    async fn join(server: &Server, name: &str, token: u8, role: MachineRole) -> Self {
        // Two agents on one machine: a port each, instead of 127.0.0.2:5432.
        let library = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let check = Duration::from_millis(50);
        Self::join_on(server, name, token, role, library, check).await
    }

    /// A workstation that carries the connections between Resolves.
    async fn join_linked(server: &Server, name: &str, token: u8) -> Self {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let library = free.local_addr().unwrap();
        drop(free);
        let check = Duration::from_millis(50);
        let role = MachineRole::Workstation;
        Self::join_with(server, name, token, role, library, check, true).await
    }

    /// The same with the port of the library and the time between two looks.
    async fn join_on(
        server: &Server,
        name: &str,
        token: u8,
        role: MachineRole,
        library: SocketAddr,
        check: Duration,
    ) -> Self {
        Self::join_with(server, name, token, role, library, check, false).await
    }

    async fn join_with(
        server: &Server,
        name: &str,
        token: u8,
        role: MachineRole,
        library: SocketAddr,
        check: Duration,
        collaborators: bool,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let resolve = Arc::new(AtomicBool::new(false));
        let socket = banc_platform::local::endpoint_in(dir.path(), "agent");
        let config = Config {
            state_dir: dir.path().join("state"),
            secrets: SecretStore::in_dir(dir.path().join("state/secrets")),
            socket: socket.clone(),
            inventory: Arc::new(Inventory::default),
            places: places(dir.path()),
            resolve_open: Arc::new(|| false),
            launcher: Arc::new(|_, _, _| Ok(0)),
            package_retry: Duration::from_secs(60),
            volume: Arc::new(banc_agent::volume::Folder(dir.path().join("volume"))),
            update: None,
            program: None,
            tunnel: tunnel::Settings {
                address: library,
                resolve: {
                    let resolve = resolve.clone();
                    Arc::new(move || Some(resolve.load(Ordering::SeqCst)))
                },
                check,
                collaborators,
            },
        };
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(banc_agent::run(config, async {
            let _ = stopped.await;
        }));
        let agent = Self {
            _dir: dir,
            task,
            stop,
            socket,
            library,
            resolve,
        };
        let request = Request::Enroll {
            invite: InviteInput::Link {
                link: server.join_link(token, role),
            },
            name: Some(name.to_owned()),
        };
        let answer = agent.ask(&request).await;
        assert!(matches!(answer, Response::Status(_)), "{answer:?}");
        agent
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

    async fn tunnel(&self) -> TunnelState {
        match self.ask(&Request::Status).await {
            Response::Status(status) => status.tunnel,
            other => panic!("status expected: {other:?}"),
        }
    }

    async fn wait_tunnel(&self, expected: TunnelState) {
        let mut state = TunnelState::Unknown;
        for _ in 0..400 {
            state = self.tunnel().await;
            if state == expected {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the tunnel is {state:?}, not {expected:?}");
    }

    async fn wait_connected(&self) {
        for _ in 0..400 {
            if let Response::Status(status) = self.ask(&Request::Status).await {
                if status.enrollment.unwrap().connection == Connection::Connected {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("never connected");
    }

    /// The password, or the code of the refusal.
    async fn password(&self) -> Result<String, String> {
        match self.ask(&Request::LibraryPassword).await {
            Response::LibraryPassword { password } => Ok(password.reveal().to_owned()),
            Response::Error { code, .. } => Err(code),
            other => panic!("password expected: {other:?}"),
        }
    }

    fn set_resolve(&self, running: bool) {
        self.resolve.store(running, Ordering::SeqCst);
    }

    /// A connection as Resolve would make one, used once.
    async fn open(&self) -> TcpStream {
        let mut tcp = TcpStream::connect(self.library).await.unwrap();
        tcp.write_all(b"?").await.unwrap();
        let mut answer = [0; GREETING.len() + 1];
        within(tcp.read_exact(&mut answer)).await.unwrap();
        assert_eq!(answer, *b"library:?");
        tcp
    }

    async fn is_closed(&self) -> bool {
        TcpStream::connect(self.library).await.is_err()
    }

    /// The port may listen for Resolve, but nothing answers.
    async fn is_refused(&self) -> bool {
        let Ok(mut tcp) = TcpStream::connect(self.library).await else {
            return true;
        };
        let _ = tcp.write_all(b"?").await;
        assert_cut(&mut tcp).await;
        true
    }

    async fn stop(self) {
        let _ = self.stop.send(());
        self.task.await.unwrap().unwrap();
    }
}

async fn within<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(20), future)
        .await
        .expect("too long")
}

async fn exchange(tcp: &mut TcpStream, message: &[u8]) {
    tcp.write_all(message).await.unwrap();
    let mut answer = vec![0; message.len()];
    within(tcp.read_exact(&mut answer)).await.unwrap();
    assert_eq!(answer, message);
}

/// Waits without connecting: that would count as a knock. Each look takes the
/// port for an instant, and an agent that tries then only does again at its
/// next check. `false`: nothing listens.
async fn is_listening_soon(address: SocketAddr) -> bool {
    for _ in 0..200 {
        if TcpListener::bind(address).await.is_err() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    false
}

async fn assert_cut(tcp: &mut TcpStream) {
    let mut byte = [0];
    let read = within(tcp.read(&mut byte)).await;
    assert!(matches!(read, Ok(0) | Err(_)), "{read:?}");
}

/// Accepted, then reset: the reset may even come before `connect` returns.
async fn assert_reset(address: SocketAddr) {
    match TcpStream::connect(address).await {
        Ok(mut tcp) => assert_cut(&mut tcp).await,
        Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_workstations_reach_the_library_until_one_is_revoked() {
    let database = Database::start().await;
    let server = Server::start(Some(database.address), false).await;
    let lea = Agent::join(&server, "lea", 1, MachineRole::Workstation).await;
    let tom = Agent::join(&server, "tom", 2, MachineRole::Workstation).await;

    // Nothing while Resolve is closed.
    lea.wait_tunnel(TunnelState::WaitingForResolve).await;
    assert!(lea.is_refused().await);
    assert_eq!(database.open.load(Ordering::SeqCst), 0);

    lea.set_resolve(true);
    tom.set_resolve(true);
    lea.wait_tunnel(TunnelState::Open).await;
    tom.wait_tunnel(TunnelState::Open).await;
    let (mut a, mut b) = (lea.open().await, tom.open().await);
    exchange(&mut a, b"from lea").await;
    exchange(&mut b, b"from tom").await;
    database.wait_open(2).await;

    // The server stops: everything is cut, then comes back by itself.
    let server = server.restart().await;
    assert_cut(&mut a).await;
    assert_cut(&mut b).await;
    database.wait_open(0).await;
    let (mut a, mut b) = (lea.open().await, tom.open().await);
    exchange(&mut a, b"lea again").await;
    exchange(&mut b, b"tom again").await;

    // Revoked: the open connection is cut and the port closes. The other
    // workstation does not notice.
    server.revoke("lea");
    assert_cut(&mut a).await;
    database.wait_open(1).await;
    exchange(&mut b, b"still here").await;
    lea.wait_tunnel(TunnelState::Off).await;
    assert!(lea.is_closed().await);

    // Resolve closes: so does the way.
    tom.set_resolve(false);
    tom.wait_tunnel(TunnelState::WaitingForResolve).await;
    assert_cut(&mut b).await;
    assert!(tom.is_refused().await);
    database.wait_open(0).await;

    lea.stop().await;
    tom.stop().await;
    server.stop().await;
}

/// Like a Resolve whose first port was taken: on the next free one of its
/// window. The system also gives these ports to outgoing connections, those of
/// the other tests for example.
async fn listen_as_resolve(first_port: u16) -> TcpListener {
    let ports = banc_proto::collaborators::window(first_port);
    for _ in 0..100 {
        for port in ports.clone().skip(1) {
            match TcpListener::bind(("127.0.0.1", port)).await {
                Ok(listener) => return listener,
                Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::AddrInUse),
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no free port in {ports:?}");
}

/// Resolve's own ports, which this test alone uses on a machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_resolves_of_two_workstations_reach_each_other() {
    use banc_proto::collaborators::{address, first_port, is_pushed, window};

    let addresses = [address(1).unwrap(), address(2).unwrap()];
    // macOS would need an administrator.
    if !banc_platform::loopback::is_present(addresses[1].into()) {
        return;
    }
    let database = Database::start().await;
    let server = Server::start(Some(database.address), false).await;
    let lea = Agent::join_linked(&server, "lea", 1).await;
    let tom = Agent::join_linked(&server, "tom", 2).await;
    let machines = store::list_machines(&server.running.state.db()).unwrap();
    let before = usize::from(is_pushed(machines[0].os));
    let port = first_port(machines[1].os, before).unwrap();
    let resolve = listen_as_resolve(port).await;
    let theirs = SocketAddr::from((addresses[1], resolve.local_addr().unwrap().port()));

    // Nothing for the colleagues while Resolve is closed.
    lea.wait_tunnel(TunnelState::WaitingForResolve).await;
    assert!(TcpStream::connect(theirs).await.is_err());

    lea.set_resolve(true);
    lea.wait_tunnel(TunnelState::Open).await;
    lea.open().await;
    assert!(is_listening_soon(theirs).await, "nothing on {theirs}");
    // Tom does not have the library: his Resolve is not bothered.
    assert_reset(theirs).await;
    let nobody = tokio::time::timeout(Duration::from_millis(200), resolve.accept()).await;
    assert!(nobody.is_err());

    tom.set_resolve(true);
    tom.wait_tunnel(TunnelState::Open).await;
    let _library = tom.open().await;
    // Until lea has heard of it.
    let mut link = None;
    for _ in 0..100 {
        let Ok(mut tcp) = TcpStream::connect(theirs).await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let accepted = tokio::time::timeout(Duration::from_millis(200), resolve.accept()).await;
        if let Ok(accepted) = accepted {
            let (mut there, from) = accepted.unwrap();
            assert_eq!(from.ip(), IpAddr::from(addresses[0]), "seen as lea");
            // Tom's Resolve speaks first.
            there.write_all(b"hello").await.unwrap();
            let mut hello = [0; 5];
            within(tcp.read_exact(&mut hello)).await.unwrap();
            assert_eq!(&hello, b"hello");
            link = Some((tcp, there));
            break;
        }
    }
    let (mut tcp, mut there) = link.expect("never carried");

    // Closed at the end of a project: refused at once.
    assert_reset((addresses[1], port).into()).await;
    assert!(!window(port).contains(&(port + 4)));

    // Out of the team: the link is cut, and Tom's agent takes no other.
    server.revoke("lea");
    assert_cut(&mut tcp).await;
    assert_cut(&mut there).await;
    lea.wait_tunnel(TunnelState::Off).await;
    assert!(TcpStream::connect(theirs).await.is_err());

    lea.stop().await;
    tom.stop().await;
    server.stop().await;
}

/// A workstation whose agent would ignore the revocation: the server alone
/// cuts the tunnel, and refuses the next one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_server_does_not_need_the_agent_to_cut_a_tunnel() {
    use iroh::endpoint::{presets, ConnectionError};

    let database = Database::start().await;
    let server = Server::start(Some(database.address), false).await;
    let lea = Agent::join(&server, "lea", 1, MachineRole::Workstation).await;
    lea.wait_tunnel(TunnelState::WaitingForResolve).await;
    let secrets = SecretStore::in_dir(lea._dir.path().join("state/secrets"));
    let key = banc_agent::state::load_key(&secrets).unwrap().unwrap();
    lea.stop().await;

    let endpoint = |key: SecretKey| async {
        iroh::Endpoint::builder(presets::Minimal)
            .secret_key(key)
            .relay_mode(iroh::RelayMode::Disabled)
            .bind()
            .await
            .unwrap()
    };
    let mut addr = iroh::EndpointAddr::new(server.running.endpoint_id);
    for socket in server.running.iroh_addrs() {
        addr = addr.with_ip_addr(socket);
    }
    let refused = |reason: ConnectionError, code: u32| match reason {
        ConnectionError::ApplicationClosed(closed) => {
            assert_eq!(closed.error_code.into_inner(), u64::from(code));
        }
        other => panic!("{other:?}"),
    };

    // A key that never enrolled gets nothing.
    let stranger = endpoint(SecretKey::generate()).await;
    let connection = stranger
        .connect(addr.clone(), banc_tunnel::ALPN)
        .await
        .unwrap();
    refused(
        within(connection.closed()).await,
        control::close::UNKNOWN_MACHINE,
    );

    let member = endpoint(key).await;
    let connection = member
        .connect(addr.clone(), banc_tunnel::ALPN)
        .await
        .unwrap();
    let (mut send, mut recv) = connection.open_bi().await.unwrap();
    send.write_all(b"?").await.unwrap();
    let mut status = [0];
    within(recv.read_exact(&mut status)).await.unwrap();
    assert_eq!(status, [banc_tunnel::Status::Connected as u8]);
    database.wait_open(1).await;

    server.revoke("lea");
    refused(within(connection.closed()).await, control::close::REVOKED);
    database.wait_open(0).await;
    let connection = member.connect(addr, banc_tunnel::ALPN).await.unwrap();
    refused(
        within(connection.closed()).await,
        control::close::UNKNOWN_MACHINE,
    );
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_relay_is_enough() {
    let database = Database::start().await;
    let server = Server::start(Some(database.address), true).await;
    assert!(server.running.state.server_info().direct_addrs.is_empty());
    let lea = Agent::join(&server, "lea", 1, MachineRole::Workstation).await;
    lea.set_resolve(true);
    lea.wait_tunnel(TunnelState::Open).await;
    let mut tcp = lea.open().await;
    exchange(&mut tcp, b"through the relay").await;
    lea.stop().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resolve_finds_its_library_at_its_very_start() {
    let database = Database::start().await;
    let server = Server::start(Some(database.address), false).await;
    let mut ready = None;
    for id in 1..=5 {
        let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let library = free.local_addr().unwrap();
        drop(free);
        // Nobody looks for Resolve again during this test.
        let check = Duration::from_secs(3600);
        let role = MachineRole::Workstation;
        let lea = Agent::join_on(&server, "lea", id, role, library, check).await;
        lea.wait_tunnel(TunnelState::WaitingForResolve).await;
        if is_listening_soon(library).await {
            ready = Some(lea);
            break;
        }
        // Our look, or another program, had the port when the agent tried.
        lea.stop().await;
    }
    let lea = ready.expect("the agent never listens");

    lea.set_resolve(true);
    let mut tcp = lea.open().await;
    exchange(&mut tcp, b"first try").await;
    lea.wait_tunnel(TunnelState::Open).await;
    lea.stop().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_port_already_taken_is_reported_then_used_once_free() {
    let database = Database::start().await;
    let server = Server::start(Some(database.address), false).await;
    let other = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (library, check) = (other.local_addr().unwrap(), Duration::from_millis(50));
    let role = MachineRole::Workstation;
    let lea = Agent::join_on(&server, "lea", 1, role, library, check).await;
    // Nobody needs it yet.
    lea.wait_tunnel(TunnelState::WaitingForResolve).await;
    lea.set_resolve(true);
    lea.wait_tunnel(TunnelState::PortTaken).await;
    drop(other);
    lea.wait_tunnel(TunnelState::Open).await;
    lea.open().await;
    lea.stop().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_database_that_is_down_is_reported() {
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = free.local_addr().unwrap();
    drop(free);
    let server = Server::start(Some(address), false).await;
    let lea = Agent::join(&server, "lea", 1, MachineRole::Workstation).await;
    lea.set_resolve(true);
    lea.wait_tunnel(TunnelState::Open).await;
    let mut tcp = TcpStream::connect(lea.library).await.unwrap();
    tcp.write_all(b"?").await.unwrap();
    assert_cut(&mut tcp).await;
    lea.wait_tunnel(TunnelState::DatabaseUnreachable).await;
    lea.stop().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_tunnel_without_a_database_nor_on_a_depot() {
    let without = Server::start(None, false).await;
    let database = Database::start().await;
    let with = Server::start(Some(database.address), false).await;
    let lea = Agent::join(&without, "lea", 1, MachineRole::Workstation).await;
    let nas = Agent::join(&with, "nas", 1, MachineRole::Depot).await;
    for agent in [lea, nas] {
        // Held here: an agent that tried to open it would say `PortTaken`.
        let _held = TcpListener::bind(agent.library).await.unwrap();
        agent.set_resolve(true);
        // Longer than several checks.
        for _ in 0..20 {
            assert_eq!(agent.tunnel().await, TunnelState::Off);
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        agent.stop().await;
    }
    without.stop().await;
    with.stop().await;
}

/// The database's container starts after the server and the workstations.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_library_turned_on_later_reaches_connected_workstations() {
    let database = Database::start().await;
    let server = Server::with_password(Some(database.address), false, true).await;
    let lea = Agent::join(&server, "lea", 1, MachineRole::Workstation).await;
    lea.set_resolve(true);
    lea.wait_connected().await;
    assert_eq!(lea.tunnel().await, TunnelState::Off);
    assert_eq!(lea.password().await, Err("library_unavailable".to_owned()));

    std::fs::write(server.password_file(), "first\n").unwrap();
    lea.wait_tunnel(TunnelState::Open).await;
    lea.open().await;
    lea.stop().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_password_goes_to_workstations_of_the_team_only() {
    let database = Database::start().await;
    let server = Server::with_password(Some(database.address), false, true).await;
    std::fs::write(server.password_file(), "first\n").unwrap();
    let lea = Agent::join(&server, "lea", 1, MachineRole::Workstation).await;
    let nas = Agent::join(&server, "nas", 2, MachineRole::Depot).await;
    lea.wait_connected().await;
    nas.wait_connected().await;
    assert_eq!(lea.password().await.as_deref(), Ok("first"));
    assert_eq!(nas.password().await, Err("library_unavailable".to_owned()));

    // Generated again: no restart needed.
    std::fs::write(server.password_file(), "second\n").unwrap();
    assert_eq!(lea.password().await.as_deref(), Ok("second"));
    // Nothing of it stays with the agent.
    for (path, content) in contents(lea._dir.path()).await {
        let found = content.windows(6).any(|part| part == b"second");
        assert!(!found, "{}", path.display());
    }

    server.revoke("lea");
    lea.wait_tunnel(TunnelState::Off).await;
    assert!(lea.password().await.is_err());
    lea.stop().await;
    nas.stop().await;
    server.stop().await;
}

/// Every file of the folder. The agent is running: when a file is renamed
/// between the listing and the reading, everything is read again.
async fn contents(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    for _ in 0..100 {
        let mut files = Vec::new();
        match read_all(dir, &mut files) {
            Ok(()) => return files,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(error) => panic!("{error}"),
        }
    }
    panic!("the agent's files never stay in place");
}

fn read_all(dir: &Path, files: &mut Vec<(PathBuf, Vec<u8>)>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            read_all(&entry.path(), files)?;
        } else if kind.is_file() {
            files.push((entry.path(), std::fs::read(entry.path())?));
        }
    }
    Ok(())
}

#[test]
fn resolve_is_told_the_address_the_agent_listens_on() {
    use banc_proto::library::{ADDRESS, PORT};
    let told = SocketAddr::new(ADDRESS.parse().unwrap(), PORT);
    assert_eq!(told, banc_tunnel::LOCAL_ADDR);
}
