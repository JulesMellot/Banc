use banc_resolve::bridge::{Bridge, Watch};
use banc_resolve::fake::{self, FakeBridge};

use super::*;
use crate::consolidation::Found;

const NOW: i64 = 1_800_000_000;

/// Resolve with a project of Banc, and a `banc-agent` that publishes at once.
struct Fake {
    bridge: FakeBridge,
    /// Its answer for a file, instead of a copy.
    says: BTreeMap<String, Outcome>,
    error: Option<&'static str>,
    /// It does not answer before this is dropped.
    slow: bool,
    pending: Option<mpsc::Sender<Answered>>,
    /// The files asked for, call after call.
    asked: Vec<Vec<Item>>,
    now: i64,
    /// The project that the server was told last.
    known: Option<String>,
    dir: tempfile::TempDir,
}

impl Desk for Fake {
    fn export(&mut self, volume: &Path, name: &str, items: Vec<Item>) -> mpsc::Receiver<Answered> {
        assert_eq!((volume, name), (&*self.volume(), "Film"));
        self.asked.push(items.clone());
        let (tell, answer) = mpsc::channel();
        if self.slow {
            self.pending = Some(tell);
            return answer;
        }
        let done = |item: Item| {
            let said = self.says.get(&item.path).cloned();
            let outcome = said.unwrap_or_else(|| Outcome::Ready {
                target: "Exports/film.mov".to_owned(),
                file: String::new(),
            });
            Found {
                path: item.path,
                outcome,
            }
        };
        let found = items.into_iter().map(done).collect();
        tell.send(self.error.map_or(Ok(found), |code| Err(code.to_owned())))
            .unwrap();
        answer
    }

    fn now(&self) -> i64 {
        self.now
    }
}

impl Fake {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("volume").join("Film").join(LOCAL_DIR);
        fs::create_dir_all(&private).unwrap();
        fs::create_dir(dir.path().join("out")).unwrap();
        fs::write(private.join("index.json"), b"{}").unwrap();
        let record = br#"{"id":"p1","name":"Film","shared":true}"#;
        fs::write(private.join("resolve.json"), record).unwrap();
        let mut bridge = FakeBridge::default();
        bridge.world.open_new("p1", "Film");
        Self {
            bridge,
            says: BTreeMap::new(),
            error: None,
            slow: false,
            pending: None,
            asked: Vec::new(),
            now: NOW,
            known: Some("p1".to_owned()),
            dir,
        }
    }

    fn volume(&self) -> PathBuf {
        self.dir.path().join("volume")
    }

    fn out(&self, name: &str) -> String {
        let file = self.dir.path().join("out").join(name);
        file.to_str().unwrap().to_owned()
    }

    /// Writes a file `ago` seconds before now.
    fn write(&self, path: &str, content: &str, ago: i64) {
        fs::write(path, content).unwrap();
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs((self.now - ago) as u64);
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(at).unwrap();
    }

    fn queue(&mut self) -> &mut Vec<fake::Job> {
        &mut self.bridge.world.projects[0].render.jobs
    }

    /// Adds a job to the queue, or says where it is now.
    fn job(&mut self, id: &str, name: &str, percent: u8) {
        let folder = self.dir.path().join("out");
        let settings = [
            ("TargetDir", folder.to_str().unwrap()),
            ("OutputFilename", name),
        ];
        let job = fake::Job {
            id: id.to_owned(),
            timeline: format!("Montage {id}"),
            settings: settings
                .map(|(name, value)| (name.to_owned(), value.into()))
                .into(),
            percent,
            ..fake::Job::default()
        };
        let queue = self.queue();
        queue.retain(|one| one.id != id);
        queue.push(job);
    }

    /// What the session helper does each minute.
    fn minute(&mut self, follower: &mut Follower) {
        self.now += 60;
        let (settled, counted) = follower.known();
        let (settled, counted) = (settled.clone(), counted.clone());
        let watch = Watch {
            renders: Some(&settled),
            counted: Some(&counted),
            team_project: self.known.as_deref(),
            ..Watch::default()
        };
        let seen = self.bridge.observe(&watch).unwrap();
        let volume = self.volume();
        follower.look(self, &volume, &seen);
    }

    fn follower(&self) -> Follower {
        Follower {
            wait: Duration::ZERO,
            ..Follower::default()
        }
    }

    fn state(&self) -> State {
        read_json(&state_file(&self.volume().join("Film")))
    }

    fn stage(&self, id: &str) -> Option<Stage> {
        self.state().jobs.get(id).map(|entry| entry.stage.clone())
    }

    /// The paths that a synchronization leaves alone.
    fn held(&self) -> Vec<String> {
        let file = dir_of(&self.volume().join("Film")).join(UNFINISHED);
        let held: Vec<Held> = read_json(&file);
        held.into_iter().map(|one| one.path).collect()
    }

    /// The names asked for, and their timelines.
    fn sent(&self) -> Vec<(String, String)> {
        let items = self.asked.iter().flatten();
        items
            .map(|item| {
                let name = Path::new(&item.path).file_name().unwrap();
                let name = name.to_str().unwrap().to_owned();
                (name, item.timeline.clone().unwrap_or_default())
            })
            .collect()
    }
}

