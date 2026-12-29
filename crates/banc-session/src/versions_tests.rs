use std::io::Write;

use banc_resolve::fake::{FakeBridge, Fault, PoolClip, World};

use super::*;

const NOW: i64 = 1_800_000_000;

/// A server, the files of the team, and Resolve.
struct Fake {
    bridge: FakeBridge,
    files: BTreeMap<Hash, Vec<u8>>,
    versions: Vec<Version>,
    /// The server does not answer.
    cut: bool,
    /// It records the next version, and its answer is lost.
    answer_lost: bool,
    /// Nobody can give the published files.
    unavailable: bool,
    archived: bool,
    /// The versions said to be the state of the project, and how long ago.
    matches: Vec<(u32, u32)>,
    fetched: usize,
    now: i64,
    dir: tempfile::TempDir,
}

impl Desk for Fake {
    fn bridge(&mut self) -> &mut dyn Bridge {
        &mut self.bridge
    }

    fn find(&mut self, name: &str) -> Result<i64, String> {
        self.answers()?;
        assert_eq!(name, "Film");
        Ok(7)
    }

    fn find_open(&mut self, name: &str) -> Result<i64, String> {
        if self.archived {
            return Err("project_archived".to_owned());
        }
        self.find(name)
    }

    fn server(&mut self, request: project::Request) -> Result<Reply, String> {
        self.answers()?;
        match request {
            project::Request::Versions { project: 7, before } => {
                let before = before.unwrap_or(u32::MAX);
                let versions = self.versions.iter().rev();
                let versions = versions.filter(|one| one.number < before);
                Ok(Reply::Versions {
                    versions: versions.take(VERSIONS_PAGE).cloned().collect(),
                })
            }
            project::Request::PublishVersion {
                project: 7,
                hash,
                base,
                comment,
            } => {
                assert!(self.files.contains_key(&hash), "announced first");
                let same =
                    |one: &&Version| (one.hash, one.base, &one.comment) == (hash, base, &comment);
                let known = self.versions.iter().find(same).cloned();
                let version = known.unwrap_or_else(|| {
                    let version = Version {
                        number: self.versions.len() as u32 + 1,
                        hash,
                        size: 1,
                        user: "Paul".to_owned(),
                        machine: "Station".to_owned(),
                        published_at: self.now,
                        comment,
                        base,
                    };
                    self.versions.push(version.clone());
                    version
                });
                if std::mem::take(&mut self.answer_lost) {
                    self.cut = true;
                    return Err("server_unreachable".to_owned());
                }
                Ok(Reply::Published { version })
            }
            project::Request::VersionMatches {
                project: 7,
                version,
                ago,
            } => {
                self.matches.push((version, ago));
                Ok(Reply::Noted)
            }
            other => panic!("{other:?}"),
        }
    }

    fn publish(&mut self, file: &Path) -> Result<Hash, String> {
        self.answers()?;
        let bytes = fs::read(file).unwrap();
        let hash = Hash::of(&bytes);
        self.files.insert(hash, bytes);
        Ok(hash)
    }

    fn fetch(&mut self, hash: Hash, to: &Path) -> Result<(), String> {
        self.answers()?;
        self.fetched += 1;
        assert!(!to.exists());
        if self.unavailable {
            return Err("server_unreachable".to_owned());
        }
        fs::write(to, &self.files[&hash]).unwrap();
        Ok(())
    }

    fn now(&self) -> i64 {
        self.now
    }
}

impl Fake {
    fn answers(&self) -> Result<(), String> {
        if self.cut {
            return Err("server_unreachable".to_owned());
        }
        Ok(())
    }

    fn world(&mut self) -> &mut World {
        &mut self.bridge.world
    }

    fn volume(&self) -> PathBuf {
        self.dir.path().to_owned()
    }

    fn folder(&self) -> PathBuf {
        self.dir.path().join("Film")
    }

