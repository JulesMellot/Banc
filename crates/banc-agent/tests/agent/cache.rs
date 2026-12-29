//! The cache of the server: the others have the files of a workstation that
//! is off, and nothing leaves before the depot has it.

use banc_agent::project::free::Reason;
use banc_agent::project::hand_over::{self, State};
use banc_blobs::transfer;
use banc_proto::cache::Amount;
use banc_proto::control::{close, read_frame, write_frame};
use banc_proto::local::Content;
use banc_server::{cache, traffic};

use super::*;

const RUSH: &str = "Rushes/D01/CamA/A001.mov";
const PROXY: &str = "Rushes/D01/CamA/Proxy/A001.mov";
const MUSIC: &str = "Audio/a.wav";
const QUOTA: &str = "[cache]\nquota_gb = 1\n";
const DAY: i64 = 24 * 3600;

impl Studio {
    pub(super) async fn with_cache() -> Self {
        Self::open_on(Server::start_with(QUOTA).await).await
    }

    async fn hand_over(&self, who: usize) -> hand_over::Report {
        let options = Options {
            settle: Duration::from_millis(20),
            quiet: Duration::from_millis(20),
            ..Options::default()
        };
        let volume = self.volume(who);
        let socket = &self.agents[who].socket;
        hand_over::hand_over(socket, &volume, &options, |_| {})
            .await
            .unwrap()
    }

    pub(super) fn cached(&self) -> cache::Summary {
        cache::summary(&self.server.running.state).unwrap()
    }

    pub(super) async fn sweep(&self) {
        let state = &self.server.running.state;
        state.cache.as_ref().unwrap().sweep(state).await.unwrap();
    }

    pub(super) async fn start_depot(&mut self) {
        let agent = Agent::start(&self.depot());
        agent.wait_connection(Connection::Connected).await;
        self.agents.push(agent);
    }

    /// The server stops and starts again on the same data.
    pub(super) async fn restart_server(self) -> Self {
        self.restart_after(|| {}).await
    }

    /// The same, with something done while it is stopped.
    pub(super) async fn restart_after(mut self, stopped: impl FnOnce()) -> Self {
        let Server {
            dir,
            running,
            admin_key,
            config,
            clock,
        } = self.server;
        running.shutdown().await.unwrap();
        stopped();
        let running = run_server(&config, &clock).await;
        self.server = Server {
            dir,
            running,
            admin_key,
            config,
            clock,
        };
        for agent in &self.agents {
            wait_services(agent).await;
        }
        self
    }

    /// The project is archived: its files have no reason to stay here.
    fn put_away(&self) {
        let db = self.server.running.state.db();
        db.execute("UPDATE projects SET archived_at = 1", [])
            .unwrap();
    }

    pub(super) fn cache_files(&self) -> usize {
        let folder = self.server.dir.path().join("data").join("cache");
        ["blobs", "data", "partial"]
            .iter()
            .map(|name| std::fs::read_dir(folder.join(name)).unwrap().count())
            .sum()
    }
}

