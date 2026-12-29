use super::*;

struct Bench {
    dir: tempfile::TempDir,
    project: Project,
}

impl Bench {
    /// The folders of the cards, and what their reports say.
    fn reported(&self) -> Vec<(String, Report)> {
        let root = self.volume().join("Film");
        let index = Index::load(&root.join(LOCAL_DIR).join(super::super::INDEX));
        let index = index.unwrap().unwrap_or_default();
        reported(&root, &index).into_iter().collect()
    }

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
                layout: Default::default(),
                on_proxies: 0,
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
        self.in_card(1, path)
    }

    /// In the folder of a card, by its number.
    fn in_card(&self, card: u32, path: &str) -> PathBuf {
        let folder = format!("Carte{card:02}");
        self.under_camera(&folder).join(path)
    }

    /// Where an older version of Banc put the cards.
    fn under_camera(&self, path: &str) -> PathBuf {
        self.volume().join("Film/Rushes/D03/CamA").join(path)
    }

    fn put(&self, path: &str, content: &[u8]) {
        let path = self.here(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn order(&self) -> Order {
        Order::card(self.card(), 3, "a".to_owned())
    }

    fn copy_with(&self, progress: impl FnMut(Progress)) -> Result<Outcome> {
        self.copy_as(&self.order(), progress)
    }

    fn copy_as(&self, order: &Order, progress: impl FnMut(Progress)) -> Result<Outcome> {
        let team = Team::known(&self.volume(), &self.project)?;
        copy(&self.volume(), &self.project, order, &team, progress)
    }

    /// The folder of the camera's next copy, as the window shows it, and
    /// whether the card seems to be there.
    fn destination(&self) -> (String, bool) {
        let team = Team::known(&self.volume(), &self.project).unwrap();
        let found = destination(&self.volume(), &self.project, &self.order(), &team).unwrap();
        let folder = found.folder.strip_prefix("Rushes/D03/CamA").unwrap();
        (folder.trim_start_matches('/').to_owned(), found.again)
    }

    /// Checks what the window announces, then copies there.
    fn copy_to(&self, folder: &str, again: bool) {
        assert_eq!(self.destination(), (folder.to_owned(), again));
        assert_eq!(self.copy().unwrap(), Outcome::Copied);
        let report = self.reports().pop().unwrap();
        let expected = format!("Rushes/D03/CamA/{folder}");
        assert_eq!(report.started.folder, expected.trim_end_matches('/'));
    }

    /// What the team has, as the last synchronization left it.
    fn publish(&self, files: &[(&str, &[u8])]) {
        let mut index = Index {
            uid: "u".to_owned(),
            ..Index::default()
        };
        for (path, content) in files {
            let remote = super::super::Remote {
                version: super::super::Version {
                    hash: Hash::of(content),
                    revision: 1,
                },
                size: content.len() as u64,
                retired: false,
            };
            index.team.insert((*path).to_owned(), remote);
        }
        let private = self.volume().join("Film").join(LOCAL_DIR);
        fs::create_dir_all(&private).unwrap();
        index.save(&private.join(super::super::INDEX)).unwrap();
    }

    /// Moves the copy of the card where the version before put it, with a
    /// report as it wrote them.
    fn as_before(&self) {
        for name in ["CLIP", "INDEX.XML"] {
            fs::rename(self.here(name), self.under_camera(name)).unwrap();
        }
        fs::remove_dir(self.here("")).unwrap();
        let report = self.reports().pop().unwrap();
        let text = fs::read_to_string(&report.file).unwrap();
        let mark = format!(",\"card\":\"{}\"", report.started.card.unwrap());
        assert!(text.contains(&mark), "{text}");
        let text = text.replace(&mark, "").replace("CamA/Carte01", "CamA");
        fs::write(&report.file, text).unwrap();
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
    assert_eq!(
        report.files[0].path,
        "Rushes/D03/CamA/Carte01/CLIP/A001.mov"
    );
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

    // "Reprendre la copie": in the same folder.
    bench.copy_to("Carte01", true);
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
    bench.copy().unwrap();
    bench.put("CLIP/A002.mov", b"sec");
    fs::remove_file(bench.here("CLIP/A001.mov")).unwrap();
    // The report tells that it is the same card, and its copy is damaged.
    assert_eq!(bench.destination(), ("Carte01".to_owned(), true));
    let Outcome::Refused(problems) = bench.copy().unwrap() else {
        panic!("copied over a partial file");
    };
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].path, "CLIP/A002.mov");
    assert_eq!(problems[0].kind, ProblemKind::Taken);
    assert_eq!(fs::read(bench.here("CLIP/A002.mov")).unwrap(), b"sec");
    assert!(!bench.here("CLIP/A001.mov").exists(), "before any copy");
    assert_eq!(bench.reports().len(), 1);
}

