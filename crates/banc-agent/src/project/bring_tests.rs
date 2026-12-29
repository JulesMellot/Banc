use std::cell::RefCell;
use std::future::Future;
use std::time::Duration;

use super::super::{Conflict, Index, Remote, Version, INDEX, LOCAL_DIR};
use super::*;

struct Bench {
    dir: tempfile::TempDir,
    project: Project,
}

impl Bench {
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
        bench
    }

    fn volume(&self) -> PathBuf {
        self.dir.path().join("volume")
    }

    fn source(&self, path: &str) -> PathBuf {
        self.dir.path().join("disk").join(path)
    }

    fn drop(&self, path: &str, content: &[u8]) {
        self.write(&self.source(path), content);
    }

    fn write(&self, path: &Path, content: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        let shot = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let file = File::options().write(true).open(path).unwrap();
        file.set_modified(shot).unwrap();
    }

    fn here(&self, path: &str) -> PathBuf {
        self.volume().join("Film").join(path)
    }

    fn read(&self, path: &str) -> String {
        let read = fs::read(self.here(path));
        String::from_utf8(read.unwrap_or_else(|e| panic!("{path}: {e}"))).unwrap()
    }

    /// Every file of the project.
    fn all(&self) -> Vec<String> {
        let found = super::super::scan(&self.volume().join("Film")).unwrap();
        found.files.into_keys().collect()
    }

    /// What the team has.
    fn publish(&self, files: &[(&str, &[u8], bool)]) {
        let mut index = Index {
            uid: "u".to_owned(),
            ..Index::default()
        };
        for (path, content, retired) in files {
            let version = Version {
                hash: Hash::of(content),
                revision: 1,
            };
            let remote = Remote {
                version,
                size: content.len() as u64,
                retired: *retired,
            };
            index.team.insert((*path).to_owned(), remote);
        }
        let private = self.here(LOCAL_DIR);
        fs::create_dir_all(&private).unwrap();
        index.save(&private.join(INDEX)).unwrap();
    }

    fn team(&self) -> Team {
        Team::known(&self.volume(), &self.project).unwrap()
    }

    fn wish(&self, sources: &[&str]) -> Wish {
        Wish {
            sources: sources.iter().map(|path| self.source(path)).collect(),
            ..Wish::default()
        }
    }

    fn plan(&self, wish: &Wish) -> Result<Plan> {
        plan(&self.volume(), &self.project, wish, &self.team())
    }

    /// The plan, with some answers changed.
    fn decided(&self, sources: &[&str], decide: impl Fn(&mut Choice)) -> Wish {
        let mut wish = self.wish(sources);
        let plan = self.plan(&wish).unwrap();
        wish.mark = Some(plan.mark);
        wish.choices = plan.groups.into_iter().map(|group| group.choice).collect();
        wish.choices.iter_mut().for_each(decide);
        wish
    }

    fn copy(&self, wish: Wish) -> Result<Brought> {
        self.copy_with(wish, |_| {}, Report::default)
    }

    fn copy_with(
        &self,
        wish: Wish,
        progress: impl FnMut(Progress),
        publish: impl FnMut() -> Report,
    ) -> Result<Brought> {
        let publish = RefCell::new(publish);
        let publish = async || Ok(publish.borrow_mut()());
        let (volume, team) = (self.volume(), self.team());
        now(copy(&volume, &self.project, wish, &team, progress, publish))
    }

    fn resume(&self) -> Result<Brought> {
        let publish = async || Ok(Report::default());
        let (volume, team) = (self.volume(), self.team());
        now(resume(&volume, &self.project, &team, |_| {}, publish))
    }

    fn unfinished(&self) -> Option<Unfinished> {
        look(&self.volume(), "Film").unwrap()
    }
}

fn now<T>(future: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = { runtime }.build().unwrap();
    runtime.block_on(future)
}

fn code<T>(result: Result<T>) -> String {
    result.err().expect("an error").code
}

fn reasons(plan: &Plan) -> Vec<(&str, Reason)> {
    let mut found: Vec<_> = plan
        .left_out
        .iter()
        .map(|left| {
            let name = Path::new(&left.path).file_name().unwrap();
            (name.to_str().unwrap(), left.reason)
        })
        .collect();
    found.sort_by_key(|(name, _)| *name);
    found
}

