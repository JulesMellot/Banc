use banc_proto::render::{Refusal, State as JobState};
use banc_resolve::bridge::TrackKind;
use banc_resolve::fake::{FakeBridge, Fault, Item, Media, RenderFault, Timeline, World};
use serde_json::json;

use super::*;

const NAME: &str = "Montage 16/9";
const MINUTE: Duration = Duration::from_secs(60);

type Event = Box<dyn FnOnce(&mut Fake)>;

/// A workstation, its Resolve, and the server's answers.
struct Fake {
    bridge: FakeBridge,
    dir: tempfile::TempDir,
    /// The `.drp` of the version.
    version: Vec<u8>,
    now: Duration,
    alone: bool,
    needs_nobody: bool,
    /// Whether the lease holds.
    ours: bool,
    held: Option<Lease>,
    /// Given by [`render::Request::Next`].
    jobs: Vec<Job>,
    offers: Vec<Offer>,
    said: Vec<Outcome>,
    /// The project does not come, for this long.
    away: Duration,
    ready: Result<(), Blocked>,
    originals: Originals,
    synced: Vec<Vec<String>>,
    /// The answer to an export.
    export: Result<consolidation::Outcome, String>,
    exported: Vec<(String, String)>,
    /// What happens at the call with this name, the first time.
    events: Vec<(&'static str, Event)>,
    calls: Vec<&'static str>,
}

impl Fake {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("out")).unwrap();
        fs::create_dir(dir.path().join("state")).unwrap();
        let media = dir.path().join("A001.mov");
        Media::default().write(&media).unwrap();
        // The project as its author exported it.
        let mut author = World::default();
        let project = author.open_new("p1", "Film");
        project
            .root
            .add_clip("c1", "A001.mov", Some(media.to_str().unwrap()));
        project.timelines.push(Timeline {
            id: "t1".to_owned(),
            name: NAME.to_owned(),
            items: vec![Item {
                track: TrackKind::Video,
                track_index: 1,
                start: 0,
                end: 100,
                source_start: None,
                source_end: None,
                clip: Some("c1".to_owned()),
            }],
        });
        let version = serde_json::to_vec(&author.projects[0]).unwrap();
        // The library, with a project of the team, and Resolve closed.
        let mut bridge = FakeBridge::default();
        bridge.world.open_new("p1", "Film");
        bridge.world.current_project = None;
        bridge.world.fault = Some(Fault::Closed);
        bridge.world.presets.insert("ProRes".to_owned(), json!({}));
        let target = "Exports/Film.mov".to_owned();
        let file = String::new();
        Self {
            bridge,
            dir,
            version,
            now: Duration::ZERO,
            alone: true,
            needs_nobody: false,
            ours: true,
            held: None,
            jobs: Vec::new(),
            offers: Vec::new(),
            said: Vec::new(),
            away: Duration::ZERO,
            ready: Ok(()),
            originals: Originals {
                fits: true,
                ..Originals::default()
            },
            synced: Vec::new(),
            export: Ok(consolidation::Outcome::Ready { target, file }),
            exported: Vec::new(),
            events: Vec::new(),
            calls: Vec::new(),
        }
    }

    fn with_job() -> Self {
        let mut fake = Self::new();
        fake.jobs.push(job(&fake.version));
        fake
    }

    fn at(mut self, call: &'static str, event: impl FnOnce(&mut Self) + 'static) -> Self {
        self.events.push((call, Box::new(event)));
        self
    }

    fn call(&mut self, name: &'static str) {
        self.calls.push(name);
        if let Some(at) = self.events.iter().position(|(call, _)| *call == name) {
            let (_, event) = self.events.remove(at);
            event(self);
        }
    }

    fn state_dir(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn offer(&mut self) -> After {
        let dir = self.state_dir();
        offer(self, &dir, true)
    }

    fn state(&self) -> State {
        Memory::load(&self.state_dir()).state
    }

    /// The projects of the library.
    fn library(&self) -> Vec<&str> {
        let projects = self.bridge.world.projects.iter();
        projects.map(|one| one.name.as_str()).collect()
    }

    fn is_closed(&self) -> bool {
        self.bridge.world.fault == Some(Fault::Closed)
    }

    /// Nothing of the render is left anywhere.
    fn assert_clean(&self) {
        assert_eq!(self.library(), ["Film"]);
        assert_eq!(self.state(), State::default());
        let out = self.dir.path().join("out");
        assert_eq!(fs::read_dir(out).unwrap().count(), 0);
        assert!(!self.state_dir().join("render-job.drp").exists());
        assert_eq!(self.held, None);
    }
}