#[test]
fn the_same_file_is_skipped_and_a_damaged_one_stops_the_copy() {
    let bench = Bench::new();
    bench.copy().unwrap();
    let modified = || {
        let copy = fs::metadata(bench.here("CLIP/A002.mov")).unwrap();
        copy.modified().unwrap()
    };
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    let write = |content: &[u8]| {
        bench.put("CLIP/A002.mov", content);
        let file = File::options()
            .write(true)
            .open(bench.here("CLIP/A002.mov"));
        file.unwrap().set_modified(old).unwrap();
    };
    write(b"second");
    bench.copy_to("Carte01", true);
    assert_eq!(modified(), old, "not written again");

    // The size of the good one: only its content tells.
    write(b"SECOND");
    assert_eq!(bench.copy().unwrap(), Outcome::Stopped);
    let conflict = ("ingest_conflict".to_owned(), "CLIP/A002.mov".to_owned());
    assert_eq!(bench.stopped(), conflict);
    assert_eq!(fs::read(bench.here("CLIP/A002.mov")).unwrap(), b"SECOND");
    assert!(!bench.in_card(2, "").exists());
}

/// Cameras that give the same names, and often the same sizes, to each card.
#[test]
fn another_card_with_the_same_names_gets_its_own_folder() {
    let bench = Bench::new();
    bench.copy_to("Carte01", false);
    let first = snapshot(&bench.in_card(1, ""));
    // The window sees it at once: the end of a file differs.
    bench.on_card("CLIP/A002.mov", b"SECOND");
    let clip = File::options()
        .write(true)
        .open(bench.card().join("CLIP/A002.mov"));
    let later = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_009_000);
    clip.unwrap().set_modified(later).unwrap();
    bench.copy_to("Carte02", false);
    // In the middle of a large file, under the same date: only the copy sees
    // it.
    let mut clip = vec![7; 3 * PIECE + 11];
    clip[PIECE] = 8;
    bench.on_card("CLIP/A001.mov", &clip);
    assert_eq!(bench.destination(), ("Carte02".to_owned(), true));
    assert_eq!(bench.copy().unwrap(), Outcome::Copied);
    assert_eq!(fs::read(bench.in_card(3, "CLIP/A001.mov")).unwrap(), clip);
    // Another size.
    bench.on_card("CLIP/A002.mov", b"longer than the first");
    bench.copy_to("Carte04", false);
    assert_eq!(snapshot(&bench.in_card(1, "")), first);
    let folders: Vec<_> = bench
        .reports()
        .iter()
        .map(|r| r.started.folder.clone())
        .collect();
    let expected = [1, 2, 3, 4].map(|card| format!("Rushes/D03/CamA/Carte0{card}"));
    assert_eq!(folders, expected);
}

/// Copied, not formatted, then more was shot on it.
#[test]
fn a_card_with_more_clips_goes_on_in_its_folder() {
    let bench = Bench::new();
    bench.copy().unwrap();
    bench.on_card("CLIP/A003.mov", b"third");
    bench.copy_to("Carte01", true);
    assert_eq!(fs::read(bench.here("CLIP/A003.mov")).unwrap(), b"third");
    // Emptied, with the same index and another clip: another card.
    for name in ["A001", "A002", "A003"] {
        fs::remove_file(bench.card().join(format!("CLIP/{name}.mov"))).unwrap();
    }
    bench.on_card("CLIP/B001.mov", b"another card");
    bench.copy_to("Carte02", false);
    assert!(!bench.here("CLIP/B001.mov").exists());
}