#[test]
fn everything_goes_to_its_place_and_the_sources_are_left_as_they_were() {
    let bench = Bench::new();
    bench.drop("Tournage/J2/CamB/PRIVATE/M4ROOT/CLIP/C0001.MP4", b"one");
    bench.drop("Tournage/J2/CamC/PRIVATE/M4ROOT/CLIP/C0001.MP4", b"two");
    bench.drop("Tournage/Musiques/Été/thème.wav", b"music");
    bench.drop("logo.png", b"logo");
    bench.drop("Tournage/notes.docx", b"notes");
    let wish = bench.wish(&["Tournage", "logo.png"]);

    let plan = bench.plan(&wish).unwrap();
    assert!(!bench.here("").exists(), "a plan writes nothing");
    let kinds: Vec<Kind> = plan.groups.iter().map(|group| group.kind).collect();
    assert_eq!(
        kinds,
        [
            Kind::Card,
            Kind::Card,
            Kind::Sound,
            Kind::Image,
            Kind::Other
        ]
    );
    let folder = |at: usize| plan.groups[at].destination.as_ref().unwrap().folder.clone();
    assert_eq!(folder(0), "Rushes/D02/CamB/Carte01");
    assert_eq!(folder(1), "Rushes/D02/CamC/Carte01");
    assert_eq!(plan.groups[0].name.as_deref(), Some("CamB"));
    assert_eq!(plan.groups[2].folders, ["Audio/Tournage/Musiques/Été"]);
    assert_eq!((plan.files, plan.bytes, plan.needed), (4, 15, 15));
    assert!(plan.fits && plan.left_out.is_empty());

    let mut said = Vec::new();
    let mut published = 0;
    let brought = bench
        .copy_with(
            wish,
            |progress| said.push(progress),
            || {
                published += 1;
                Report::default()
            },
        )
        .unwrap();
    assert!(brought.complete, "{brought:?}");
    assert_eq!((brought.cards.len(), brought.assets.copied), (2, 2));
    assert_eq!(published, 3, "after each card, and at the end");
    assert_eq!(
        bench.all(),
        [
            "Audio/Tournage/Musiques/Été/thème.wav",
            "Graphics/logo.png",
            "Rushes/D02/CamB/Carte01/PRIVATE/M4ROOT/CLIP/C0001.MP4",
            "Rushes/D02/CamC/Carte01/PRIVATE/M4ROOT/CLIP/C0001.MP4",
        ]
    );
    assert_eq!(
        bench.read("Rushes/D02/CamC/Carte01/PRIVATE/M4ROOT/CLIP/C0001.MP4"),
        "two"
    );
    let percents: Vec<u8> = said.iter().map(|progress| progress.percent).collect();
    assert!(percents.is_sorted() && !percents.is_empty(), "{percents:?}");
    assert!(said.iter().all(|progress| progress.total == 4));
    assert_eq!(
        fs::read(bench.source("Tournage/notes.docx")).unwrap(),
        b"notes"
    );
    assert!(bench
        .source("Tournage/J2/CamB/PRIVATE/M4ROOT/CLIP/C0001.MP4")
        .exists());
    assert_eq!(bench.unfinished(), None);
    // The synchronization does not read them again.
    let stamp = Stamp::of(&bench.here("Graphics/logo.png")).unwrap();
    let copied = ingest::copied(&bench.here(""));
    assert_eq!(copied["Graphics/logo.png"], (stamp, Hash::of(b"logo")));
}

#[test]
fn a_numbered_project_gets_its_own_folders() {
    let mut bench = Bench::new();
    bench.project.layout = Layout::Numbered;
    bench.drop("Tournage/J2/CamB/PRIVATE/M4ROOT/CLIP/C0001.MP4", b"one");
    bench.drop("Musiques/theme.wav", b"music");
    bench.drop("ambiance.wav", b"sound");
    bench.drop("logo.png", b"logo");
    let sources = ["Tournage", "Musiques", "ambiance.wav", "logo.png"];
    let plan = bench.plan(&bench.wish(&sources)).unwrap();
    let sounds = |group: &&Shown| group.kind == Kind::Sound;
    // The person sees that a name decided.
    assert!(plan.groups.iter().filter(sounds).any(|group| group.by_name));
    assert!(plan
        .groups
        .iter()
        .all(|group| sounds(&group) || !group.by_name));
    assert!(
        bench
            .copy(bench.decided(&sources, |_| {}))
            .unwrap()
            .complete
    );
    assert_eq!(
        bench.all(),
        [
            "01_RUSHES/D02/CAM_B/CARD_01/PRIVATE/M4ROOT/CLIP/C0001.MP4",
            "02_AUDIO/MUSIC/theme.wav",
            "02_AUDIO/ambiance.wav",
            "03_GRAPHICS/logo.png",
        ]
    );
}