    /// The `.drp` files left on the workstation.
    fn left(&self) -> usize {
        fs::read_dir(self.folder().join(LOCAL_DIR).join(VERSIONS))
            .map(|entries| {
                let names = entries.flatten().map(|entry| entry.file_name());
                names
                    .filter(|name| name.to_string_lossy().ends_with(".drp"))
                    .count()
            })
            .unwrap_or_default()
    }

    /// The person opens a project in Resolve, by identifier, or closes it.
    fn opens(&mut self, id: Option<&str>) {
        self.world().current_project = id.map(str::to_owned);
    }

    /// The person changes the project.
    fn works(&mut self, clip: &str) {
        self.world().projects[0].root.clips.push(PoolClip {
            id: clip.to_owned(),
            name: clip.to_owned(),
            ..PoolClip::default()
        });
    }

    fn look(&mut self, keeper: &mut Keeper) {
        let seen = self.bridge.observe(&Watch::default()).unwrap();
        let volume = self.volume();
        keeper.look(self, &volume, seen.project.as_ref());
    }

    /// Opened, seen, closed, seen.
    fn session(&mut self, keeper: &mut Keeper) {
        self.opens(Some("film"));
        self.look(keeper);
        self.opens(None);
        self.look(keeper);
    }

    fn closed(&mut self, keeper: &mut Keeper) {
        let volume = self.volume();
        keeper.resolve_closed(self, &volume);
    }

    fn answer(&mut self, step: Step) -> Answer {
        let volume = self.volume();
        answer(self, &volume, "Film", step)
    }

    fn asked(&mut self, comment: &str) -> Answer {
        self.answer(Step::Publish {
            comment: comment.to_owned(),
        })
    }

    fn state(&self) -> State {
        Shelf::of(&self.folder()).unwrap().load()
    }
}

/// The project "Film", opened once from Banc, closed in Resolve.
fn desk() -> Fake {
    let dir = tempfile::tempdir().unwrap();
    let private = dir.path().join("Film").join(LOCAL_DIR);
    fs::create_dir_all(&private).unwrap();
    fs::write(private.join(INDEX), b"{}").unwrap();
    let record = br#"{"id":"film","name":"Film","shared":true}"#;
    fs::write(private.join(RESOLVE_PROJECT), record).unwrap();
    let mut bridge = FakeBridge::default();
    bridge.world.open_new("film", "Film");
    bridge.world.open_new("pub", "Pub");
    bridge.world.current_project = None;
    Fake {
        bridge,
        files: BTreeMap::new(),
        versions: Vec::new(),
        cut: false,
        answer_lost: false,
        unavailable: false,
        archived: false,
        matches: Vec::new(),
        fetched: 0,
        now: NOW,
        dir,
    }
}

const LONG: i64 = 3600;

#[test]
fn the_day_a_project_was_last_open_is_kept() {
    let (mut here, mut keeper) = (desk(), Keeper::default());
    let file = here.folder().join(LOCAL_DIR).join(OPENED);
    let set = |days: u64| {
        let date = SystemTime::now() - Duration::from_secs(days * 24 * 3600);
        fs::write(&file, b"1").unwrap();
        let open = fs::File::options().write(true).open(&file).unwrap();
        open.set_modified(date).unwrap();
        fs::metadata(&file).unwrap().modified().unwrap()
    };
    let date = || fs::metadata(&file).unwrap().modified().unwrap();
    let old = set(40);
    here.opens(None);
    here.look(&mut keeper);
    assert_eq!(date(), old, "not this project");
    here.opens(Some("film"));
    here.look(&mut keeper);
    assert!(date() > old);
    // At most once a day: the observation comes every minute.
    let today = date();
    here.look(&mut keeper);
    assert_eq!(date(), today);
}