/// The calls of [`FakeBridge`] go through here, for the events.
impl Station for Fake {
    fn bridge(&mut self) -> &mut dyn Bridge {
        self.call("bridge");
        &mut self.bridge
    }

    fn queue(&mut self, request: render::Request) -> Option<Reply> {
        match request {
            render::Request::Next { offer } => {
                self.offers.push(offer);
                let job = self.jobs.pop().filter(|_| offer.idle);
                Some(
                    job.map_or(Reply::Nothing { again_secs: None }, |job| Reply::Job {
                        job: Box::new(job),
                    }),
                )
            }
            render::Request::Report { outcome, .. } => {
                self.call("report");
                self.said.push(outcome);
                Some(if self.ours {
                    Reply::Noted
                } else {
                    Reply::Refused {
                        reason: Refusal::LeaseLost,
                    }
                })
            }
            _ => None,
        }
    }

    fn hold(&mut self, lease: Option<Lease>) {
        self.held = lease;
    }

    fn needs_nobody(&mut self, needed: bool) {
        self.needs_nobody = needed;
    }

    fn halt(&mut self) -> Option<Halt> {
        assert!(self.held.is_some(), "a step without the lease");
        if !self.ours {
            return Some(Halt::Lost);
        }
        (self.needs_nobody && !self.alone).then_some(Halt::Attended)
    }

    fn unattended(&mut self) -> bool {
        self.alone
    }

    fn resolve_running(&mut self) -> Option<bool> {
        Some(!self.is_closed())
    }

    fn name(&mut self, project: i64) -> Result<Option<String>, String> {
        Ok((project == 1).then(|| "Film".to_owned()))
    }

    fn sync(&mut self, name: &str, files: &[String]) -> Result<(), String> {
        assert_eq!(name, "Film");
        self.call("sync");
        if self.now < self.away {
            return Err("project_syncing".to_owned());
        }
        self.synced.push(files.to_vec());
        if !files.is_empty() {
            self.originals.files.clear();
        }
        Ok(())
    }

    fn fetch(&mut self, _hash: Hash, to: &Path) -> Result<(), String> {
        self.call("fetch");
        fs::write(to, &self.version).unwrap();
        Ok(())
    }

    fn originals(&mut self, _name: &str, paths: &[String]) -> Result<Originals, String> {
        assert_eq!(paths.len(), 1);
        self.call("originals");
        Ok(self.originals.clone())
    }

    fn export(
        &mut self,
        name: &str,
        file: &Path,
        timeline: &str,
    ) -> Result<consolidation::Outcome, String> {
        self.call("export");
        assert!(file.is_file());
        self.exported.push((name.to_owned(), timeline.to_owned()));
        self.export.clone()
    }

    fn ready(&mut self) -> Result<(), Blocked> {
        self.ready.clone()
    }

    fn start_resolve(&mut self) -> Result<(), Blocked> {
        assert!(self.is_closed(), "Resolve started twice");
        self.bridge.world.fault = None;
        self.call("start");
        Ok(())
    }

    fn output(&mut self) -> io::Result<PathBuf> {
        Ok(self.dir.path().join("out"))
    }

    fn pause(&mut self, time: Duration) {
        self.now += time;
        self.call("pause");
    }

    fn now(&mut self) -> Duration {
        self.now
    }
}

fn job(version: &[u8]) -> Job {
    Job {
        id: 12,
        order: render::Order {
            project: 1,
            version: 3,
            timeline: NAME.to_owned(),
            preset: "ProRes".to_owned(),
            not_before: None,
            own_only: false,
        },
        hash: Some(Hash::of(version)),
        asked_by: 2,
        user: "Léa".to_owned(),
        machine: "mac-lea".to_owned(),
        asked_at: 0,
        state: JobState::Running,
        renderer: None,
        attempt: 1,
        failure: None,
        missing: Vec::new(),
        ended_at: None,
    }
}

fn failed(reason: Failure, missing: &[&str]) -> Outcome {
    let missing = missing.iter().map(|name| (*name).to_owned()).collect();
    Outcome::Failed { reason, missing }
}