#[test]
fn two_cards_of_one_camera_get_two_numbers() {
    let bench = Bench::new();
    bench.drop("a/CamA 1/DCIM/100/C0001.MP4", b"one");
    bench.drop("a/CamA 2/DCIM/100/C0001.MP4", b"two!");
    let wish = bench.decided(&["a"], |choice| {
        choice.day = 4;
        choice.camera = "A".to_owned();
    });
    let plan = bench.plan(&wish).unwrap();
    let folders = plan
        .groups
        .iter()
        .map(|g| &g.destination.as_ref().unwrap().folder);
    let expected = ["Rushes/D04/CamA/Carte01", "Rushes/D04/CamA/Carte02"];
    assert_eq!(folders.collect::<Vec<_>>(), expected);
    assert!(bench.copy(wish.clone()).unwrap().complete);
    assert_eq!(
        bench.read("Rushes/D04/CamA/Carte01/DCIM/100/C0001.MP4"),
        "one"
    );
    assert_eq!(
        bench.read("Rushes/D04/CamA/Carte02/DCIM/100/C0001.MP4"),
        "two!"
    );

    // Again: nothing new.
    let again = bench.plan(&wish).unwrap();
    assert!(again
        .groups
        .iter()
        .all(|g| g.destination.as_ref().unwrap().again));
    assert_eq!(again.needed, 0);
    assert!(bench.copy(wish).unwrap().complete);
    assert_eq!(bench.all().len(), 2);
}

#[test]
fn only_a_whole_card_may_be_formatted_one_day() {
    let bench = Bench::new();
    bench.drop("card/DCIM/100/C0001.MP4", b"one");
    bench.drop("rushes/C0009.MP4", b"nine");
    let brought = bench.copy(bench.wish(&["card", "rushes"])).unwrap();
    assert!(brought.complete);
    let summaries = now(ingest::check(
        Path::new("nowhere"),
        &bench.volume(),
        "Film",
        ingest::Telling::Nothing,
    ))
    .unwrap();
    let mut loose: Vec<_> = summaries
        .iter()
        .map(|summary| {
            (
                summary.source.file_name().unwrap().to_str().unwrap(),
                summary.loose,
            )
        })
        .collect();
    loose.sort_unstable();
    assert_eq!(loose, [("card", false), ("rushes", true)]);
}

#[test]
fn a_path_is_shown_as_its_system_writes_it() {
    let shown = |path| inside(Path::new("disk"), path).display().to_string();
    let written = |names: &[&str]| names.join(std::path::MAIN_SEPARATOR_STR);
    assert_eq!(
        shown("in/sub/.hidden"),
        written(&["disk", "in", "sub", ".hidden"])
    );
    assert_eq!(shown("in/"), written(&["disk", "in"]));
    assert_eq!(shown(""), "disk");
}