#[test]
fn closing_a_project_makes_a_version_if_something_changed() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    desk.opens(Some("film"));
    desk.look(&mut keeper);
    desk.look(&mut keeper);
    assert_eq!(desk.versions.len(), 0, "still open");
    // Another project takes its place: Banc does not touch it.
    desk.opens(Some("pub"));
    desk.look(&mut keeper);
    assert_eq!(desk.versions.len(), 1);
    assert_eq!((desk.versions[0].base, desk.left()), (None, 0));
    assert_eq!(desk.world().current_project.as_deref(), Some("pub"));
    assert!(desk.world().opened.is_empty());

    desk.now += LONG;
    desk.session(&mut keeper);
    assert_eq!(desk.versions.len(), 1, "nothing changed");
    assert_eq!(desk.left(), 0);

    desk.works("c1");
    desk.session(&mut keeper);
    assert_eq!(desk.versions.len(), 2);
    assert_eq!(desk.versions[1].base, Some(1));
    // Closed: nothing more is asked of Resolve than the observation.
    let calls = desk.bridge.calls;
    desk.look(&mut keeper);
    assert_eq!(desk.bridge.calls, calls + 1);
}

/// What an admin needs to know before archiving a project.
#[test]
fn the_server_learns_which_version_is_the_state_of_the_project() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    desk.session(&mut keeper);
    assert_eq!(desk.matches, [(1, 0)]);
    // Opened and closed without a change: it still is, and later.
    desk.now += LONG;
    desk.session(&mut keeper);
    assert_eq!((desk.versions.len(), &*desk.matches), (1, &[(1, 0); 2][..]));
    // Published long after its export: someone may have worked meanwhile.
    desk.works("c1");
    desk.now += LONG;
    desk.cut = true;
    desk.session(&mut keeper);
    desk.now += 120;
    desk.cut = false;
    desk.closed(&mut keeper);
    assert_eq!(desk.matches[2..], [(2, 120)]);

    // Exported by a version of Banc that did not write when.
    desk.works("c2");
    desk.now += LONG;
    desk.cut = true;
    desk.session(&mut keeper);
    desk.cut = false;
    let file = desk
        .folder()
        .join(LOCAL_DIR)
        .join(VERSIONS)
        .join("state.json");
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    state["pending"][0].as_object_mut().unwrap().remove("at");
    fs::write(&file, state.to_string()).unwrap();
    desk.closed(&mut keeper);
    assert_eq!((desk.versions.len(), desk.matches.len()), (3, 3));
}

#[test]
fn a_version_of_an_archived_project_waits_and_is_not_lost() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    desk.session(&mut keeper);
    desk.archived = true;
    desk.works("late");
    desk.now += LONG;
    desk.session(&mut keeper);
    assert_eq!((desk.versions.len(), desk.left()), (1, 1));
    let files = desk.files.len();
    let reason = "project_archived".to_owned();
    assert_eq!(desk.asked("mine"), Answer::Waiting { reason });
    assert_eq!(desk.files.len(), files, "nothing is shared for nothing");
    // Resolve is not asked again and again meanwhile.
    desk.now += LONG;
    let calls = desk.bridge.calls;
    desk.look(&mut keeper);
    assert_eq!(desk.bridge.calls, calls + 1);

    desk.archived = false;
    desk.look(&mut keeper);
    assert_eq!((desk.versions.len(), desk.left()), (2, 0));
    assert_eq!(desk.versions[1].comment, "mine");
}

#[test]
fn two_workstations_make_one_version_of_the_same_state() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    desk.works("c1");
    desk.session(&mut keeper);
    // The other one has never seen that version: it looks into it, once.
    fs::remove_dir_all(desk.folder().join(LOCAL_DIR).join(VERSIONS)).unwrap();
    let mut other = Keeper::default();
    desk.session(&mut other);
    assert_eq!((desk.versions.len(), desk.fetched), (1, 1));
    desk.session(&mut other);
    assert_eq!((desk.versions.len(), desk.fetched), (1, 1));
}