/// Two cards read by the same reader, the first one cut early.
#[test]
fn another_card_does_not_go_on_in_the_folder_of_a_cut_one() {
    let bench = Bench::new();
    bench.copy().unwrap();
    let report = bench.reports().pop().unwrap();
    let text = fs::read_to_string(&report.file).unwrap();
    fs::write(
        &report.file,
        text.lines().take(2).collect::<Vec<_>>().join("\n"),
    )
    .unwrap();
    fs::remove_dir_all(bench.here("")).unwrap();
    // Its number stays its own, with no file at all.
    bench.on_card("CLIP/A002.mov", b"of another card");
    bench.copy_to("Carte02", false);
    // The first card again.
    bench.on_card("CLIP/A002.mov", b"second");
    bench.copy_to("Carte01", true);
}

/// Another workstation copied it: this one may have nothing but the list.
#[test]
fn a_card_that_the_team_has_goes_on_in_its_folder() {
    let bench = Bench::new();
    let clip = vec![7; 3 * PIECE + 11];
    let files = [
        ("Rushes/D03/CamA/Carte03/CLIP/A001.mov", &clip[..]),
        ("Rushes/D03/CamA/Carte03/CLIP/A002.mov", b"second"),
        ("Rushes/D03/CamA/Carte03/INDEX.XML", b""),
        ("Rushes/D03/CamA/Carte03/CLIP/Proxy/A001.mov", b"small"),
    ];
    bench.publish(&files);
    bench.copy_to("Carte03", true);
    fs::remove_dir_all(bench.volume().join("Film")).unwrap();

    // The names and the sizes of the team's card, with another content.
    let others = [files[0], (files[1].0, b"others"), files[2]];
    bench.publish(&others);
    assert_eq!(bench.copy().unwrap(), Outcome::Copied);
    let report = bench.reports().pop().unwrap();
    assert_eq!(report.started.folder, "Rushes/D03/CamA/Carte04");
    assert!(
        !bench.in_card(3, "").exists(),
        "nothing of one in the other"
    );
}

/// Retired files keep their place, and a folder may have lost its files.
#[test]
fn a_number_is_free_only_if_nothing_ever_used_it() {
    let bench = Bench::new();
    bench.publish(&[("Rushes/D03/CamA/Carte02/old.mov", b"old")]);
    let path = bench.volume().join("Film/.banc/index.json");
    let mut index = Index::load(&path).unwrap().unwrap();
    for remote in index.team.values_mut() {
        remote.retired = true;
    }
    index.save(&path).unwrap();
    assert_eq!(bench.destination(), ("Carte03".to_owned(), false));
    fs::create_dir_all(bench.in_card(4, "")).unwrap();
    bench.copy_to("Carte05", false);
    fs::create_dir_all(bench.in_card(999, "")).unwrap();
    bench.on_card("CLIP/A002.mov", b"another card");
    assert_eq!(bench.copy().unwrap_err().code, "ingest_full");
}

#[test]
fn cards_copied_by_the_version_before_keep_working() {
    let bench = Bench::new();
    bench.copy().unwrap();
    bench.as_before();
    let old = snapshot(&bench.under_camera(""));
    let before = ("Rushes/D03/CamA".to_owned(), Report::Whole);
    assert_eq!(bench.reported(), std::slice::from_ref(&before));
    let report = bench.reports().pop().unwrap();
    assert_eq!(report.started.card, None);
    assert!(report.complete.is_some());
    // The same card stays where it is, and the next one has its folder.
    bench.copy_to("", true);
    assert_eq!(snapshot(&bench.under_camera("")), old);
    bench.on_card("CLIP/A002.mov", b"of another card");
    bench.copy_to("Carte01", false);
    let next = ("Rushes/D03/CamA/Carte01".to_owned(), Report::Whole);
    assert_eq!(bench.reported(), [before, next]);
}

/// Cut before the update, in a folder that already had another card.
#[test]
fn a_copy_cut_by_the_version_before_goes_on_where_it_was() {
    let bench = Bench::new();
    bench.copy().unwrap();
    bench.as_before();
    let report = bench.reports().pop().unwrap();
    let text = fs::read_to_string(&report.file).unwrap();
    fs::write(
        &report.file,
        text.lines().take(3).collect::<Vec<_>>().join("\n"),
    )
    .unwrap();
    fs::remove_file(bench.under_camera("CLIP/A002.mov")).unwrap();
    fs::write(bench.under_camera("CLIP/Z001.mov"), b"another card").unwrap();
    bench.copy_to("", true);
    let copied = fs::read(bench.under_camera("CLIP/A002.mov")).unwrap();
    assert_eq!(copied, b"second");
}

