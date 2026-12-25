use banc_resolve::fake::{Bin, FakeBridge, Fault, Job, Media, RenderFault};

use super::*;

const NOW: i64 = 1_800_000_000;
const CARD: [&str; 3] = ["Rushes", "D03", "A2"];

type During = Box<dyn FnOnce(&mut Fake)>;

/// Resolve with a project of Banc, and a card copied into it.
struct Fake {
    bridge: FakeBridge,
    copied: Copied,
    available: u64,
    present: bool,
    now: i64,
    /// Between two looks.
    lasts: i64,
    /// What happens at a look, from the first one.
    during: BTreeMap<usize, During>,
    looks: usize,
    dir: tempfile::TempDir,
}

impl Desk for Fake {
    fn bridge(&mut self) -> &mut dyn Bridge {
        &mut self.bridge
    }

    fn copied(&mut self, _: &Path, name: &str) -> Result<Copied, String> {
        assert_eq!(name, "Film");
        Ok(self.copied.clone())
    }

    fn format(&mut self, _: &str) -> Result<ProxyFormat, String> {
        Ok(ProxyFormat::DnxhrLb)
    }

    fn is_present(&mut self, _: &Path) -> bool {
        self.present
    }

    fn available(&mut self, _: &Path) -> io::Result<u64> {
        Ok(self.available)
    }

    fn pause(&mut self) {
        self.now += self.lasts;
        self.looks += 1;
        if let Some(during) = self.during.remove(&self.looks) {
            during(self);
        }
    }

    fn now(&self) -> i64 {
        self.now
    }
}

impl Fake {
    /// With these rushes, written an hour ago.
    fn new(rushes: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("volume").join("Film").join(LOCAL_DIR);
        fs::create_dir_all(&private).unwrap();
        fs::write(private.join("index.json"), b"{}").unwrap();
        let record = br#"{"id":"p1","name":"Film","shared":true}"#;
        fs::write(private.join("resolve.json"), record).unwrap();
        let mut bridge = FakeBridge::default();
        bridge.world.open_new("p1", "Film");
        bridge.world.page = "edit".to_owned();
        let project = &mut bridge.world.projects[0];
        let target = dir.path().join("Exports");
        project.settings.insert(
            banc_resolve::settings::Key::RenderFolder.name().to_owned(),
            target.to_str().unwrap().to_owned(),
        );
        // A person's job, which waits.
        project.render.jobs.push(theirs());
        let card = Card {
            folder: CARD.join("/"),
            bins: vec!["D03".to_owned(), "A2".to_owned()],
            files: rushes
                .iter()
                .map(|name| format!("{}/{name}", CARD.join("/")))
                .collect(),
        };
        let fake = Self {
            bridge,
            copied: Copied {
                cards: vec![card],
                assets: Vec::new(),
                away: Vec::new(),
            },
            available: 1 << 40,
            present: true,
            now: NOW,
            lasts: 5,
            during: BTreeMap::new(),
            looks: 0,
            dir,
        };
        for name in rushes {
            write_old(&fake.file(&[name]), &Media::default());
        }
        fake
    }

    fn at(mut self, look: usize, during: impl FnOnce(&mut Fake) + 'static) -> Self {
        self.during.insert(look, Box::new(during));
        self
    }

    fn volume(&self) -> PathBuf {
        self.dir.path().join("volume")
    }

    fn project(&self) -> PathBuf {
        self.volume().join("Film")
    }

    /// A file of the card.
    fn file(&self, names: &[&str]) -> PathBuf {
        let card = CARD.iter().fold(self.project(), |at, name| at.join(name));
        names.iter().fold(card, |at, name| at.join(name))
    }

    fn settings(&self) -> PathBuf {
        self.dir.path().join("proxies.json")
    }

    fn shelf(&self) -> Shelf {
        Shelf::of(&self.project())
    }

    fn answer(&mut self, step: Step) -> Answer {
        let (settings, volume) = (self.settings(), self.volume());
        let mut said = Vec::new();
        answer(self, &settings, &volume, "Film", step, &mut |one| {
            said.push(one);
        });
        assert_eq!(said.len(), 1, "one answer: {said:?}");
        said.remove(0)
    }

    fn known(&mut self, step: Step) -> Known {
        match self.answer(step) {
            Answer::Known(known) => *known,
            other => panic!("{other:?}"),
        }
    }

    fn plan(&mut self) -> Plan {
        match self.answer(Step::Plan) {
            Answer::Plan(plan) => plan,
            other => panic!("{other:?}"),
        }
    }