fn sent(name: &str, id: &str) -> Vec<(String, String)> {
    vec![(name.to_owned(), format!("Montage {id}"))]
}

fn done() -> Option<Stage> {
    Some(Stage::Done {
        target: "Exports/film.mov".to_owned(),
    })
}

#[test]
fn a_finished_render_is_sent_once() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    let film = fake.out("film.mov");
    fake.job("j1", "film.mov", 0);
    fake.minute(&mut follower);
    fake.write(&film, "ha", 0);
    fake.job("j1", "film.mov", 40);
    fake.minute(&mut follower);
    assert!(fake.asked.is_empty());
    assert_eq!(fake.held(), [&*film]);

    fake.write(&film, "half and more", 0);
    fake.job("j1", "film.mov", 100);
    for _ in 0..3 {
        fake.minute(&mut follower);
    }
    assert_eq!(fake.sent(), sent("film.mov", "j1"));
    assert_eq!(fake.stage("j1"), done());
    assert!(fake.held().is_empty());
    assert!(follower.known().0.contains("j1"), "not asked again");
    assert_eq!(
        list(&fake.volume(), "Film").renders,
        [],
        "the team's list has it"
    );

    // The session helper starts again.
    let mut follower = fake.follower();
    fake.minute(&mut follower);
    assert_eq!(fake.asked.len(), 1);

    // Rendered again to the same place.
    fake.job("j1", "film.mov", 10);
    fake.write(&film, "se", 0);
    fake.minute(&mut follower);
    assert_eq!(fake.stage("j1"), Some(Stage::Unfinished));
    fake.write(&film, "second", 0);
    fake.job("j1", "film.mov", 100);
    fake.minute(&mut follower);
    assert_eq!(fake.asked.len(), 2);
}

#[test]
fn a_published_render_is_told_once() {
    let mut fake = Fake::new();
    let (teller, mut told) = crate::notify::channel();
    let telling = || Follower {
        wait: Duration::ZERO,
        ..Follower::telling(teller.clone())
    };
    let mut follower = telling();
    fake.job("j1", "film.mov", 0);
    fake.minute(&mut follower);
    fake.write(&fake.out("film.mov"), "whole", 0);
    fake.job("j1", "film.mov", 100);
    for _ in 0..3 {
        fake.minute(&mut follower);
    }
    let event = told.try_recv().unwrap();
    assert!(
        matches!(&event, banc_proto::news::Event::RenderDone { project, .. } if project == "Film"),
        "{event:?}"
    );
    // The session helper starts again.
    fake.minute(&mut telling());
    assert!(told.try_recv().is_err());
}

#[test]
fn drawings_that_show_in_a_render_are_told_once() {
    use banc_resolve::fake::{Montage, Timeline, VideoTrack};
    use banc_resolve::review::TRACK;

    let mut fake = Fake::new();
    let (teller, mut told) = crate::notify::channel();
    let telling = || Follower {
        wait: Duration::ZERO,
        ..Follower::telling(teller.clone())
    };
    let project = &mut fake.bridge.world.projects[0];
    project.timelines.push(Timeline {
        id: "t1".to_owned(),
        name: "Montage j1".to_owned(),
        items: Vec::new(),
    });
    project.current_timeline = Some("t1".to_owned());
    let track = VideoTrack {
        name: TRACK.to_owned(),
        enabled: true,
    };
    let montage = Montage {
        tracks: vec![track],
        ..Montage::default()
    };
    project.montages.insert("t1".to_owned(), montage);
    let mut follower = telling();
    // Nothing started yet, then another timeline.
    fake.job("j1", "film.mov", 0);
    fake.job("j2", "autre.mov", 50);
    fake.minute(&mut follower);
    assert!(told.try_recv().is_err());
    fake.job("j1", "film.mov", 10);
    fake.minute(&mut follower);
    let expected = Event::ReviewShown {
        project: "Film".to_owned(),
        timeline: "Montage j1".to_owned(),
    };
    assert_eq!(told.try_recv().ok(), Some(expected));
    fake.job("j1", "film.mov", 60);
    fake.minute(&mut follower);
    // The session helper starts again.
    fake.minute(&mut telling());
    assert!(told.try_recv().is_err());
    // With the track off, another render says nothing.
    let montages = &mut fake.bridge.world.projects[0].montages;
    montages.get_mut("t1").unwrap().tracks[0].enabled = false;
    fake.job("j3", "encore.mov", 10);
    fake.queue().last_mut().unwrap().timeline = "Montage j1".to_owned();
    fake.minute(&mut follower);
    assert!(told.try_recv().is_err());
}

