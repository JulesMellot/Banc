//! The day a team changes its version of Resolve, from the signed date to the
//! last workstation: real agents, a real depot, a TCP server in the place of
//! PostgreSQL, and installers that only pretend.

use std::net::SocketAddr;

use banc_agent::tunnel;
use banc_backup::Library;
use banc_proto::local::TunnelState;
use banc_proto::manifest::NextResolve;
use banc_proto::packages::InstallerPhase;
use banc_proto::project;
use banc_proto::switchover::{Standing, Step};
use banc_server::backup;
use banc_server::switchover::rules::Failure;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::resolve::{required, Station};
use super::*;

/// The date of the change. In the past for the workstations, which look at
/// the real time. The server has a clock of its own here.
const AT: i64 = 1_790_000_000;
const OLD: &str = "20.3";

struct Team {
    server: Server,
    dir: tempfile::TempDir,
}

struct Desk {
    name: &'static str,
    station: Station,
    agent: Agent,
    library: SocketAddr,
    running: Arc<AtomicBool>,
}

/// Sends back what it gets.
async fn database() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut read, mut write) = tcp.split();
                let _ = tokio::io::copy(&mut read, &mut write).await;
            });
        }
    });
    address
}

impl Team {
    async fn new() -> Self {
        let postgres = database().await;
        let server = Server::start_with(&format!(
            "[collaboration]\npostgres = \"{postgres}\"\npassword_file = \"password\"\n\
             backups_dir = \"dumps\"\ndump_request = \"request\"\n"
        ))
        .await;
        std::fs::create_dir(server.dir.path().join("dumps")).unwrap();
        std::fs::write(server.dir.path().join("password"), "secret\n").unwrap();
        server.clock.store(AT - 3600, Ordering::Relaxed);
        let team = Self {
            server,
            dir: tempfile::tempdir().unwrap(),
        };
        team.manifest(1, Some(OLD), None);
        team
    }

    fn manifest(&self, version: u64, resolve: Option<&str>, next: Option<NextResolve>) {
        let manifest = Manifest {
            version,
            resolve: resolve.map(|version| RequiredResolve {
                version: version.to_owned(),
                ..RequiredResolve::default()
            }),
            resolve_next: next,
            packages: Vec::new(),
            limits: Default::default(),
        };
        let signed = SignedManifest::sign(&self.server.admin_key, &manifest).unwrap();
        self.server.send(version, &signed);
    }

    fn plan(&self) {
        let next = NextResolve {
            at: AT,
            resolve: required(vec![self.server.zipped_installer()]),
        };
        self.manifest(2, Some(OLD), Some(next));
    }

    async fn depot(&self) -> Agent {
        let agent = Agent::start(&self.dir.path().join("nas"));
        if let Response::Status(status) = agent.ask(&Request::Status).await {
            if status.enrollment.is_none() {
                self.enroll(&agent, "nas", 99, MachineRole::Depot).await;
            }
        }
        agent.wait_connection(Connection::Connected).await;
        agent
    }

    async fn enroll(&self, agent: &Agent, name: &str, token: u8, role: MachineRole) {
        let request = Request::Enroll {
            invite: InviteInput::Link {
                link: self.server.invite_for(token, role).link(),
            },
            name: Some(name.to_owned()),
        };
        let answer = agent.ask(&request).await;
        assert!(matches!(answer, Response::Status(_)), "{answer:?}");
    }

    /// A new workstation, Resolve closed.
    async fn joins(&self, name: &'static str, token: u8, resolve: &str) -> Desk {
        let desk = self.starts(name, Station::new(Some(resolve)));
        let role = MachineRole::Workstation;
        self.enroll(&desk.agent, name, token, role).await;
        desk.agent.wait_connection(Connection::Connected).await;
        desk
    }

    fn starts(&self, name: &'static str, station: Station) -> Desk {
        let library = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let running = Arc::new(AtomicBool::new(false));
        let mut config = station.config(&self.dir.path().join(name));
        let (seen, open) = (running.clone(), running.clone());
        config.resolve_open = Arc::new(move || open.load(Ordering::SeqCst));
        config.tunnel = tunnel::Settings {
            address: library,
            resolve: Arc::new(move || Some(seen.load(Ordering::SeqCst))),
            check: Duration::from_millis(50),
            collaborators: false,
        };
        Desk {
            name,
            station,
            agent: Agent::run(config),
            library,
            running,
        }
    }