    /// Renders until the end, and says what is remembered.
    fn render(&mut self) -> Run {
        assert!(self.known(Step::Render).running);
        let known = self.known(Step::Look);
        assert!(!known.running);
        known.run.unwrap()
    }

    fn proxy_of(&self, name: &str) -> Option<String> {
        let clips = &self.bridge.world.projects[0].root.bins[0].bins[0].clips;
        let clip = clips.iter().find(|clip| clip.name == name).unwrap();
        clip.proxy.clone()
    }

    /// What a person had in Resolve is as it was, with nothing of Banc.
    fn assert_untouched(&self) {
        let world = &self.bridge.world;
        let project = &world.projects[0];
        assert_eq!(project.render.jobs, [theirs()]);
        assert!(project
            .root
            .bins
            .iter()
            .all(|bin| !bin.name.starts_with(TAG)));
        assert_eq!(world.page, "edit");
        assert_eq!(world.rendering, None);
        // Nor on the disk.
        let kept: Vec<_> = fs::read_dir(self.shelf().dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name != "lock" && name != "state.json")
            .collect();
        assert_eq!(kept, Vec::<String>::new());
    }
}

fn theirs() -> Job {
    Job {
        id: "theirs".to_owned(),
        name: "Export client".to_owned(),
        timeline: "Montage".to_owned(),
        ..Job::default()
    }
}

fn write_old(path: &Path, media: &Media) {
    media.write(path).unwrap();
    age(path);
}

fn age(path: &Path) {
    let file = File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
}

fn reason_of(answer: &Answer) -> (&str, Vec<&str>) {
    match answer {
        Answer::Blocked { reason, detail } => (reason, detail.iter().map(String::as_str).collect()),
        other => panic!("{other:?}"),
    }
}

fn failures(run: &Run) -> Vec<(&str, &str)> {
    let failed = run.failed.iter();
    failed
        .map(|one| (one.name.as_str(), one.reason.as_str()))
        .collect()
}

fn stopped_by(run: &Run) -> &str {
    match &run.end {
        Some(End::Blocked { reason }) => reason,
        other => panic!("{other:?}"),
    }
}

// ------------------------------------------------------------------- import

#[test]
fn a_card_comes_once_into_its_bins() {
    let mut fake = Fake::new(&["A001.mov", "A002.mov"]);
    let import = fake.known(Step::Import).import.unwrap();
    assert_eq!((import.imported, import.already), (2, 0));
    let import = fake.known(Step::Import).import.unwrap();
    assert_eq!((import.imported, import.already), (0, 2));
    let bins = &fake.bridge.world.projects[0].root.bins;
    assert_eq!(bins.len(), 1);
    assert_eq!(bins[0].name, "D03");
    assert_eq!(bins[0].bins[0].name, "A2");
    fake.assert_untouched();
}

#[test]
fn assets_come_into_bins_like_their_folders() {
    let mut fake = Fake::new(&["A001.mov"]);
    let private = fake.project().join(LOCAL_DIR);
    fs::create_dir(private.join(INGESTS)).unwrap();
    let arrived = |at: i64| {
        fs::write(private.join(INGESTS).join(ARRIVED), at.to_string()).unwrap();
    };
    assert!(!fake.known(Step::Look).to_import);
    arrived(NOW - 5);
    assert!(fake.known(Step::Look).to_import);
    let folder = |folder: &str, file: &str| Card {
        folder: folder.to_owned(),
        bins: folder.split('/').map(str::to_owned).collect(),
        files: vec![format!("{folder}/{file}")],
    };
    fake.copied.assets = vec![
        folder("Audio/Musiques", "theme.wav"),
        folder("Graphics", "logo.png"),
    ];
    let known = fake.known(Step::Import);
    assert!(!known.to_import);
    assert_eq!(known.import.unwrap().imported, 3);
    let bins = &fake.bridge.world.projects[0].root.bins;
    let names: Vec<&str> = bins.iter().map(|bin| &*bin.name).collect();
    assert_eq!(names, ["D03", "Audio", "Graphics"]);
    assert_eq!(bins[1].bins[0].name, "Musiques");
    let import = fake.known(Step::Import).import.unwrap();
    assert_eq!((import.imported, import.already), (0, 3));
    fake.assert_untouched();
    arrived(NOW + 5);
    assert!(fake.known(Step::Look).to_import);

    // Without any card, and with a bin that a colleague holds.
    let mut fake = Fake::new(&[]);
    fake.copied.cards.clear();
    fake.copied.assets = vec![folder("Audio/Musiques", "theme.wav")];
    fake.bridge.world.bins_locked = true;
    let import = fake.known(Step::Import).import.unwrap();
    assert_eq!(import.later, ["Audio / Musiques"]);
}