#[test]
fn a_render_is_done_published_and_leaves_nothing() {
    let mut fake = Fake::with_job();
    assert_eq!(fake.offer(), After::Next);
    let published = [("Film".to_owned(), NAME.to_owned())];
    assert_eq!(fake.exported, published);
    // The lease is confirmed just before the publication.
    assert_eq!(fake.said, [Outcome::Running, Outcome::Done]);
    fake.assert_clean();
    assert!(fake.is_closed(), "Banc had started it");
    assert_eq!(fake.offer(), After::Wait);
}

#[test]
fn a_machine_in_use_takes_nothing() {
    let mut fake = Fake::with_job();
    fake.alone = false;
    assert_eq!(fake.offer(), After::Wait);
    // Someone left Resolve open: it is theirs.
    let mut fake = Fake::with_job();
    fake.bridge.world.fault = None;
    assert_eq!(fake.offer(), After::Wait);
    let offer = Offer {
        idle: false,
        for_others: true,
    };
    assert_eq!(fake.offers, [offer]);
    assert!(fake.calls.is_empty());
}

#[test]
fn someone_who_comes_back_before_the_render_gets_the_machine() {
    for step in ["sync", "fetch", "start", "originals"] {
        let mut fake = Fake::with_job().at(step, |fake| fake.alone = false);
        assert_eq!(fake.offer(), After::Rest, "{step}");
        assert_eq!(fake.said, [Outcome::GivenBack], "{step}");
        assert!(fake.exported.is_empty());
        fake.assert_clean();
        // Resolve stays open for them if it had started.
        let started = ["start", "originals"].contains(&step);
        assert_eq!(!fake.is_closed(), started, "{step}");
        assert!(!fake.calls.contains(&"pause"), "{step}");
    }
}

#[test]
fn someone_who_only_touches_the_mouse_does_not_lose_the_render() {
    let mut fake = Fake::with_job().at("pause", |fake| fake.alone = false);
    assert_eq!(fake.offer(), After::Next);
    assert_eq!(fake.said.last(), Some(&Outcome::Done));
    fake.assert_clean();
    assert!(!fake.is_closed(), "someone is there: Resolve stays open");
}

#[test]
fn what_someone_opens_during_a_render_is_left_alone() {
    let mut fake = Fake::with_job().at("pause", |fake| {
        fake.alone = false;
        fake.bridge.world.rendering = None;
        fake.bridge.world.current_project = Some("p1".to_owned());
    });
    assert_eq!(fake.offer(), After::Rest);
    assert_eq!(fake.said, [Outcome::GivenBack]);
    assert_eq!(fake.bridge.world.current_project.as_deref(), Some("p1"));
    fake.assert_clean();
    assert!(!fake.is_closed());

    // They leave again before the end: their project is still open.
    let mut fake = Fake::with_job().at("pause", |fake| {
        fake.bridge.world.current_project = Some("p1".to_owned());
    });
    fake.offer();
    assert!(!fake.is_closed(), "a project is open");
    assert_eq!(fake.bridge.world.current_project.as_deref(), Some("p1"));
}

#[test]
fn a_render_that_someone_stops_is_given_back() {
    let mut fake = Fake::with_job();
    fake.bridge.world.render_fault = Some(RenderFault::Stopped);
    assert_eq!(fake.offer(), After::Rest);
    assert_eq!(fake.said, [Outcome::GivenBack]);
    fake.assert_clean();

    // They close Resolve: the project is removed the next time it opens.
    let mut fake = Fake::with_job().at("pause", |fake| {
        fake.bridge.world.fault = Some(Fault::Closed);
        fake.bridge.world.current_project = None;
        fake.bridge.world.rendering = None;
    });
    assert_eq!(fake.offer(), After::Rest);
    assert_eq!(fake.library().len(), 2);
    let dir = fake.state_dir();
    assert!(sweep_again(&mut fake, &dir), "Resolve is closed");
    fake.bridge.world.fault = None;
    fake.alone = false;
    assert!(!sweep_again(&mut fake, &dir));
    fake.assert_clean();
}