#[test]
fn what_stays_out_is_named_with_its_reason() {
    let bench = Bench::new();
    bench.drop("in/music.wav", b"music");
    bench.drop("in/.DS_Store", b"x");
    bench.drop("in/._music.wav", b"x");
    bench.drop("in/__MACOSX.txt", b"x");
    bench.drop("in/.hidden/a.wav", b"x");
    bench.drop("in/~$notes.docx", b"x");
    let long = vec!["d".repeat(110); 5].join("/");
    bench.drop(&format!("in/{long}/deep.wav"), b"deep");
    fs::create_dir_all(bench.source("in/empty")).unwrap();
    bench.drop("elsewhere/other.wav", b"other");
    let linked = bench.source("in/link.wav");
    let links = banc_platform::fs::symlink(&bench.source("elsewhere/other.wav"), &linked).is_ok();
    let plan = bench.plan(&bench.wish(&["in"])).unwrap();
    let mut expected = vec![
        (".hidden", Reason::Hidden),
        ("deep.wav", Reason::TooLong),
        ("link.wav", Reason::Link),
        ("~$notes.docx", Reason::Hidden),
    ];
    expected.retain(|(_, reason)| links || *reason != Reason::Link);
    assert_eq!(reasons(&plan), expected);
    assert_eq!((plan.left_out_total, plan.files), (expected.len(), 1));
    bench.copy(bench.wish(&["in"])).unwrap();
    assert_eq!(bench.all(), ["Audio/in/music.wav"]);

    if !links {
        return; // Windows makes none here.
    }
    // The link itself, when someone drops it.
    let plan = bench.plan(&bench.wish(&["in/link.wav"])).unwrap();
    assert_eq!(plan.groups[0].names, ["other.wav"]);
}

#[test]
fn what_cannot_be_dropped_says_so() {
    let bench = Bench::new();
    fs::create_dir_all(bench.source("empty/folder")).unwrap();
    bench.write(&bench.here("Audio/a.wav"), b"a");
    assert_eq!(code(bench.plan(&bench.wish(&["empty"]))), "ingest_empty");
    assert_eq!(code(bench.plan(&bench.wish(&[]))), "ingest_empty");
    assert_eq!(code(bench.plan(&bench.wish(&["gone"]))), "ingest_source");
    let relative = Wish {
        sources: vec!["a.wav".into()],
        ..Wish::default()
    };
    assert_eq!(code(bench.plan(&relative)), "bad_request");
    // In the volume, or around it.
    for source in [
        bench.here("Audio/a.wav"),
        bench.here("Audio"),
        bench.dir.path().into(),
    ] {
        let wish = Wish {
            sources: vec![source],
            ..Wish::default()
        };
        let plan = bench.plan(&wish).unwrap();
        assert_eq!(plan.left_out[0].reason, Reason::InBanc);
        assert!(plan.groups.is_empty());
    }
    let unplugged = Bench::new();
    unplugged.drop("a.wav", b"a");
    fs::remove_dir(unplugged.volume()).unwrap();
    let wish = unplugged.wish(&["a.wav"]);
    let team = bench.team();
    let plan = plan(&unplugged.volume(), &unplugged.project, &wish, &team);
    assert_eq!(code(plan), "volume_missing");
}

#[test]
fn a_file_dropped_with_its_folder_counts_once() {
    let bench = Bench::new();
    bench.drop("in/a.wav", b"a");
    bench.drop("in/b.wav", b"b");
    let plan = bench.plan(&bench.wish(&["in/a.wav", "in", "in"])).unwrap();
    assert_eq!((plan.groups.len(), plan.files), (1, 2));
}

#[test]
fn a_file_never_takes_the_place_of_another() {
    let bench = Bench::new();
    bench.drop("a/theme.wav", b"new");
    bench.drop("b/theme.wav", b"ne2");
    bench.drop("c/THEME.wav", b"third");
    bench.write(&bench.here("Audio/theme.wav"), b"old");
    let files = ["a/theme.wav", "b/theme.wav", "c/THEME.wav"];
    let plan = bench.plan(&bench.wish(&files)).unwrap();
    // The same size is only settled by the copy.
    assert_eq!((plan.groups[0].already, plan.groups[0].renamed), (2, 1));
    let brought = bench.copy(bench.wish(&files)).unwrap();
    assert_eq!((brought.assets.copied, brought.renamed_total), (3, 3));
    assert_eq!(bench.read("Audio/theme.wav"), "old");
    assert_eq!(bench.read("Audio/theme 2.wav"), "new");
    assert_eq!(bench.read("Audio/theme 3.wav"), "ne2");
    assert_eq!(bench.read("Audio/THEME 4.wav"), "third");
    // Again: each finds its copy.
    let brought = bench.copy(bench.wish(&files)).unwrap();
    assert_eq!((brought.assets.copied, brought.assets.already), (0, 3));
    assert_eq!(bench.all().len(), 4);
}