#[test]
fn what_resolve_does_not_take_is_listed() {
    let mut fake = Fake::new(&["A001.mov", "A002.mov", "A001.xml"]);
    fake.bridge.world.unreadable = vec!["A002.mov".to_owned()];
    let import = fake.known(Step::Import).import.unwrap();
    assert_eq!(import.imported, 1);
    assert_eq!(import.refused.count, 1);
    assert_eq!(import.unread.names, ["Rushes/D03/A2/A001.xml"]);
}

#[test]
fn a_bin_held_by_a_colleague_waits() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.bridge.world.bins_locked = true;
    let import = fake.known(Step::Import).import.unwrap();
    assert_eq!(import.imported, 0);
    assert_eq!(import.later, ["D03 / A2"]);
}

#[test]
fn nothing_is_done_in_another_project_or_without_resolve() {
    for step in [Step::Import, Step::Plan, Step::Render] {
        let mut fake = Fake::new(&["A001.mov"]);
        fake.bridge.world.open_new("p2", "Pub");
        let before = fake.bridge.world.clone();
        assert_eq!(reason_of(&fake.answer(step)), ("other_project", vec![]));
        assert_eq!(fake.bridge.world, before);

        let mut fake = Fake::new(&["A001.mov"]);
        fake.bridge.world.database.name = "Local Database".to_owned();
        let answer = fake.answer(step);
        assert_eq!(reason_of(&answer), ("library_not_selected", vec![]));

        let mut fake = Fake::new(&["A001.mov"]);
        fake.bridge.world.fault = Some(Fault::Closed);
        let closed = reason(&BridgeError::ResolveClosed);
        assert_eq!(reason_of(&fake.answer(step)), (closed, vec![]));
    }
}

#[test]
fn without_a_complete_card_nothing_is_imported() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.copied.cards.clear();
    let answer = fake.answer(Step::Import);
    assert_eq!(reason_of(&answer), ("no_rushes", vec![]));
}

#[test]
fn an_unplugged_disk_stops_the_import() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.present = false;
    let answer = fake.answer(Step::Import);
    assert_eq!(reason_of(&answer), ("error", vec!["volume_missing"]));
    assert!(unplugged(VolumeState::Missing).is_some());
}

#[test]
fn a_project_never_opened_in_resolve_is_left_alone() {
    let mut fake = Fake::new(&["A001.mov"]);
    fs::remove_file(fake.project().join(LOCAL_DIR).join("resolve.json")).unwrap();
    let answer = fake.answer(Step::Import);
    assert_eq!(reason_of(&answer), ("never_opened", vec![]));
}

// --------------------------------------------------------------------- plan

#[test]
fn the_plan_says_how_much_there_is_and_changes_nothing() {
    let mut fake = Fake::new(&["A001.mov", "A002.mov"]);
    fake.known(Step::Import);
    let before = fake.bridge.world.clone();
    let plan = fake.plan();
    assert_eq!((plan.render, plan.link, plan.seconds), (2, 0, 8));
    assert!(plan.fits && plan.bytes > 0);
    assert_eq!(fake.bridge.world, before);
}

#[test]
fn clips_that_get_no_proxy_say_why() {
    let mut fake = Fake::new(&["A001.mov", "A001.mp4", "B001.mov", "C001.mov", "D001.mov"]);
    fake.known(Step::Import);
    let lut = Media {
        lut: "film.cube".to_owned(),
        ..Media::default()
    };
    write_old(&fake.file(&["B001.mov"]), &lut);
    // Still being written.
    Media::default().write(&fake.file(&["C001.mov"])).unwrap();
    fake.copied.away = vec!["Rushes/D03/A2/Proxy/D001.mov".to_owned()];
    let plan = fake.plan();
    assert_eq!(plan.render, 0);
    let skipped: Vec<_> = plan
        .skipped
        .iter()
        .map(|one| (one.reason, one.clips.count))
        .collect();
    let expected = [("away", 1), ("lut", 1), ("same_name", 2), ("writing", 1)];
    assert_eq!(skipped, expected);
}

