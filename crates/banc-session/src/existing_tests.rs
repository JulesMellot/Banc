use banc_proto::existing::Planned;
use banc_resolve::bridge::TrackKind;
use banc_resolve::fake::{FakeBridge, Fault, Item, ReplaceFault, Timeline};
use serde_json::json;

use super::*;

/// The files of the clips are in `disk`, and this `banc-agent` copies them
/// all to `Media/`.
struct Fake {
    bridge: FakeBridge,
    dir: tempfile::TempDir,
    /// What it answers for a path, instead of a copy.
    says: BTreeMap<String, Why>,
    error: Option<&'static str>,
    asked: Vec<Request>,
    copies: usize,
    versions: usize,
}

impl Desk for Fake {
    fn bridge(&mut self) -> &mut dyn Bridge {
        &mut self.bridge
    }

    fn plan(&mut self, _: &Scene, request: &Request) -> Result<Plan, String> {
        self.asked.push(request.clone());
        let place = |wanted: &Wanted| match self.end(wanted) {
            End::Ready { .. } => Fate::Copy {
                to: if wanted.proxy_of.is_some() {
                    Kind::Proxy
                } else {
                    Kind::Video
                },
                bytes: 1,
            },
            End::Inside => Fate::Inside,
            End::Missing => Fate::Missing,
            End::Left { reason } => Fate::Left { reason },
        };
        let files = request.files.iter().map(|wanted| Planned {
            path: wanted.path.clone(),
            place: place(wanted),
        });
        let files: Vec<_> = files.collect();
        let copied = |file: &&Planned| matches!(file.place, Fate::Copy { .. });
        let mut matches = Vec::new();
        if let Some(folder) = &request.search {
            for file in files.iter().filter(|file| file.place == Fate::Missing) {
                for entry in fs::read_dir(folder).unwrap() {
                    let at = entry.unwrap().path().join(name_of(&file.path));
                    if let Ok(content) = fs::read(&at) {
                        matches.push(Match {
                            path: file.path.clone(),
                            at: at.to_str().unwrap().to_owned(),
                            size: content.len() as u64,
                            mark: Hash::of(&content),
                        });
                    }
                }
            }
        }
        matches.sort_by(|a, b| a.at.cmp(&b.at));
        Ok(Plan {
            count: files.iter().filter(copied).count(),
            fits: true,
            files,
            matches,
            ..Plan::default()
        })
    }

    fn copy(
        &mut self,
        _: &Scene,
        request: &Request,
        _: &mut dyn FnMut(Progress),
    ) -> Result<Vec<Copied>, String> {
        self.asked.push(request.clone());
        if let Some(code) = self.error {
            return Err(code.to_owned());
        }
        let copied = request.files.iter().map(|wanted| {
            let result = self.end(wanted);
            if let End::Ready { file, .. } = &result {
                fs::create_dir_all(Path::new(file).parent().unwrap()).unwrap();
                fs::copy(wanted.at.as_ref().unwrap_or(&wanted.path), file).unwrap();
            }
            Copied {
                path: wanted.path.clone(),
                result,
            }
        });
        let copied: Vec<_> = copied.collect();
        self.copies += 1;
        Ok(copied)
    }

    fn keep_version(&mut self, _: &Scene) -> bool {
        self.versions += 1;
        true
    }
}

/// What Resolve reads in a file.
fn clip(frames: u32, width: u32) -> Vec<u8> {
    let signs = json!({
        "frames": frames, "fps": 25.0, "start": "01:00:00:00", "width": width, "height": 1080,
    });
    serde_json::to_vec(&signs).unwrap()
}