/// Another workstation chose the same number at the same moment, and its
/// files were published first.
#[test]
fn a_folder_given_to_two_cards_is_said_and_the_card_goes_elsewhere() {
    let bench = Bench::new();
    bench.copy().unwrap();
    let theirs = [("Rushes/D03/CamA/Carte01/CLIP/A002.mov", &b"theirs"[..])];
    bench.publish(&theirs);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let look = || {
        let nobody = bench.dir.path().join("no.sock");
        let volume = bench.volume();
        let cards = check(&nobody, &volume, "Film", Telling::Nothing);
        runtime.block_on(cards).unwrap()
    };
    let cards = look();
    assert_eq!(cards[0].state, State::Stopped);
    let stopped = cards[0].stopped.as_ref().unwrap();
    assert_eq!(stopped.code, "ingest_folder_taken");
    assert_eq!(stopped.path, theirs[0].0);
    assert_eq!(bench.reported()[0].1, Report::Held);

    // "Reprendre la copie".
    bench.copy_to("Carte02", false);
    let cards = look();
    assert_eq!(cards.len(), 1, "the first copy is not needed any more");
    assert_eq!(cards[0].state, State::Waiting);
    assert_eq!(fs::read(bench.here("CLIP/A002.mov")).unwrap(), b"second");
}