/// Resolve shows an error as the render starts: only a person here can answer.
#[test]
fn a_dialog_gives_the_render_to_another_machine() {
    let mut fake = Fake::with_job().at("pause", |fake| {
        fake.bridge.world.rendering = None;
        fake.bridge.world.dialog = true;
    });
    assert_eq!(fake.offer(), After::Rest);
    assert_eq!(fake.said, [Outcome::GivenBack]);
    let dir = fake.state_dir();
    assert!(sweep_again(&mut fake, &dir), "nothing is removed before");
    assert_eq!(fake.library().len(), 2);
    fake.bridge.world.dialog = false;
    assert!(!sweep_again(&mut fake, &dir));
    fake.assert_clean();
}

#[test]
fn a_lost_lease_publishes_nothing() {
    for step in ["sync", "originals", "pause", "report"] {
        let mut fake = Fake::with_job().at(step, |fake| fake.ours = false);
        assert_eq!(fake.offer(), After::Next, "{step}");
        assert!(fake.exported.is_empty(), "{step}");
        assert!(!fake.said.contains(&Outcome::Done), "{step}");
        fake.assert_clean();
        assert!(fake.is_closed(), "{step}");
    }
}

#[test]
fn what_is_missing_is_said_by_its_name_and_nothing_renders() {
    let check = |fake: &mut Fake, reason, missing: &[&str]| {
        fake.offer();
        assert_eq!(fake.said, [failed(reason, missing)]);
        assert!(!fake.calls.contains(&"pause"), "a render was followed");
        fake.assert_clean();
    };
    let mut fake = Fake::with_job();
    fake.jobs[0].order.timeline = "Autre".to_owned();
    check(&mut fake, Failure::TimelineMissing, &["Autre"]);

    let mut fake = Fake::with_job();
    fake.jobs[0].order.preset = "YouTube".to_owned();
    check(&mut fake, Failure::PresetMissing, &["YouTube"]);

    let mut fake = Fake::with_job();
    let here = fake.dir.path().join("A001.mov");
    fake.originals.outside = vec![
        here.to_str().unwrap().to_owned(),
        r"D:\Perso\voix.wav".to_owned(),
    ];
    fake.originals.retired = vec!["Rushes/D01/B001.mov".to_owned()];
    let missing = ["B001.mov", "voix.wav"];
    check(&mut fake, Failure::OriginalsMissing, &missing);

    let mut fake = Fake::with_job();
    fake.originals.on_proxies = vec!["Rushes/D01/Proxy/A001.mp4".to_owned()];
    check(&mut fake, Failure::OnProxies, &["A001.mp4"]);

    let mut fake = Fake::with_job();
    let detail = vec!["Neat Video".to_owned()];
    let reason = "packages".to_owned();
    fake.ready = Err(Blocked { reason, detail });
    check(&mut fake, Failure::PluginMissing, &["Neat Video"]);
    assert!(fake.calls.iter().all(|call| *call == "report"));

    let mut fake = Fake::with_job();
    fake.originals.files = vec!["Rushes/D01/A001.mov".to_owned()];
    fake.originals.fits = false;
    check(&mut fake, Failure::DiskFull, &[]);

    let mut fake = Fake::with_job();
    fake.jobs[0].hash = Some(Hash::of(b"another"));
    check(&mut fake, Failure::VersionUnavailable, &[]);
    let mut fake = Fake::with_job();
    fake.jobs[0].order.project = 9;
    check(&mut fake, Failure::VersionUnavailable, &[]);
}

#[test]
fn the_originals_are_fetched_first() {
    let mut fake = Fake::with_job();
    let files = vec!["Rushes/D01/A001.mov".to_owned()];
    fake.originals.files.clone_from(&files);
    fake.offer();
    assert_eq!(fake.synced, [Vec::new(), files]);
    assert_eq!(fake.said.last(), Some(&Outcome::Done));
}

#[test]
fn a_render_that_fails_says_so() {
    for fault in [RenderFault::Fails, RenderFault::Refused, RenderFault::Stuck] {
        let mut fake = Fake::with_job();
        fake.bridge.world.render_fault = Some(fault);
        assert_eq!(fake.offer(), After::Next);
        let resolve = failed(Failure::ResolveFailed, &[]);
        assert_eq!(fake.said, [resolve], "{fault:?}");
        assert!(fake.exported.is_empty());
        fake.assert_clean();
    }
    let mut fake = Fake::with_job();
    fake.export = Ok(consolidation::Outcome::Later {
        reason: "no_space".to_owned(),
    });
    fake.offer();
    let not_published = failed(Failure::NotPublished, &[]);
    assert_eq!(fake.said.last(), Some(&not_published));
    assert!(fake.exported.len() > 1, "tried again");
    fake.assert_clean();
}