#[test]
fn a_render_made_from_proxies_is_told_once_and_marked() {
    let mut fake = Fake::new();
    let (teller, mut told) = crate::notify::channel();
    let telling = || Follower {
        wait: Duration::ZERO,
        ..Follower::telling(teller.clone())
    };
    let project = &mut fake.bridge.world.projects[0];
    let small = "/volume/Film/Rushes/D01/A1/Proxy/A001.mp4";
    project.root.add_clip("c1", "A001.mp4", Some(small));
    let item = fake::Item {
        track: banc_resolve::bridge::TrackKind::Video,
        track_index: 1,
        start: 0,
        end: 50,
        source_start: Some(0),
        source_end: Some(49),
        clip: Some("c1".to_owned()),
    };
    project.timelines.push(fake::Timeline {
        id: "t1".to_owned(),
        name: "Montage j1".to_owned(),
        items: vec![item],
    });
    let mut follower = telling();
    fake.job("j1", "film.mov", 0);
    fake.minute(&mut follower);
    assert!(told.try_recv().is_err(), "it did not start");
    fake.job("j1", "film.mov", 10);
    fake.minute(&mut follower);
    let expected = Event::RenderOnProxies {
        project: "Film".to_owned(),
        timeline: "Montage j1".to_owned(),
        count: 1,
    };
    assert_eq!(told.try_recv().ok(), Some(expected.clone()));
    // The clip gets its original meanwhile: the render had begun without it.
    let clip = &mut fake.bridge.world.projects[0].root.clips[0];
    clip.path = Some("/volume/Film/Rushes/D01/A1/A001.braw".to_owned());
    fake.minute(&mut telling());
    assert!(told.try_recv().is_err());
    let film = fake.out("film.mov");
    fake.write(&film, "film", 0);
    fake.job("j1", "film.mov", 100);
    fake.minute(&mut follower);
    assert_eq!(fake.asked.concat()[0].on_proxies, Some(1));
    assert!(!matches!(
        told.try_recv(),
        Ok(Event::RenderOnProxies { .. })
    ));

    // Rendered again, from the originals this time.
    fake.now += 600;
    fake.write(&film, "again", 0);
    fake.job("j1", "film.mov", 100);
    fake.minute(&mut follower);
    fake.minute(&mut follower);
    assert_eq!(fake.asked.concat()[1].on_proxies, Some(0));
}

#[test]
fn a_render_between_two_looks_is_seen_by_its_new_file() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    let film = fake.out("film.mov");
    fake.write(&film, "first", 0);
    fake.job("j1", "film.mov", 100);
    fake.minute(&mut follower);
    assert_eq!(fake.stage("j1"), Some(Stage::Old), "never looked before");
    fake.minute(&mut follower);
    assert!(fake.asked.is_empty());

    // Started and finished within a minute, each time.
    fake.write(&film, "second", 0);
    fake.minute(&mut follower);
    let teaser = fake.out("teaser.mp4");
    fake.write(&teaser, "teaser", 0);
    fake.job("j2", "teaser.mp4", 100);
    fake.minute(&mut follower);
    let names: Vec<_> = fake.sent().into_iter().map(|one| one.0).collect();
    assert_eq!(names, ["film.mov", "teaser.mp4"]);
}

