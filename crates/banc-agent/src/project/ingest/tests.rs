use super::*;

struct Bench {
    dir: tempfile::TempDir,
    project: Project,
}

impl Bench {
    /// A card with two clips, and an empty volume.
    fn new() -> Self {
        let bench = Self {
            dir: tempfile::tempdir().unwrap(),
            project: Project {
                id: 1,
                uid: "u".to_owned(),
                name: "Film".to_owned(),
                title: None,
                files: 0,
                bytes: 0,
                at_depot: 0,
                created_at: 0,
                archived_at: None,
                erased: false,
            },
        };
        fs::create_dir(bench.volume()).unwrap();
        bench.on_card("CLIP/A001.mov", &vec![7; 3 * PIECE + 11]);
        bench.on_card("CLIP/A002.mov", b"second");
        bench.on_card("INDEX.XML", b"");
        bench
    }

    fn volume(&self) -> PathBuf {
        self.dir.path().join("volume")
    }

    fn card(&self) -> PathBuf {
        self.dir.path().join("card")
    }

    fn on_card(&self, path: &str, content: &[u8]) {
        let path = self.card().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        let shot = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let file = File::options().write(true).open(path).unwrap();
        file.set_modified(shot).unwrap();
    }

    fn here(&self, path: &str) -> PathBuf {
        self.volume().join("Film/Rushes/D03/CamA").join(path)
    }

    fn put(&self, path: &str, content: &[u8]) {
        let path = self.here(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn order(&self) -> Order {
        Order {
            source: self.card(),
            day: 3,
            camera: "a".to_owned(),
        }
    }

    fn copy_with(&self, progress: impl FnMut(Progress)) -> Result<Outcome> {
        copy(&self.volume(), &self.project, &self.order(), progress)
    }

    fn copy(&self) -> Result<Outcome> {
        self.copy_with(|_| {})
    }

    fn reports(&self) -> Vec<Ingest> {
        journal::read_all(&folder_of_reports(&self.volume().join("Film")))
    }

    fn stopped(&self) -> (String, String) {
        let stopped = self.reports().pop().unwrap().stopped.unwrap();
        (stopped.code, stopped.path)
    }
}

/// Every name, content and date under a folder.
fn snapshot(folder: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        let modified = fs::metadata(&folder).unwrap().modified().unwrap();
        found.insert(folder.clone(), (Vec::new(), modified));
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let modified = fs::metadata(&path).unwrap().modified().unwrap();
                found.insert(path.clone(), (fs::read(&path).unwrap(), modified));
            }
        }
    }
    found
}

#[test]
fn a_card_is_copied_with_its_structure_and_left_as_it_was() {
    let bench = Bench::new();
    bench.on_card(".hidden", b"kept by the camera");
    bench.on_card("CLIP/.DS_Store", b"x");
    let before = snapshot(&bench.card());
    let mut last = None;
    let outcome = bench.copy_with(|progress| last = Some(progress)).unwrap();
    assert_eq!(outcome, Outcome::Copied);
    assert_eq!(snapshot(&bench.card()), before);
    for path in ["CLIP/A001.mov", "CLIP/A002.mov", "INDEX.XML"] {
        let (card, here) = (bench.card().join(path), bench.here(path));
        assert_eq!(fs::read(&here).unwrap(), fs::read(&card).unwrap(), "{path}");
        assert_eq!(Stamp::of(&here).unwrap(), Stamp::of(&card).unwrap());
    }
    assert!(!bench.here(".hidden").exists() && !bench.here("CLIP/.DS_Store").exists());
    assert_eq!(last.unwrap().total, 3);

    let report = bench.reports().pop().unwrap();
    assert!(report.complete.is_some());
    assert_eq!(report.files.len(), 3);
    assert_eq!(report.files[0].path, "Rushes/D03/CamA/CLIP/A001.mov");
    assert_eq!(report.files[1].hash, Hash::of(b"second"));
    assert_eq!(report.started.left_out, [".hidden"]);
    assert!(!folder_of_reports(&bench.volume().join("Film"))
        .join("tmp")
        .exists());
}

