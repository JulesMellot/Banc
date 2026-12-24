use std::sync::atomic::{AtomicI64, Ordering};

use banc_blobs::Holding;
use banc_proto::enroll::ServerInfo;
use banc_proto::project::Request;

use super::*;
use crate::projects::tests::{key, Team, NOW};
use crate::store::active_machine;

const PROXY: &str = "Rushes/D01/CamA/Proxy/A001.mov";
const RUSH: &str = "Rushes/D01/CamA/A001.mov";
const MUSIC: &str = "Audio/a.wav";
const PAUL: u8 = 1;
const LEA: u8 = 2;
const DEPOT: u8 = 3;
const HOUR: i64 = 3600;

/// A server with a cache, whose database Paul filled.
struct Bench {
    dir: tempfile::TempDir,
    state: AppState,
    now: Arc<AtomicI64>,
}

impl Bench {
    /// The last step of `prepare` is what the database holds at the start.
    fn new(quota: u64, prepare: impl FnOnce(&mut Team)) -> Self {
        let mut team = Team::new();
        prepare(&mut team);
        let dir = tempfile::tempdir().unwrap();
        let now = Arc::new(AtomicI64::new(NOW));
        let clock = now.clone();
        let info = ServerInfo {
            version: "0.0.0".to_owned(),
            endpoint_id: key(9),
            relay_url: None,
            direct_addrs: Vec::new(),
        };
        let mut state = AppState::new(
            team.db,
            Arc::new(move || clock.load(Ordering::Relaxed)),
            None,
            info,
            false,
            None,
            dir.path().join("packages"),
        )
        .unwrap();
        state.cache = Some(Self::cache(dir.path(), quota, &state));
        Self { dir, state, now }
    }

    fn cache(dir: &Path, quota: u64, state: &AppState) -> Cache {
        Cache::open_at(&dir.join("cache"), quota, 30 * DAY, &state.db()).unwrap()
    }

    /// The server stops where it is, and starts again.
    fn restart(&mut self) {
        let quota = self.get().quota;
        self.state.cache = None;
        self.state.cache = Some(Self::cache(self.dir.path(), quota, &self.state));
    }

    fn get(&self) -> &Cache {
        self.state.cache.as_ref().unwrap()
    }

    fn wait(&self, seconds: i64) {
        self.now.fetch_add(seconds, Ordering::Relaxed);
    }

    async fn offer(&self, machine: u8, content: &[u8]) -> Result<Reception<'_>, Verdict> {
        let offer = Offer {
            hash: Hash::of(content),
            size: content.len() as u64,
        };
        self.offer_as(machine, offer).await
    }

    async fn offer_as(&self, machine: u8, offer: Offer) -> Result<Reception<'_>, Verdict> {
        let machine = active_machine(&self.state.db(), &key(machine))
            .unwrap()
            .unwrap();
        let admitted = self.get().admit(&self.state, &machine, &offer).await;
        admitted.unwrap()
    }

    async fn refused(&self, machine: u8, content: &[u8]) -> Option<Verdict> {
        self.offer(machine, content).await.err()
    }

    /// The content, whole in the store.
    async fn fill(&self, content: &[u8]) {
        let source = tempfile::tempdir().unwrap();
        let from = Store::open(source.path().join("store")).unwrap();
        let file = source.path().join("file");
        std::fs::write(&file, content).unwrap();
        from.import(&file).await.unwrap();
        let (mut here, mut there) = tokio::io::duplex(1 << 20);
        let (mut answers, mut asks) = tokio::io::split(&mut there);
        let (mut recv, mut send) = tokio::io::split(&mut here);
        let (hash, size) = (Hash::of(content), content.len() as u64);
        let (stored, sent) = tokio::join!(
            transfer::receive_upload(&self.get().store, hash, size, &mut send, &mut recv),
            transfer::serve(&from, &mut answers, &mut asks),
        );
        stored.unwrap();
        sent.unwrap();
    }

    /// Received as from a workstation.
    async fn store(&self, machine: u8, content: &[u8]) {
        let reception = self.offer(machine, content).await.unwrap();
        self.fill(content).await;
        table::progressed(&self.state.db(), reception.blob, true, self.state.now()).unwrap();
    }

    fn row(&self, content: &[u8]) -> Option<Row> {
        let rows = table::rows(&self.state.db()).unwrap();
        rows.into_iter().find(|row| row.hash == Hash::of(content))
    }

    fn holds(&self, content: &[u8]) -> bool {
        let holding = self.get().store.holding(Hash::of(content)).unwrap();
        holding != Holding::Missing
    }

    fn at_depot(&self, content: &[u8]) {
        self.state
            .db()
            .execute(
                "INSERT INTO blob_locations (blob_id, machine_id, reported_at)
                 SELECT id, 3, 0 FROM blobs WHERE hash = ?1",
                [Hash::of(content).to_string()],
            )
            .unwrap();
    }

    /// Every file of the folder.
    fn files(&self) -> Vec<String> {
        let mut found = Vec::new();
        for folder in ["blobs", "data", "partial"] {
            for file in std::fs::read_dir(self.dir.path().join("cache").join(folder)).unwrap() {
                found.push(file.unwrap().file_name().into_string().unwrap());
            }
        }
        found
    }
}

