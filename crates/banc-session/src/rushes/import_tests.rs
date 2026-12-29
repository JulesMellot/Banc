use super::super::tests::{age, reason_of, unit, write_old, Fake, NOW};
use super::*;

fn waiting(import: &Import) -> (&str, Vec<&str>) {
    match &import.end {
        Some(Ended::Waiting { reason, detail }) => {
            (reason, detail.iter().map(String::as_str).collect())
        }
        other => panic!("{other:?}"),
    }
}

impl Fake {
    fn import(&mut self, step: Step) -> Import {
        let known = self.known(step);
        assert!(!known.importing && !self.held, "the turn is given back");
        known.import.unwrap()
    }

    /// Another folder of the project, with these files.
    fn add(&mut self, folder: &str, files: &[&str]) {
        let bins: Vec<_> = folder.split('/').collect();
        let files = files.iter().map(|name| format!("{folder}/{name}"));
        self.found.units.push(unit(folder, &bins, files.collect()));
    }
}

#[test]
fn a_card_comes_once_for_the_whole_team() {
    let mut fake = Fake::new(&["A001.mov", "A002.mov"]);
    let import = fake.import(Step::Automatic);
    assert_eq!((import.imported, import.already), (2, 0));
    assert_eq!(import.end, Some(Ended::Done));
    assert_eq!(fake.noted.len(), 2);
    let bins = &fake.bridge.world.projects[0].root.bins;
    assert_eq!(bins.len(), 1);
    assert_eq!(bins[0].name, "D03");
    assert_eq!(bins[0].bins[0].name, "A2");

    // A person deletes a clip: it stays away, even when someone asks.
    let card = &mut fake.bridge.world.projects[0].root.bins[0].bins[0];
    card.clips.remove(0);
    let calls = fake.bridge.calls;
    for step in [Step::Automatic, Step::Import] {
        // What the last one did is still told.
        assert_eq!(fake.import(step).imported, 2);
    }
    assert_eq!(fake.bridge.calls, calls, "Resolve was left alone");
    fake.assert_untouched();
}

#[test]
fn what_is_there_already_is_only_noted() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.import(Step::Automatic);
    // The server could not be told, or another machine imported it.
    fake.noted.clear();
    let import = fake.import(Step::Automatic);
    assert_eq!((import.imported, import.already), (0, 1));
    assert_eq!(fake.noted.len(), 1);
}

#[test]
fn a_server_that_does_not_answer_makes_no_double() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.offline = true;
    let answer = fake.answer(Step::Automatic);
    assert_eq!(reason_of(&answer), ("error", vec!["offline"]));
    let import = fake.import(Step::Look);
    assert_eq!(waiting(&import), ("error", vec!["offline"]));
    fake.offline = false;
    let import = fake.import(Step::Automatic);
    assert_eq!((import.imported, import.already), (0, 1));
}

#[test]
fn folders_come_into_bins_like_them() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.add("Audio/Musiques", &["theme.wav"]);
    fake.add("Graphics", &["logo.png"]);
    assert_eq!(fake.import(Step::Automatic).imported, 3);
    let bins = &fake.bridge.world.projects[0].root.bins;
    let names: Vec<&str> = bins.iter().map(|bin| &*bin.name).collect();
    assert_eq!(names, ["D03", "Audio", "Graphics"]);
    assert_eq!(bins[1].bins[0].name, "Musiques");
    fake.assert_untouched();
}

#[test]
fn what_resolve_does_not_take_waits_for_a_person() {
    let mut fake = Fake::new(&["A001.mov", "A002.mov", "A001.xml", "A003.mkv"]);
    fake.bridge.world.unreadable = vec!["A002.mov".to_owned()];
    let import = fake.import(Step::Automatic);
    assert_eq!((import.imported, import.refused.count), (1, 1));
    // Nobody looks for the side file of a camera.
    assert_eq!(import.unread.names, ["Rushes/D03/A2/A003.mkv"]);
    assert_eq!(import.end, Some(Ended::Done));
    assert_eq!(fake.noted, ["Rushes/D03/A2/A001.mov"]);

    fake.bridge.world.unreadable.clear();
    let calls = fake.bridge.calls;
    let import = fake.import(Step::Automatic);
    assert_eq!((import.refused.count, fake.bridge.calls), (1, calls));
    let import = fake.import(Step::Import);
    assert_eq!((import.imported, import.refused.count), (1, 0));
    assert_eq!(import.unread.count, 1);
}

#[test]
fn a_bin_held_by_a_colleague_waits() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.bridge.world.bins_locked = true;
    let import = fake.import(Step::Automatic);
    assert_eq!(import.imported, 0);
    assert_eq!(waiting(&import), ("bins_held", vec!["D03 / A2"]));
    fake.bridge.world.bins_locked = false;
    assert_eq!(fake.import(Step::Automatic).imported, 1);
}