#[test]
fn a_cut_copy_goes_on_and_never_trusts_a_partial_file() {
    let bench = Bench::new();
    bench.copy().unwrap();
    // As a cut in the second file leaves it: a report without its end, and a
    // temporary file.
    let first = bench.reports().pop().unwrap();
    let text = fs::read_to_string(&first.file).unwrap();
    let lines: Vec<&str> = text.lines().take(3).collect();
    fs::write(
        &first.file,
        format!("{}\n{{\"type\":\"fi", lines.join("\n")),
    )
    .unwrap();
    fs::remove_file(bench.here("CLIP/A002.mov")).unwrap();
    fs::remove_file(bench.here("INDEX.XML")).unwrap();
    let work = folder_of_reports(&bench.volume().join("Film")).join("tmp");
    fs::create_dir(&work).unwrap();
    fs::write(work.join("file"), b"sec").unwrap();
    let cut = bench.reports().pop().unwrap();
    assert_eq!((cut.files.len(), cut.complete), (1, None));
    let state = |running| judge(&cut, running, |_| true, |_| true).state;
    assert_eq!(
        (state(false), state(true)),
        (State::Interrupted, State::Copying)
    );

    assert_eq!(bench.copy().unwrap(), Outcome::Copied);
    assert_eq!(fs::read(bench.here("CLIP/A002.mov")).unwrap(), b"second");
    let reports = bench.reports();
    assert_eq!(reports.len(), 2, "both reports are kept");
    assert!(reports[0].is_covered_by(&reports[1]));
    assert!(!reports[1].is_covered_by(&reports[0]));
    assert!(!work.exists());
}

/// A file cut by another program, under its final name.
#[test]
fn a_short_file_at_its_place_is_not_taken_for_the_whole() {
    let bench = Bench::new();
    bench.put("CLIP/A002.mov", b"sec");
    let Outcome::Refused {
        problems,
        next_camera,
    } = bench.copy().unwrap()
    else {
        panic!("copied over a partial file");
    };
    assert_eq!(next_camera.as_deref(), Some("A2"));
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].path, "CLIP/A002.mov");
    assert_eq!(problems[0].kind, ProblemKind::Taken);
    assert_eq!(fs::read(bench.here("CLIP/A002.mov")).unwrap(), b"sec");
    assert!(!bench.here("CLIP/A001.mov").exists(), "before any copy");
    assert!(bench.reports().is_empty());
}

