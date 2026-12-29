//! From a card to "two verified copies", with a real server and a real
//! depot. Someone formats a card on this word: most tests check that it does
//! not come.

use banc_agent::project::ingest::{self, Order, Outcome, State, Summary, Team, Telling};
use banc_agent::project::plugged;

use super::*;

const CLIPS: [(&str, &[u8]); 3] = [
    ("CLIP/A001.mov", &[1; 400_000]),
    ("CLIP/A002.mov", b"second"),
    ("CLIP/A003.mov", b"third"),
];
const FOLDER: &str = "Rushes/D03/CamA/Carte01";

impl Studio {
    fn card(&self) -> PathBuf {
        self.dir.path().join("card")
    }

    fn fill_card(&self) {
        std::fs::create_dir_all(self.card().join("CLIP")).unwrap();
        for (path, content) in CLIPS {
            std::fs::write(self.card().join(path), content).unwrap();
        }
    }

    async fn copy_card(&self) {
        assert_eq!(self.try_copy(0).await, Outcome::Copied);
    }

    async fn team(&self, machine: usize) -> Team {
        let socket = &self.agents[machine].socket;
        Team::fetch(socket, &self.volume(machine), &self.project)
            .await
            .unwrap()
    }

    async fn try_copy(&self, machine: usize) -> Outcome {
        let order = Order::card(self.card(), 3, "A".to_owned());
        let team = self.team(machine).await;
        ingest::copy(&self.volume(machine), &self.project, &order, &team, |_| {}).unwrap()
    }

    async fn cards(&self, machine: usize) -> Vec<Summary> {
        let socket = &self.agents[machine].socket;
        ingest::check(socket, &self.volume(machine), "Film", Telling::Nothing)
            .await
            .unwrap()
    }

    /// What the window shows, asked the way it asks: from the disk, by a
    /// program that remembers nothing.
    async fn card_state(&self) -> Summary {
        let mut found = ingest::check(
            &self.agents[0].socket,
            &self.volume(0),
            "Film",
            Telling::Nothing,
        )
        .await
        .unwrap();
        assert_eq!(found.len(), 1);
        found.remove(0)
    }