#[tokio::test]
async fn only_proxies_and_media_enter() {
    let bench = Bench::new(1 << 30, |team| {
        team.publish(PAUL, PROXY, b"proxy", 0);
        team.publish(PAUL, MUSIC, b"music", 0);
        team.publish(PAUL, RUSH, b"rush", 0);
        team.publish(PAUL, "Exports/film.mov", b"export", 0);
        // The same content as a proxy, and as a rush under another name.
        team.publish(PAUL, "Rushes/D01/CamA/Proxy/A002.mov", b"both", 0);
        team.publish(PAUL, "Rushes/D01/CamA/A002.mov", b"both", 0);
        // Announced, and in no project.
        team.announce(PAUL, b"loose");
        // Retired: nobody fetches it any more.
        team.publish(PAUL, "Audio/old.wav", b"retired", 0);
        let project = team.project;
        team.ask(
            PAUL,
            Request::Retire {
                project,
                path: "Audio/old.wav".to_owned(),
                revision: 1,
                retired: true,
            },
        );
        team.publish(LEA, "Audio/lea.wav", b"of lea", 0);
        team.publish(PAUL, "Audio/safe.wav", b"safe", 0);
        team.announce(DEPOT, b"safe");
        team.announce(DEPOT, b"proxy of the depot");
    });
    for content in [&b"proxy"[..], b"music"] {
        assert_eq!(bench.refused(PAUL, content).await, None);
    }
    for content in [
        &b"rush"[..],
        b"export",
        b"both",
        b"loose",
        b"retired",
        b"unknown to all",
        b"of lea",
    ] {
        let verdict = bench.refused(PAUL, content).await;
        assert_eq!(verdict, Some(Verdict::NotAllowed), "{content:?}");
    }
    assert_eq!(bench.refused(PAUL, b"safe").await, Some(Verdict::AtDepot));
    let depot = bench.refused(DEPOT, b"proxy of the depot").await;
    assert_eq!(depot, Some(Verdict::NotAllowed));
    // Another size than the one of the catalog.
    let offer = Offer {
        hash: Hash::of(b"proxy"),
        size: 6,
    };
    let verdict = bench.offer_as(PAUL, offer).await.err();
    assert_eq!(verdict, Some(Verdict::NotAllowed));
    // The two accepted, and nothing else.
    assert_eq!(table::rows(&bench.state.db()).unwrap().len(), 2);
}

#[tokio::test]
async fn a_file_arrives_from_one_machine_at_a_time() {
    let bench = Bench::new(1 << 30, |team| {
        team.publish(PAUL, MUSIC, b"music", 0);
        team.announce(LEA, b"music");
    });
    let first = bench.offer(PAUL, b"music").await.unwrap();
    assert_eq!(bench.refused(LEA, b"music").await, Some(Verdict::Busy));
    drop(first);
    bench.store(LEA, b"music").await;
    assert_eq!(bench.refused(PAUL, b"music").await, Some(Verdict::Stored));
}