#[test]
fn a_resolve_that_never_writes_the_same_thing_does_not_flood_the_list() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    for minute in 0..60 {
        desk.now = NOW + minute * 60;
        desk.works(&format!("noise {minute}"));
        desk.session(&mut keeper);
    }
    assert_eq!(desk.versions.len(), 4, "every quarter of an hour");
    // The last one waits, and is not lost.
    assert_eq!(desk.state().pending.len(), 1);
    desk.now += LONG;
    desk.look(&mut keeper);
    assert_eq!((desk.versions.len(), desk.left()), (5, 0));
    assert!(String::from_utf8_lossy(&desk.files[&desk.versions[4].hash]).contains("noise 59"));
}

#[test]
fn a_version_that_waited_is_not_an_old_state() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    desk.session(&mut keeper);
    desk.works("mine");
    desk.session(&mut keeper);
    assert_eq!(desk.versions.len(), 1, "too soon");
    // A colleague goes on in the shared library.
    desk.works("theirs");
    // Open here again: closing it will make the version.
    desk.now += LONG;
    desk.opens(Some("film"));
    desk.look(&mut keeper);
    assert_eq!(desk.versions.len(), 1);
    desk.opens(None);
    desk.look(&mut keeper);
    assert_eq!(desk.versions.len(), 2);

    desk.works("mine again");
    desk.session(&mut keeper);
    desk.works("theirs again");
    desk.now += LONG;
    desk.look(&mut keeper);
    let newest = &desk.files[&desk.versions[2].hash];
    assert!(String::from_utf8_lossy(newest).contains("theirs again"));
}

#[test]
fn resolve_closing_sends_what_waits_and_exports_the_rest_later() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    desk.session(&mut keeper);
    desk.works("c1");
    desk.session(&mut keeper);
    assert_eq!(desk.versions.len(), 1);
    desk.closed(&mut keeper);
    assert_eq!(desk.versions.len(), 2, "the end of the day");

    // Resolve closed with the project open: no export is possible.
    desk.now += LONG;
    desk.works("c2");
    desk.opens(Some("film"));
    desk.look(&mut keeper);
    let calls = desk.bridge.calls;
    desk.closed(&mut keeper);
    assert_eq!((desk.versions.len(), desk.bridge.calls), (2, calls));
    let Answer::Listed { due, waiting, .. } = desk.answer(Step::List { before: None }) else {
        panic!("a list");
    };
    assert!(due && waiting == 0, "the window says so");
    // At the next opening, even in another run of the helper.
    desk.opens(None);
    desk.look(&mut Keeper::default());
    assert_eq!(desk.versions.len(), 3);
    assert!(!desk.state().due);
}

#[test]
fn a_cut_network_keeps_the_version_and_makes_no_duplicate() {
    for lost in [false, true] {
        let (mut desk, mut keeper) = (desk(), Keeper::default());
        desk.cut = !lost;
        desk.answer_lost = lost;
        desk.session(&mut keeper);
        assert_eq!(desk.left(), 1, "kept in .banc");
        assert_eq!(desk.versions.len(), usize::from(lost));
        desk.look(&mut Keeper::default());
        assert_eq!(desk.left(), 1);
        desk.cut = false;
        desk.look(&mut Keeper::default());
        assert_eq!((desk.versions.len(), desk.left()), (1, 0));
    }
    // The same, where the published file cannot be read back to compare.
    let mut desk = desk();
    desk.unavailable = true;
    desk.answer_lost = true;
    assert!(matches!(desk.asked("Vu"), Answer::Waiting { .. }));
    desk.cut = false;
    desk.look(&mut Keeper::default());
    assert_eq!((desk.versions.len(), desk.left()), (1, 0));
}

#[test]
fn an_unreadable_last_version_counts_as_another_content() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    desk.session(&mut keeper);
    fs::remove_dir_all(desk.folder().join(LOCAL_DIR).join(VERSIONS)).unwrap();
    desk.unavailable = true;
    desk.now += LONG;
    desk.session(&mut keeper);
    assert_eq!(
        desk.versions.len(),
        2,
        "a version too many, never one missed"
    );
}