/// Until the agent reaches the server again.
async fn wait_services(agent: &Agent) {
    for _ in 0..200 {
        if matches!(
            agent.ask(&Request::HandOver).await,
            Response::HandOver { .. }
        ) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the agent did not come back");
}

fn amount(files: u64, bytes: u64) -> Amount {
    Amount { files, bytes }
}

/// The whole story: Paul publishes and leaves, Léa works with the depot off,
/// the depot catches up from the cache alone, and only then a file can go.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_cache_covers_a_workstation_that_leaves_until_the_depot_has_it() {
    let mut studio = Studio::with_cache().await;
    studio.stop_depot().await;
    studio.write(0, PROXY, &[1; 100_000]);
    studio.write(0, MUSIC, b"music");
    studio.write(0, RUSH, b"rush");
    let report = studio.hand_over(0).await;
    assert_eq!(report.state, State::Ready, "{report:?}");
    assert_eq!(report.sent, amount(2, 100_005));
    assert_eq!(report.left.cached, amount(2, 100_005));
    // The rush waits for the depot on its workstation.
    assert_eq!(report.left.for_depot, amount(1, 4));
    assert_eq!((studio.cached().files, studio.cached().waiting), (2, 2));
    studio.agents.remove(0).stop().await;
    // From now on, Léa is the first of the agents.
    let lea = |studio: &Studio| studio.agents[0].socket.clone();
    let volume = studio.volume(1);

    let options = Options {
        settle: Duration::from_millis(20),
        quiet: Duration::from_millis(20),
        ..Options::default()
    };
    let project = studio.project.clone();
    let synced = project::sync(&lea(&studio), &volume, &project, &options, |_| {}).await;
    assert_eq!(counts(&synced.unwrap()), (0, 2, 1));
    assert_eq!(studio.read(1, PROXY), [1; 100_000]);

    // The cache is no copy: not for a card, and not to free some space.
    let content = Content {
        hash: banc_blobs::Hash::of(b"music"),
        size: 5,
    };
    let request = Request::AtDepot {
        files: vec![content],
        wait_ms: 5000,
    };
    let answer = studio.agents[0].ask(&request).await;
    assert!(
        matches!(&answer, Response::AtDepot { held } if held[..] == [Some(false)]),
        "{answer:?}"
    );
    let closed = banc_agent::project::free::Options {
        settle: Duration::ZERO,
        resolve: || Some(false),
    };
    let plan =
        banc_agent::project::free::plan(&lea(&studio), &volume, &project, &closed, |_| {}).await;
    let plan = plan.unwrap();
    assert!(plan.files.is_empty(), "{plan:?}");
    assert!(plan.kept.iter().all(|kept| kept.reason == Reason::NoDepot));

    // Months go by without the depot: nothing leaves.
    studio.server.clock.fetch_add(90 * DAY, Ordering::Relaxed);
    studio.sweep().await;
    assert_eq!(studio.cached().files, 2);

    // Nobody but the cache is there when the depot comes back.
    studio.agents.remove(0).stop().await;
    studio.start_depot().await;
    studio.wait_depot(2).await;
    assert_eq!((studio.cached().files, studio.cached().waiting), (2, 0));
    // The catalog says that the depot has them. It is off, and proves
    // nothing.
    studio.stop_depot().await;
    studio.sweep().await;
    assert_eq!(studio.cached().files, 2);
    studio.start_depot().await;
    // People work on this project: its files stay while there is room.
    studio.sweep().await;
    assert_eq!(studio.cached().files, 2);
    studio.put_away();
    studio.sweep().await;
    assert_eq!((studio.cached().files, studio.cache_files()), (0, 0));
    // Two files for Léa and two for the depot, all from the VPS.
    let month = studio.cached().month;
    assert_eq!((month.direct, month.relayed), (0, 0));
    assert!(studio.cached().outbound > 0);
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn without_a_quota_nothing_changes() {
    let mut studio = Studio::open().await;
    studio.stop_depot().await;
    studio.write(0, MUSIC, b"music");
    assert_eq!(counts(&studio.sync(0, false).await), (1, 0, 0));
    let report = studio.hand_over(0).await;
    assert_eq!(report.state, State::CacheOff, "{report:?}");
    assert_eq!(report.left.waiting, amount(1, 5));
    assert_eq!(report.sent, amount(0, 0));
    assert!(!studio.server.dir.path().join("data").join("cache").exists());
    assert_eq!(studio.cached(), cache::Summary::default());
    // The server does not even speak the protocols of the cache.
    for alpn in [banc_proto::cache::ALPN, transfer::ALPN] {
        assert!(stranger(&studio.server, alpn).await.is_err());
    }
    // Paul is there: Léa fetches from him, as before.
    assert_eq!(counts(&studio.sync(1, false).await), (0, 1, 0));
    // Once the depot has everything, there is nothing left to send.
    studio.start_depot().await;
    studio.wait_depot(1).await;
    assert_eq!(studio.hand_over(0).await.state, State::Ready);
    studio.close().await;
}

/// A connection from a machine that never joined the team, and its endpoint:
/// dropping it would close the connection from here.
async fn stranger(
    server: &Server,
    alpn: &[u8],
) -> anyhow::Result<(iroh::Endpoint, iroh::endpoint::Connection)> {
    let endpoint = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(iroh::RelayMode::Disabled)
        .bind()
        .await?;
    let mut address = iroh::EndpointAddr::new(server.running.endpoint_id);
    for direct in server.running.iroh_addrs() {
        address = address.with_ip_addr(direct);
    }
    let connected = endpoint.connect(address, alpn);
    let connection = tokio::time::timeout(Duration::from_secs(10), connected).await??;
    Ok((endpoint, connection))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_stranger_gets_nothing_from_the_cache() {
    let server = Server::start_with(QUOTA).await;
    for alpn in [banc_proto::cache::ALPN, transfer::ALPN] {
        let (_endpoint, connection) = stranger(&server, alpn).await.unwrap();
        let reason = tokio::time::timeout(Duration::from_secs(10), connection.closed()).await;
        let iroh::endpoint::ConnectionError::ApplicationClosed(closed) = reason.unwrap() else {
            panic!("closed by the server");
        };
        assert_eq!(
            closed.error_code.into_inner(),
            u64::from(close::UNKNOWN_MACHINE)
        );
    }
    server.running.shutdown().await.unwrap();
}

/// The depot answers directly: it takes the files itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_depot_within_reach_leaves_the_cache_empty() {
    let studio = Studio::with_cache().await;
    for i in 0..5u8 {
        studio.write(0, &format!("Audio/{i}.wav"), &[i; 1000]);
    }
    studio.sync(0, false).await;
    studio.wait_depot(5).await;
    studio.sync(0, false).await;
    assert_eq!(studio.cached().files, 0);
    // Léa has three machines to choose from, and none of them is the VPS.
    studio.sync(1, false).await;
    let state = &studio.server.running.state;
    for _ in 0..100 {
        let total = {
            let db = state.db();
            let month = traffic::month(&db, state.now()).unwrap();
            traffic::total(&db, month).unwrap()
        };
        assert_eq!((total.cached, total.relayed), (0, 0));
        // Once by the depot, once by Léa.
        if total.direct == 10_000 {
            return studio.close().await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the traffic was never reported");
}

/// Paul has the file and so does the cache: the direct source gives it.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_direct_source_that_works_is_never_replaced() {
    let mut studio = Studio::with_cache().await;
    studio.stop_depot().await;
    studio.write(0, MUSIC, &[4; 20_000_000]);
    assert_eq!(studio.hand_over(0).await.state, State::Ready);
    studio.sync(1, false).await;
    assert_eq!(studio.cached().month.cached, 0);

    // Paul renders: he stays a source that sends nothing, and the cache
    // takes over.
    studio.write(0, "Audio/b.wav", b"another");
    assert_eq!(studio.hand_over(0).await.state, State::Ready);
    let busy = |seconds| Request::Busy { seconds };
    studio.agents[0].ask(&busy(60)).await;
    assert_eq!(counts(&studio.sync(1, false).await), (0, 1, 0));
    assert_eq!(studio.read(1, "Audio/b.wav"), b"another");

    // And sends nothing to the cache either.
    studio.write(0, "Audio/c.wav", b"third");
    let report = studio.hand_over(0).await;
    assert_eq!(report.state, State::Rendering, "{report:?}");
    studio.agents[0].ask(&busy(0)).await;
    assert_eq!(studio.hand_over(0).await.state, State::Ready);
    studio.close().await;
}

/// A file damaged on the disk of the VPS is not spread, and does not stay.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_damaged_file_of_the_cache_reaches_nobody() {
    let mut studio = Studio::with_cache().await;
    studio.stop_depot().await;
    studio.write(0, MUSIC, &[4; 300_000]);
    assert_eq!(studio.hand_over(0).await.state, State::Ready);
    let hash = banc_blobs::Hash::of(&[4; 300_000]);
    let folder = studio.server.dir.path().join("data").join("cache");
    damage(&folder.join("data").join(hash.to_string()));
    let paul = studio.agents.remove(0);
    paul.stop().await;

    let options = Options::default();
    let volume = studio.volume(1);
    let socket = studio.agents[0].socket.clone();
    let sync = || project::sync(&socket, &volume, &studio.project, &options, |_| {});
    let report = sync().await.unwrap();
    assert_eq!((report.received, report.issues.len()), (0, 1), "{report:?}");
    assert!(!studio.file(1, MUSIC).exists());
    assert_eq!((studio.cached().files, studio.cache_files()), (0, 0));

    // Paul is back, and gives it.
    let paul = Agent::start(&studio.dir.path().join("paul"));
    paul.wait_connection(Connection::Connected).await;
    assert_eq!(sync().await.unwrap().received, 1);
    paul.stop().await;
    studio.close().await;
}

/// The server restarts in the middle of a reception, which goes on from
/// there.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_reception_goes_on_after_a_restart_of_the_server() {
    const SIZE: usize = 200_000_000;
    let mut studio = Studio::with_cache().await;
    studio.stop_depot().await;
    let content: Vec<u8> = (0..SIZE).map(|i| (i * 31 + i / 997) as u8).collect();
    studio.write(0, MUSIC, &content);
    studio.sync(0, false).await;
    let hash = banc_blobs::Hash::of(&content);
    let folder = studio.server.dir.path().join("data").join("cache");
    let progress = folder.join("partial").join(format!("{hash}.json"));
    for _ in 0..4000 {
        if progress.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(progress.exists(), "the synchronization sends it by itself");
    let studio = studio.restart_server().await;
    let row = studio.cached();
    assert_eq!((row.files, row.waiting), (1, 1));
    let report = studio.hand_over(0).await;
    assert_eq!(report.state, State::Ready, "{report:?}");
    let kept = std::fs::read(folder.join("data").join(hash.to_string()));
    assert!(kept.unwrap() == content);
    studio.close().await;
}

/// The agents name the file they want by hash. One the catalog does not know,
/// or that the workstation may not send, is refused before a byte.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_server_refuses_what_a_workstation_has_no_right_to_send() {
    let mut studio = Studio::with_cache().await;
    studio.stop_depot().await;
    studio.write(0, RUSH, b"rush");
    studio.write(0, "Exports/film.mov", b"export");
    studio.sync(0, false).await;
    // An agent that would lie: a key of the team, and offers of its own.
    let (endpoint, server) = studio.impostor().await;
    let connection = endpoint
        .connect(server, banc_proto::cache::ALPN)
        .await
        .unwrap();
    for content in [&b"rush"[..], b"export", b"unknown"] {
        let (mut send, mut recv) = connection.open_bi().await.unwrap();
        let offer = banc_proto::cache::Offer {
            hash: banc_blobs::Hash::of(content),
            size: content.len() as u64,
        };
        write_frame(&mut send, &offer).await.unwrap();
        let verdict: Option<banc_proto::cache::Verdict> = read_frame(&mut recv).await.unwrap();
        assert_eq!(verdict, Some(banc_proto::cache::Verdict::NotAllowed));
    }
    assert_eq!((studio.cached().files, studio.cache_files()), (0, 0));
    studio.close().await;
}