impl Fake {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut bridge = FakeBridge::default();
        bridge.world.open_new("p1", "Film");
        let fake = Self {
            bridge,
            dir,
            says: BTreeMap::new(),
            error: None,
            asked: Vec::new(),
            copies: 0,
            versions: 0,
        };
        let memory = Memory {
            stage: Stage::Choosing,
            ..Memory::default()
        };
        memory.save(&fake.scene().folder()).unwrap();
        fake
    }

    fn scene(&self) -> Scene {
        Scene {
            volume: self.dir.path().join("volume"),
            name: "Film".to_owned(),
            project: "p1".to_owned(),
            settings: self.dir.path().join("settings.json"),
        }
    }

    fn memory(&self) -> Memory {
        Memory::load(&self.scene().folder()).unwrap()
    }

    fn at(&self, name: &str) -> String {
        let mut path = self.dir.path().join("disk");
        // With the separators of this system, as a search gives them.
        path.extend(name.split('/'));
        path.to_str().unwrap().to_owned()
    }

    fn write(&self, name: &str, content: &[u8]) -> String {
        let path = self.at(name);
        fs::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    /// A clip in a timeline of its own.
    fn add(&mut self, id: &str, path: &str) {
        let project = &mut self.bridge.world.projects[0];
        project.root.add_clip(id, name_of(path), Some(path));
        project.timelines.push(Timeline {
            id: format!("t{id}"),
            name: "Montage".to_owned(),
            items: vec![Item {
                track: TrackKind::Video,
                track_index: 1,
                start: 0,
                end: 24,
                source_start: None,
                source_end: None,
                clip: Some(id.to_owned()),
            }],
        });
    }

    fn pool(&mut self, id: &str) -> &mut banc_resolve::fake::PoolClip {
        let clips = &mut self.bridge.world.projects[0].root.clips;
        clips.iter_mut().find(|clip| clip.id == id).unwrap()
    }

    fn path_of(&mut self, id: &str) -> String {
        self.pool(id).path.clone().unwrap()
    }

    /// Where the copy of a file goes.
    fn copy_of(&self, path: &str) -> String {
        let folder = self.scene().folder();
        let file = folder.join("Media").join(name_of(path));
        file.to_str().unwrap().to_owned()
    }

    fn end(&self, wanted: &Wanted) -> End {
        if let Some(reason) = self.says.get(&wanted.path) {
            return End::Left { reason: *reason };
        }
        let source = wanted.at.as_ref().unwrap_or(&wanted.path);
        if Path::new(source).starts_with(self.scene().volume) {
            End::Inside
        } else if Path::new(source).is_file() {
            End::Ready {
                target: format!("Media/{}", name_of(source)),
                file: self.copy_of(source),
            }
        } else {
            End::Missing
        }
    }

    fn look(&mut self, search: Option<&str>) -> Shown {
        let scene = self.scene();
        let search = search.map(|name| PathBuf::from(self.at(name)));
        match look(self, &scene, search, &mut |_| {}) {
            Answer::Plan { plan } => *plan,
            other => panic!("{other:?}"),
        }
    }

    fn try_bring(&mut self, choice: Option<Choice>) -> Answer {
        let scene = self.scene();
        bring(self, &scene, choice, &mut |_| {})
    }

    fn bring(&mut self, choice: Choice) -> Report {
        match self.try_bring(Some(choice)) {
            Answer::Finished { report } => *report,
            other => panic!("{other:?}"),
        }
    }

    fn permission(&self) -> Permission {
        let version = &self.bridge.world.version;
        consolidation::permission(&self.scene().settings, version)
    }
}

#[test]
fn looking_changes_nothing_and_agreeing_points_every_clip_at_its_copy() {
    let mut fake = Fake::new();
    let rush = fake.write("a.mov", &clip(100, 1920));
    let other = fake.write("b.mov", &clip(50, 1920));
    // Two clips of one file.
    for (id, path) in [("c1", &rush), ("c2", &rush), ("c3", &other)] {
        fake.add(id, path);
    }
    let before = fake.bridge.world.clone();
    let shown = fake.look(None);
    assert_eq!((shown.files, shown.count), (2, 2));
    assert_eq!(fake.bridge.world, before);
    assert_eq!(fake.copies, 0);

    let report = fake.bring(Choice::default());
    assert_eq!((report.files, report.clips), (2, 3));
    assert!(report.is_complete(), "{report:?}");
    assert_eq!(fake.path_of("c1"), fake.copy_of(&rush));
    assert_eq!(fake.path_of("c2"), fake.copy_of(&rush));
    assert_eq!(fs::read(&rush).unwrap(), clip(100, 1920));
    let timelines = |world: &banc_resolve::fake::World| world.projects[0].timelines.clone();
    assert_eq!(timelines(&fake.bridge.world), timelines(&before));
    assert_eq!((fake.memory().stage, fake.versions), (Stage::Finished, 1));

    // Again: all is in the project.
    let report = fake.bring(Choice::default());
    assert_eq!((report.files, report.clips), (2, 3));
}