#[test]
fn the_same_file_is_skipped_and_another_one_stops_the_copy() {
    let bench = Bench::new();
    bench.put("CLIP/A002.mov", b"second");
    let modified = fs::metadata(bench.here("CLIP/A002.mov"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(bench.copy().unwrap(), Outcome::Copied);
    let after = fs::metadata(bench.here("CLIP/A002.mov")).unwrap();
    assert_eq!(after.modified().unwrap(), modified, "not written again");

    // Another card, with the names and sizes of the first.
    bench.on_card("CLIP/A002.mov", b"SECOND");
    assert_eq!(bench.copy().unwrap(), Outcome::Stopped);
    let conflict = ("ingest_conflict".to_owned(), "CLIP/A002.mov".to_owned());
    assert_eq!(bench.stopped(), conflict);
    assert_eq!(fs::read(bench.here("CLIP/A002.mov")).unwrap(), b"second");
    assert_eq!(
        fs::read(bench.card().join("CLIP/A002.mov")).unwrap(),
        b"SECOND"
    );
}

/// What a workstation that never fetched the rush still knows.
#[test]
fn a_place_that_the_team_gave_to_another_file_stops_the_copy() {
    let bench = Bench::new();
    let path = "Rushes/D03/CamA/CLIP/A002.mov";
    for (size, hash) in [(6, Hash::of(b"others")), (7, Hash::of(b"longer!"))] {
        let version = super::super::Version { hash, revision: 1 };
        let mut index = Index {
            uid: "u".to_owned(),
            ..Index::default()
        };
        let remote = super::super::Remote {
            version,
            size,
            retired: false,
        };
        index.team.insert(path.to_owned(), remote);
        let private = bench.volume().join("Film").join(LOCAL_DIR);
        fs::create_dir_all(&private).unwrap();
        index.save(&private.join(super::super::INDEX)).unwrap();
        let outcome = bench.copy().unwrap();
        assert_ne!(outcome, Outcome::Copied);
        assert!(!bench.here("CLIP/A002.mov").exists());
    }
    assert_eq!(bench.stopped().0, "ingest_conflict");
}

#[test]
fn a_source_that_changes_during_the_copy_is_not_complete() {
    let bench = Bench::new();
    let mut added = false;
    let outcome = bench.copy_with(|_| {
        if !std::mem::replace(&mut added, true) {
            bench.on_card("CLIP/A003.mov", b"still recording");
        }
    });
    assert_eq!(outcome.unwrap(), Outcome::Stopped);
    let changed = "ingest_source_changed".to_owned();
    assert_eq!(bench.stopped(), (changed, "CLIP/A003.mov".to_owned()));
}

#[test]
fn what_cannot_be_copied_is_said_first() {
    let bench = Bench::new();
    let code = |result: Result<Outcome>| result.unwrap_err().code;
    let with = |order: Order| code(copy(&bench.volume(), &bench.project, &order, |_| {}));
    for camera in ["", "../B", "A B"] {
        let camera = camera.to_owned();
        assert_eq!(
            with(Order {
                camera,
                ..bench.order()
            }),
            "ingest_place"
        );
    }
    let from = |source: PathBuf| {
        with(Order {
            source,
            ..bench.order()
        })
    };
    assert_eq!(from(bench.dir.path().join("none")), "ingest_source");
    assert_eq!(from(bench.card().join("INDEX.XML")), "ingest_source");
    fs::create_dir_all(bench.volume().join("Film/Audio")).unwrap();
    assert_eq!(
        from(bench.volume().join("Film/Audio")),
        "ingest_source_inside"
    );
    assert_eq!(from(bench.dir.path().to_owned()), "ingest_source_inside");
    let empty = bench.dir.path().join("empty");
    fs::create_dir(&empty).unwrap();
    assert_eq!(from(empty), "ingest_empty");
    let unplugged = copy(&empty_path(), &bench.project, &bench.order(), |_| {});
    assert_eq!(code(unplugged), "volume_missing");

    let reports = folder_of_reports(&bench.volume().join("Film"));
    fs::create_dir_all(&reports).unwrap();
    let running = lock(&reports, true).unwrap();
    assert!(running.is_some());
    assert_eq!(code(bench.copy()), "ingest_running");
    drop(running);
    assert_eq!(bench.copy().unwrap(), Outcome::Copied);
}

fn empty_path() -> PathBuf {
    PathBuf::from("/nowhere/volume")
}

/// The only path to [`State::Safe`], one condition removed at a time.
#[test]
fn a_card_is_safe_only_when_nothing_is_missing() {
    let bench = Bench::new();
    bench.copy().unwrap();
    let mut ingest = bench.reports().pop().unwrap();
    let state = |ingest: &Ingest| judge(ingest, false, |_| true, |_| true).state;
    assert_eq!(state(&ingest), State::Waiting);
    ingest.at_depot = ingest.files.iter().map(|file| file.hash).collect();
    assert_eq!(state(&ingest), State::Safe);

    for file in ingest.files.clone() {
        let mut one_missing = ingest.clone();
        one_missing.at_depot.remove(&file.hash);
        assert_eq!(state(&one_missing), State::Waiting, "{}", file.path);
        let other = |found: &Copied| *found != file;
        let changed = judge(&ingest, false, other, |_| true);
        assert_eq!(changed.state, State::Changed);
        assert_eq!(changed.changed, std::slice::from_ref(&file.path));
        let unpublished = judge(&ingest, false, |_| true, other);
        assert_eq!(
            (unpublished.state, unpublished.at_depot),
            (State::Waiting, 2)
        );
    }
    let cut = Ingest {
        complete: None,
        ..ingest.clone()
    };
    assert_eq!(state(&cut), State::Interrupted);
    let stopped = Ingest {
        stopped: Some(Fault::Taken.stopped("a")),
        ..ingest.clone()
    };
    assert_eq!(state(&stopped), State::Stopped);
}

/// A report whose lines were lost says less, never more.
#[test]
fn a_damaged_report_is_not_complete() {
    let bench = Bench::new();
    bench.copy().unwrap();
    let file = bench.reports().pop().unwrap().file;
    let text = fs::read_to_string(&file).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    for lost in 1..lines.len() {
        let mut left = lines.clone();
        left[lost] = "{";
        fs::write(&file, left.join("\n")).unwrap();
        let read = bench.reports().pop();
        assert!(
            read.is_none_or(|ingest| ingest.complete.is_none()),
            "{lost}"
        );
    }
}

/// Two cards have the same small files, and are plugged in at the same place.
#[test]
fn a_card_that_was_not_copied_whole_stays_in_sight() {
    let bench = Bench::new();
    bench.copy().unwrap();
    let whole = bench.reports().pop().unwrap();
    let mut cut = Ingest {
        files: Vec::new(),
        complete: None,
        ..whole.clone()
    };
    assert!(cut.is_covered_by(&whole), "copied again, whole");
    cut.started.source = PathBuf::from("/another/card");
    assert!(!cut.is_covered_by(&whole));
    cut.started = whole.started.clone();
    cut.started.folder = "Rushes/D03/CamB".to_owned();
    assert!(!cut.is_covered_by(&whole));
    // The same reader, a larger card, the first file in common.
    cut.started = Started {
        files: whole.started.files + 1,
        ..whole.started.clone()
    };
    cut.files = whole.files[..1].to_vec();
    assert!(!cut.is_covered_by(&whole));
}

#[test]
fn a_second_card_is_offered_another_camera() {
    let bench = Bench::new();
    bench.copy().unwrap();
    bench.on_card("CLIP/A002.mov", b"longer than the first");
    let refused = |outcome| match outcome {
        Outcome::Refused { next_camera, .. } => next_camera,
        other => panic!("{other:?}"),
    };
    assert_eq!(refused(bench.copy().unwrap()).as_deref(), Some("A2"));
    let second = Order {
        camera: "A2".to_owned(),
        ..bench.order()
    };
    let copied = copy(&bench.volume(), &bench.project, &second, |_| {});
    assert_eq!(copied.unwrap(), Outcome::Copied);
    assert_eq!(refused(bench.copy().unwrap()).as_deref(), Some("A3"));
    // Another camera would not make a path that is too long shorter.
    let too_deep = format!("{}/a.mov", vec!["d".repeat(60); 9].join("/"));
    bench.on_card(&too_deep, b"x");
    assert_eq!(refused(bench.copy().unwrap()), None);
}

/// Deeper than the 260 characters of Windows.
#[test]
fn a_deep_card_is_copied_and_its_source_can_be_asked_again() {
    let bench = Bench::new();
    let deep = format!("{}/a.mov", vec!["d".repeat(60); 6].join("/"));
    bench.on_card(&deep, b"deep");
    assert_eq!(bench.copy().unwrap(), Outcome::Copied);
    assert_eq!(fs::read(bench.here(&deep)).unwrap(), b"deep");
    // What the window shows, and sends back to resume.
    let source = bench.reports().pop().unwrap().started.source;
    assert!(!source.to_string_lossy().contains('?'), "{source:?}");
    let again = Order {
        source: source.clone(),
        ..bench.order()
    };
    let copied = copy(&bench.volume(), &bench.project, &again, |_| {});
    assert_eq!(copied.unwrap(), Outcome::Copied);
    let reports = bench.reports();
    assert_eq!(reports[1].started.source, source);
    assert!(reports[0].is_covered_by(&reports[1]));
}

#[test]
fn only_whole_and_unchanged_cards_go_to_resolve() {
    let bench = Bench::new();
    let ready = || ready(&bench.volume(), "Film").unwrap().0;
    assert_eq!(ready(), []);
    bench.copy().unwrap();
    let files = ["CLIP/A001.mov", "CLIP/A002.mov", "INDEX.XML"];
    let expected = Ready {
        folder: "Rushes/D03/CamA".to_owned(),
        bins: vec!["D03".to_owned(), "CamA".to_owned()],
        files: files
            .iter()
            .map(|name| format!("Rushes/D03/CamA/{name}"))
            .collect(),
    };
    assert_eq!(ready(), [expected]);
    // One damaged file holds the card back.
    bench.put("CLIP/A002.mov", b"other content");
    assert_eq!(ready(), []);
    fs::remove_file(bench.here("CLIP/A002.mov")).unwrap();
    assert_eq!(ready(), []);
}

#[test]
fn a_card_that_was_not_copied_whole_stays_out_of_resolve() {
    let bench = Bench::new();
    bench.copy().unwrap();
    let reports = folder_of_reports(&bench.volume().join("Film"));
    let report = fs::read_dir(&reports)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|found| found == "jsonl"))
        .unwrap();
    let text = fs::read_to_string(&report).unwrap();
    let cut: Vec<_> = text.lines().filter(|l| !l.contains("complete")).collect();
    fs::write(&report, cut.join("\n")).unwrap();
    assert_eq!(ready(&bench.volume(), "Film").unwrap().0, []);
}