#[test]
fn folders_keep_the_spelling_that_the_project_has() {
    let bench = Bench::new();
    // `é` in one letter, then in two as macOS writes it.
    bench.write(&bench.here("Audio/M\u{e9}lodies/a.wav"), b"a");
    bench.drop("me\u{301}lodies/b.wav", b"b");
    bench.copy(bench.wish(&["me\u{301}lodies"])).unwrap();
    assert_eq!(bench.all().len(), 2);
    assert_eq!(bench.read("Audio/M\u{e9}lodies/b.wav"), "b");
}

#[test]
fn a_file_that_only_the_team_has_counts_too() {
    let bench = Bench::new();
    bench.publish(&[
        ("Audio/same.wav", b"same", false),
        ("Audio/other.wav", b"team", false),
        ("Audio/retired.wav", b"gone", true),
    ]);
    bench.drop("same.wav", b"same");
    bench.drop("other.wav", b"mine");
    bench.drop("retired.wav", b"gone");
    let wish = bench.wish(&["same.wav", "other.wav", "retired.wav"]);
    let brought = bench.copy(wish).unwrap();
    assert_eq!((brought.assets.copied, brought.assets.already), (2, 1));
    assert_eq!(bench.all(), ["Audio/other 2.wav", "Audio/retired 2.wav"]);
}

#[test]
fn a_group_goes_where_the_person_says() {
    let bench = Bench::new();
    bench.drop("in/film.mp4", b"film");
    bench.drop("in/a.wav", b"a");
    bench.drop("in/data.xyz", b"data");
    let wish = bench.decided(&["in"], |choice| {
        *choice = match choice.goes {
            Goes::Media => Choice {
                goes: Goes::Rushes,
                day: 5,
                camera: "b".to_owned(),
            },
            Goes::Nowhere => Choice {
                goes: Goes::Media,
                ..choice.clone()
            },
            _ => Choice {
                goes: Goes::Nowhere,
                ..choice.clone()
            },
        }
    });
    let plan = bench.plan(&wish).unwrap();
    assert_eq!((plan.files, plan.needed), (2, 8));
    assert!(bench.copy(wish.clone()).unwrap().complete);
    assert_eq!(
        bench.all(),
        ["Media/in/data.xyz", "Rushes/D05/CamB/Carte01/film.mp4"]
    );

    let mut wrong = wish.clone();
    wrong.choices[0].goes = Goes::Audio;
    assert_eq!(code(bench.plan(&wrong)), "bad_request");
    let mut wrong = wish.clone();
    wrong.choices.pop();
    assert_eq!(code(bench.plan(&wrong)), "drop_changed");
    // A camera that cannot be stops its group only.
    let mut wrong = wish;
    wrong.choices[0].camera = "../x".to_owned();
    let plan = bench.plan(&wrong).unwrap();
    assert_eq!(plan.groups[0].error.as_deref(), Some("ingest_place"));
}

#[test]
fn a_card_that_cannot_be_copied_does_not_stop_the_others() {
    let bench = Bench::new();
    bench.drop("a/DCIM/100/C0001.MP4", b"one");
    bench.drop("a/DCIM/100/c0001.mp4", b"twin");
    bench.drop("b/DCIM/100/C0001.MP4", b"two");
    bench.drop("a.wav", b"a");
    let wish = bench.wish(&["a", "b", "a.wav"]);
    let plan = bench.plan(&wish).unwrap();
    if plan.groups[0].files == 1 {
        return; // This disk does not tell the case apart.
    }
    assert_eq!(plan.groups[0].problems_total, 1);
    assert_eq!(plan.files, 2);
    let brought = bench.copy(wish).unwrap();
    let ended: Vec<Ended> = brought.cards.iter().map(|card| card.ended).collect();
    assert_eq!(ended, [Ended::Refused, Ended::Copied]);
    assert_eq!(brought.assets.copied, 1);
    assert!(brought.complete, "asking again would change nothing");
}

#[test]
fn a_change_since_the_plan_stops_everything() {
    let bench = Bench::new();
    bench.drop("in/a.wav", b"a");
    let wish = bench.decided(&["in"], |_| {});
    bench.drop("in/b.wav", b"b");
    assert_eq!(code(bench.copy(wish)), "drop_changed");
    assert_eq!(bench.all(), Vec::<String>::new());
    assert_eq!(bench.unfinished(), None);
}

