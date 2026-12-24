//! What the session helper tells a person: once, whatever restarts, and for
//! a card only with the word of the depot.

use std::sync::Mutex;

use banc_agent::project::ingest::{self, Order, State, Telling};
use banc_proto::news::Event;
use banc_proto::render::Failure;
use banc_session::notify::{self, Settings, Teller, Times};

use super::*;

const LOGO: &str = "Graphics/logo.png";

const RETRIES: &[Duration] = &[Duration::from_millis(200); 5];

/// The part of a session helper that notifies.
struct Listener {
    said: Arc<Mutex<Vec<Event>>>,
    teller: Teller,
    conflicts: Conflicts,
    task: JoinHandle<()>,
}

impl Listener {
    /// `dir`: where this user's state is, kept from one start to the next.
    async fn start(socket: &Path, volume: &Path, dir: &Path) -> Self {
        let said: Arc<Mutex<Vec<Event>>> = Arc::default();
        let conflicts = Conflicts::default();
        let (teller, told) = notify::channel();
        std::fs::create_dir_all(dir).unwrap();
        let heard = said.clone();
        let settings = Settings {
            socket: socket.to_owned(),
            volume: volume.to_owned(),
            agent: env!("CARGO_BIN_EXE_banc-agent").into(),
            dir: dir.to_owned(),
            conflicts: conflicts.clone(),
            say: Arc::new(move |events| heard.lock().unwrap().extend_from_slice(events)),
            times: Times {
                gather: Duration::from_millis(20),
                retries: RETRIES,
                settle: Duration::from_millis(50),
                rest: Duration::from_millis(100),
            },
        };
        let task = tokio::spawn(notify::run(settings, told));
        // What happens from here on is news.
        let known = dir.join("notifications.json");
        eventually("the first look", || known.exists()).await;
        Self {
            said,
            teller,
            conflicts,
            task,
        }
    }

    fn said(&self) -> Vec<Event> {
        self.said.lock().unwrap().clone()
    }

    async fn wait(&self, count: usize) -> Vec<Event> {
        eventually("a notification", || self.said().len() >= count).await;
        self.said()
    }

    async fn stop(self) {
        self.task.abort();
        let _ = self.task.await;
    }
}

impl Studio {
    async fn listener(&self, who: usize) -> Listener {
        let dir = self.dir.path().join(["paul-user", "lea-user"][who]);
        Listener::start(&self.agents[who].socket, &self.volume(who), &dir).await
    }

    /// Both change the logo. The version of Léa takes another name.
    async fn disagree(&self, round: u8) {
        self.write(0, LOGO, &[b'p', round]);
        self.write(1, LOGO, &[b'l', round, round]);
        self.sync(0, false).await;
        assert_eq!(self.sync(1, false).await.conflicts.len(), 1);
        self.sync(0, false).await;
    }
}