#[test]
fn resolve_that_refuses_is_left_alone_after_a_few_tries() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    desk.world().no_export = true;
    desk.session(&mut keeper);
    for _ in 0..5 {
        desk.look(&mut keeper);
    }
    // The observations, and the exports.
    assert_eq!(desk.bridge.calls, 7 + usize::from(TRIES));
    assert!(desk.state().due);
    desk.closed(&mut keeper);
    desk.world().no_export = false;
    desk.look(&mut keeper);
    assert_eq!(desk.versions.len(), 1);
}

/// Resolve exports nothing during a render, however long it lasts.
#[test]
fn a_render_does_not_use_up_the_tries() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    desk.world().no_export = true;
    desk.session(&mut keeper);
    desk.world().no_export = false;
    // Another project renders when the export is asked for.
    desk.opens(Some("pub"));
    desk.world().rendering = Some("theirs".to_owned());
    let volume = desk.volume();
    for _ in 0..10 {
        keeper.look(&mut desk, &volume, None);
    }
    assert!(desk.state().due);
    desk.world().rendering = None;
    desk.opens(None);
    desk.look(&mut keeper);
    assert_eq!(desk.versions.len(), 1);
}

#[test]
fn a_dialog_in_resolve_only_delays_a_version() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    desk.world().no_export = true;
    desk.session(&mut keeper);
    desk.world().no_export = false;
    desk.opens(None);
    desk.world().dialog = true;
    let volume = desk.volume();
    for _ in 0..10 {
        keeper.look(&mut desk, &volume, None);
    }
    assert!(desk.state().due);
    assert_eq!(desk.asked(""), blocked("resolve_dialog"));
    desk.world().dialog = false;
    desk.look(&mut keeper);
    assert_eq!(desk.versions.len(), 1);
}

#[test]
fn only_the_project_of_the_team_gets_versions() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    desk.opens(Some("pub"));
    desk.look(&mut keeper);
    desk.opens(None);
    desk.look(&mut keeper);
    // Should a version brought back keep the identifier of the project.
    desk.world().projects[0].name = "Film (version 2)".to_owned();
    desk.session(&mut keeper);
    assert_eq!((desk.versions.len(), desk.left()), (0, 0));
    desk.opens(Some("film"));
    let blocked = blocked("restored_open");
    assert_eq!(desk.asked(""), blocked);
}

#[test]
fn a_person_asks_for_a_version() {
    let mut desk = desk();
    desk.opens(Some("film"));
    // Renamed in Resolve since Banc opened it.
    desk.world().projects[0].name = "Film final".to_owned();
    assert_eq!(desk.asked(" Vu "), Answer::Published { number: 1 });
    assert_eq!(desk.versions[0].comment, "Vu");
    assert_eq!(desk.asked(""), Answer::Unchanged { number: 1 });
    // A comment is something new. It does not wait either.
    let second = Answer::Published { number: 2 };
    assert_eq!(desk.asked("Validé par le client"), second);
    assert_eq!(desk.versions[1].base, Some(1));

    desk.cut = true;
    desk.works("c1");
    let waiting = Answer::Waiting {
        reason: "server_unreachable".to_owned(),
    };
    assert_eq!(desk.asked("Hors ligne"), waiting);
    desk.cut = false;
    desk.look(&mut Keeper::default());
    assert_eq!(desk.versions[2].comment, "Hors ligne");
    assert_eq!(desk.left(), 0);
}

#[test]
fn what_prevents_a_version_is_said() {
    let mut desk = desk();
    let long = "a".repeat(project::MAX_COMMENT + 1);
    assert_eq!(desk.asked(&long), blocked("bad_comment"));
    desk.opens(Some("film"));
    desk.world().unsaved = true;
    assert_eq!(desk.asked(""), blocked("project_not_saved"));
    desk.world().unsaved = false;
    desk.world().no_export = true;
    assert_eq!(desk.asked(""), blocked("not_exported"));
    desk.world().fault = Some(Fault::Closed);
    assert_eq!(desk.asked(""), blocked("resolve_needed"));
    desk.world().fault = None;
    desk.world().rendering = Some("theirs".to_owned());
    assert_eq!(desk.asked(""), blocked("resolve_rendering"));
    desk.world().rendering = None;
    desk.world().database.address = Some("192.168.1.10".to_owned());
    assert_eq!(desk.asked(""), blocked("library_not_selected"));
    let record = desk.folder().join(LOCAL_DIR).join(RESOLVE_PROJECT);
    fs::remove_file(record).unwrap();
    assert_eq!(desk.asked(""), blocked("never_opened"));
    fs::remove_file(desk.folder().join(LOCAL_DIR).join(INDEX)).unwrap();
    assert_eq!(desk.asked(""), blocked("not_synchronized"));
    assert!(desk.versions.is_empty());
}