#[tokio::test]
async fn a_quota_full_of_unconfirmed_files_refuses_the_next_one() {
    let bench = Bench::new(footprint(1000) * 2, |team| {
        for (path, byte) in [("Audio/a.wav", 1), ("Audio/b.wav", 2), ("Audio/c.wav", 3)] {
            team.publish(PAUL, path, &[byte; 1000], 0);
        }
    });
    bench.store(PAUL, &[1; 1000]).await;
    // A file on its way holds its place.
    let second = bench.offer(PAUL, &[2; 1000]).await.unwrap();
    assert_eq!(bench.refused(PAUL, &[3; 1000]).await, Some(Verdict::Full));
    drop(second);
    // Whatever the time that goes by.
    bench.wait(365 * DAY);
    assert_eq!(bench.refused(PAUL, &[3; 1000]).await, Some(Verdict::Full));
    assert!(bench.holds(&[1; 1000]));
    // The catalog says that the depot has the first one. It is not there to
    // prove it: a row is not enough.
    bench.at_depot(&[1; 1000]);
    assert_eq!(bench.refused(PAUL, &[3; 1000]).await, Some(Verdict::Full));
    bench.get().sweep(&bench.state).await.unwrap();
    assert!(bench.holds(&[1; 1000]) && bench.row(&[1; 1000]).is_some());
    // The interrupted one was forgotten after a day.
    assert!(bench.row(&[2; 1000]).is_none());
    assert_eq!(bench.refused(PAUL, &[3; 1000]).await, None);
}

#[tokio::test]
async fn an_interrupted_reception_keeps_its_place_for_a_day() {
    let bench = Bench::new(1 << 30, |team| {
        team.publish(PAUL, MUSIC, b"music", 0);
    });
    drop(bench.offer(PAUL, b"music").await.unwrap());
    bench.wait(23 * HOUR);
    bench.get().sweep(&bench.state).await.unwrap();
    assert!(bench.row(b"music").is_some());
    bench.wait(HOUR);
    let arriving = bench.offer(PAUL, b"music").await.unwrap();
    bench.wait(48 * HOUR);
    bench.get().sweep(&bench.state).await.unwrap();
    assert!(bench.row(b"music").is_some(), "still arriving");
    drop(arriving);
    bench.get().sweep(&bench.state).await.unwrap();
    assert!(bench.row(b"music").is_none());
}

/// The server stops at each step of a reception.
#[tokio::test]
async fn a_reception_cut_anywhere_leaves_the_rows_and_the_files_agreed() {
    let mut bench = Bench::new(1 << 30, |team| {
        team.publish(PAUL, MUSIC, b"music", 0);
        team.publish(PAUL, PROXY, &[7; 300_000], 0);
    });
    // The place is held, and nothing arrived.
    drop(bench.offer(PAUL, b"music").await.unwrap());
    bench.restart();
    assert!(bench.row(b"music").is_none());
    assert_eq!(bench.files(), [""; 0]);

    // In the middle: it goes on from there.
    drop(bench.offer(PAUL, &[7; 300_000]).await.unwrap());
    let started = transfer::Download::begin(&bench.get().store, Hash::of(&[7; 300_000]), 300_000);
    let started = started.unwrap();
    started.save().await.unwrap();
    drop(started);
    bench.restart();
    assert!(bench.row(&[7; 300_000]).is_some_and(|row| !row.complete));
    assert_eq!(bench.files().len(), 3);
    bench.store(PAUL, &[7; 300_000]).await;

    // In place, and its row does not say so yet.
    drop(bench.offer(PAUL, b"music").await.unwrap());
    bench.fill(b"music").await;
    assert!(bench.row(b"music").is_some_and(|row| !row.complete));
    bench.restart();
    assert!(bench.row(b"music").is_some_and(|row| row.complete));
    assert_eq!(bench.refused(PAUL, b"music").await, Some(Verdict::Stored));
}

/// The server stops at each step of a departure, and in the middle of the
/// question to the depot.
#[tokio::test]
async fn an_eviction_cut_anywhere_leaves_the_rows_and_the_files_agreed() {
    let mut bench = Bench::new(1 << 30, |team| {
        team.publish(PAUL, MUSIC, b"music", 0);
        team.publish(PAUL, PROXY, b"proxy", 0);
    });
    bench.store(PAUL, b"music").await;
    bench.store(PAUL, b"proxy").await;
    bench.at_depot(b"music");
    bench.at_depot(b"proxy");

    // The depot was asked, and its answer never came: nothing is remembered.
    bench.wait(40 * DAY);
    bench.get().sweep(&bench.state).await.unwrap();
    bench.restart();
    assert!(bench.holds(b"music") && bench.row(b"music").is_some());

    // The store no longer knows the file, the row is still there.
    drop(bench.get().store.set_aside(Hash::of(b"music")).unwrap());
    bench.restart();
    assert!(bench.row(b"music").is_none());
    assert!(bench
        .files()
        .iter()
        .all(|file| !file.starts_with(&Hash::of(b"music").to_string())));

    // The row is gone, the content is still there.
    let blob = bench.row(b"proxy").unwrap().kept.blob;
    assert!(table::remove(&bench.state.db(), blob, true).unwrap());
    assert!(!bench.files().is_empty());
    bench.restart();
    assert_eq!(bench.files(), [""; 0]);
}