#[test]
fn the_program_never_starts_the_copies_without_an_agreement() {
    let mut fake = Fake::new();
    let rush = fake.write("a.mov", &clip(100, 1920));
    fake.add("c1", &rush);
    assert!(matches!(fake.try_bring(None), Answer::Plan { .. }));
    assert_eq!(fake.copies, 0);
    // Agreed, then cut: it goes on without asking again.
    fake.error = Some("server_unreachable");
    let choice = Choice {
        rushes: Some(BTreeSet::from(["/disk".to_owned()])),
        ..Choice::default()
    };
    assert_eq!(fake.try_bring(Some(choice)), error("server_unreachable"));
    assert_eq!(fake.memory().stage, Stage::Copying);
    fake.error = None;
    assert!(matches!(fake.try_bring(None), Answer::Finished { .. }));
    let rushes = fake.asked.last().unwrap().rushes.clone().unwrap();
    assert!(rushes.contains("/disk"));
}

#[test]
fn a_missing_file_is_matched_by_more_than_its_name() {
    let mut fake = Fake::new();
    for (id, name) in [
        ("c1", "a.mov"),
        ("c2", "b.mov"),
        ("c3", "c.mov"),
        ("c4", "d.mov"),
    ] {
        fake.add(id, &format!("/gone/{name}"));
        fake.pool(id).remembered = serde_json::from_slice(&clip(100, 1920)).ok();
    }
    // The right one, twice.
    let first = fake.write("archive/1/a.mov", &clip(100, 1920));
    fake.write("archive/2/a.mov", &clip(100, 1920));
    // The same name, another content.
    let other = fake.write("archive/1/b.mov", &clip(99, 1920));
    // Two different files that look right.
    let mut longer = clip(100, 1920);
    longer.push(b' ');
    let doubt = fake.write("archive/1/c.mov", &clip(100, 1920));
    fake.write("archive/2/c.mov", &longer);

    let shown = fake.look(None);
    assert_eq!(shown.missing.len(), 4);
    assert_eq!(shown.missing[0].lead, Leads::None);
    let shown = fake.look(Some("archive"));
    let leads: Vec<_> = shown.missing.iter().map(|one| one.lead.clone()).collect();
    let bytes = clip(100, 1920).len() as u64;
    let found = Leads::Found {
        at: first.clone(),
        bytes,
    };
    assert_eq!(leads[0], found);
    assert_eq!(leads[1], Leads::Other { at: other.clone() });
    assert!(matches!(&leads[2], Leads::Doubt { files } if files.len() == 2));
    assert_eq!(leads[3], Leads::None);
    // It counts among the files to copy.
    assert_eq!(shown.count, 1);
    // The next look, without a search, still knows them.
    assert_eq!(fake.look(None).missing[0].lead, found);

    // A person took one of the doubts. What Banc never showed is not taken.
    let choice = |found: &[(&str, &String)]| Choice {
        found: found
            .iter()
            .map(|(path, at)| ((*path).to_owned(), (*at).clone()))
            .collect(),
        rushes: None,
    };
    let report = fake.bring(choice(&[
        ("/gone/a.mov", &first),
        ("/gone/b.mov", &other),
        ("/gone/c.mov", &doubt),
    ]));
    assert_eq!(fake.path_of("c1"), fake.copy_of("a.mov"));
    assert_eq!(fake.path_of("c2"), "/gone/b.mov");
    assert_eq!(fake.path_of("c3"), fake.copy_of("c.mov"));
    let missing: Vec<_> = report.missing.iter().map(|one| &*one.name).collect();
    assert_eq!((report.clips, missing), (2, vec!["b.mov", "d.mov"]));
    assert_eq!(fake.memory().stage, Stage::Partial);
    // The person says that it is fine.
    let folder = fake.scene().folder();
    assert!(matches!(
        close(&folder),
        Answer::Known {
            stage: Some(Stage::Finished),
            ..
        }
    ));
}

#[test]
fn a_proxy_is_kept_only_if_it_matches() {
    let mut fake = Fake::new();
    for (id, name, frames) in [("c1", "a", 100), ("c2", "b", 99)] {
        let rush = fake.write(&format!("{name}.mov"), &clip(100, 3840));
        let proxy = fake.write(&format!("cache/{name}_proxy.mov"), &clip(frames, 1280));
        fake.add(id, &rush);
        fake.pool(id).proxy = Some(proxy);
    }
    let shown = fake.look(None);
    assert_eq!((shown.files, shown.count, shown.proxies_left), (2, 3, 1));
    let report = fake.bring(Choice::default());
    assert_eq!((report.clips, report.proxies_left), (2, 1));
    let kept = fake.copy_of("a_proxy.mov");
    assert_eq!(fake.pool("c1").proxy, Some(kept));
    assert_eq!(fake.pool("c2").proxy, None);
    assert!(!Path::new(&fake.copy_of("b_proxy.mov")).exists());
}