    fn report(&self, desk: &Desk) -> Option<WorkstationReport> {
        let db = self.server.running.state.db();
        let machines = store::list_machines(&db).unwrap();
        let id = machines.iter().find(|row| row.name == desk.name)?.id;
        let mut reports = store::machine_packages(&db).unwrap().into_iter();
        Some(reports.find(|line| line.machine_id == id)?.report)
    }

    async fn wait(&self, desk: &Desk, what: &str, done: impl Fn(&WorkstationReport) -> bool) {
        for _ in 0..600 {
            if self.report(desk).is_some_and(|report| done(&report)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never: {what} for {}, {:?}", desk.name, self.report(desk));
    }

    async fn wait_standing(&self, desk: &Desk, what: &str, done: impl Fn(&Standing) -> bool) {
        self.wait(desk, what, |report| {
            report.switchover.as_ref().is_some_and(&done)
        })
        .await;
    }

    /// The step, and what stands in the way of the backup.
    fn step(&self) -> (Option<Step>, Option<Failure>) {
        let change = banc_server::switchover::latest(&self.server.running.state).unwrap();
        let failure = change.as_ref().and_then(|change| change.failure);
        (change.map(|change| change.step()), failure)
    }

    fn moves(&self, seconds: i64) {
        self.server.clock.fetch_add(seconds, Ordering::Relaxed);
        self.server.running.state.switchover.look();
    }

    /// Time goes by on the server, a second at each look.
    async fn wait_step(&self, expected: Step) {
        for _ in 0..400 {
            if self.step().0 == Some(expected) {
                return;
            }
            self.moves(1);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the change never reaches {expected:?}: {:?}", self.step());
    }

    /// What the container of PostgreSQL does when the server asks.
    async fn dump(&self) {
        let folder = self.server.dir.path();
        // The server does not ask in the second of the closing.
        self.moves(5);
        eventually("the request for a backup", || {
            folder.join("request").exists()
        })
        .await;
        self.moves(1);
        let now = self.server.clock.load(Ordering::Relaxed);
        let name = format!("{}.backup", banc_backup::dates::format(now));
        std::fs::write(folder.join("partial"), b"PGDMP").unwrap();
        std::fs::rename(folder.join("partial"), folder.join("dumps").join(name)).unwrap();
        std::fs::remove_file(folder.join("request")).unwrap();
    }
}

impl Desk {
    fn opens_resolve(&self) {
        self.running.store(true, Ordering::SeqCst);
    }

    fn quits_resolve(&self) {
        self.running.store(false, Ordering::SeqCst);
    }

    /// One connection, as Resolve makes several.
    async fn try_library(&self) -> Option<TcpStream> {
        let mut tcp = TcpStream::connect(self.library).await.ok()?;
        speak(&mut tcp).await.then_some(tcp)
    }

    async fn enters(&self) -> TcpStream {
        for _ in 0..600 {
            if let Some(tcp) = self.try_library().await {
                return tcp;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("{} never gets into the library", self.name);
    }

    /// Resolve is open, tries, and does not get in.
    async fn is_held(&self) {
        for _ in 0..600 {
            assert!(self.try_library().await.is_none(), "{} got in", self.name);
            if let Response::Status(status) = self.agent.ask(&Request::Status).await {
                if status.tunnel == TunnelState::Held {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("{} is not told that the library is closed", self.name);
    }

    async fn installs(&self, team: &Team) {
        team.wait(self, "the installer of the new version", |report| {
            report.resolve_mismatch
                && report.resolve_required.as_deref() == Some("21.1")
                && report
                    .resolve_installer
                    .as_ref()
                    .is_some_and(|installer| installer.phase == InstallerPhase::Ready)
        })
        .await;
        assert_eq!(self.station.launches(), 0, "nobody clicked");
        self.agent.ask(&Request::InstallResolve).await;
        team.wait(self, "the new version", |report| !report.resolve_mismatch)
            .await;
        assert_eq!(self.station.launches(), 1);
    }

    /// As the session helper does once a minute.
    async fn says_the_library_is_open(&self) {
        let installed = self.station.installed.lock().unwrap().clone();
        let request = Request::Project {
            request: project::Request::Present {
                resolve: None,
                library: installed,
            },
        };
        let answer = self.agent.ask(&request).await;
        assert!(matches!(answer, Response::Project { .. }), "{answer:?}");
    }
}

async fn speak(tcp: &mut TcpStream) -> bool {
    let mut byte = [0];
    let answer = async {
        tcp.write_all(b"?").await?;
        tcp.read_exact(&mut byte).await
    };
    let answered = tokio::time::timeout(Duration::from_secs(20), answer).await;
    matches!(answered, Ok(Ok(_)))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_team_changes_its_version_from_the_date_to_the_last_workstation() {
    let team = Team::new().await;
    let depot = team.depot().await;
    let paul = team.joins("paul", 1, "20.3.1").await;
    let tom = team.joins("tom", 2, "20.3.1").await;
    // This one did not wait.
    let zoe = team.joins("zoe", 3, "21.1.0").await;
    // And this one is off from the start to the end.
    let lea = team.joins("lea", 4, "20.3.1").await;
    lea.agent.stop().await;

    // Before the date: everyone works, and the installer is already there.
    team.plan();
    for desk in [&paul, &tom] {
        team.wait_standing(desk, "the installer in advance", |change| change.ready)
            .await;
        let report = team.report(desk).unwrap();
        assert!(!report.resolve_mismatch, "{report:?}");
        assert_eq!(report.resolve_required.as_deref(), Some(OLD));
        assert_eq!(report.resolve_installer, None, "nothing to install yet");
    }
    let refused = paul.agent.ask(&Request::InstallResolve).await;
    assert!(!matches!(refused, Response::Error { .. }), "{refused:?}");
    paul.opens_resolve();
    let mut open = paul.enters().await;
    zoe.opens_resolve();
    zoe.is_held().await;
    assert_eq!(team.step(), (Some(Step::Planned), None));

    // The date: Paul may finish, nobody else gets in.
    team.moves(3600);
    team.wait_step(Step::Closing).await;
    team.wait_standing(&paul, "the closing", |change| change.step == Step::Closing)
        .await;
    tom.opens_resolve();
    tom.is_held().await;
    let mut second = paul.enters().await;
    team.moves(3600);
    assert!(speak(&mut open).await && speak(&mut second).await);
    assert_eq!(team.step().0, Some(Step::Closing), "nobody is cut");

    // He quits. Without a backup made after that, nothing opens.
    std::fs::write(
        team.server.dir.path().join("dumps/20260101T000000Z.backup"),
        b"PGDMP before",
    )
    .unwrap();
    drop((open, second));
    paul.quits_resolve();
    team.moves(60);
    team.wait_step(Step::BackingUp).await;
    paul.opens_resolve();
    paul.is_held().await;
    team.moves(5);
    let reason = || team.step().1 == Some(Failure::NoDump);
    eventually("the wait for a backup of the closed library", reason).await;
    assert_eq!(
        team.report(&paul).unwrap().resolve_required.as_deref(),
        Some(OLD)
    );
    paul.quits_resolve();
    tom.quits_resolve();

    team.dump().await;
    team.wait_step(Step::Open).await;
    let good = backup::last_good(&team.server.running.state.db())
        .unwrap()
        .unwrap();
    assert!(matches!(good.library, Library::Included { .. }), "{good:?}");

    // Now the new version is the right one, and still a click away.
    team.wait(&zoe, "the right version", |report| !report.resolve_mismatch)
        .await;
    paul.installs(&team).await;
    tom.installs(&team).await;
    let changed = |desk: &Desk| desk.station.installed.lock().unwrap().clone();
    assert_eq!(changed(&paul).as_deref(), Some("21.1.0"));

    // One upgrades the library, the others wait for it by name.
    paul.opens_resolve();
    let mut open = paul.enters().await;
    team.wait_step(Step::Upgrading).await;
    tom.opens_resolve();
    tom.is_held().await;
    let waits = |change: &Standing| change.waits_for.as_deref() == Some("paul");
    team.wait_standing(&tom, "the turn of the other", waits)
        .await;
    team.wait_standing(&paul, "its own turn", |change| {
        change.step == Step::Upgrading && change.waits_for.is_none()
    })
    .await;
    paul.says_the_library_is_open().await;
    team.wait_step(Step::Done).await;
    tom.enters().await;
    zoe.enters().await;
    assert!(speak(&mut open).await);

    // A week later, the last one: held until it has the new version.
    team.moves(7 * 24 * 3600);
    let lea = team.starts("lea", lea.station);
    lea.agent.wait_connection(Connection::Connected).await;
    lea.opens_resolve();
    lea.is_held().await;
    lea.quits_resolve();
    lea.installs(&team).await;
    lea.opens_resolve();
    lea.enters().await;

    // The admin publishes the new version as the only one.
    team.manifest(3, Some("21.1"), None);
    for desk in [&paul, &tom, &zoe, &lea] {
        team.wait(desk, "the last manifest", |report| {
            report.manifest_version == Some(3) && report.switchover.is_none()
        })
        .await;
        assert!(!team.report(desk).unwrap().resolve_mismatch);
        desk.enters().await;
    }
    for desk in [paul, tom, zoe, lea] {
        desk.agent.stop().await;
    }
    depot.stop().await;
    team.server.running.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn without_the_depot_the_library_opens_again_on_its_version() {
    let mut team = Team::new().await;
    let paul = team.joins("paul", 1, "20.3.1").await;
    team.plan();
    team.wait_standing(&paul, "the date", |change| change.ready)
        .await;
    team.moves(3700);
    paul.opens_resolve();
    // No depot: nobody is even asked to close.
    drop(paul.enters().await);
    team.moves(3600);
    paul.enters().await;
    assert_eq!(team.step(), (Some(Step::Planned), None));
    paul.quits_resolve();

    // One joins, and the change begins by itself.
    let depot = team.depot().await;
    team.moves(120);
    team.wait_step(Step::BackingUp).await;

    // The server starts again in the middle: still closed.
    team.server.running.shutdown().await.unwrap();
    team.server.running = {
        let mut tries = 0;
        loop {
            let clock = team.server.clock.clone();
            let clock = Arc::new(move || clock.load(Ordering::Relaxed));
            match server::start(&team.server.config, clock).await {
                Ok(running) => break running,
                Err(error) if tries == 100 => panic!("{error:#}"),
                Err(_) => tries += 1,
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    paul.agent.wait_connection(Connection::Connected).await;
    assert_eq!(team.step().0, Some(Step::BackingUp));
    paul.opens_resolve();
    paul.is_held().await;

    // The depot goes away for good. After an hour and a half, people work.
    depot.stop().await;
    eventually("the depot is off", || {
        let state = &team.server.running.state;
        let machines = store::list_machines(&state.db()).unwrap();
        let nas = machines.iter().find(|row| row.name == "nas").unwrap();
        !state
            .connections
            .is_connected(&nas.public_key.parse().unwrap())
    })
    .await;
    team.dump().await;
    let reason = || team.step().1 == Some(Failure::DepotOffline);
    eventually("the backup without a depot", reason).await;
    assert_eq!(team.step().0, Some(Step::BackingUp));
    team.moves(90 * 60);
    team.wait_step(Step::Planned).await;
    assert_eq!(team.step().1, Some(Failure::DepotOffline));
    paul.enters().await;

    // Nothing begins again without the admin, even with the depot back.
    let depot = team.depot().await;
    paul.quits_resolve();
    team.moves(3600);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(team.step().0, Some(Step::Planned));
    let report = team.report(&paul).unwrap();
    assert!(!report.resolve_mismatch, "{report:?}");
    assert_eq!(paul.station.launches(), 0);

    paul.agent.stop().await;
    depot.stop().await;
    team.server.running.shutdown().await.unwrap();
}