#[test]
fn a_version_comes_back_beside_the_project() {
    let mut desk = desk();
    desk.opens(Some("film"));
    desk.works("c1");
    desk.asked("");
    desk.works("c2");
    let before = desk.world().projects.clone();
    for name in ["Film (version 1)", "Film (version 1) 2"] {
        let restored = Answer::Restored {
            name: name.to_owned(),
        };
        assert_eq!(desk.answer(Step::Restore { number: 1 }), restored);
    }
    let world = desk.world();
    assert_eq!(world.projects[..2], before[..], "left as they were");
    assert_eq!(world.projects[2].root.clips.len(), 1);
    assert_eq!(world.current_project.as_deref(), Some("film"));
    // Still linked to the first one.
    assert_eq!(linked(&desk.folder()).unwrap().id, "film");
    assert_eq!(desk.left(), 0);
}

#[test]
fn nothing_is_restored_in_doubt() {
    let mut desk = desk();
    desk.opens(Some("film"));
    desk.asked("");
    let restore = Step::Restore { number: 1 };
    assert_eq!(
        desk.answer(Step::Restore { number: 9 }),
        blocked("version_unknown")
    );
    // Another content than the one published.
    let hash = desk.versions[0].hash;
    let good = desk.files.insert(hash, b"{}".to_vec()).unwrap();
    assert_eq!(desk.answer(restore.clone()), blocked("version_damaged"));
    desk.files.insert(hash, good);
    desk.unavailable = true;
    assert_eq!(
        desk.answer(restore.clone()),
        blocked("version_not_received")
    );
    desk.unavailable = false;
    desk.world().no_import = true;
    assert_eq!(desk.answer(restore.clone()), blocked("not_imported"));
    desk.world().no_import = false;
    let fetched = desk.fetched;
    desk.world().database.address = Some("192.168.1.10".to_owned());
    assert_eq!(desk.answer(restore), blocked("library_not_selected"));
    assert_eq!(desk.fetched, fetched, "not even downloaded");
    assert_eq!((desk.world().projects.len(), desk.left()), (2, 0));
}

/// A `.drp` as Resolve is thought to write it.
fn drp(entries: &[(&str, &str)], year: u16) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let date = zip::DateTime::from_date_and_time(year, 1, 1, 0, 0, 0).unwrap();
    let options = zip::write::SimpleFileOptions::default().last_modified_time(date);
    for (name, text) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn a_drp_is_compared_by_what_it_holds() {
    let dir = tempfile::tempdir().unwrap();
    let of = |bytes: &[u8]| {
        let file = dir.path().join("file");
        fs::write(&file, bytes).unwrap();
        content(&file).unwrap()
    };
    let first = drp(&[("project.xml", "a"), ("pool.xml", "b")], 2026);
    let later = drp(&[("pool.xml", "b"), ("project.xml", "a")], 2027);
    assert_ne!(first, later);
    assert_eq!(of(&first), of(&later), "only the dates and the order");
    let changed = drp(&[("project.xml", "c"), ("pool.xml", "b")], 2026);
    assert_ne!(of(&first), of(&changed));
    let renamed = drp(&[("project.xml", "a"), ("pool2.xml", "b")], 2026);
    assert_ne!(of(&first), of(&renamed));
    // Not a zip: the whole file.
    assert_eq!(of(b"x"), Hash::of(b"x"));
}