#[test]
fn one_machine_at_a_time() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.turn = Some("Poste 2".to_owned());
    let before = fake.bridge.world.clone();
    let answer = fake.answer(Step::Automatic);
    assert_eq!(reason_of(&answer), ("colleague_imports", vec!["Poste 2"]));
    assert_eq!(fake.bridge.world, before);
    let import = fake.import(Step::Look);
    assert_eq!(waiting(&import), ("colleague_imports", vec!["Poste 2"]));
}

#[test]
fn a_person_who_selects_clips_is_left_alone() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.bridge.world.selected = vec!["1".to_owned(), "2".to_owned()];
    let answer = fake.answer(Step::Automatic);
    assert_eq!(reason_of(&answer), ("selecting", vec![]));
    // They asked for it.
    assert_eq!(fake.import(Step::Import).imported, 1);
}

#[test]
fn a_file_that_settles_and_one_that_is_elsewhere_are_told() {
    let mut fake = Fake::new(&[]);
    fake.found.units.clear();
    fake.found.waiting = true;
    fake.found.elsewhere = vec!["Rushes/D04/A1".to_owned()];
    let import = fake.import(Step::Automatic);
    assert_eq!(import.elsewhere, ["Rushes/D04/A1"]);
    assert_eq!(waiting(&import), ("settling", vec![]));
}