#[test]
fn an_old_render_stays_where_it_is() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    fake.minute(&mut follower);
    let film = fake.out("film.mov");
    fake.write(&film, "last month", 30 * 24 * 3600);
    fake.job("j1", "film.mov", 100);
    fake.job("j2", "gone.mov", 100);
    fake.minute(&mut follower);
    assert_eq!(fake.stage("j1"), Some(Stage::Old));
    assert_eq!(fake.stage("j2"), Some(Stage::Old));
    assert!(fake.asked.is_empty());
    let shown = list(&fake.volume(), "Film").renders;
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0].name, "film.mov");
    assert_eq!(shown[0].stage, Stage::Old);

    // Banc was away for two weeks: within what it may have missed, but old.
    fake.now += 14 * 24 * 3600;
    fake.write(&film, "last week", 10 * 24 * 3600);
    fake.minute(&mut follower);
    assert_eq!(fake.stage("j1"), Some(Stage::Old));
    // The next one is from yesterday.
    fake.now += 24 * 3600;
    fake.write(&film, "yesterday", 3600);
    fake.minute(&mut follower);
    assert_eq!(fake.stage("j1"), done());
}

#[test]
fn a_cancelled_or_failed_render_is_not_sent() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    let film = fake.out("film.mov");
    fake.job("j1", "film.mov", 30);
    fake.write(&film, "a third", 0);
    fake.minute(&mut follower);
    // Failed, whatever its percentage.
    fake.queue()[0].percent = 100;
    fake.queue()[0].failed = true;
    fake.minute(&mut follower);
    assert_eq!(fake.stage("j1"), Some(Stage::Unfinished));
    // Cancelled, then taken out of the queue.
    fake.queue()[0].percent = 0;
    fake.minute(&mut follower);
    fake.queue().clear();
    for _ in 0..3 {
        fake.minute(&mut follower);
        assert_eq!(fake.stage("j1"), Some(Stage::Unseen));
        assert_eq!(fake.held(), [&*film], "half of a file");
    }
    // A person replaced it, or deleted it.
    fake.write(&film, "another file", 0);
    fake.minute(&mut follower);
    assert_eq!(fake.stage("j1"), None);
    assert!(fake.held().is_empty());
    assert!(fake.asked.is_empty());
}

#[test]
fn no_queue_is_not_an_empty_one() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    let film = fake.out("film.mov");
    fake.job("j1", "film.mov", 30);
    fake.write(&film, "a third", 0);
    fake.minute(&mut follower);
    fake.bridge.world.no_render_list = true;
    fake.minute(&mut follower);
    assert_eq!(fake.stage("j1"), Some(Stage::Unfinished));
    assert_eq!(fake.held(), [&*film]);
}

#[test]
fn several_files_are_said_and_not_sent() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    let earlier = fake.out("earlier.mov");
    fake.write(&earlier, "of another day", 24 * 3600);
    fake.job("j1", "clip 1.mov", 50);
    fake.minute(&mut follower);
    for name in ["clip 1.mov", "clip 2.mov"] {
        fake.write(&fake.out(name), name, 0);
    }
    fake.minute(&mut follower);
    assert_eq!(fake.held().len(), 2, "both may be half written");
    fake.job("j1", "clip 1.mov", 100);
    fake.minute(&mut follower);
    assert_eq!(fake.stage("j1"), Some(skipped("several")));

    // With its sound apart.
    fake.now += 3600;
    fake.job("j2", "film.mov", 100);
    fake.queue()[1].took_ms = Some(20_000);
    fake.write(&fake.out("film.mov"), "film", 0);
    fake.write(&fake.out("film.wav"), "sound", 10);
    fake.minute(&mut follower);
    assert_eq!(fake.stage("j2"), Some(skipped("several")));
    assert!(fake.asked.is_empty());

    // Two jobs of the same folder are two renders.
    fake.now += 3600;
    for (id, name) in [("j3", "a.mp4"), ("j4", "b.mp4")] {
        fake.job(id, name, 100);
        fake.write(&fake.out(name), name, 0);
    }
    fake.minute(&mut follower);
    assert_eq!(fake.asked.concat().len(), 2);
}

#[test]
fn proxies_belong_to_another_lot() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    let folder = fake.volume().join("Film").join("Rushes").join("Proxy");
    fs::create_dir_all(&folder).unwrap();
    fake.job("j1", "a.mov", 100);
    let target = folder.to_str().unwrap().into();
    let settings = &mut fake.queue()[0].settings;
    settings.insert("TargetDir".to_owned(), target);
    fake.minute(&mut follower);
    fake.write(folder.join("a.mov").to_str().unwrap(), "proxy", 0);
    fake.minute(&mut follower);
    assert!(fake.state().jobs.is_empty());

    // A folder of that name elsewhere is anyone's.
    let volume = fake.volume();
    assert!(!is_proxy(&fake.out("film.mov"), &volume));
    assert!(!is_proxy("/Users/lea/Proxy/film.mov", &volume));
    assert!(is_proxy(r"B:\Film\Rushes\proxy\a.mov", &volume));
}