#[test]
fn only_moving_pictures_of_the_rushes_get_a_proxy() {
    let clip = |path: &str| Rush {
        id: "1".to_owned(),
        name: "x".to_owned(),
        path: path.to_owned(),
        proxy: false,
        frames: Some(100),
        fps: Some(25.0),
        size: Some((3840, 2160)),
        lut: false,
    };
    let mov = "Rushes/D03/A2/A001.mov";
    assert!(wants_proxy(mov, &clip(mov)));
    let sound = Rush {
        size: None,
        ..clip(mov)
    };
    assert!(!wants_proxy(mov, &sound));
    let done = Rush {
        proxy: true,
        ..clip(mov)
    };
    assert!(!wants_proxy(mov, &done));
    for path in ["Audio/a.mov", "Rushes/D03/A2/a.JPG"] {
        assert!(!wants_proxy(path, &clip(path)), "{path}");
    }
    let sequence = "Rushes/D03/A2/a_[001-100].dpx";
    assert!(wants_proxy(sequence, &clip(sequence)));
}

#[test]
fn a_proxy_keeps_the_shape_of_its_original() {
    assert_eq!(proxy_size((3840, 2160)), (1920, 1080));
    assert_eq!(proxy_size((4096, 2160)), (1920, 1012));
    assert_eq!(proxy_size((2160, 3840)), (1080, 1920));
    assert_eq!(proxy_size((1280, 720)), (1280, 720));
    assert_eq!(proxy_size((6000, 4000)), (1620, 1080));
}

#[test]
fn without_room_nothing_starts() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.known(Step::Import);
    fake.available = 10 << 20;
    assert!(!fake.plan().fits);
    let answer = fake.answer(Step::Render);
    assert_eq!(reason_of(&answer), ("no_space", vec![]));
    fake.assert_untouched();
}

// ------------------------------------------------------------------- render

#[test]
fn proxies_get_their_place_and_their_link() {
    let mut fake = Fake::new(&["A001.mov", "A002.mov"]);
    fake.known(Step::Import);
    let run = fake.render();
    assert_eq!((run.total, run.done, run.failed.len()), (2, 2, 0));
    assert_eq!(run.end, Some(End::Done));
    for name in ["A001.mov", "A002.mov"] {
        let proxy = fake.file(&["Proxy", name]);
        assert!(proxy.is_file());
        assert_eq!(fake.proxy_of(name).as_deref(), proxy.to_str());
    }
    fake.assert_untouched();
    assert_eq!(fake.plan().render, 0);
}

#[test]
fn a_proxy_is_not_seen_by_the_team_before_it_is_verified() {
    let look = |fake: &mut Fake| {
        assert!(!fake.file(&["Proxy"]).exists());
        assert!(is_busy(&fake.project()));
        assert!(fake.known(Step::Look).running);
        let answer = fake.answer(Step::Import);
        assert_eq!(reason_of(&answer), ("rushes_busy", vec![]));
    };
    let mut fake = Fake::new(&["A001.mov"]).at(1, look).at(3, look);
    fake.known(Step::Import);
    assert_eq!(fake.render().done, 1);
    assert!(fake.during.is_empty());
    assert!(!is_busy(&fake.project()));
}

#[test]
fn one_that_fails_does_not_stop_the_others() {
    let mut fake = Fake::new(&["A001.mov", "A002.mov"])
        .at(1, |fake| {
            fake.bridge.world.render_fault = Some(RenderFault::Fails)
        })
        .at(2, |fake| fake.bridge.world.render_fault = None);
    fake.known(Step::Import);
    let run = fake.render();
    assert_eq!(run.done + run.failed.len(), 2);
    assert_eq!(run.end, Some(End::Done));
    fake.assert_untouched();

    for (fault, why) in [
        (RenderFault::Fails, "render_failed"),
        (RenderFault::Shorter, "different"),
        (RenderFault::Refused, "refused"),
    ] {
        let mut fake = Fake::new(&["A001.mov", "A002.mov"]);
        fake.known(Step::Import);
        fake.bridge.world.render_fault = Some(fault);
        let run = fake.render();
        assert_eq!(failures(&run), [("A001.mov", why), ("A002.mov", why)]);
        assert_eq!((run.done, run.end), (0, Some(End::Done)));
        assert!(!fake.file(&["Proxy"]).exists());
        fake.assert_untouched();
    }
}