impl Studio {
    /// An endpoint with a key of the team, that announces nothing.
    async fn impostor(&self) -> (iroh::Endpoint, iroh::EndpointAddr) {
        let key = SecretKey::generate();
        self.server
            .running
            .state
            .db()
            .execute(
                "UPDATE machines SET public_key = ?1, revoked_at = NULL WHERE role = 'depot'",
                [key.public().as_bytes()],
            )
            .unwrap();
        self.server
            .running
            .state
            .db()
            .execute("UPDATE machines SET role = 'workstation'", [])
            .unwrap();
        let endpoint = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
            .secret_key(key)
            .relay_mode(iroh::RelayMode::Disabled)
            .bind()
            .await
            .unwrap();
        let mut address = iroh::EndpointAddr::new(self.server.running.endpoint_id);
        for direct in self.server.running.iroh_addrs() {
            address = address.with_ip_addr(direct);
        }
        (endpoint, address)
    }
}

/// The copy of the depot is damaged before the file left the cache: it
/// proves nothing, and the cache repairs it.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_damaged_file_of_the_depot_is_repaired_from_the_cache() {
    let mut studio = Studio::with_cache().await;
    studio.stop_depot().await;
    studio.write(0, MUSIC, b"music");
    assert_eq!(studio.hand_over(0).await.state, State::Ready);
    studio.start_depot().await;
    studio.wait_depot(1).await;
    // Paul leaves. `damage_at_depot` counts three machines.
    studio.agents.remove(0).stop().await;
    let other = Agent::start(&studio.dir.path().join("elsewhere"));
    studio.agents.insert(0, other);

    let data = studio.damage_at_depot(b"music").await;
    // Nothing keeps it here any more, but the proof of the depot is missing.
    studio.put_away();
    studio.sweep().await;
    for _ in 0..200 {
        if std::fs::read(&data).is_ok_and(|content| content == b"music") {
            studio.wait_depot(1).await;
            // Asked again, the depot now proves it.
            studio.sweep().await;
            assert_eq!(studio.cached().files, 0);
            return studio.close().await;
        }
        assert_eq!(studio.cached().files, 1, "nobody else has it");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the depot was not repaired");
}
