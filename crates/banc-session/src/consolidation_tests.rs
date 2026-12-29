use banc_resolve::bridge::Watch;
use banc_resolve::fake::{FakeBridge, Fault, ReplaceFault};

use super::*;

const NOW: i64 = 1_800_000_000;

/// Resolve with a project of Banc, and a `banc-agent` that copies to
/// `Audio/` at once.
struct Fake {
    bridge: FakeBridge,
    /// Its answer for a source, instead of a copy.
    says: BTreeMap<String, Outcome>,
    error: Option<&'static str>,
    /// It does not answer before this is dropped.
    slow: bool,
    pending: Option<mpsc::Sender<Answered>>,
    /// The files asked for, call after call.
    asked: Vec<Vec<Item>>,
    now: i64,
    dir: tempfile::TempDir,
}

impl Desk for Fake {
    fn bridge(&mut self) -> &mut dyn Bridge {
        &mut self.bridge
    }

    fn bring(&mut self, volume: &Path, name: &str, items: Vec<Item>) -> mpsc::Receiver<Answered> {
        assert_eq!(name, "Film");
        self.asked.push(items.clone());
        let (tell, answer) = mpsc::channel();
        if self.slow {
            self.pending = Some(tell);
            return answer;
        }
        let done = |item: Item| {
            let said = self.says.get(&item.path).cloned();
            let outcome = said.unwrap_or_else(|| {
                let file_name = Path::new(&item.path).file_name().unwrap();
                let target = format!("Audio/{}", file_name.to_str().unwrap());
                let file = volume.join(name).join("Audio").join(file_name);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::copy(&item.path, &file).unwrap();
                let file = file.to_str().unwrap().to_owned();
                Outcome::Ready { target, file }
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
        let private = dir.path().join("volume/Film").join(LOCAL_DIR);
        fs::create_dir_all(&private).unwrap();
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
            dir,
        }
    }

    fn volume(&self) -> PathBuf {
        self.dir.path().join("volume")
    }

    fn settings(&self) -> PathBuf {
        self.dir.path().join("settings.json")
    }

    fn consolidator(&self) -> Consolidator {
        Consolidator {
            wait: Duration::ZERO,
            ..Consolidator::new(self.settings())
        }
    }

    /// A clip that uses a file of the downloads, in a timeline.
    fn import(&mut self, id: &str, name: &str) -> String {
        let file = self.dir.path().join(name);
        fs::write(&file, name).unwrap();
        let path = file.to_str().unwrap().to_owned();
        let project = &mut self.bridge.world.projects[0];
        project.root.add_clip(id, name, Some(&path));
        project.timelines.push(banc_resolve::fake::Timeline {
            id: format!("t{id}"),
            name: "Montage".to_owned(),
            items: vec![banc_resolve::fake::Item {
                track: banc_resolve::bridge::TrackKind::Audio,
                track_index: 1,
                start: 0,
                end: 24,
                source_start: None,
                source_end: None,
                clip: Some(id.to_owned()),
            }],
        });
        path
    }

    fn path_of(&self, id: &str) -> String {
        let clips = &self.bridge.world.projects[0].root.clips;
        let clip = clips.iter().find(|clip| clip.id == id).unwrap();
        clip.path.clone().unwrap()
    }

    fn target(&self, name: &str) -> String {
        let file = self.volume().join("Film").join("Audio").join(name);
        file.to_str().unwrap().to_owned()
    }

    /// What the session helper does each minute.
    fn minute(&mut self, consolidator: &mut Consolidator) {
        self.now += 60;
        let watch = Watch {
            clips: consolidator.watched(),
            ..Watch::default()
        };
        let seen = self.bridge.observe(&watch).unwrap();
        let volume = self.volume();
        consolidator.look(self, &volume, &seen);
    }

    fn minutes(&mut self, consolidator: &mut Consolidator, count: usize) {
        for _ in 0..count {
            self.minute(consolidator);
        }
    }

    fn ask(&self, step: Step) -> Answer {
        answer(&self.settings(), &self.volume(), "Film", step)
    }

    fn stages(&self) -> Vec<(String, Stage)> {
        let Answer::Listed { files, .. } = self.ask(Step::Look) else {
            panic!("blocked");
        };
        files.into_iter().map(|one| (one.name, one.stage)).collect()
    }

    fn stage(&self) -> Stage {
        let mut stages = self.stages();
        assert_eq!(stages.len(), 1);
        stages.remove(0).1
    }

    fn stopped(&self) -> Option<Swap> {
        Settings::load(&self.settings()).stopped.map(|one| one.why)
    }

    fn state(&self) -> State {
        read_json(&state_file(&self.volume().join("Film")))
    }
}

fn copied(name: &str) -> Stage {
    let target = format!("Audio/{name}");
    Stage::Copied { target }
}

fn waiting(reason: &str) -> Stage {
    let reason = Some(reason.to_owned());
    Stage::Waiting { reason }
}

// ------------------------------------------------- refusals, and going back

#[test]
fn after_a_difference_nothing_is_replaced_until_a_person_says_so() {
    for (fault, why) in [
        (ReplaceFault::Moves, Swap::Undone),
        (ReplaceFault::LosesColor, Swap::NotUndone),
        (ReplaceFault::MovesForGood, Swap::NotUndone),
    ] {
        let mut fake = Fake::new();
        let source = fake.import("c1", "a.wav");
        let second = fake.import("c2", "b.wav");
        fake.bridge.world.projects[0].root.clips[0].color = Some("Orange".to_owned());
        fake.bridge.world.replace_fault = Some(fault);
        let mut consolidator = fake.consolidator();
        fake.minutes(&mut consolidator, 2);
        assert_eq!(fake.path_of("c1"), source, "{fault:?}");
        assert_eq!(fake.stopped(), Some(why), "{fault:?}");

        // Resolve would do it now. The files are still published.
        fake.bridge.world.replace_fault = None;
        fake.minutes(&mut consolidator, 3);
        let mut again = fake.consolidator();
        fake.minutes(&mut again, 3);
        assert_eq!((fake.path_of("c1"), fake.path_of("c2")), (source, second));
        let kept = ["a.wav", "b.wav"].map(|name| (name.to_owned(), copied(name)));
        assert_eq!(fake.stages(), kept);

        fake.ask(Step::Resume);
        fake.minute(&mut again);
        assert_eq!(fake.path_of("c1"), fake.target("a.wav"));
        assert_eq!(fake.path_of("c2"), fake.target("b.wav"));
        assert_eq!(fake.stopped(), None);
    }
}

#[test]
fn another_version_of_resolve_is_given_its_chance() {
    let mut fake = Fake::new();
    fake.import("c1", "a.wav");
    fake.bridge.world.replace_fault = Some(ReplaceFault::Moves);
    let mut consolidator = fake.consolidator();
    fake.minutes(&mut consolidator, 2);
    fake.bridge.world.replace_fault = None;
    fake.bridge.world.version = "21.2.0.1".to_owned();
    fake.minute(&mut consolidator);
    assert_eq!(fake.path_of("c1"), fake.target("a.wav"));
}

#[test]
fn a_refusal_is_tried_again_later_and_later() {
    let mut fake = Fake::new();
    let source = fake.import("c1", "a.wav");
    fake.bridge.world.replace_fault = Some(ReplaceFault::Refuses);
    let mut consolidator = fake.consolidator();
    fake.minutes(&mut consolidator, 33);
    // At 0, 1, 3, 7, 15 and 31 minutes.
    assert_eq!(fake.asked.len(), 6);
    assert_eq!((fake.stage(), fake.stopped()), (waiting("refused"), None));
    assert_eq!(fake.path_of("c1"), source);
    // The colleague left the bin.
    fake.bridge.world.replace_fault = None;
    fake.minutes(&mut consolidator, 32);
    assert_eq!(fake.path_of("c1"), fake.target("a.wav"));
    assert_eq!([0, 6, 20].map(spacing), [60, 3600, 3600]);
}

/// This program ended, or stopped waiting, while Resolve replaced the file.
#[test]
fn a_replacement_that_nobody_compared_stops_the_others() {
    for reopened in [false, true] {
        let mut fake = Fake::new();
        fake.import("c1", "a.wav");
        let mut consolidator = fake.consolidator();
        fake.minute(&mut consolidator);
        let watch = Watch {
            clips: consolidator.watched(),
            ..Watch::default()
        };
        let seen = fake.bridge.observe(&watch).unwrap();
        fake.bridge.world.fault = Some(Fault::Hangs);
        let volume = fake.volume();
        consolidator.look(&mut fake, &volume, &seen);
        assert_eq!(fake.stage(), waiting("resolve_busy"));
        assert!(fake.state().trying.contains("c1"));

        fake.bridge.world.fault = None;
        let target = fake.target("a.wav");
        fake.bridge.world.projects[0].root.clips[0].path = Some(target);
        if reopened {
            consolidator = fake.consolidator();
        }
        fake.minutes(&mut consolidator, 3);
        assert_eq!(fake.stopped(), Some(Swap::Unchecked), "{reopened}");
        assert!(fake.state().trying.is_empty());
    }
}

#[test]
fn a_cut_call_that_did_nothing_is_only_tried_again() {
    let mut fake = Fake::new();
    fake.import("c1", "a.wav");
    let mut consolidator = fake.consolidator();
    fake.minute(&mut consolidator);
    let index = ClipIndex::default();
    let watch = Watch {
        clips: Some(&index),
        ..Watch::default()
    };
    let seen = fake.bridge.observe(&watch).unwrap();
    fake.bridge.world.fault = Some(Fault::Hangs);
    let volume = fake.volume();
    consolidator.look(&mut fake, &volume, &seen);
    fake.bridge.world.fault = None;
    fake.minutes(&mut consolidator, 2);
    assert_eq!(fake.path_of("c1"), fake.target("a.wav"));
    assert_eq!(fake.stopped(), None);
}

/// The person starts a render between the observation and the replacement.
#[test]
fn a_render_only_delays_a_replacement() {
    let mut fake = Fake::new();
    fake.import("c1", "a.wav");
    let mut consolidator = fake.consolidator();
    fake.minute(&mut consolidator);
    let watch = Watch {
        clips: consolidator.watched(),
        ..Watch::default()
    };
    let seen = fake.bridge.observe(&watch).unwrap();
    fake.bridge.world.rendering = Some("theirs".to_owned());
    let volume = fake.volume();
    consolidator.look(&mut fake, &volume, &seen);
    assert!(fake.state().trying.is_empty(), "nothing was tried");
    fake.bridge.world.rendering = None;
    fake.minutes(&mut consolidator, 2);
    assert_eq!(fake.path_of("c1"), fake.target("a.wav"));
    assert_eq!(fake.stopped(), None);
}

#[test]
fn a_dialog_that_waits_is_not_a_failed_replacement() {
    let mut fake = Fake::new();
    fake.import("c1", "a.wav");
    let mut consolidator = fake.consolidator();
    fake.minute(&mut consolidator);
    let watch = Watch {
        clips: consolidator.watched(),
        ..Watch::default()
    };
    let seen = fake.bridge.observe(&watch).unwrap();
    fake.bridge.world.dialog = true;
    let volume = fake.volume();
    consolidator.look(&mut fake, &volume, &seen);
    assert!(fake.state().trying.is_empty(), "nothing was tried");
    fake.bridge.world.dialog = false;
    fake.minutes(&mut consolidator, 2);
    assert_eq!(fake.path_of("c1"), fake.target("a.wav"));
    assert_eq!(fake.stopped(), None);
}

#[test]
fn another_project_opened_meanwhile_is_not_touched() {
    let mut fake = Fake::new();
    let source = fake.import("c1", "a.wav");
    let mut consolidator = fake.consolidator();
    fake.minute(&mut consolidator);
    let watch = Watch {
        clips: consolidator.watched(),
        ..Watch::default()
    };
    let seen = fake.bridge.observe(&watch).unwrap();
    // A copy keeps the identifiers of its clips.
    let mut other = fake.bridge.world.projects[0].clone();
    other.id = "p2".to_owned();
    fake.bridge.world.projects.push(other);
    fake.bridge.world.current_project = Some("p2".to_owned());
    let before = fake.bridge.world.clone();
    let volume = fake.volume();
    consolidator.look(&mut fake, &volume, &seen);
    assert_eq!(fake.bridge.world, before);
    assert!(fake.state().trying.is_empty());

    // Not linked to a folder of Banc, although it has the same name: neither
    // copied, nor even listed.
    fake.minutes(&mut consolidator, 3);
    assert!(consolidator.watched().is_none());
    assert_eq!(fake.asked.len(), 1);
    fake.bridge.world.current_project = Some("p1".to_owned());
    fake.minutes(&mut consolidator, 2);
    assert_ne!(fake.path_of("c1"), source);
}

#[test]
fn replacement_can_be_switched_off_here() {
    let mut fake = Fake::new();
    let source = fake.import("c1", "a.wav");
    fake.ask(Step::Replace(false));
    let mut consolidator = fake.consolidator();
    fake.minutes(&mut consolidator, 4);
    // Published all the same, once.
    assert_eq!((fake.stage(), fake.asked.len()), (copied("a.wav"), 1));
    assert_eq!(fake.path_of("c1"), source);
    fake.ask(Step::Replace(true));
    fake.minute(&mut consolidator);
    assert_eq!(fake.path_of("c1"), fake.target("a.wav"));

    // Nobody knows what it said.
    fs::write(fake.settings(), b"{").unwrap();
    fake.import("c2", "b.wav");
    fake.minute(&mut consolidator);
    assert_ne!(fake.path_of("c2"), fake.target("b.wav"));
}

// ------------------------------------------------------------- what is done

#[test]
fn an_imported_file_is_brought_in_once() {
    let mut fake = Fake::new();
    let source = fake.import("c1", "a.wav");
    let own = fake.target("own.wav");
    let project = &mut fake.bridge.world.projects[0];
    project.root.add_clip("c2", "own.wav", Some(&own));
    project.root.add_clip("c3", "Montage", None);
    let of_windows = Some(r"B:\film\Rushes\A001.mov");
    project.root.add_clip("c4", "A001.mov", of_windows);
    let mut consolidator = fake.consolidator();
    fake.minutes(&mut consolidator, 5);
    let sent = Item {
        path: source.clone(),
        agreed: false,
    };
    assert_eq!(fake.asked, [[sent]]);
    assert_eq!(fake.path_of("c1"), fake.target("a.wav"));
    let done = Stage::Done {
        target: "Audio/a.wav".to_owned(),
        at: NOW + 120,
    };
    assert_eq!(fake.stage(), done);
    // One observation a minute, and one more call for the clip.
    assert_eq!(fake.bridge.calls, 6);
    let Answer::Listed { no_file, .. } = fake.ask(Step::Look) else {
        panic!("blocked");
    };
    assert_eq!(
        (no_file.count, &*no_file.names),
        (1, &["Montage".to_owned()][..])
    );

    // The project was closed without being saved.
    fake.bridge.world.projects[0].root.clips[0].path = Some(source);
    consolidator.resolve_closed();
    assert!(consolidator.watched().is_none());
    fake.minutes(&mut consolidator, 2);
    assert_eq!(fake.path_of("c1"), fake.target("a.wav"));
}

#[test]
fn a_long_copy_does_not_hold_the_looks() {
    let mut fake = Fake::new();
    let source = fake.import("c1", "a.wav");
    fake.slow = true;
    let mut consolidator = fake.consolidator();
    fake.minutes(&mut consolidator, 5);
    assert_eq!(fake.asked.len(), 1, "one at a time");
    assert_eq!(fake.path_of("c1"), source);
    // `banc-agent` ended without a word.
    fake.slow = false;
    fake.pending = None;
    fake.minutes(&mut consolidator, 3);
    assert_eq!(fake.path_of("c1"), fake.target("a.wav"));
}

#[test]
fn a_large_file_waits_for_an_answer_that_is_remembered() {
    let mut fake = Fake::new();
    let source = fake.import("c1", "a.wav");
    let ask = Outcome::Ask { bytes: 9 };
    fake.says.insert(source.clone(), ask);
    let mut consolidator = fake.consolidator();
    fake.minutes(&mut consolidator, 4);
    assert_eq!(
        (fake.stage(), fake.asked.len()),
        (Stage::Ask { bytes: 9 }, 1)
    );

    let answer = |agreed| Step::Answer {
        source: source.clone(),
        agreed,
    };
    fake.ask(answer(false));
    assert_eq!(fake.stage(), Stage::Refused { bytes: 9 });
    // Even for another clip, and once Resolve opened again.
    fake.minute(&mut consolidator);
    let project = &mut fake.bridge.world.projects[0];
    project.root.add_clip("c2", "a.wav", Some(&source));
    consolidator.resolve_closed();
    fake.minutes(&mut consolidator, 3);
    assert_eq!(
        (fake.stage(), fake.asked.len()),
        (Stage::Refused { bytes: 9 }, 1)
    );

    fake.says.clear();
    fake.ask(answer(true));
    fake.minute(&mut consolidator);
    assert!(fake.asked[1][0].agreed);
    assert_eq!((fake.path_of("c1"), fake.path_of("c2")), {
        let target = fake.target("a.wav");
        (target.clone(), target)
    });
}

#[test]
fn what_stays_where_it_is_is_listed() {
    let mut fake = Fake::new();
    let raw = fake.import("c1", "a.braw");
    let gone = fake.import("c2", "b.wav");
    let busy = fake.import("c3", "c.wav");
    fake.import("c4", "d.wav");
    fake.bridge.world.projects[0].root.clips[3].proxy = Some("/p.mov".to_owned());
    let reason = || "camera".to_owned();
    let skipped = Outcome::Skipped { reason: reason() };
    fake.says.insert(raw, skipped);
    fake.says.insert(gone, Outcome::Absent);
    let reason = "busy".to_owned();
    fake.says.insert(busy.clone(), Outcome::Later { reason });
    let mut consolidator = fake.consolidator();
    fake.minutes(&mut consolidator, 2);
    let skipped = |reason: &str| Stage::Skipped {
        reason: reason.to_owned(),
    };
    let expected = [
        ("a.braw".to_owned(), skipped("camera")),
        ("c.wav".to_owned(), waiting("busy")),
        ("d.wav".to_owned(), skipped("attached")),
    ];
    assert_eq!(fake.stages(), expected);
    assert_eq!(fake.state().absent.names, ["b.wav"]);

    // Only what can change is asked again. A clip that was deleted is
    // forgotten at the next opening.
    fake.minute(&mut consolidator);
    assert_eq!(fake.asked[1].len(), 1);
    assert_eq!(fake.asked[1][0].path, busy);
    let clips = &mut fake.bridge.world.projects[0].root.clips;
    clips.retain(|clip| clip.id == "c3");
    consolidator.resolve_closed();
    fake.minutes(&mut consolidator, 2);
    assert_eq!(fake.stages(), [("c.wav".to_owned(), waiting("busy"))]);
    assert_eq!(fake.state().absent, Listing::default());
}

#[test]
fn a_failure_is_shown_and_tried_less_and_less() {
    let mut fake = Fake::new();
    fake.import("c1", "a.wav");
    let error = |fake: &Fake| fake.state().error;
    let mut consolidator = fake.consolidator();
    // It will end soon: nothing to say.
    fake.error = Some("project_syncing");
    fake.minutes(&mut consolidator, 4);
    assert_eq!((fake.asked.len(), error(&fake)), (3, None));

    // Also the answer of an agent that does not know this command.
    fake.error = Some("agent_unreachable");
    fake.minutes(&mut consolidator, 33);
    assert_eq!(fake.asked.len(), 9);
    assert_eq!(error(&fake).as_deref(), Some("agent_unreachable"));
    fake.error = None;
    fake.minutes(&mut consolidator, 32);
    assert_eq!(error(&fake), None);
    assert_eq!(fake.path_of("c1"), fake.target("a.wav"));
}

#[test]
fn a_large_project_is_not_walked_twice() {
    let mut fake = Fake::new();
    let project = &mut fake.bridge.world.projects[0];
    for number in 0..2500 {
        let path = format!("/Volumes/Banc/Film/Rushes/{number}.mov");
        project
            .root
            .add_clip(&format!("r{number}"), "Rush", Some(&path));
    }
    fake.import("z", "a.wav");
    let mut consolidator = fake.consolidator();
    fake.minutes(&mut consolidator, 5);
    assert_eq!(fake.asked.len(), 1);
    // The rushes are nowhere in the state.
    assert_eq!(fake.state().clips.len(), 1);
    let watch = Watch {
        clips: consolidator.watched(),
        ..Watch::default()
    };
    assert!(fake.bridge.observe(&watch).unwrap().clips.is_empty());
}

#[test]
fn the_list_of_what_is_done_has_an_end() {
    let mut state = State::default();
    for number in 0..70 {
        let stage = Stage::Done {
            target: String::new(),
            at: number,
        };
        let entry = Entry {
            name: String::new(),
            source: String::new(),
            stage,
            tries: 0,
            not_before: 0,
        };
        state.clips.insert(number.to_string(), entry);
    }
    forget_old(&mut state);
    assert_eq!(state.clips.len(), DONE_KEPT);
    assert!(state.clips.contains_key("69") && !state.clips.contains_key("19"));
}

#[test]
fn paths_in_the_project_in_the_form_of_any_system() {
    let volume = Path::new("/mnt/banc");
    for path in [
        "/mnt/banc/Film/a.wav",
        "/Volumes/Banc/Film/Audio/a.wav",
        r"B:\FILM\Audio\a.wav",
        "B:/Film/a.wav",
    ] {
        assert!(inside(path, volume, "Film").is_some(), "{path}");
    }
    let found = inside(r"B:\film\Audio\Été.wav", volume, "Film");
    assert_eq!(found.as_deref(), Some("Audio/Été.wav"));
    for outside in [
        "/Volumes/Banc/Film 2/a.wav",
        "/Volumes/Banc/Film/../Pub/a.wav",
        r"\\nas\Banc\Film\a.wav",
        r"C:\Film\a.wav",
        "/Volumes/Banc/Film",
        "",
    ] {
        assert_eq!(inside(outside, volume, "Film"), None, "{outside}");
    }
}

#[test]
fn the_window_only_asks_about_a_project_that_is_here() {
    let fake = Fake::new();
    for name in ["Pub", "../Film"] {
        let answer = answer(&fake.settings(), &fake.volume(), name, Step::Look);
        assert_eq!(answer, blocked("not_synchronized", Vec::new()));
    }
    assert!(unplugged(VolumeState::Missing).is_some());
    assert!(unplugged(VolumeState::Ready).is_none());
}

/// The words that `banc-agent` writes.
#[test]
fn the_answer_of_the_agent_is_read() {
    let line = r#"[{"path":"/a.wav","state":"ready","target":"Audio/a.wav","file":"/f","bytes":1},
        {"path":"/b","state":"skipped","reason":"unknown_type"},{"path":"/c","state":"inside"}]"#;
    let found: Vec<Found> = serde_json::from_str(line).unwrap();
    let ready = Outcome::Ready {
        target: "Audio/a.wav".to_owned(),
        file: "/f".to_owned(),
    };
    assert_eq!(found[0].outcome, ready);
    assert_eq!(found[2].outcome, Outcome::Inside);
}

#[test]
fn nothing_is_followed_while_banc_works_on_the_rushes() {
    let mut fake = Fake::new();
    fake.import("c1", "musique.wav");
    let folder = fake.volume().join("Film").join(LOCAL_DIR).join("proxies");
    fs::create_dir_all(&folder).unwrap();
    let lock = fs::File::create(folder.join("lock")).unwrap();
    lock.try_lock().unwrap();
    let mut consolidator = fake.consolidator();
    fake.minutes(&mut consolidator, 5);
    assert!(fake.asked.is_empty());
    drop(lock);
    fake.minutes(&mut consolidator, 5);
    assert_eq!(fake.path_of("c1"), fake.target("musique.wav"));
}

#[test]
fn the_timeline_of_a_render_is_not_a_clip_of_the_person() {
    let mut fake = Fake::new();
    let root = &mut fake.bridge.world.projects[0].root;
    root.add_clip("t1", "Montage", None);
    root.add_clip("t2", &format!("{TAG}42"), None);
    let mut consolidator = fake.consolidator();
    fake.minutes(&mut consolidator, 3);
    let (settings, volume) = (fake.settings(), fake.volume());
    let answer = answer(&settings, &volume, "Film", Step::Look);
    let Answer::Listed { no_file, .. } = answer else {
        panic!("{answer:?}");
    };
    assert_eq!(no_file.names, ["Montage"]);
}