#[test]
fn a_render_of_a_person_is_never_disturbed() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.known(Step::Import);
    fake.bridge.world.rendering = Some("theirs".to_owned());
    for step in [Step::Import, Step::Plan, Step::Render] {
        let answer = fake.answer(step);
        assert_eq!(reason_of(&answer), ("resolve_rendering", vec![]));
    }
    assert_eq!(fake.bridge.world.rendering.as_deref(), Some("theirs"));
    assert_eq!(fake.bridge.world.projects[0].render.jobs, [theirs()]);
}

#[test]
fn a_dialog_that_waits_is_not_the_failure_of_a_clip() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.known(Step::Import);
    fake.bridge.world.dialog = true;
    for step in [Step::Import, Step::Plan, Step::Render] {
        let answer = fake.answer(step);
        assert_eq!(reason_of(&answer), ("resolve_dialog", vec![]));
    }
    fake.bridge.world.dialog = false;
    let run = fake.render();
    assert_eq!((run.done, run.end), (1, Some(End::Done)));
}

#[test]
fn it_stops_when_asked() {
    let mut fake = Fake::new(&["A001.mov", "A002.mov"]).at(1, |fake| {
        assert!(fake.known(Step::Stop).stopping);
    });
    fake.known(Step::Import);
    let run = fake.render();
    assert_eq!((run.done, run.end), (0, Some(End::Stopped)));
    fake.assert_untouched();
    // It starts again where it stopped.
    assert_eq!(fake.render().done, 2);
}

#[test]
fn a_render_stopped_in_resolve_is_not_started_again() {
    let mut fake = Fake::new(&["A001.mov", "A002.mov"]);
    fake.known(Step::Import);
    fake.bridge.world.render_fault = Some(RenderFault::Stopped);
    let run = fake.render();
    assert_eq!(run.end, Some(End::StoppedInResolve));
    assert_eq!(run.done, 0);
    fake.assert_untouched();
}

#[test]
fn a_render_that_does_not_advance_ends() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.known(Step::Import);
    fake.bridge.world.render_fault = Some(RenderFault::Stuck);
    fake.lasts = 600;
    assert_eq!(stopped_by(&fake.render()), "render_stuck");
    fake.assert_untouched();
}

#[test]
fn an_existing_proxy_is_never_overwritten() {
    let mut fake = Fake::new(&["A001.mov"]).at(2, |fake| {
        let folder = fake.file(&["Proxy"]);
        fs::create_dir(&folder).unwrap();
        // Of another tool, with another extension.
        fs::write(folder.join("a001.MP4"), b"theirs").unwrap();
    });
    fake.known(Step::Import);
    let run = fake.render();
    assert_eq!(failures(&run), [("A001.mov", "exists")]);
    let files = by_stem(&fake.file(&["Proxy"]));
    assert_eq!(files.len(), 1);
    assert_eq!(fs::read(&files["a001"]).unwrap(), b"theirs");
    fake.assert_untouched();
}

#[test]
fn proxies_of_another_tool_are_checked_then_linked_without_a_render() {
    let mut fake = Fake::new(&["A001.mov", "A002.mov"]);
    fake.known(Step::Import);
    write_old(&fake.file(&["Proxy", "A001.mp4"]), &Media::default());
    let shorter = Media {
        frames: 99,
        ..Media::default()
    };
    write_old(&fake.file(&["Proxy", "A002.mov"]), &shorter);
    let plan = fake.plan();
    assert_eq!((plan.render, plan.link), (0, 2));
    let run = fake.render();
    assert_eq!((run.linked, run.total), (1, 0));
    assert_eq!(failures(&run), [("A002.mov", "different")]);
    assert!(fake.proxy_of("A001.mov").unwrap().ends_with("A001.mp4"));
    assert_eq!(fake.proxy_of("A002.mov"), None);
    assert!(fake.file(&["Proxy", "A002.mov"]).is_file());
}

#[test]
fn an_original_changed_meanwhile_gets_no_proxy() {
    let mut fake = Fake::new(&["A001.mov"]).at(3, |fake| {
        let other = Media {
            start: "02:00:00:00".to_owned(),
            ..Media::default()
        };
        // The same length, another date: read as the same by Resolve.
        other.write(&fake.file(&["A001.mov"])).unwrap();
        Media::default().write(&fake.file(&["A001.mov"])).unwrap();
    });
    fake.known(Step::Import);
    let run = fake.render();
    assert_eq!(failures(&run), [("A001.mov", "changed")]);
    assert!(!fake.file(&["Proxy"]).exists());
}

// ------------------------------------------------------------- cut in the middle