#[test]
fn two_jobs_on_one_path_are_one_file() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    let film = fake.out("film.mov");
    fake.job("j1", "film.mov", 0);
    fake.job("j2", "film.mov", 0);
    fake.minute(&mut follower);
    fake.write(&film, "first", 0);
    fake.job("j2", "film.mov", 0);
    fake.queue()[0].percent = 100;
    fake.minute(&mut follower);
    assert!(fake.asked.is_empty(), "the second will write over it");
    fake.write(&film, "second", 0);
    fake.queue()[1].percent = 100;
    fake.minute(&mut follower);
    assert_eq!(fake.sent(), sent("film.mov", "j2"));
    assert_eq!((fake.stage("j1"), fake.stage("j2")), (done(), done()));
}

#[test]
fn resolve_closed_right_after_a_render() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    let film = fake.out("film.mov");
    fake.job("j1", "film.mov", 50);
    fake.minute(&mut follower);
    // Its end was not seen: the queue says it at the next opening.
    fake.write(&film, "film", 0);
    fake.job("j1", "film.mov", 100);
    follower.resolve_closed(&mut fake);
    assert!(fake.asked.is_empty());
    assert_eq!(fake.held(), [&*film]);
    fake.now += 24 * 3600;
    fake.minute(&mut follower);
    assert_eq!(fake.stage("j1"), done());

    // Its end was seen, but `banc-agent` could not work.
    fake.error = Some("server_unreachable");
    fake.job("j2", "teaser.mp4", 100);
    fake.write(&fake.out("teaser.mp4"), "teaser", 0);
    fake.minute(&mut follower);
    assert_eq!(fake.stage("j2"), Some(Stage::Waiting { reason: None }));
    let error = list(&fake.volume(), "Film").error;
    assert_eq!(error.as_deref(), Some("server_unreachable"));
    fake.error = None;
    follower.resolve_closed(&mut fake);
    assert_eq!(fake.stage("j2"), done(), "without waiting for its turn");
    assert_eq!(fake.state().error, None);
}

#[test]
fn a_file_that_cannot_go_is_tried_again_less_and_less() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    let film = fake.out("film.mov");
    let later = Outcome::Later {
        reason: "no_space".to_owned(),
    };
    fake.says.insert(film.clone(), later);
    fake.job("j1", "film.mov", 50);
    fake.minute(&mut follower);
    fake.write(&film, "film", 0);
    fake.job("j1", "film.mov", 100);
    for _ in 0..8 {
        fake.minute(&mut follower);
    }
    assert_eq!(fake.asked.len(), 4, "after 1, 2 and 4 minutes");
    let reason = Some("no_space".to_owned());
    assert_eq!(fake.stage("j1"), Some(Stage::Waiting { reason }));
    fake.says.clear();
    for _ in 0..8 {
        fake.minute(&mut follower);
    }
    assert_eq!(fake.stage("j1"), done());
}

#[test]
fn a_long_copy_does_not_hold_the_observation() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    let film = fake.out("film.mov");
    fake.slow = true;
    fake.job("j1", "film.mov", 50);
    fake.minute(&mut follower);
    fake.write(&film, "film", 0);
    fake.job("j1", "film.mov", 100);
    for _ in 0..3 {
        fake.minute(&mut follower);
    }
    assert_eq!(fake.asked.len(), 1);
    assert_eq!(fake.stage("j1"), Some(Stage::Waiting { reason: None }));
    let outcome = Outcome::Ready {
        target: "Exports/film.mov".to_owned(),
        file: String::new(),
    };
    let found = Found {
        path: film,
        outcome,
    };
    fake.pending.take().unwrap().send(Ok(vec![found])).unwrap();
    fake.minute(&mut follower);
    assert_eq!(fake.stage("j1"), done());
}

#[test]
fn another_project_is_left_alone() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    fake.bridge.world.projects[0].id = "p2".to_owned();
    fake.job("j1", "film.mov", 100);
    fake.write(&fake.out("film.mov"), "film", 0);
    fake.minute(&mut follower);
    fake.minute(&mut follower);
    assert!(fake.asked.is_empty());
    assert_eq!(fake.state(), State::default());
    assert_eq!(list(&fake.volume(), "Pub").renders, []);
    assert_eq!(list(&fake.volume(), "../Film").renders, []);
}