    async fn wait_state(&self, state: State) -> Summary {
        for _ in 0..200 {
            let found = self.card_state().await;
            if found.state == state {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("never {state:?}: {:?}", self.card_state().await);
    }

    /// Where the depot keeps a content.
    fn depot_file(&self, content: &[u8]) -> PathBuf {
        let identities = self.depot().join("state/identities");
        let identity = std::fs::read_dir(identities).unwrap().next().unwrap();
        let hash = banc_blobs::Hash::of(content).to_string();
        identity.unwrap().path().join("store/data").join(hash)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_card_is_safe_once_the_depot_has_every_file() {
    let studio = Studio::open().await;
    studio.fill_card();
    studio.copy_card().await;
    let found = studio.card_state().await;
    assert_eq!((found.state, found.at_depot), (State::Waiting, 0));
    assert_eq!((found.copied, found.published), (3, 0));
    assert_eq!(counts(&studio.sync(0, false).await), (3, 0, 0));
    let found = studio.wait_state(State::Safe).await;
    assert_eq!((found.files, found.at_depot), (3, 3));
    assert!(found.confirmed_at.is_some());
    // The other workstation gets what was on the card.
    assert_eq!(counts(&studio.sync(1, true).await), (0, 3, 0));
    for (path, content) in CLIPS {
        assert_eq!(studio.read(1, &format!("{FOLDER}/{path}")), content);
    }

    // The word is taken back when a copy here goes away or changes.
    let first = format!("{FOLDER}/{}", CLIPS[1].0);
    studio.write(0, &first, b"edited");
    let found = studio.card_state().await;
    assert_eq!(found.state, State::Changed);
    assert_eq!(found.changed, std::slice::from_ref(&first));
    std::fs::remove_file(studio.file(0, &first)).unwrap();
    assert_eq!(studio.card_state().await.state, State::Changed);
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_depot_that_goes_offline_midway_leaves_the_card_waiting() {
    let mut studio = Studio::open().await;
    studio.fill_card();
    studio.copy_card().await;
    // One clip reaches the depot, then it goes off.
    let held = [banc_blobs::Hash::of(CLIPS[0].1)];
    let first = studio.file(0, &format!("{FOLDER}/{}", CLIPS[0].0));
    let hash = banc_agent::files::publish(&studio.agents[0].socket, &first)
        .await
        .unwrap();
    assert_eq!([hash], held);
    studio.wait_depot(1).await;
    studio.stop_depot().await;
    assert_eq!(studio.sync(0, false).await.published, 3);
    for _ in 0..3 {
        let found = studio.card_state().await;
        assert_eq!((found.state, found.at_depot), (State::Waiting, 0));
    }
    // Back, it proves what it has and takes the rest.
    let depot = Agent::start(&studio.depot());
    studio.wait_state(State::Safe).await;
    depot.stop().await;
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_file_the_depot_lost_is_not_counted_until_it_has_it_again() {
    let studio = Studio::open().await;
    studio.fill_card();
    studio.copy_card().await;
    studio.sync(0, false).await;
    studio.wait_depot(3).await;
    // The server still believes that the depot has everything.
    let lost = studio.depot_file(CLIPS[1].1);
    std::fs::remove_file(&lost).unwrap();
    let found = studio.card_state().await;
    assert_eq!((found.state, found.at_depot), (State::Waiting, 2));
    // Being asked, the depot noticed, and takes it again from here.
    studio.wait_state(State::Safe).await;
    assert_eq!(std::fs::read(lost).unwrap(), CLIPS[1].1);
    studio.close().await;
}

/// Damaged between the copy and its publication, under the same size and
/// date: neither copy is the card's any more.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_copy_damaged_before_it_is_published_never_makes_a_card_safe() {
    let studio = Studio::open().await;
    studio.fill_card();
    studio.copy_card().await;
    damage(&studio.file(0, &format!("{FOLDER}/{}", CLIPS[1].0)));
    let report = studio.sync(0, false).await;
    assert_eq!(report.published, 2);
    assert_eq!(report.issues.len(), 1, "{report:?}");
    assert_eq!(report.issues[0].kind, IssueKind::Damaged);
    studio.wait_depot(2).await;
    for _ in 0..3 {
        let found = studio.card_state().await;
        assert_eq!(found.state, State::Waiting);
        assert!(found.at_depot <= 2);
    }
    // The damaged content was not shared in the place of the good one.
    let summary = banc_server::catalog::summary(&studio.server.running.state.db()).unwrap();
    assert_eq!(summary.files, 2);

    // Copying the card again finds it, whatever its date says. Once it is
    // out of the way, the card gives the good one.
    let damaged = studio.file(0, &format!("{FOLDER}/{}", CLIPS[1].0));
    assert_eq!(studio.try_copy(0).await, Outcome::Stopped);
    std::fs::remove_file(damaged).unwrap();
    studio.copy_card().await;
    assert_eq!(counts(&studio.sync(0, false).await), (1, 0, 0));
    for _ in 0..200 {
        let cards = ingest::check(
            &studio.agents[0].socket,
            &studio.volume(0),
            "Film",
            Telling::Nothing,
        )
        .await
        .unwrap();
        if cards[0].state == State::Safe {
            return studio.close().await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never safe");
}

/// The helper synchronizes while a large file is being copied: it must not
/// see it before it is whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_synchronization_during_the_copy_sees_whole_files_only() {
    let studio = Studio::open().await;
    studio.sync(0, false).await;
    studio.fill_card();
    let large = vec![5u8; 48_000_000];
    std::fs::write(studio.card().join("CLIP/A000.mov"), &large).unwrap();
    let handle = tokio::runtime::Handle::current();
    let mut published = Vec::new();
    let order = Order::card(studio.card(), 3, "A".to_owned());
    let team = studio.team(0).await;
    // The copy waits in the middle of the large file for a synchronization.
    tokio::task::block_in_place(|| {
        ingest::copy(
            &studio.volume(0),
            &studio.project,
            &order,
            &team,
            |progress| {
                let report = handle.block_on(studio.sync(0, false));
                assert_eq!(report.issues, []);
                published.push((progress.done, report.published));
            },
        )
        .unwrap()
    });
    assert_eq!(
        published[0],
        (0, 0),
        "nothing while the first one is written"
    );
    studio.sync(0, false).await;
    let projects = project::list(&studio.agents[0].socket).await.unwrap();
    assert_eq!(projects[0].files, 4);
    let summary = banc_server::catalog::summary(&studio.server.running.state.db()).unwrap();
    assert_eq!(summary.files, 4, "no other content was ever announced");
    studio.wait_state(State::Safe).await;
    studio.close().await;
}

/// What the window runs. It may close at any moment: here it does not even
/// read the answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_command_goes_on_without_its_window() {
    let studio = Studio::open().await;
    studio.fill_card();
    let command = |args: &[&str]| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_banc-agent"));
        command
            .arg("--socket")
            .arg(&studio.agents[0].socket)
            .args(["ingest", "--volume"])
            .arg(studio.volume(0))
            .args(args);
        command
    };
    let card = studio.card();
    let card = card.to_str().unwrap();
    let mut child = command(&["--day", "3", "--camera", "a", "--", "film", card])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    tokio::task::spawn_blocking(move || child.wait())
        .await
        .unwrap()
        .unwrap();
    studio.wait_state(State::Safe).await;

    let run = |mut command: std::process::Command| async move {
        let output = tokio::task::spawn_blocking(move || command.output().unwrap());
        let output = output.await.unwrap().stdout;
        let text = String::from_utf8(output).unwrap();
        serde_json::from_str::<serde_json::Value>(text.lines().last().unwrap()).unwrap()
    };
    let answer = run(command(&["--check", "--", "Film"])).await;
    assert_eq!(answer["ingests"][0]["state"], "safe");
    std::fs::write(studio.card().join(CLIPS[2].0), b"longer than before").unwrap();
    // Another card: the window shows its folder, then copies it there.
    let ask = ["--day", "3", "--camera", "a", "Film", card];
    let answer = run(command(&[&["--plan"], &ask[..]].concat())).await;
    let second = "Rushes/D03/CamA/Carte02";
    let expected = serde_json::json!({ "folder": second, "again": false });
    assert_eq!(answer["destination"], expected);
    let answer = run(command(&ask)).await;
    assert_eq!(answer["ingest"]["refused"], serde_json::json!([]));
    let copied = studio.file(0, &format!("{second}/{}", CLIPS[2].0));
    assert_eq!(std::fs::read(copied).unwrap(), b"longer than before");
    let answer = run(command(&["--day", "0", "--camera", "a", "Film", card])).await;
    assert_eq!(answer["code"], "ingest_place");
    studio.close().await;
}

/// A look answers in time, whatever is left to ask, and the next one goes on
/// from there.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_card_of_many_files_is_confirmed_over_several_looks() {
    const FILES: usize = 400;
    let studio = Studio::open().await;
    std::fs::create_dir_all(studio.card()).unwrap();
    for number in 0..FILES {
        let name = format!("{number:05}.dng");
        std::fs::write(studio.card().join(&name), name).unwrap();
    }
    studio.copy_card().await;
    studio.sync(0, false).await;
    studio.wait_depot(FILES as i64).await;
    let look = async |budget| {
        let socket = &studio.agents[0].socket;
        let volume = studio.volume(0);
        let cards = ingest::check_within(socket, &volume, "Film", budget, Telling::Nothing).await;
        cards.unwrap().remove(0)
    };
    let found = look(Duration::ZERO).await;
    assert_eq!((found.state, found.at_depot), (State::Waiting, 0));
    // Short looks, as long as this machine needs to connect and ask a few.
    let mut budget = Duration::from_millis(20);
    let mut known = 0;
    loop {
        let found = look(budget).await;
        assert!(found.at_depot >= known, "{} < {known}", found.at_depot);
        assert_eq!(found.state == State::Safe, found.at_depot == FILES);
        if found.state == State::Safe {
            break;
        }
        if found.at_depot == known {
            budget *= 2;
            assert!(budget < Duration::from_secs(60), "stuck at {known}");
        }
        known = found.at_depot;
    }
    // The proofs are written down: nothing is asked again.
    assert_eq!(look(Duration::ZERO).await.state, State::Safe);
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_rush_freed_on_purpose_leaves_the_card_safe() {
    use banc_agent::project::free;
    let studio = Studio::open().await;
    studio.fill_card();
    studio.copy_card().await;
    studio.sync(0, false).await;
    studio.wait_state(State::Safe).await;
    studio.sync(1, true).await;
    let options = free::Options {
        settle: Duration::ZERO,
        resolve: || Some(false),
    };
    let (socket, volume) = (&studio.agents[0].socket, studio.volume(0));
    let plan = free::plan(socket, &volume, &studio.project, &options, |_| {})
        .await
        .unwrap();
    let freed = free::free(
        socket,
        &volume,
        &studio.project,
        &plan.files,
        &options,
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(freed.files, 3, "{freed:?}");
    assert_eq!(studio.card_state().await.state, State::Safe);
    // Another content under this name is not the one that was freed.
    studio.write(0, &format!("{FOLDER}/{}", CLIPS[1].0), b"edited");
    assert_eq!(studio.card_state().await.state, State::Changed);
    studio.close().await;
}

/// This workstation never synchronized the project: the server knows.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_card_copied_elsewhere_keeps_its_folder_and_its_number() {
    let studio = Studio::open().await;
    studio.fill_card();
    studio.copy_card().await;
    studio.sync(0, false).await;
    // The same card, on the other workstation.
    assert_eq!(studio.try_copy(1).await, Outcome::Copied);
    let first = studio.cards(1).await.remove(0);
    assert_eq!(first.folder, FOLDER);
    // Another one.
    std::fs::write(studio.card().join(CLIPS[1].0), b"SECOND").unwrap();
    assert_eq!(studio.try_copy(1).await, Outcome::Copied);
    let second = studio.cards(1).await.remove(0);
    assert_eq!(second.folder, "Rushes/D03/CamA/Carte02");
    studio.close().await;
}

/// Two people copy two cards of one camera at the same moment.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn two_cards_that_took_the_same_number_are_both_kept() {
    let studio = Studio::open().await;
    studio.fill_card();
    studio.copy_card().await;
    std::fs::write(studio.card().join(CLIPS[1].0), b"SECOND").unwrap();
    assert_eq!(studio.try_copy(1).await, Outcome::Copied);
    assert_eq!(studio.cards(1).await[0].folder, FOLDER);
    studio.sync(0, false).await;
    // The second one to publish is refused the place, and keeps its file.
    let report = studio.sync(1, false).await;
    assert_eq!(report.issues.len(), 1, "{report:?}");
    let clip = format!("{FOLDER}/{}", CLIPS[1].0);
    assert_eq!(studio.read(0, &clip), b"second");
    assert_eq!(studio.read(1, &clip), b"SECOND");
    studio.sync(1, false).await;
    let lost = studio.cards(1).await.remove(0);
    assert_eq!(lost.state, State::Stopped);
    assert_eq!(lost.stopped.unwrap().code, "ingest_folder_taken");
    studio.wait_state(State::Safe).await;

    // "Reprendre la copie" gives it a folder of its own, and it gets safe.
    assert_eq!(studio.try_copy(1).await, Outcome::Copied);
    studio.sync(1, false).await;
    for _ in 0..200 {
        let cards = studio.cards(1).await;
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].folder, "Rushes/D03/CamA/Carte02");
        if cards[0].state == State::Safe {
            return studio.close().await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never safe");
}

// ---------------------------------------------------------------- on a shoot

const PROXY: (&str, &[u8]) = ("CLIP/Proxy/A001.mp4", b"a light clip");

impl Studio {
    async fn copy_live(&self, rushes_later: bool) {
        let order = Order {
            rushes_later,
            ..Order::card(self.card(), 3, "A".to_owned())
        };
        let team = self.team(0).await;
        let volume = self.volume(0);
        let copied = ingest::copy_live(&volume, &self.project, &order, &team, |_| {});
        assert_eq!(copied.await.unwrap(), Outcome::Copied);
    }
}

/// The team has the clips when the copy ends, without any synchronization.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn each_clip_leaves_once_it_is_verified() {
    let studio = Studio::open().await;
    studio.fill_card();
    std::fs::create_dir_all(studio.card().join("CLIP/Proxy")).unwrap();
    std::fs::write(studio.card().join(PROXY.0), PROXY.1).unwrap();
    // The last one is long enough for the others to leave meanwhile.
    std::fs::write(studio.card().join("Z.mov"), vec![7; 48_000_000]).unwrap();
    studio.copy_live(false).await;
    let found = studio.card_state().await;
    assert!(found.published >= 4, "{found:?}");
    assert_eq!((found.proxies.files, found.proxies.published), (1, 1));
    // What did not leave during the copy does with the synchronization, and
    // nothing leaves twice.
    let report = studio.sync(0, false).await;
    assert_eq!(report.published, 5 - found.published, "{report:?}");
    assert_eq!(report.issues, []);
    let safe = studio.wait_state(State::Safe).await;
    assert_eq!((safe.at_depot, safe.proxies.at_depot), (5, 1));
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn rushes_held_back_leave_on_a_click_only() {
    let studio = Studio::open().await;
    studio.fill_card();
    std::fs::create_dir_all(studio.card().join("CLIP/Proxy")).unwrap();
    std::fs::write(studio.card().join(PROXY.0), PROXY.1).unwrap();
    studio.copy_live(true).await;
    // Any synchronization, as after a restart: the choice is on the disk.
    for _ in 0..2 {
        let report = studio.sync(0, false).await;
        assert_eq!(report.held, 3, "{report:?}");
    }
    studio.wait_depot(1).await;
    let found = studio.card_state().await;
    assert_eq!((found.state, found.held), (State::Waiting, 3));
    assert_eq!((found.published, found.proxies.published), (1, 1));
    assert!(found.rushes_later);
    // An editor has the proxy, whose original is not at the team yet.
    assert_eq!(counts(&studio.sync(1, true).await), (0, 1, 0));
    assert_eq!(studio.read(1, &format!("{FOLDER}/{}", PROXY.0)), PROXY.1);

    assert_eq!(ingest::send_rushes(&studio.volume(0), "Film").unwrap(), 1);
    let report = studio.sync(0, false).await;
    assert_eq!((report.published, report.held), (3, 0), "{report:?}");
    let safe = studio.wait_state(State::Safe).await;
    assert_eq!((safe.held, safe.rushes_later), (0, false));
    studio.close().await;
}

/// The rushes were published first and wait for the depot. The proxy that
/// comes after them gets there before.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_depot_takes_a_proxy_before_the_rushes_that_wait() {
    let mut studio = Studio::open().await;
    studio.stop_depot().await;
    let rushes: Vec<Vec<u8>> = (1..6).map(|byte| vec![byte; 48_000_000]).collect();
    for (number, rush) in rushes.iter().enumerate() {
        studio.write(0, &format!("{FOLDER}/CLIP/A00{number}.mov"), rush);
    }
    assert_eq!(studio.sync(0, false).await.published, 5);
    studio.write(0, &format!("{FOLDER}/{}", PROXY.0), PROXY.1);
    assert_eq!(studio.sync(0, false).await.published, 1);
    let depot = Agent::start(&studio.depot());
    let hash = banc_blobs::Hash::of(PROXY.1);
    let has = |hash: banc_blobs::Hash| {
        let db = studio.server.running.state.db();
        let count = "SELECT COUNT(*) FROM blob_locations l JOIN blobs b ON b.id = l.blob_id
             JOIN machines m ON m.id = l.machine_id WHERE b.hash = ?1 AND m.role = 'depot'";
        let count: i64 = db
            .query_row(count, [hash.to_string()], |row| row.get(0))
            .unwrap();
        count > 0
    };
    let started = std::time::Instant::now();
    while !has(hash) {
        assert!(started.elapsed() < Duration::from_secs(20));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let hashes = rushes.iter().map(|rush| banc_blobs::Hash::of(rush));
    let there = hashes.filter(|hash| has(*hash)).count();
    assert!(there < rushes.len(), "all the rushes went first");
    studio.wait_depot(6).await;
    depot.stop().await;
    studio.close().await;
}

/// The laptop of a shoot: no Resolve, one folder chosen, and the rest follows.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_card_copied_in_one_go_without_resolve() {
    let mut studio = Studio::open().await;
    studio.agents.remove(0).stop().await;
    let mut laptop = config(&studio.dir.path().join("paul"), Arc::new(|| false), None);
    laptop.inventory = Arc::new(|| Inventory {
        hostname: "laptop".to_owned(),
        os_version: "Test OS 1".to_owned(),
        resolve: None,
        storage: None,
    });
    studio.agents.insert(0, Agent::run(laptop));
    studio.agents[0]
        .wait_connection(Connection::Connected)
        .await;

    let files: [(&str, &[u8]); 4] = [
        ("PRIVATE/M4ROOT/CLIP/C0001.MP4", b"the first clip"),
        ("PRIVATE/M4ROOT/SUB/C0001S03.MP4", b"its proxy"),
        ("PRIVATE/M4ROOT/CLIP/C0002.MP4", b"the second clip"),
        ("PRIVATE/M4ROOT/SUB/C0002S03.MP4", b"another proxy"),
    ];
    for folder in ["CLIP", "SUB"] {
        let folder = studio.card().join("PRIVATE/M4ROOT").join(folder);
        std::fs::create_dir_all(folder).unwrap();
    }
    for (name, content) in files {
        std::fs::write(studio.card().join(name), content).unwrap();
    }
    let run = |args: Vec<String>| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_banc-agent"));
        command
            .arg("--socket")
            .arg(&studio.agents[0].socket)
            .args(["ingest", "--volume"])
            .arg(studio.volume(0))
            .args(args);
        async move {
            let output = tokio::task::spawn_blocking(move || command.output().unwrap());
            let text = String::from_utf8(output.await.unwrap().stdout).unwrap();
            serde_json::from_str::<serde_json::Value>(text.lines().last().unwrap()).unwrap()
        }
    };
    let card = studio.card().to_str().unwrap().to_owned();
    let again = vec!["Film".to_owned(), card];
    let answer = run(again.clone()).await;
    let folder = "Rushes/D01/CamA/Carte01";
    assert_eq!(answer["ingest"]["folder"], folder, "{answer}");
    let safe = studio.wait_state(State::Safe).await;
    assert_eq!((safe.camera.as_str(), safe.day), ("A", 1));
    assert_eq!((safe.proxies.files, safe.proxies.at_depot), (2, 2));
    assert_eq!(safe.unlinked_total, 0);

    assert_eq!(safe.clips, 2, "without the proxies");
    assert_eq!(
        (safe.copied_bytes, safe.at_depot_bytes),
        (safe.bytes, safe.bytes)
    );

    // Among what is plugged in, the card and nothing else, and it says that it
    // was copied. A disk of someone, with a card somewhere in it, is not one.
    let disk = studio.dir.path().join("disk");
    std::fs::create_dir_all(disk.join("Films/PRIVATE/M4ROOT/CLIP")).unwrap();
    std::fs::write(disk.join("Films/PRIVATE/M4ROOT/CLIP/C0001.MP4"), b"x").unwrap();
    std::fs::write(disk.join("letter.txt"), b"x").unwrap();
    let tops = [disk, studio.card(), studio.dir.path().join("gone")];
    let volume = studio.volume(0);
    let team = Team::fetch(&studio.agents[0].socket, &volume, &studio.project);
    let team = team.await.unwrap();
    let plugged = || plugged::cards(&volume, &studio.project, &team, &tops).unwrap();
    let [found] = &plugged()[..] else {
        panic!("one card expected");
    };
    // In the only spelling that the reports of the copies have: the folder of
    // a test is behind a link on macOS, and has a short name on Windows.
    let card = banc_platform::fs::plain_path(studio.card().canonicalize().unwrap());
    assert_eq!((&found.source, found.copied), (&card, true));
    assert_eq!(safe.source, card);

    // The same card goes on in its folder. Another one with the same names may
    // be of a second camera: one question, with the first one filled in.
    let answer = run(again.clone()).await;
    assert_eq!(answer["ingest"]["folder"], folder, "{answer}");
    std::fs::write(studio.card().join(files[0].0), b"of the other camera").unwrap();
    assert!(!plugged()[0].copied);
    let answer = run(again).await;
    let question = &answer["ingest"]["question"];
    assert_eq!(
        (&question["camera"], &question["camera_known"]),
        (&"A".into(), &false.into())
    );
    assert!(!studio.file(0, "Rushes/D01/CamA/Carte02").exists());

    // The editor has each proxy where Resolve looks for it.
    studio.sync(1, false).await;
    let proxy = format!("{folder}/PRIVATE/M4ROOT/CLIP/Proxy/C0001.MP4");
    assert_eq!(studio.read(1, &proxy), files[1].1);

    // The team has it: its place is final.
    let to = ["--move", "--day", "2", "--camera", "B", "Film", folder];
    let answer = run(to.map(str::to_owned).to_vec()).await;
    assert_eq!(answer["code"], "ingest_published", "{answer}");
    studio.close().await;
}