/// Longer than a notification takes in these tests.
async fn a_while() {
    tokio::time::sleep(Duration::from_millis(1500)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_conflict_is_told_to_both_people_once_whatever_restarts() {
    let mut studio = Studio::open().await;
    studio.write(0, LOGO, b"first");
    studio.sync(0, false).await;
    studio.sync(1, false).await;
    let (paul, lea) = (studio.listener(0).await, studio.listener(1).await);
    studio.disagree(1).await;
    for listener in [&paul, &lea] {
        let said = listener.wait(1).await;
        let [Event::Conflict { project, path, .. }] = &said[..] else {
            panic!("{said:?}");
        };
        assert_eq!((&**project, &**path), ("Film", LOGO));
        assert_eq!(listener.conflicts.waiting(), [LOGO], "on the icon too");
    }

    // The helper and the agent of Paul start again.
    paul.stop().await;
    let depot = studio.agents.pop().unwrap();
    let other = studio.agents.pop().unwrap();
    studio.agents.pop().unwrap().stop().await;
    let agent = Agent::start(&studio.dir.path().join("paul"));
    agent.wait_connection(Connection::Connected).await;
    studio.agents = vec![agent, other, depot];
    let paul = studio.listener(0).await;
    a_while().await;
    assert_eq!(paul.said(), [], "already told");
    assert_eq!(lea.said().len(), 1);

    // What happens while the helper is off is told when it comes back.
    lea.stop().await;
    studio.disagree(2).await;
    assert_eq!(paul.wait(1).await.len(), 1);
    let lea = studio.listener(1).await;
    assert_eq!(lea.wait(1).await.len(), 1);
    a_while().await;
    assert_eq!((paul.said().len(), lea.said().len()), (1, 1));
    paul.stop().await;
    lea.stop().await;
    studio.close().await;
}

impl Studio {
    async fn add_card(&self, camera: &str) {
        let card = self.dir.path().join(format!("card-{camera}"));
        std::fs::create_dir_all(&card).unwrap();
        for clip in ["1.mov", "2.mov"] {
            std::fs::write(card.join(clip), format!("{camera}{clip}")).unwrap();
        }
        let order = Order {
            source: card,
            day: 3,
            camera: camera.to_owned(),
        };
        let (socket, volume) = (&self.agents[0].socket, self.volume(0));
        let team = ingest::Team::fetch(socket, &volume, &self.project).await;
        ingest::copy(&volume, &self.project, &order, &team.unwrap(), |_| {}).unwrap();
        self.sync(0, false).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_safe_card_is_told_once_and_never_without_the_depot() {
    let mut studio = Studio::open().await;
    let paul = studio.listener(0).await;
    studio.stop_depot().await;
    studio.add_card("A").await;
    // Whoever says that the depot has everything, only the depot proves it.
    let claim = "INSERT INTO blob_locations (blob_id, machine_id, reported_at)
        SELECT b.id, m.id, 0 FROM blobs b JOIN machines m ON m.role = 'depot'";
    let state = studio.server.running.state.clone();
    state.db().execute(claim, []).unwrap();
    paul.stop().await;
    let paul = studio.listener(0).await;
    a_while().await;
    assert_eq!(paul.said(), []);
    let withdraw = "DELETE FROM blob_locations WHERE machine_id IN
        (SELECT id FROM machines WHERE role = 'depot')";
    state.db().execute(withdraw, []).unwrap();

    let depot = Agent::start(&studio.depot());
    studio.agents.push(depot);
    let said = paul.wait(1).await;
    let [Event::CardSafe {
        project,
        day: 3,
        camera,
        files: 2,
        ..
    }] = &said[..]
    else {
        panic!("{said:?}");
    };
    assert_eq!((&**project, &**camera), ("Film", "A"));
    paul.stop().await;

    // The next one is seen in the window first.
    studio.add_card("B").await;
    studio.wait_depot(4).await;
    let (socket, volume) = (&studio.agents[0].socket, studio.volume(0));
    let cards = ingest::check(socket, &volume, "Film", Telling::Seen).await;
    let cards = cards.unwrap();
    assert!(cards.iter().all(|card| card.state == State::Safe));
    let paul = studio.listener(0).await;
    a_while().await;
    assert_eq!(paul.said(), []);

    // The depot proved a third one, then the admin deleted everything.
    paul.stop().await;
    studio.add_card("C").await;
    studio.wait_depot(6).await;
    let erase = "UPDATE projects SET archived_at = 1, erased_at = 1";
    state.db().execute(erase, []).unwrap();
    let paul = studio.listener(0).await;
    a_while().await;
    assert_eq!(paul.said(), []);

    // A render of this workstation, which knows it by itself.
    paul.teller.tell(Event::RenderDone {
        project: "Film".to_owned(),
        timeline: "Montage".to_owned(),
    });
    assert_eq!(paul.wait(1).await.len(), 1);
    paul.stop().await;
    studio.close().await;
}

/// The end of a render of the queue, for whoever asked it.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_failed_render_is_told_to_the_person_who_asked() {
    use super::render_queue::{ask, next, report, Farm};
    use banc_proto::render::{Outcome, Reply};

    let farm = Farm::open().await;
    let nowhere = farm.dir.path().join("nowhere");
    let user = |name: &str| farm.dir.path().join(name);
    let paul = Listener::start(&farm.paul.socket, &nowhere, &user("paul-user")).await;
    let other = Listener::start(&farm.farm.socket, &nowhere, &user("farm-user")).await;
    farm.farm
        .ask(&Request::RenderConsent { allow: Some(true) })
        .await;
    ask(&farm.paul, farm.order("ProRes")).await;
    let Reply::Job { job } = next(&farm.farm).await else {
        panic!("a job expected");
    };
    let outcome = Outcome::Failed {
        reason: Failure::OriginalsMissing,
        missing: vec!["A001.mov".to_owned()],
    };
    let request = report(&job, outcome);
    farm.farm.ask(&Request::Render { request }).await;
    let expected = Event::RenderFailed {
        project: "Film".to_owned(),
        timeline: "Montage".to_owned(),
        reason: Failure::OriginalsMissing,
        missing: vec!["A001.mov".to_owned()],
    };
    assert_eq!(paul.wait(1).await, [expected]);
    a_while().await;
    assert_eq!(paul.said().len(), 1);
    assert_eq!(other.said(), [], "it only made it");
    paul.stop().await;
    other.stop().await;
    farm.close().await;
}