#[test]
fn a_cut_copy_goes_on_with_the_same_answers() {
    let bench = Bench::new();
    bench.drop("in/card/DCIM/100/C0001.MP4", b"one");
    bench.drop("in/a.wav", b"a");
    bench.drop("in/b.wav", b"bee");
    let wish = bench.decided(&["in"], |choice| choice.day = 7);
    // Killed while the first sound is copied.
    let cut = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let stop = |progress: Progress| assert!(!progress.path.ends_with("a.wav"), "cut");
        let _ = bench.copy_with(wish.clone(), stop, Report::default);
    }));
    assert!(cut.is_err());
    let work = folder_of_reports(&bench.here("")).join("tmp");
    assert!(work.join("file").exists());
    let unfinished = bench.unfinished().unwrap();
    assert!(!unfinished.running);
    assert_eq!(unfinished.sources, wish.sources);
    assert_eq!(
        bench.read("Rushes/D07/CamA/Carte01/DCIM/100/C0001.MP4"),
        "one"
    );

    let brought = bench.resume().unwrap();
    assert!(brought.complete);
    assert_eq!(brought.cards[0].ended, Ended::Copied);
    assert_eq!(bench.read("Audio/in/b.wav"), "bee");
    assert_eq!(bench.all().len(), 3);
    assert!(!work.exists());
    assert_eq!(bench.unfinished(), None);
    assert_eq!(code(bench.resume()), "drop_nothing");
}

#[test]
fn a_file_that_changes_during_the_copy_is_named_and_the_others_go_on() {
    let bench = Bench::new();
    bench.drop("in/a.wav", b"first");
    bench.drop("in/b.wav", b"second");
    let a = bench.source("in/a.wav");
    let change = |progress: Progress| {
        if progress.path.ends_with("a.wav") {
            fs::write(&a, b"longer than before").unwrap();
        }
    };
    let brought = bench
        .copy_with(bench.wish(&["in"]), change, Report::default)
        .unwrap();
    assert_eq!(brought.assets.failed[0].code, "ingest_source_changed");
    assert_eq!((brought.assets.copied, brought.complete), (1, false));
    assert_eq!(bench.all(), ["Audio/in/b.wav"]);
    // What was agreed was another file.
    assert_eq!(code(bench.resume()), "drop_changed");
    give_up(&bench.volume(), "Film").unwrap();
    assert_eq!(bench.unfinished(), None);
}

#[test]
fn one_copy_at_a_time() {
    let bench = Bench::new();
    bench.drop("a.wav", b"a");
    let reports = folder_of_reports(&bench.here(""));
    fs::create_dir_all(&reports).unwrap();
    let held = lock(&reports).unwrap().unwrap();
    assert_eq!(code(bench.copy(bench.wish(&["a.wav"]))), "ingest_running");
    drop(held);
    assert!(bench.copy(bench.wish(&["a.wav"])).unwrap().complete);
}

#[test]
fn a_name_changed_by_the_publication_is_followed() {
    let bench = Bench::new();
    bench.drop("a.wav", b"mine");
    let (from, to) = (bench.here("Audio/a.wav"), bench.here("Audio/a (Léa).wav"));
    let publish = || {
        fs::rename(&from, &to).unwrap();
        Report {
            conflicts: vec![Conflict {
                path: "Audio/a.wav".to_owned(),
                kept_as: "Audio/a (Léa).wav".to_owned(),
            }],
            ..Report::default()
        }
    };
    bench
        .copy_with(bench.wish(&["a.wav"]), |_| {}, publish)
        .unwrap();
    let copied = ingest::copied(&bench.here(""));
    assert_eq!(copied.keys().collect::<Vec<_>>(), ["Audio/a (Léa).wav"]);
}

#[test]
fn a_failed_publication_is_said_and_the_files_stay() {
    let bench = Bench::new();
    bench.drop("a.wav", b"a");
    let publish = async || Err(ProjectError::new("agent_unreachable", "no agent"));
    let (volume, team, wish) = (bench.volume(), bench.team(), bench.wish(&["a.wav"]));
    let brought = now(copy(&volume, &bench.project, wish, &team, |_| {}, publish)).unwrap();
    assert_eq!(brought.publish_error.as_deref(), Some("agent_unreachable"));
    assert!(brought.complete && bench.here("Audio/a.wav").exists());
}