#[test]
fn the_jobs_of_the_proxies_are_not_exports() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    fake.minute(&mut follower);
    // Holds the settings of the person, whose last render is there.
    let film = fake.out("film.mov");
    fake.write(&film, "ha", 0);
    for (id, percent) in [("settings", 0), ("proxy", 100)] {
        fake.job(id, "film.mov", percent);
        fake.queue().last_mut().unwrap().timeline = format!("{TAG}42");
    }
    fake.minute(&mut follower);
    assert!(fake.asked.is_empty());
    assert_eq!(fake.held(), Vec::<String>::new());
    assert_eq!(fake.state().jobs, BTreeMap::new());
}

/// Resolve hides its library for the whole render, and the project was never
/// seen before: its queue cannot be read until the end.
#[test]
fn a_render_begun_before_the_project_was_known_is_published() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    let (film, old) = (fake.out("film.mov"), fake.out("old.mov"));
    fake.write(&old, "old", 3600);
    fake.job("old", "old.mov", 100);
    fake.job("j1", "film.mov", 10);
    fake.known = None;
    fake.bridge.world.rendering = Some("j1".to_owned());
    for _ in 0..30 {
        fake.minute(&mut follower);
    }
    assert_eq!(fake.state(), State::default(), "nothing was read");

    fake.write(&film, "whole", 0);
    fake.job("j1", "film.mov", 100);
    fake.bridge.world.rendering = None;
    fake.minute(&mut follower);
    assert_eq!(fake.sent(), sent("film.mov", "j1"));
    assert_eq!(fake.stage("old"), Some(Stage::Old));
}

#[test]
fn a_render_of_a_known_project_is_followed_to_its_end() {
    let mut fake = Fake::new();
    let mut follower = fake.follower();
    fake.minute(&mut follower);
    let film = fake.out("film.mov");
    fake.write(&film, "ha", 0);
    fake.job("j1", "film.mov", 10);
    fake.bridge.world.rendering = Some("j1".to_owned());
    fake.minute(&mut follower);
    assert_eq!(fake.stage("j1"), Some(Stage::Unfinished));
    assert_eq!(fake.held(), std::slice::from_ref(&film));
    fake.write(&film, "whole", 0);
    fake.job("j1", "film.mov", 100);
    fake.bridge.world.rendering = None;
    fake.minute(&mut follower);
    assert_eq!(fake.sent(), sent("film.mov", "j1"));
}

#[test]
fn the_pause_is_renewed_and_ends() {
    let mut fake = Fake::new();
    let mut look = |rendering| {
        fake.bridge.world.rendering = rendering;
        let finished = BTreeSet::new();
        fake.bridge.observe(&Watch {
            renders: Some(&finished),
            ..Watch::default()
        })
    };
    let (busy, idle) = (look(Some("j1".to_owned())), look(None));
    // The first look during a render is enough, even at a project that
    // nobody can place.
    assert_eq!(busy.as_ref().unwrap().project, None);
    let silent = Err(BridgeError::ScriptingDisabled);
    let mut pause = Pause::default();
    assert_eq!(pause.after(&idle, 0), None, "nothing to say");
    assert_eq!(pause.after(&silent, 0), None, "it never rendered");
    assert_eq!(pause.after(&busy, 0), Some(BUSY_LIMIT));
    assert_eq!(pause.after(&busy, 60), Some(BUSY_LIMIT));
    assert_eq!(pause.after(&silent, 120), Some(BUSY_LIMIT));
    let dialog = Err(BridgeError::DialogOpen);
    assert_eq!(pause.after(&dialog, 150), Some(BUSY_LIMIT));
    assert_eq!(pause.after(&idle, 180), Some(Duration::ZERO));
    assert_eq!(pause.after(&idle, 240), None, "said once");
    // Resolve that never answers again does not silence the workstation.
    pause.after(&busy, 300);
    assert_eq!(pause.after(&silent, 300 + UNSEEN), Some(Duration::ZERO));
    pause.after(&busy, 9000);
    let closed = Err(BridgeError::ResolveClosed);
    assert_eq!(pause.after(&closed, 9060), Some(Duration::ZERO));
    assert_eq!(pause.end(), None);
}