#[test]
fn another_synchronization_is_waited_for() {
    let mut fake = Fake::with_job();
    fake.away = MINUTE * 3;
    fake.offer();
    assert_eq!(fake.said.last(), Some(&Outcome::Done));
    let mut fake = Fake::with_job();
    fake.away = MINUTE * 60;
    assert_eq!(fake.offer(), After::Rest);
    assert_eq!(fake.said, [Outcome::GivenBack]);
    assert!(fake.is_closed() && !fake.calls.contains(&"start"));
}

/// The helper ends at any step: the next one cleans, and says the truth.
#[test]
fn a_helper_that_crashed_is_followed_by_one_that_cleans() {
    struct Crash;
    for step in ["sync", "fetch", "start", "originals", "pause", "export"] {
        let mut fake = Fake::with_job().at(step, |_| std::panic::panic_any(Crash));
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fake.offer()));
        assert!(ended.unwrap_err().is::<Crash>(), "{step}");
        fake.said.clear();
        fake.held = None;
        let dir = fake.state_dir();
        recover(&mut fake, &dir);
        assert_eq!(fake.said, [Outcome::GivenBack], "{step}");
        fake.assert_clean();
        assert!(fake.is_closed(), "{step}");
        fake.said.clear();
        recover(&mut fake, &dir);
        assert!(fake.said.is_empty(), "once");
    }
}

#[test]
fn a_crash_after_the_publication_is_a_render_that_is_done() {
    let mut fake = Fake::with_job();
    fake.offer();
    let dir = fake.state_dir();
    let mut memory = Memory::load(&dir);
    let lease = job(b"").lease();
    memory.state.current = Some(Current {
        lease,
        project: Temporary::new(lease),
        started: true,
        published: true,
    });
    memory.save().unwrap();
    fake.said.clear();
    recover(&mut fake, &dir);
    assert_eq!(fake.said, [Outcome::Done]);
}

#[test]
fn a_crash_leaves_the_open_project_of_someone_who_is_there() {
    struct Crash;
    let mut fake = Fake::with_job().at("pause", |_| std::panic::panic_any(Crash));
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fake.offer()));
    assert!(ended.is_err());
    fake.held = None;
    fake.alone = false;
    let open = fake.bridge.world.current_project.clone();
    let dir = fake.state_dir();
    recover(&mut fake, &dir);
    assert_eq!(fake.bridge.world.current_project, open);
    assert!(sweep_again(&mut fake, &dir), "still there");
    // They open their own project.
    fake.bridge.world.current_project = Some("p1".to_owned());
    fake.bridge.world.rendering = None;
    assert!(!sweep_again(&mut fake, &dir));
    assert_eq!(fake.bridge.world.current_project.as_deref(), Some("p1"));
    fake.assert_clean();
}

#[test]
fn only_what_the_state_names_is_removed() {
    let mut fake = Fake::with_job();
    let other = "Banc render 4-1-00000000000000ff";
    fake.bridge.world.open_new("other", other);
    fake.bridge.world.current_project = None;
    fs::create_dir(fake.dir.path().join("out").join(other)).unwrap();
    fake.offer();
    assert_eq!(fake.said.last(), Some(&Outcome::Done));
    // The render of another workstation, in the same library.
    assert_eq!(fake.library(), ["Film", other]);
    assert!(fake.dir.path().join("out").join(other).is_dir());
}

#[test]
fn a_refusal_or_a_long_silence_loses_the_lease() {
    let start = Instant::now();
    let mut heard = Heard {
        at: start,
        lost: false,
    };
    heard.take(&None, start + MINUTE);
    assert!(!heard.lost && !heard.is_old(start + MINUTE * 4));
    assert!(heard.is_old(start + LEASE));
    heard.take(&Some(Reply::Noted), start + MINUTE * 4);
    assert!(!heard.is_old(start + LEASE));
    let reason = Refusal::NotAllowed;
    heard.take(&Some(Reply::Refused { reason }), start + MINUTE * 5);
    assert!(heard.lost);
    heard.take(&Some(Reply::Noted), start + MINUTE * 6);
    assert!(heard.lost, "for good");
}