#[test]
fn what_banc_cannot_point_is_copied_and_named() {
    let mut fake = Fake::new();
    let rush = fake.write("a.mov", &clip(100, 1920));
    let sound = fake.write("a.wav", b"sound");
    let odd = fake.write("odd.xyz", b"?");
    fake.add("c1", &rush);
    fake.pool("c1").linked_audio = vec![sound.clone()];
    fake.add("c2", &odd);
    fake.says.insert(odd.clone(), Why::UnknownType);
    let root = &mut fake.bridge.world.projects[0].root;
    root.add_clip("c3", "Multicam", None);

    let shown = fake.look(None);
    let reasons = |list: &[Named]| {
        let reasons = list
            .iter()
            .map(|one| (one.name.clone(), one.reason.clone()));
        reasons.collect::<Vec<_>>()
    };
    let named = |name: &str, reason: &str| vec![(name.to_owned(), reason.to_owned())];
    assert_eq!(reasons(&shown.by_hand), named("a.mov", "attached"));
    assert_eq!(reasons(&shown.left), named("odd.xyz", "unknown_type"));
    assert_eq!(shown.made, ["Multicam"]);
    let report = fake.bring(Choice::default());
    assert_eq!(reasons(&report.by_hand), named("a.mov", "attached"));
    assert_eq!((report.files, report.clips), (2, 0));
    assert!(Path::new(&fake.copy_of("a.wav")).exists());
    assert_eq!(fake.path_of("c1"), rush);
    // The consolidation leaves alone what has its copy, and nothing else.
    let claimed = Claim::Files(BTreeSet::from([rush, sound]));
    assert_eq!(claim(&fake.scene().folder()), claimed);
}