/// An export of a project saved `saves` times. Resolve never writes the same
/// `noise` twice.
fn saved(saves: u32, noise: u32) -> Option<Vec<u8>> {
    let project = format!(
        "<LastModTimeInSecs>{}</LastModTimeInSecs>\n<DbSavedTime>{saves}</DbSavedTime>\n<FieldsBlob>{noise:08x}</FieldsBlob>\n",
        1_798_204_289 + saves
    );
    Some(drp(&[("project.xml", &project)], 2026))
}

#[test]
fn a_project_that_nobody_saved_gets_no_version_when_it_closes() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    desk.world().drp = saved(1, 1);
    desk.session(&mut keeper);
    assert_eq!((desk.versions.len(), &*desk.matches), (1, &[(1, 0)][..]));
    for noise in 2..5 {
        desk.now += LONG;
        desk.world().drp = saved(1, noise);
        desk.session(&mut keeper);
        assert_eq!((desk.versions.len(), desk.left()), (1, 0));
    }
    // Too weak to let an admin archive the project without another version.
    assert_eq!(desk.matches.len(), 1);
    // On a workstation that did not make the version too.
    fs::remove_dir_all(desk.folder().join(LOCAL_DIR).join(VERSIONS)).unwrap();
    desk.session(&mut Keeper::default());
    assert_eq!((desk.versions.len(), desk.fetched), (1, 1));

    desk.world().drp = saved(2, 5);
    desk.session(&mut keeper);
    assert_eq!(desk.versions.len(), 2);
}

/// Resolve can export a change before it saves it, with the date and the
/// number of the save before.
#[test]
fn a_change_that_was_not_saved_yet_is_not_missed() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    desk.world().drp = saved(1, 1);
    desk.session(&mut keeper);
    desk.now += LONG;
    // Exported while a person opens the project again and changes it.
    desk.opens(Some("film"));
    desk.look(&mut keeper);
    desk.world().drp = saved(1, 2);
    let volume = desk.volume();
    keeper.look(&mut desk, &volume, None);
    assert_eq!(desk.versions.len(), 1);
    desk.look(&mut keeper);
    assert!(desk.state().due, "closing it makes the comparison again");
    desk.world().drp = saved(2, 3);
    desk.opens(None);
    desk.look(&mut keeper);
    assert_eq!(desk.versions.len(), 2);
}

#[test]
fn a_version_that_a_person_asks_for_is_only_skipped_for_the_same_bytes() {
    let mut desk = desk();
    desk.opens(Some("film"));
    desk.world().drp = saved(1, 1);
    assert_eq!(desk.asked(""), Answer::Published { number: 1 });
    assert_eq!(desk.asked(""), Answer::Unchanged { number: 1 });
    desk.world().drp = saved(1, 2);
    assert_eq!(desk.asked(""), Answer::Published { number: 2 });
}

/// Written by a version of Banc that only knew the bytes.
#[test]
fn a_state_without_the_mark_of_a_save_counts_as_a_change() {
    let (mut desk, mut keeper) = (desk(), Keeper::default());
    desk.world().drp = saved(1, 1);
    desk.session(&mut keeper);
    let file = desk.folder().join(LOCAL_DIR).join(VERSIONS);
    let file = file.join("state.json");
    let mut state: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    state["seen"].as_object_mut().unwrap().remove("saved");
    fs::write(&file, state.to_string()).unwrap();
    desk.now += LONG;
    desk.world().drp = saved(1, 2);
    desk.session(&mut keeper);
    assert_eq!(desk.versions.len(), 2);
}

#[test]
fn an_unplugged_disk_is_not_a_project_that_is_not_here() {
    let answer = unplugged(VolumeState::Missing);
    assert_eq!(answer, Some(blocked_by("error", "volume_missing")));
    for other in [
        VolumeState::Ready,
        VolumeState::Absent,
        VolumeState::Unknown,
    ] {
        assert_eq!(unplugged(other), None);
    }
}