/// Published while the card was being copied.
#[test]
fn a_place_that_the_team_gives_meanwhile_stops_the_copy() {
    let bench = Bench::new();
    let mut team = Team::known(&bench.volume(), &bench.project).unwrap();
    let order = bench.order();
    let asked = Asked::new(&bench.volume(), &bench.project, &order).unwrap();
    let survey = Survey::new(&asked, &team).unwrap();
    let path = format!("{}/CLIP/A002.mov", survey.next);
    bench.publish(&[(&path, b"others")]);
    team = Team::known(&bench.volume(), &bench.project).unwrap();
    let work = bench.dir.path().join("work");
    fs::create_dir(&work).unwrap();
    let mut run = Run {
        source: &asked.source,
        root: &asked.root,
        folder: survey.next,
        work: &work,
        team: &team.files,
        seen: BTreeMap::new(),
        meter: Meter::new(&asked.card, |_| {}),
        buffer: vec![0; PIECE],
    };
    let stamp = asked.card.files["CLIP/A002.mov"];
    let copied = run.file("CLIP/A002.mov", "CLIP/A002.mov", stamp);
    assert!(matches!(copied, Err(Fault::Taken)));
    assert!(!bench.here("CLIP/A002.mov").exists());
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
    let with = |order: Order| code(bench.copy_as(&order, |_| {}));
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
    let team = Team {
        files: BTreeMap::new(),
        socket: None,
    };
    let order = bench.order();
    let unplugged = copy(&empty_path(), &bench.project, &order, &team, |_| {});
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
        // It left during the copy, and the team does not have it any more.
        let mut sent = ingest.clone();
        sent.published = ingest.files.iter().map(|file| file.path.clone()).collect();
        let lost = judge(&sent, false, |_| true, other);
        assert_eq!((lost.state, lost.at_depot), (State::Waiting, 3));
        assert_eq!(judge(&sent, false, |_| true, |_| true).state, State::Safe);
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
fn a_path_too_long_in_the_folder_of_the_card_is_said_first() {
    let bench = Bench::new();
    let deep = format!("{}/a.mov", vec!["d".repeat(60); 9].join("/"));
    bench.on_card(&deep, b"x");
    let Outcome::Refused(problems) = bench.copy().unwrap() else {
        panic!("copied");
    };
    assert_eq!(problems[0].kind, ProblemKind::BadName);
    fs::remove_dir_all(bench.card().join("d".repeat(60))).unwrap();
    // Short enough under the camera, not under its card.
    let deep = format!(
        "{}/{}.mov",
        vec!["d".repeat(60); 7].join("/"),
        "a".repeat(60)
    );
    assert_eq!("Rushes/D03/CamA/".len() + deep.len(), 507);
    bench.on_card(&deep, b"x");
    let Outcome::Refused(problems) = bench.copy().unwrap() else {
        panic!("copied");
    };
    let path = deep;
    let kind = ProblemKind::BadName;
    assert_eq!(problems, [Problem { path, kind }]);
    assert!(bench.reports().is_empty());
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
    assert_eq!(bench.copy_as(&again, |_| {}).unwrap(), Outcome::Copied);
    let reports = bench.reports();
    assert_eq!(reports[1].started.source, source);
    assert!(reports[0].is_covered_by(&reports[1]));
}

#[test]
fn only_whole_and_unchanged_cards_go_to_resolve() {
    let bench = Bench::new();
    assert_eq!(bench.reported(), []);
    bench.copy().unwrap();
    let card = "Rushes/D03/CamA/Carte01".to_owned();
    assert_eq!(bench.reported(), [(card.clone(), Report::Whole)]);
    // One damaged file holds the card back.
    bench.put("CLIP/A002.mov", b"other content");
    assert_eq!(bench.reported(), [(card.clone(), Report::Held)]);
    fs::remove_file(bench.here("CLIP/A002.mov")).unwrap();
    assert_eq!(bench.reported(), [(card, Report::Held)]);
}

#[test]
fn a_copy_that_runs_is_seen() {
    let bench = Bench::new();
    let root = bench.volume().join("Film");
    assert!(!is_copying(&root).unwrap(), "nothing was ever copied");
    bench.copy().unwrap();
    assert!(!is_copying(&root).unwrap());
    let lock = lock_for_copy(&folder_of_reports(&root)).unwrap();
    assert!(is_copying(&root).unwrap());
    drop(lock);
    assert!(!is_copying(&root).unwrap());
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
    assert_eq!(bench.reported()[0].1, Report::Held);
}

/// Even a whole card, once it came with a project begun without Banc.
#[test]
fn the_rushes_of_an_existing_project_are_no_card() {
    let bench = Bench::new();
    let order = Order {
        loose: true,
        existing: true,
        ..bench.order()
    };
    assert_eq!(bench.copy_as(&order, |_| {}).unwrap(), Outcome::Copied);
    let report = bench.reports().pop().unwrap();
    assert!(report.started.loose && report.started.existing);
    // They have their clips: nothing to import, and the team is told so.
    let root = bench.volume().join("Film");
    assert_eq!(bench.reported()[0].1, Report::Held);
    assert_eq!(from_resolve(&root).count(), 3);
    // Their day says nothing of the day of other cards.
    let team = Team::known(&bench.volume(), &bench.project).unwrap();
    let known = |bench: &Bench| days(&bench.volume(), &bench.project, &team).unwrap().known;
    assert!(known(&bench).is_empty());

    // The same card, brought as a card since.
    let order = Order::card(bench.card(), 4, "b".to_owned());
    assert_eq!(bench.copy_as(&order, |_| {}).unwrap(), Outcome::Copied);
    assert_eq!(bench.reported()[1].1, Report::Whole);
    assert_eq!(from_resolve(&root).count(), 3);
    assert!(!known(&bench).is_empty());
}

// ------------------------------------------------- on a shoot

impl Bench {
    /// A camera that made a proxy beside each clip.
    fn with_proxies(&self) {
        self.on_card("CLIP/Proxy/A001.mp4", b"light one");
        self.on_card("CLIP/Proxy/A002.mp4", b"light two");
    }
}

#[test]
fn the_proxies_of_the_camera_are_copied_first() {
    let bench = Bench::new();
    bench.with_proxies();
    // Before every folder by its name.
    bench.on_card("A000.mov", b"first by name");
    let mut order = Vec::new();
    let team = Team::known(&bench.volume(), &bench.project).unwrap();
    let copied = copy_with(
        (&bench.volume(), &bench.project),
        &bench.order(),
        &team,
        |_| {},
        |_, report, file| {
            // Already there, whole, and in the report.
            let place = bench.volume().join("Film").join(&file.path);
            assert_eq!(Hash::of(&fs::read(place).unwrap()), file.hash);
            assert!(fs::read_to_string(report).unwrap().contains(&file.path));
            order.push(file.path.rsplit_once("Carte01/").unwrap().1.to_owned());
        },
    );
    assert_eq!(copied.unwrap(), Outcome::Copied);
    let expected = [
        "CLIP/Proxy/A001.mp4",
        "CLIP/Proxy/A002.mp4",
        "A000.mov",
        "CLIP/A001.mov",
        "CLIP/A002.mov",
        "INDEX.XML",
    ];
    assert_eq!(order, expected);
    assert_eq!(bench.reports()[0].started.proxies, 2);
}

#[test]
fn a_card_is_formatted_on_the_word_of_the_depot_only() {
    assert!(may_format(3, 0, 3));
    for (files, changed, at_depot) in [(3, 0, 2), (3, 1, 3), (3, 0, 0), (0, 0, 0)] {
        assert!(!may_format(files, changed, at_depot));
    }
}

#[test]
fn rushes_held_back_wait_for_a_person() {
    let bench = Bench::new();
    bench.with_proxies();
    let order = Order {
        rushes_later: true,
        ..bench.order()
    };
    bench.copy_as(&order, |_| {}).unwrap();
    let root = bench.volume().join("Film");
    let rush = "Rushes/D03/CamA/Carte01/CLIP/A001.mov";
    let held = HeldBack::read(&root);
    assert!(held.has(rush) && held.has("Rushes/D03/CamA/Carte01/CLIP/new.mov"));
    assert!(!held.has("Rushes/D03/CamA/Carte02/CLIP/A001.mov"));
    assert!(!held.has("Audio/a.wav"));

    let summary = judge(&bench.reports()[0], false, |_| true, |_| false);
    assert_eq!((summary.held, summary.proxies.files), (3, 2));
    assert_eq!(summary.held_bytes, (3 * PIECE + 11 + 6) as u64);
    // One that the team has anyway is not waiting.
    let summary = judge(&bench.reports()[0], false, |_| true, |f| f.path == rush);
    assert_eq!(summary.held, 2);

    assert_eq!(send_rushes(&bench.volume(), "Film").unwrap(), 1);
    assert_eq!(send_rushes(&bench.volume(), "Film").unwrap(), 0);
    assert!(!HeldBack::read(&root).has(rush));
    let summary = judge(&bench.reports()[0], false, |_| true, |_| false);
    assert!(!summary.rushes_later && summary.held == 0);

    // The last word on a card is the one that counts.
    bench.copy_as(&order, |_| {}).unwrap();
    assert!(HeldBack::read(&root).has(rush));
    bench.copy().unwrap();
    assert!(!HeldBack::read(&root).has(rush));
}

impl Bench {
    /// A camera that puts its proxies in a folder of its own, under another
    /// name.
    fn sony(&self) {
        fs::remove_dir_all(self.card()).unwrap();
        self.on_card("PRIVATE/M4ROOT/CLIP/C0001.MP4", b"rush one");
        self.on_card("PRIVATE/M4ROOT/CLIP/C0002.MP4", b"rush two");
        self.on_card("PRIVATE/M4ROOT/SUB/C0001S03.MP4", b"light one");
        self.on_card("PRIVATE/M4ROOT/SUB/C0002S03.MP4", b"light two");
        self.on_card("PRIVATE/M4ROOT/MEDIAPRO.XML", b"index");
    }

    fn moved_to(&self, day: u16, camera: &str) -> Result<String> {
        let team = Team::known(&self.volume(), &self.project)?;
        let folder = "Rushes/D03/CamA/Carte01";
        move_to(&self.volume(), &self.project, (folder, day, camera), &team)
    }
}

const PROXY: &str = "PRIVATE/M4ROOT/CLIP/Proxy/C0001.MP4";
const SUB: &str = "PRIVATE/M4ROOT/SUB/C0001S03.MP4";

#[test]
fn the_proxies_of_a_card_go_where_resolve_finds_them() {
    let bench = Bench::new();
    bench.sony();
    bench.copy_to("Carte01", false);
    assert_eq!(fs::read(bench.here(PROXY)).unwrap(), b"light one");
    assert!(!bench.here(SUB).exists());

    let report = bench.reports().pop().unwrap();
    assert_eq!(report.started.proxies, 2);
    assert_eq!(report.started.family.as_deref(), Some("sony"));
    // The report names what was on the card, all of it.
    let named: BTreeSet<&str> = report.on_card().map(|(path, _)| path).collect();
    assert!(named.contains(SUB) && !named.contains(PROXY));
    assert_eq!(named.len(), 5);
    // Copied first.
    assert!(report.files[0].path.ends_with(PROXY));

    // The same card again: nothing more, and it covers the first report.
    bench.copy_to("Carte01", true);
    let reports = bench.reports();
    assert!(reports[0].is_covered_by(&reports[1]));
    assert!(!bench.in_card(2, "").exists());
}

/// Before the cameras were known, each file stayed where the camera had it.
#[test]
fn an_older_copy_of_a_card_is_recognized() {
    let bench = Bench::new();
    bench.sony();
    bench.put("PRIVATE/M4ROOT/CLIP/C0001.MP4", b"rush one");
    bench.put("PRIVATE/M4ROOT/CLIP/C0002.MP4", b"rush two");
    bench.put(SUB, b"light one");
    bench.put("PRIVATE/M4ROOT/SUB/C0002S03.MP4", b"light two");
    bench.put("PRIVATE/M4ROOT/MEDIAPRO.XML", b"index");
    bench.copy_to("Carte01", true);
    assert!(bench.here(SUB).exists() && !bench.here(PROXY).exists());

    // Another content there makes it another card.
    bench.on_card(SUB, b"another light");
    bench.copy_to("Carte02", false);
    assert!(bench.in_card(2, PROXY).exists());
}

#[test]
fn a_proxy_whose_original_is_in_doubt_stays_and_is_named() {
    let bench = Bench::new();
    fs::remove_dir_all(bench.card()).unwrap();
    bench.on_card("A001.braw", b"raw");
    bench.on_card("A001.mov", b"other");
    bench.on_card("A001.mp4", b"light");
    bench.copy().unwrap();
    assert!(bench.here("A001.mp4").exists());
    let summary = judge(&bench.reports()[0], false, |_| true, |_| false);
    assert_eq!(
        (summary.unlinked, summary.unlinked_total),
        (vec!["A001.mp4".to_owned()], 1)
    );
}

/// Its clips know the files by their paths.
#[test]
fn an_existing_project_keeps_every_path() {
    let bench = Bench::new();
    bench.sony();
    let order = Order {
        existing: true,
        ..bench.order()
    };
    bench.copy_as(&order, |_| {}).unwrap();
    assert!(bench.here(SUB).exists() && !bench.here(PROXY).exists());
}

#[test]
fn a_card_changes_place_while_nobody_has_it() {
    let bench = Bench::new();
    bench.sony();
    bench.copy().unwrap();
    // Nothing to do, then a place that cannot be.
    assert_eq!(bench.moved_to(3, "a").unwrap(), "Rushes/D03/CamA/Carte01");
    assert_eq!(bench.moved_to(0, "a").unwrap_err().code, "ingest_place");

    assert_eq!(bench.moved_to(4, "b").unwrap(), "Rushes/D04/CamB/Carte01");
    let there = bench.volume().join("Film/Rushes/D04/CamB/Carte01");
    assert_eq!(fs::read(there.join(PROXY)).unwrap(), b"light one");
    assert!(!bench.volume().join("Film/Rushes/D03").exists());
    let report = bench.reports().pop().unwrap();
    assert_eq!((report.started.day, &*report.started.camera), (4, "B"));
    assert_eq!(report.on_card().count(), 5);
    let root = bench.volume().join("Film");
    let unchanged = |file: &Copied| is_unchanged(&root, &Index::default(), file);
    let state = judge(&report, false, unchanged, |_| false).state;
    assert_eq!(state, State::Waiting);
    // It is not there any more.
    assert_eq!(bench.moved_to(5, "b").unwrap_err().code, "ingest_unknown");
}

#[test]
fn a_card_that_the_team_has_stays() {
    let bench = Bench::new();
    bench.copy().unwrap();
    bench.publish(&[("Rushes/D03/CamA/Carte01/INDEX.XML", b"")]);
    assert_eq!(bench.moved_to(4, "b").unwrap_err().code, "ingest_published");

    // Gone during the copy, before any synchronization.
    let bench = Bench::new();
    bench.copy().unwrap();
    let report = bench.reports().pop().unwrap();
    let line = Line::Published {
        path: report.files[0].path.clone(),
        at: 1,
    };
    Journal::open(&report.file).unwrap().add(&line).unwrap();
    assert_eq!(bench.moved_to(4, "b").unwrap_err().code, "ingest_published");
    // Nor while a copy or a synchronization runs.
    let bench = Bench::new();
    bench.copy().unwrap();
    let private = bench.volume().join("Film").join(LOCAL_DIR);
    let _lock = super::super::lock(&private).unwrap();
    assert_eq!(bench.moved_to(4, "b").unwrap_err().code, "project_syncing");
}