#[test]
fn with_replacing_off_the_files_are_copied_and_the_clips_stay() {
    let mut fake = Fake::new();
    let rush = fake.write("a.mov", &clip(100, 1920));
    fake.add("c1", &rush);
    fs::write(fake.scene().settings, br#"{"replace":false}"#).unwrap();
    assert_eq!(fake.look(None).replace, Permission::Off);
    let report = fake.bring(Choice::default());
    assert_eq!(
        (report.replace, report.waiting, report.clips),
        (Permission::Off, 1, 0)
    );
    assert_eq!(fake.path_of("c1"), rush);
    assert_eq!(fake.memory().stage, Stage::Partial);
    // Allowed again, it goes on.
    fs::write(fake.scene().settings, br#"{"replace":true}"#).unwrap();
    assert!(matches!(fake.try_bring(None), Answer::Finished { report } if report.is_complete()));
    assert_eq!(fake.path_of("c1"), fake.copy_of(&rush));
}

#[test]
fn a_difference_stops_everything_and_the_project_stays_usable() {
    let mut fake = Fake::new();
    let mut sources = Vec::new();
    for number in 0..5 {
        let path = fake.write(&format!("{number}.mov"), &clip(100, 1920));
        fake.add(&format!("c{number}"), &path);
        sources.push(path);
    }
    fake.bridge.world.replace_fault = Some(ReplaceFault::Moves);
    fake.bridge.world.fault_clip = Some("c2".to_owned());
    let before = fake.bridge.world.projects[0].timelines.clone();
    let report = fake.bring(Choice::default());
    assert_eq!(report.replace, Permission::Stopped);
    assert_eq!(report.clips + report.waiting, 5, "{report:?}");
    assert_eq!(fake.bridge.world.projects[0].timelines, before);
    assert_eq!(fake.path_of("c2"), sources[2]);
    assert_eq!(fake.permission(), Permission::Stopped);
    // Asked again, nothing is tried before a person says so.
    fake.bridge.world.replace_fault = None;
    let calls = fake.path_of("c4");
    assert!(matches!(fake.try_bring(None), Answer::Finished { report } if report.waiting > 0));
    assert_eq!(fake.path_of("c4"), calls);
    fs::write(fake.scene().settings, br#"{"replace":true}"#).unwrap();
    assert!(matches!(fake.try_bring(None), Answer::Finished { report } if report.is_complete()));
}

/// The program was stopped while Resolve worked: nobody compared.
#[test]
fn a_replacement_whose_end_nobody_saw_stops_the_next_ones() {
    let mut fake = Fake::new();
    for name in ["a.mov", "b.mov"] {
        let path = fake.write(name, &clip(100, 1920));
        fake.add(&name[..1], &path);
    }
    let first = fake.path_of("a");
    let copy = fake.copy_of(&first);
    for done in [false, true] {
        let mut memory = fake.memory();
        memory.stage = Stage::Copying;
        memory.trying = BTreeSet::from(["a".to_owned()]);
        memory.save(&fake.scene().folder()).unwrap();
        if done {
            fs::create_dir_all(Path::new(&copy).parent().unwrap()).unwrap();
            fs::copy(&first, &copy).unwrap();
            fake.pool("a").path = Some(copy.clone());
        }
        fake.look(None);
        let stopped = fake.permission() == Permission::Stopped;
        assert_eq!(stopped, done);
        assert!(fake.memory().trying.is_empty());
    }
}

#[test]
fn a_silence_of_resolve_loses_nothing() {
    let mut fake = Fake::new();
    let rush = fake.write("a.mov", &clip(100, 1920));
    fake.add("c1", &rush);
    fake.bridge.world.fault = Some(Fault::Closed);
    let answer = fake.try_bring(Some(Choice::default()));
    assert_eq!(answer, blocked("resolve_needed"));
    fake.bridge.world.fault = None;
    fake.bridge.world.current_project = None;
    assert_eq!(fake.try_bring(None), blocked("existing_closed"));
    fake.bridge.world.current_project = Some("p1".to_owned());
    fake.bridge.world.dialog = true;
    assert_eq!(fake.try_bring(None), blocked("resolve_dialog"));
    fake.bridge.world.dialog = false;
    assert!(matches!(fake.try_bring(None), Answer::Finished { .. }));
}

#[test]
fn a_file_that_waits_is_said_and_asked_again() {
    let mut fake = Fake::new();
    let rush = fake.write("a.mov", &clip(100, 1920));
    fake.add("c1", &rush);
    fake.says.insert(rush.clone(), Why::Busy);
    let report = fake.bring(Choice::default());
    assert_eq!(report.again, [named(&rush, "busy")]);
    assert_eq!(fake.memory().stage, Stage::Partial);
    fake.says.clear();
    assert!(matches!(fake.try_bring(None), Answer::Finished { report } if report.is_complete()));
}

#[test]
fn sequences_are_known_by_their_name() {
    assert!(is_sequence("/d/a.[0001-0240].dpx"));
    assert!(is_sequence(r"D:\d\a.[1-9].exr"));
    for path in ["/d/a [v2-3b].mov", "/d/[1-2]/a.mov", "/d/a.0001.dpx"] {
        assert!(!is_sequence(path), "{path}");
    }
}

#[test]
fn the_whole_project_is_left_alone_until_its_files_are_copied() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(claim(dir.path()), Claim::Nothing);
    for (stage, expected) in [
        (Stage::Importing, Claim::All),
        (Stage::Choosing, Claim::All),
        (Stage::Copying, Claim::All),
        (Stage::Partial, Claim::Files(BTreeSet::new())),
        (Stage::Finished, Claim::Files(BTreeSet::new())),
    ] {
        let memory = Memory {
            stage,
            ..Memory::default()
        };
        memory.save(dir.path()).unwrap();
        assert_eq!(claim(dir.path()), expected);
    }
    // Unreadable: in doubt, nothing is copied twice.
    fs::write(folder_of(dir.path()).join("state.json"), b"{").unwrap();
    assert_eq!(claim(dir.path()), Claim::All);
}

#[test]
fn the_lines_of_banc_agent() {
    let lines = concat!(
        r#"{"type":"progress","progress":{"done":1,"total":2,"path":"a"}}"#,
        "\nnoise\n",
        r#"{"type":"copied","files":[{"path":"/a","state":"missing"}]}"#,
    );
    let mut said = Vec::new();
    let files: Vec<Copied> =
        read(lines.as_bytes(), "files", &mut |one| said.push(one.done)).unwrap();
    assert_eq!((files[0].result.clone(), said), (End::Missing, vec![1]));
    let none = &mut |_| {};
    let refused = read::<Plan>(
        &br#"{"type":"error","code":"volume_missing"}"#[..],
        "plan",
        none,
    );
    assert_eq!(refused, Err("volume_missing".to_owned()));
    let silent = read::<Plan>(&b""[..], "plan", none);
    assert_eq!(silent, Err("agent_unreachable".to_owned()));
}