#[tokio::test]
async fn a_file_the_depot_lost_meanwhile_stays() {
    let bench = Bench::new(1 << 30, |team| {
        team.publish(PAUL, MUSIC, b"music", 0);
    });
    bench.store(PAUL, b"music").await;
    let row = bench.row(b"music").unwrap();
    let proof = Proof {
        blob: row.kept.blob,
    };
    // The depot withdrew it right after its proof.
    bench.get().evict(&bench.state, &row, &proof).unwrap();
    assert!(bench.holds(b"music") && bench.row(b"music").is_some());
    bench.at_depot(b"music");
    bench.get().evict(&bench.state, &row, &proof).unwrap();
    assert!(!bench.holds(b"music") && bench.row(b"music").is_none());
    assert_eq!(bench.files(), [""; 0]);
}

#[tokio::test]
async fn a_cache_that_lost_its_quota_only_empties() {
    let mut bench = Bench::new(1 << 30, |team| {
        team.publish(PAUL, MUSIC, b"music", 0);
        team.publish(PAUL, PROXY, b"proxy", 0);
    });
    bench.store(PAUL, b"music").await;
    let config = |quota: u32| {
        let text = format!("data_dir = \"data\"\n[cache]\nquota_gb = {quota}");
        Config::parse(&text, bench.dir.path()).unwrap()
    };
    // The folder of the configuration is the one of the bench.
    let config = Config {
        data_dir: bench.dir.path().to_owned(),
        ..config(0)
    };
    let opened = Cache::open(&config, &bench.state.db()).unwrap();
    bench.state.cache = Some(opened.expect("a file is still there"));
    assert_eq!(bench.refused(PAUL, b"proxy").await, Some(Verdict::Off));
    bench.get().sweep(&bench.state).await.unwrap();
    assert!(bench.holds(b"music"), "no depot has it");
    assert!(has(&bench.state, &bench.state.db(), &Hash::of(b"music")).unwrap());

    bench
        .state
        .db()
        .execute("DELETE FROM cache_files", [])
        .unwrap();
    assert!(Cache::open(&config, &bench.state.db()).unwrap().is_none());
    assert!(!bench.dir.path().join("cache").exists());
}

#[tokio::test]
async fn a_workstation_knows_what_is_left_to_hand_over() {
    let bench = Bench::new(1 << 30, |team| {
        team.publish(PAUL, MUSIC, b"music", 0);
        team.publish(PAUL, PROXY, b"proxy", 0);
        team.publish(PAUL, RUSH, b"the rush", 0);
        team.publish(PAUL, "Audio/safe.wav", b"safe", 0);
        team.announce(DEPOT, b"safe");
        team.publish(LEA, "Audio/lea.wav", b"of lea", 0);
    });
    let look = || {
        let machine = active_machine(&bench.state.db(), &key(PAUL))
            .unwrap()
            .unwrap();
        let db = bench.state.db();
        let Reply::HandOver { standing } = hand_over(&bench.state, &db, &machine).unwrap() else {
            panic!("a standing");
        };
        let Reply::ToCache { files, open, .. } = to_cache(&bench.state, &db, &machine, 0).unwrap()
        else {
            panic!("a page");
        };
        assert!(open);
        (standing, files.len())
    };
    let (standing, files) = look();
    let amounts = |standing: &HandOver| {
        [standing.for_depot, standing.waiting, standing.cached].map(|a| (a.files, a.bytes))
    };
    assert!(standing.cache && !standing.depot);
    assert_eq!(amounts(&standing), [(1, 8), (2, 10), (0, 0)]);
    assert_eq!(files, 2);
    bench.store(PAUL, b"music").await;
    let (standing, files) = look();
    assert_eq!(amounts(&standing), [(1, 8), (1, 5), (1, 5)]);
    assert_eq!(files, 1);
}

#[test]
fn no_cache_is_nothing_at_all() {
    let mut team = Team::new();
    team.publish(PAUL, MUSIC, b"music", 0);
    let dir = tempfile::tempdir().unwrap();
    let text = "data_dir = \"data\"";
    let config = Config::parse(text, dir.path()).unwrap();
    assert!(Cache::open(&config, &team.db).unwrap().is_none());
    assert!(!dir.path().join("data").exists());
}