/// Many files: several calls, with a moment between them, in which a person
/// stops the import. It only goes on when they say so.
#[test]
fn a_person_stops_a_long_import() {
    let names: Vec<_> = (0..300).map(|n| format!("A{n:03}.mov")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut fake = Fake::new(&names).at(1, |fake| {
        let known = fake.known(Step::Look);
        assert!(known.importing && !known.stopping && !known.running);
        let import = known.import.unwrap();
        assert_eq!(import.total, 300);
        assert!(import.done > 0 && import.done < 300);
        assert!(fake.held);
        assert!(fake.known(Step::Stop).stopping);
    });
    fake.bridge.world.files_per_call = Some(100);
    let known = fake.known(Step::Automatic);
    assert!(known.paused && !known.stopping);
    let import = known.import.unwrap();
    assert_eq!((import.imported, import.end), (100, Some(Ended::Stopped)));

    let calls = fake.bridge.calls;
    assert!(fake.known(Step::Automatic).paused);
    assert_eq!(fake.bridge.calls, calls);
    let known = fake.known(Step::Import);
    assert!(!known.paused);
    assert_eq!(known.import.unwrap().imported, 200);
    assert_eq!(fake.noted.len(), 300);
}

#[test]
fn what_stops_it_halfway_loses_nothing() {
    for (change, why) in [
        (
            (|fake| fake.present = false) as fn(&mut Fake),
            ("error", vec!["volume_missing"]),
        ),
        (
            |fake| fake.turn = Some("Poste 2".to_owned()),
            ("colleague_imports", vec!["Poste 2"]),
        ),
        (
            |fake| {
                fake.bridge.world.open_new("p2", "Pub");
            },
            ("other_project", vec![]),
        ),
    ] {
        let mut fake = Fake::new(&["A001.mov", "A002.mov", "A003.mov"]).at(1, change);
        fake.bridge.world.files_per_call = Some(1);
        assert_eq!(reason_of(&fake.answer(Step::Automatic)), why);
        assert_eq!(fake.noted.len(), 1);
        fake.present = true;
        fake.turn = None;
        fake.bridge.world.current_project = Some("p1".to_owned());
        assert_eq!(fake.import(Step::Automatic).imported, 2);
    }
}

#[test]
fn an_import_that_was_cut_is_not_under_way() {
    let mut fake = Fake::new(&["A001.mov"]);
    fake.known(Step::Stop);
    let mut state = fake.shelf().load();
    state.import = Some(Import {
        at: NOW,
        total: 10,
        done: 4,
        ..Import::default()
    });
    fake.shelf().save(&state).unwrap();
    assert!(!fake.known(Step::Look).importing);
    let import = fake.known(Step::Stop).import.unwrap();
    assert_eq!(waiting(&import), ("interrupted", vec![]));
}

#[test]
fn small_copies_and_side_files_are_not_missed() {
    for path in ["Audio/a.WAV", "Rushes/D01/A1/CLIP/a.mxf", "logo.png"] {
        assert!(is_expected(path), "{path}");
    }
    for path in [
        "Rushes/D01/A1/Sub/a.mp4",
        "Rushes/D01/A1/THMBNL/a.jpg",
        "Rushes/D01/A1/a.xml",
        "Documents/README",
    ] {
        assert!(!is_expected(path), "{path}");
    }
}

// ----------------------------------------------------------------- the moment

#[test]
fn only_when_something_may_have_come() {
    let quiet = Signs {
        paused: false,
        taken: false,
        changed: false,
        due: false,
    };
    assert!(!is_time(quiet));
    let changed = Signs {
        changed: true,
        ..quiet
    };
    let due = Signs { due: true, ..quiet };
    assert!(is_time(changed) && is_time(due));
    for signs in [changed, due] {
        assert!(!is_time(Signs {
            paused: true,
            ..signs
        }));
        assert!(!is_time(Signs {
            taken: true,
            ..signs
        }));
    }
}

/// The looks of the helper, which count what they would start.
struct Looks {
    fake: Fake,
    importer: Importer,
    open: Project,
    version: &'static str,
    consolidating: bool,
    now: i64,
}

impl Looks {
    fn new() -> Self {
        let mut fake = Fake::new(&["A001.mov"]);
        fake.known(Step::Stop);
        Self {
            fake,
            importer: Importer::default(),
            open: Project {
                id: "p1".to_owned(),
                name: "Film".to_owned(),
            },
            version: "20.0",
            consolidating: false,
            now: NOW,
        }
    }

    /// A minute later.
    fn look(&mut self) -> bool {
        self.now += 60;
        let volume = self.fake.volume();
        let mut started = false;
        let moment = Moment {
            open: Some(&self.open),
            version: self.version,
            consolidating: self.consolidating,
            now: self.now,
        };
        self.importer.look(&volume, moment, &mut |name| {
            assert_eq!(name, "Film");
            started = true;
            Err(io::ErrorKind::Other.into())
        });
        started
    }

    fn write_index(&self, content: &str) {
        let index = self.fake.project().join(LOCAL_DIR).join(INDEX);
        fs::write(&index, content).unwrap();
        age(&index);
    }
}

#[test]
fn a_look_starts_an_import_when_files_came() {
    let mut looks = Looks::new();
    assert!(looks.look(), "the project was just opened");
    looks.fake.known(Step::Automatic);
    assert!(!looks.look() && !looks.look());
    looks.write_index("{ }");
    assert!(looks.look());
    assert!(!looks.look());

    // While something else works, it only waits.
    looks.write_index("{  }");
    looks.consolidating = true;
    assert!(!looks.look());
    looks.consolidating = false;
    let lock = looks.fake.shelf().lock().unwrap().unwrap();
    assert!(!looks.look());
    drop(lock);
    assert!(looks.look());

    // Opened again.
    looks.importer.resolve_closed();
    assert!(looks.look());
    looks.open.id = "p2".to_owned();
    assert!(!looks.look(), "not a project of Banc");
}

#[test]
fn a_look_tries_again_less_and_less_often() {
    let mut looks = Looks::new();
    looks.fake.bridge.world.bins_locked = true;
    looks.fake.known(Step::Automatic);
    let tries: Vec<_> = (0..16).filter(|_| looks.look()).collect();
    assert_eq!(tries, [0, 1, 3, 7, 15]);
}

#[test]
fn another_version_of_resolve_gets_its_chance() {
    let mut looks = Looks::new();
    write_old(&looks.fake.file(&["A002.mov"]), &Default::default());
    looks.fake.bridge.world.unreadable = vec!["A001.mov".to_owned()];
    looks.fake.known(Step::Automatic);
    assert!(looks.look());
    looks.fake.known(Step::Automatic);
    assert!(!looks.look());
    looks.version = "21.0";
    assert!(looks.look());
    assert!(looks.fake.shelf().tried().files.is_empty());
    assert!(!looks.look());
}

#[test]
fn a_project_that_is_not_agreed_or_was_stopped_is_left_alone() {
    let mut looks = Looks::new();
    let mut state = looks.fake.shelf().load();
    state.paused = true;
    looks.fake.shelf().save(&state).unwrap();
    assert!(!looks.look());
    state.paused = false;
    looks.fake.shelf().save(&state).unwrap();
    assert!(looks.look());
}

#[test]
fn a_clip_gets_what_its_camera_wrote() {
    let mut fake = Fake::new(&["A001.mov", "A002.mov"]);
    let facts = ClipFacts {
        iso: Some(800),
        timecode: Some("10:00:00:00".to_owned()),
        ..ClipFacts::default()
    };
    let unit = &mut fake.found.units[0];
    unit.facts.insert(unit.fresh[0].clone(), facts);
    unit.facts
        .insert(unit.fresh[1].clone(), ClipFacts::default());
    assert_eq!(fake.import(Step::Automatic).imported, 2);
    let clips = fake.bridge.world.projects[0].root.all_clips();
    let of = |name: &str| {
        let clip = clips.iter().find(|clip| clip.name == name).unwrap();
        clip.metadata.clone().into_iter().collect::<Vec<_>>()
    };
    assert_eq!(of("A001.mov"), [("ISO".to_owned(), "800".to_owned())]);
    assert!(of("A002.mov").is_empty());
}