#[test]
fn another_project_opened_meanwhile_is_not_touched() {
    let mut fake = Fake::new(&["A001.mov"]).at(1, |fake| {
        fake.bridge.world.rendering = None;
        fake.bridge.world.open_new("p2", "Pub");
    });
    fake.known(Step::Import);
    assert_eq!(stopped_by(&fake.render()), "other_project");
    assert_eq!(fake.bridge.world.projects[1].root, Bin::default());
    assert!(fake.known(Step::Look).leftover);
    // Back in the project, the next step tidies up.
    fake.bridge.world.current_project = Some("p1".to_owned());
    assert!(!fake.known(Step::Import).leftover);
    fake.assert_untouched();
}

#[test]
fn resolve_closed_meanwhile_leaves_something_to_remove() {
    let mut fake = Fake::new(&["A001.mov"]).at(1, |fake| {
        fake.bridge.world.fault = Some(Fault::Closed);
    });
    fake.known(Step::Import);
    let closed = reason(&BridgeError::ResolveClosed);
    assert_eq!(stopped_by(&fake.render()), closed);
    assert!(fake.known(Step::Look).leftover);
    fake.bridge.world.fault = None;
    fake.bridge.world.rendering = None;
    let known = fake.known(Step::Stop);
    assert!(!known.leftover);
    fake.assert_untouched();
}

#[test]
fn a_disk_unplugged_meanwhile_stops_everything() {
    let mut fake = Fake::new(&["A001.mov", "A002.mov"]).at(1, |fake| fake.present = false);
    fake.known(Step::Import);
    assert_eq!(stopped_by(&fake.render()), "volume_missing");
    assert!(!fake.file(&["Proxy"]).exists());
}

#[test]
fn a_folder_gone_with_its_disk_does_not_come_back() {
    let mut fake = Fake::new(&["A001.mov"]).at(1, |fake| {
        // Not renamed: Windows refuses while the lock is open in it.
        fs::remove_dir_all(fake.volume()).unwrap();
    });
    fake.known(Step::Import);
    let _ = fake.answer(Step::Render);
    assert!(!fake.volume().exists());
}

#[test]
fn a_run_that_was_killed_is_tidied_up_by_the_next_one() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.known(Step::Import);
    let id = "dead".to_owned();
    let tag = format!("{TAG}{id}");
    let output = fake.shelf().output(&id);
    fs::create_dir_all(&output).unwrap();
    fs::write(output.join("half.mov"), b"half").unwrap();
    let state = State {
        run: Some(Run {
            total: 1,
            current: Some("A001.mov".to_owned()),
            ..Run::default()
        }),
        leftover: Some(Leftover {
            tag: tag.clone(),
            id,
            page: Some("edit".to_owned()),
        }),
        ..State::default()
    };
    fake.shelf().save(&state).unwrap();
    let world = &mut fake.bridge.world;
    world.page = "deliver".to_owned();
    world.projects[0].root.bins.push(Bin {
        name: tag.clone(),
        ..Bin::default()
    });
    world.projects[0].render.jobs.push(Job {
        id: tag.clone(),
        timeline: tag.clone(),
        ..theirs()
    });
    let known = fake.known(Step::Look);
    assert!(known.leftover && !known.running);
    assert_eq!(known.run.unwrap().end, None);

    // Its render goes on in Resolve: only a person stops it.
    fake.bridge.world.rendering = Some(tag);
    let answer = fake.answer(Step::Plan);
    assert_eq!(reason_of(&answer), ("resolve_rendering", vec![]));
    let known = fake.known(Step::Stop);
    assert_eq!(known.run.unwrap().end, Some(End::Stopped));
    fake.assert_untouched();
}

#[test]
fn settings_not_given_back_stop_the_renders_on_this_version() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.known(Step::Import);
    fake.bridge.world.render_fault = Some(RenderFault::SettingsLost);
    assert_eq!(stopped_by(&fake.render()), "settings_lost");
    fake.bridge.world.render_fault = None;
    assert!(fake.known(Step::Look).lost);
    let answer = fake.answer(Step::Render);
    assert_eq!(reason_of(&answer), ("settings_lost", vec![]));
    // The import does not touch them.
    assert_eq!(fake.known(Step::Import).import.unwrap().already, 1);
    assert!(!fake.known(Step::Resume).lost);
    assert_eq!(fake.render().done, 1);

    // Another version is given its chance.
    let lost = Some("0.0".to_owned());
    write_json(&fake.settings(), &Settings { lost }).unwrap();
    fake.plan();
    assert!(!fake.known(Step::Look).lost);
}
