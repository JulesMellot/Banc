#![cfg(test)]
//! What every bridge must do, checked on the fake and on the real script.
//!
//! The script runs in a real Python, against the simulated scripting module
//! of `resolve-scripts/simulated`. These tests say nothing about the real
//! Resolve: `banc-session bridge-check` does.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use banc_resolve::bridge::{
    Bridge, BridgeError, ClipIndex, Database, DatabaseKind, Export, Exported, Import, Imported,
    Join, Joining, Leave, Observation, Opening, Order, Renders, Replace, Replacement, Replacing,
    SettingOutcome, Settled, Setup, Sourced, Sources, Swap, Target, TimelineSources, TrackKind,
    Watch, CLIPS_PER_CALL, RENDERS_PER_CALL,
};
use banc_resolve::fake::{
    Bin, FakeBridge, Fault, Item, Job, RenderFault, ReplaceFault, Timeline, World,
};
use banc_resolve::script::{ScriptBridge, Settings};
use banc_resolve::settings::{Key, Setting};
use serde_json::Value;

/// A bridge and the Resolve behind it.
trait Case {
    fn bridge(&mut self) -> &mut dyn Bridge;
    /// The user does something in Resolve.
    fn change(&mut self, change: &dyn Fn(&mut World));
    fn world(&self) -> World;

    fn observe(&mut self, watch: Watch<'_>) -> Observation {
        self.bridge().observe(&watch).unwrap()
    }
}

impl Case for FakeBridge {
    fn bridge(&mut self) -> &mut dyn Bridge {
        self
    }
    fn change(&mut self, change: &dyn Fn(&mut World)) {
        change(&mut self.world);
    }
    fn world(&self) -> World {
        self.world.clone()
    }
}

/// The real script, on a world kept in a file.
struct Simulated {
    bridge: ScriptBridge,
    file: PathBuf,
    dir: tempfile::TempDir,
}

impl Simulated {
    fn new() -> Self {
        Self::with(None, vec![python()], Duration::from_secs(60))
    }

    fn with(fault: Option<&str>, pythons: Vec<PathBuf>, limit: Duration) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("world.json");
        write(&file, &World::default());
        let api = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resolve-scripts/simulated");
        let mut env = vec![
            ("RESOLVE_SCRIPT_API".into(), api.into()),
            ("BANC_SIMULATED_WORLD".into(), file.clone().into()),
        ];
        if let Some(fault) = fault {
            env.push(("BANC_SIMULATED_FAULT".into(), fault.into()));
        }
        let (for_pythons, for_running) = (file.clone(), file.clone());
        let bridge = ScriptBridge::with(Settings {
            pythons: Box::new(move || match read(&for_pythons).fault {
                Some(Fault::PythonMissing) => Vec::new(),
                _ => pythons.clone(),
            }),
            resolve_running: Box::new(move || read(&for_running).fault != Some(Fault::Closed)),
            env,
            lock: dir.path().join("state/bridge.lock"),
            limit,
            open_limit: limit,
        });
        Self { bridge, file, dir }
    }

    /// The changing calls received by the simulated Resolve.
    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join("world.json.calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

impl Case for Simulated {
    fn bridge(&mut self) -> &mut dyn Bridge {
        &mut self.bridge
    }
    fn change(&mut self, change: &dyn Fn(&mut World)) {
        let mut world = read(&self.file);
        change(&mut world);
        write(&self.file, &world);
    }
    fn world(&self) -> World {
        read(&self.file)
    }
}

fn read(file: &Path) -> World {
    serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
}

fn write(file: &Path, world: &World) {
    std::fs::write(file, serde_json::to_vec(world).unwrap()).unwrap();
}

/// The Python of the machine running the tests.
fn python() -> PathBuf {
    static PYTHON: OnceLock<PathBuf> = OnceLock::new();
    PYTHON
        .get_or_init(|| {
            ["python3", "python"]
                .into_iter()
                .find(|name| {
                    Command::new(name)
                        .args(["-c", "import sys; sys.exit(sys.version_info < (3, 7))"])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .is_ok_and(|status| status.success())
                })
                .expect("the tests of the bridge need Python 3.7 or later")
                .into()
        })
        .clone()
}

/// Runs each contract on both bridges.
macro_rules! contract {
    ($($name:ident),+ $(,)?) => {
        mod fake {
            $(#[test] fn $name() { super::$name(&mut super::FakeBridge::default()); })+
        }
        mod script {
            $(#[test] fn $name() { super::$name(&mut super::Simulated::new()); })+
        }
    };
}

// After the macro, which they use.
#[path = "contract/links.rs"]
mod links;
#[path = "contract/media.rs"]
mod media;
#[path = "contract/notes.rs"]
mod notes;
#[path = "contract/renders.rs"]
mod renders;
#[path = "contract/review.rs"]
mod review;
#[path = "contract/rushes.rs"]
mod rushes;

contract!(
    resolve_without_a_project,
    new_clips_once,
    unrecorded_clips_come_back,
    many_clips_in_several_calls,
    another_project_starts_over,
    unusual_names_and_paths,
    items_of_the_current_timeline,
    projects_of_a_local_database_are_withheld,
    the_library_is_selected_when_no_project_is_open,
    an_open_project_is_never_closed_unasked,
    a_library_that_is_not_ours_is_left_alone,
    a_library_that_resolve_does_not_open,
    the_project_resolve_starts_with_counts_as_none,
    a_project_is_created_once,
    a_project_is_known_by_its_identifier,
    a_project_that_cannot_be_opened,
    nothing_is_opened_in_another_library,
    leaving_a_project_takes_an_agreement,
    a_new_project_gets_its_settings_then_its_name,
    a_name_already_taken_is_left_to_its_project,
    a_project_that_holds_something_keeps_its_own_settings,
    an_imported_project_gets_its_name_and_keeps_its_settings,
    a_refused_setting_does_not_stop_the_others,
    a_folder_already_right_is_not_written,
    a_folder_of_another_system_is_kept_on_request,
    a_project_in_use_stops_the_search,
    a_project_is_exported_open_or_closed,
    only_the_right_project_is_exported,
    a_version_comes_back_as_a_new_project,
    nothing_is_imported_over_a_project_or_elsewhere,
    settings_are_for_the_open_project_only,
    the_files_of_a_timeline_and_of_those_inside,
    only_the_timeline_of_the_right_project_is_read,
    a_timeline_that_moves_brings_the_clip_back,
    what_does_not_come_back_is_said,
    a_refused_replacement_changes_nothing,
    a_clip_that_would_lose_something_is_left_alone,
    a_clip_that_is_not_the_expected_one_is_left_alone,
    clips_are_replaced_in_the_right_project_only,
    a_clip_is_replaced_and_every_timeline_stays,
    the_render_queue_is_read,
    a_render_hides_the_library,
    nothing_changes_during_a_render,
    nothing_changes_while_a_dialog_waits,
    an_unknown_render_queue_is_not_an_empty_one,
    a_long_render_queue_stays_cheap,
    errors_are_told_apart,
);

const RUSH: &str = "/Volumes/Banc/Film/Rushes/D01/CamA/A001.mov";

fn with_clips(case: &mut dyn Case) {
    case.change(&|world| {
        let project = world.open_new("p1", "Film");
        project.root.add_clip("c1", "A001.mov", Some(RUSH));
        project.root.bins.push(Bin {
            name: "Musique".to_owned(),
            ..Bin::default()
        });
        project.root.bins[0].add_clip("c2", "theme.wav", Some(r"C:\Users\lea\theme.wav"));
        project.root.bins[0].add_clip("c3", "Montage", None);
    });
}

fn ids(observation: &Observation) -> Vec<&str> {
    let mut ids: Vec<_> = observation.clips.iter().map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    ids
}

fn new_clips(index: &ClipIndex) -> Watch<'_> {
    Watch {
        clips: Some(index),
        ..Watch::default()
    }
}

fn record(index: &mut ClipIndex, observation: &Observation) {
    for clip in &observation.clips {
        index.record(observation.project.as_ref().unwrap(), clip);
    }
}

fn resolve_without_a_project(case: &mut dyn Case) {
    let index = ClipIndex::default();
    let seen = case.observe(Watch {
        clips: Some(&index),
        timeline: true,
        ..Watch::default()
    });
    assert_eq!(seen.resolve.product, "DaVinci Resolve Studio");
    assert_eq!(seen.resolve.version, "21.1.0.14");
    assert_eq!(seen.database, Some(ours()));
    assert_eq!(seen.project, None);
    assert!(!seen.project_withheld);
    assert!(seen.clips.is_empty() && !seen.more_clips);
    assert_eq!(seen.timeline, None);
}

fn new_clips_once(case: &mut dyn Case) {
    with_clips(case);
    // Not asked for: not read.
    let seen = case.observe(Watch::default());
    assert_eq!(seen.project.as_ref().unwrap().id, "p1");
    assert_eq!(seen.project.as_ref().unwrap().name, "Film");
    assert!(seen.clips.is_empty());

    let mut index = ClipIndex::default();
    let seen = case.observe(new_clips(&index));
    assert_eq!(ids(&seen), ["c1", "c2", "c3"]);
    let clip = |id: &str| seen.clips.iter().find(|clip| clip.id == id).unwrap();
    assert_eq!(clip("c1").name, "A001.mov");
    assert_eq!(clip("c1").path.as_deref(), Some(RUSH));
    assert_eq!(clip("c2").path.as_deref(), Some(r"C:\Users\lea\theme.wav"));
    assert_eq!(clip("c3").path, None);

    record(&mut index, &seen);
    assert!(case.observe(new_clips(&index)).clips.is_empty());

    case.change(&|world| world.projects[0].root.bins[0].add_clip("c4", "b.wav", Some("/b.wav")));
    let seen = case.observe(new_clips(&index));
    assert_eq!(ids(&seen), ["c4"]);
    // A clip moved to another bin is the same clip.
    record(&mut index, &seen);
    case.change(&|world| {
        let root = &mut world.projects[0].root;
        let moved = root.clips.remove(0);
        root.bins[0].clips.push(moved);
    });
    assert!(case.observe(new_clips(&index)).clips.is_empty());
}

fn unrecorded_clips_come_back(case: &mut dyn Case) {
    with_clips(case);
    let mut index = ClipIndex::default();
    let seen = case.observe(new_clips(&index));
    let first = seen.clips.iter().find(|clip| clip.id == "c1").unwrap();
    index.record(seen.project.as_ref().unwrap(), first);
    assert_eq!(ids(&case.observe(new_clips(&index))), ["c2", "c3"]);
}

fn many_clips_in_several_calls(case: &mut dyn Case) {
    // More identifiers than a Windows command line can hold.
    let total = CLIPS_PER_CALL * 2 + 1;
    case.change(&|world| {
        let project = world.open_new("p1", "Film");
        for number in 0..total {
            let id = format!("{number:08}-727b-49d4-bb07-dfab5ece8476");
            project.root.add_clip(&id, "a.mov", Some("/a.mov"));
        }
    });
    let mut index = ClipIndex::default();
    for (count, more) in [(CLIPS_PER_CALL, true), (CLIPS_PER_CALL, true), (1, false)] {
        let seen = case.observe(new_clips(&index));
        assert_eq!((seen.clips.len(), seen.more_clips), (count, more));
        record(&mut index, &seen);
    }
}

fn another_project_starts_over(case: &mut dyn Case) {
    with_clips(case);
    let mut index = ClipIndex::default();
    let seen = case.observe(new_clips(&index));
    record(&mut index, &seen);
    // Same name and same clip identifier, as in a copy.
    case.change(&|world| {
        world
            .open_new("p2", "Film")
            .root
            .add_clip("c1", "A001.mov", Some(RUSH));
    });
    let seen = case.observe(new_clips(&index));
    assert_eq!(seen.project.as_ref().unwrap().id, "p2");
    assert_eq!(ids(&seen), ["c1"]);
}

fn unusual_names_and_paths(case: &mut dyn Case) {
    let path = "/Volumes/Banc/Été 🎬/\"prise\" n°1\nbis.mov";
    case.change(&|world| {
        world
            .open_new("p1", "Forêt d’été 🎬")
            .root
            .add_clip("c1", "prise", Some(path));
    });
    let index = ClipIndex::default();
    let seen = case.observe(new_clips(&index));
    assert_eq!(seen.project.unwrap().name, "Forêt d’été 🎬");
    assert_eq!(seen.clips[0].path.as_deref(), Some(path));
}

fn items_of_the_current_timeline(case: &mut dyn Case) {
    let item = |track, track_index, start, clip: Option<&str>| Item {
        track,
        track_index,
        start,
        end: start + 240,
        source_start: Some(12),
        source_end: Some(252),
        clip: clip.map(str::to_owned),
    };
    with_clips(case);
    let watch = Watch {
        timeline: true,
        ..Watch::default()
    };
    assert_eq!(case.observe(watch).timeline, None);

    case.change(&|world| {
        let project = &mut world.projects[0];
        let mut title = item(TrackKind::Video, 2, 86400, None);
        // An older Resolve does not give the source range.
        (title.source_start, title.source_end) = (None, None);
        project.timelines = vec![
            Timeline {
                id: "t1".to_owned(),
                name: "Rushes".to_owned(),
                items: vec![item(TrackKind::Video, 1, 0, Some("c1"))],
            },
            Timeline {
                id: "t2".to_owned(),
                name: "Montage".to_owned(),
                items: vec![
                    item(TrackKind::Audio, 1, 86400, Some("c2")),
                    title,
                    item(TrackKind::Video, 1, 86640, Some("c1")),
                    item(TrackKind::Video, 1, 86400, Some("c3")),
                ],
            },
        ];
        project.current_timeline = Some("t2".to_owned());
    });
    let timeline = case.observe(watch).timeline.unwrap();
    assert_eq!(
        (timeline.id.as_str(), timeline.name.as_str()),
        ("t2", "Montage")
    );
    let found: Vec<_> = timeline
        .items
        .iter()
        .map(|item| {
            (
                item.track,
                item.track_index,
                item.start,
                item.clip.as_deref(),
                item.path.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            // A compound clip: in the Media Pool, without a file.
            (TrackKind::Video, 1, 86400, Some("c3"), None),
            (TrackKind::Video, 1, 86640, Some("c1"), Some(RUSH)),
            (TrackKind::Video, 2, 86400, None, None),
            (
                TrackKind::Audio,
                1,
                86400,
                Some("c2"),
                Some(r"C:\Users\lea\theme.wav")
            ),
        ]
    );
    assert_eq!(timeline.items[1].end, 86880);
    assert_eq!(timeline.items[1].source_start, Some(12));
    assert_eq!(timeline.items[1].source_end, Some(252));
    assert_eq!(timeline.items[2].source_start, None);
}

fn sources(case: &mut dyn Case, project: &str) -> Sourced {
    let wanted = Sources {
        library: ours(),
        project: project.to_owned(),
    };
    case.bridge().sources(&wanted).unwrap()
}

/// A timeline that shows these clips, `None` for a title.
fn showing(id: &str, name: &str, clips: &[Option<&str>]) -> Timeline {
    let items = clips.iter().zip(0..).map(|(clip, at)| Item {
        track: TrackKind::Video,
        track_index: 1,
        start: at * 24,
        end: (at + 1) * 24,
        source_start: None,
        source_end: None,
        clip: clip.map(str::to_owned),
    });
    Timeline {
        id: id.to_owned(),
        name: name.to_owned(),
        items: items.collect(),
    }
}

fn the_files_of_a_timeline_and_of_those_inside(case: &mut dyn Case) {
    const SEQUENCE: &str = "/Volumes/Banc/Film/Rushes/D01/CamB/plan.[0001-0100].dpx";
    const SOUND: &str = "/Volumes/Banc/Film/Rushes/D01/Son/T01.wav";
    with_clips(case);
    assert_eq!(sources(case, "p1"), Sourced::NoTimeline);

    case.change(&|world| {
        let project = &mut world.projects[0];
        let root = &mut project.root;
        root.clips[0].linked_audio = vec![SOUND.to_owned()];
        root.add_clip("c4", "plan", Some(SEQUENCE));
        root.add_clip("c5", "ailleurs.mov", Some("/ailleurs.mov"));
        // The clips of two timelines, and a compound clip.
        for (id, timeline) in [("s1", "t1"), ("s2", "t2")] {
            root.add_clip(id, timeline, None);
            let last = root.clips.last_mut().unwrap();
            last.timeline = Some(timeline.to_owned());
        }
        project.timelines = vec![
            // Used twice, and once more in the timeline inside.
            showing(
                "t1",
                "Film",
                &[Some("c1"), None, Some("c1"), Some("s2"), Some("c3")],
            ),
            showing("t2", "Scène", &[Some("c4"), Some("c1"), None, Some("c3")]),
            showing("t3", "Autre", &[Some("c5")]),
        ];
        project.current_timeline = Some("t1".to_owned());
    });
    let before = case.world();
    let found = sources(case, "p1");
    let wanted = TimelineSources {
        name: "Film".to_owned(),
        paths: [RUSH, SOUND, SEQUENCE].map(str::to_owned).to_vec(),
        generated: 2,
        unopened: vec!["Montage".to_owned()],
    };
    assert_eq!(found, Sourced::Timeline(wanted));
    assert_eq!(case.world(), before);
}

fn only_the_timeline_of_the_right_project_is_read(case: &mut dyn Case) {
    with_clips(case);
    case.change(&|world| {
        let project = &mut world.projects[0];
        project.timelines = vec![showing("t1", "Film", &[Some("c1")])];
        project.current_timeline = Some("t1".to_owned());
    });
    assert!(matches!(sources(case, "p1"), Sourced::Timeline(_)));
    // Same name, another identifier.
    assert_eq!(sources(case, "p2"), Sourced::OtherProject);
    case.change(&|world| world.current_project = None);
    assert_eq!(sources(case, "p1"), Sourced::OtherProject);
    case.change(&|world| {
        world.current_project = Some("p1".to_owned());
        world.database = local();
    });
    assert_eq!(sources(case, "p1"), Sourced::OtherLibrary);
}

/// Two files outside the project and their copies.
struct Media {
    dir: tempfile::TempDir,
}

impl Media {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.wav", "b.wav", "copy-a.wav", "copy-b.wav"] {
            std::fs::write(dir.path().join(name), b"sound").unwrap();
        }
        Self { dir }
    }

    fn path(&self, name: &str) -> String {
        self.dir.path().join(name).to_str().unwrap().to_owned()
    }

    fn swap(&self, id: &str, name: &str) -> Replacement {
        Replacement {
            id: id.to_owned(),
            from: self.path(name),
            to: self.path(&format!("copy-{name}")),
            ..Replacement::default()
        }
    }

    /// Clips `a` and `b`, each in a timeline that is not shown.
    fn edited(&self, case: &mut dyn Case) {
        case.change(&|world| {
            let project = world.open_new("p1", "Film");
            for (id, name) in [("a", "a.wav"), ("b", "b.wav")] {
                let path = self.path(name);
                project.root.add_clip(id, name, Some(&path));
                let timeline = showing(&format!("t-{id}"), id, &[Some(id), None, Some(id)]);
                project.timelines.push(timeline);
            }
            project.root.clips[0].color = Some("Orange".to_owned());
        });
    }
}

fn replace(case: &mut dyn Case, project: &str, clips: &[Replacement]) -> Replacing {
    let order = Replace {
        library: ours(),
        project: project.to_owned(),
        clips: clips.to_vec(),
    };
    case.bridge().replace(&order).unwrap()
}

fn tried(outcomes: &[Swap]) -> Replacing {
    Replacing::Tried {
        outcomes: outcomes.to_vec(),
    }
}

fn path_of(case: &dyn Case, clip: usize) -> String {
    let clip = &case.world().projects[0].root.clips[clip];
    clip.path.clone().unwrap()
}

fn a_timeline_that_moves_brings_the_clip_back(case: &mut dyn Case) {
    let media = Media::new();
    media.edited(case);
    let before = case.world().projects;
    case.change(&|world| world.replace_fault = Some(ReplaceFault::Moves));
    // The second one is not even tried.
    let both = [media.swap("a", "a.wav"), media.swap("b", "b.wav")];
    assert_eq!(replace(case, "p1", &both), tried(&[Swap::Undone]));
    assert_eq!(case.world().projects, before);
}

fn what_does_not_come_back_is_said(case: &mut dyn Case) {
    for fault in [ReplaceFault::MovesForGood, ReplaceFault::LosesColor] {
        let media = Media::new();
        case.change(&|world| *world = World::default());
        media.edited(case);
        case.change(&|world| world.replace_fault = Some(fault));
        let both = [media.swap("a", "a.wav"), media.swap("b", "b.wav")];
        assert_eq!(replace(case, "p1", &both), tried(&[Swap::NotUndone]));
        assert_eq!(path_of(case, 0), media.path("a.wav"));
        assert_eq!(path_of(case, 1), media.path("b.wav"));
    }
}

/// As in a bin that a colleague holds.
fn a_refused_replacement_changes_nothing(case: &mut dyn Case) {
    let media = Media::new();
    media.edited(case);
    let before = case.world().projects;
    case.change(&|world| world.replace_fault = Some(ReplaceFault::Refuses));
    let both = [media.swap("a", "a.wav"), media.swap("b", "b.wav")];
    let refused = tried(&[Swap::Refused, Swap::Refused]);
    assert_eq!(replace(case, "p1", &both), refused);
    assert_eq!(case.world().projects, before);
}

fn a_clip_that_would_lose_something_is_left_alone(case: &mut dyn Case) {
    let media = Media::new();
    media.edited(case);
    case.change(&|world| {
        let clips = &mut world.projects[0].root.clips;
        clips[0].proxy = Some("/p/a.mov".to_owned());
        clips[1].linked_audio = vec!["/s/b.wav".to_owned()];
    });
    let before = case.world();
    let both = [media.swap("a", "a.wav"), media.swap("b", "b.wav")];
    let attached = tried(&[Swap::Attached, Swap::Attached]);
    assert_eq!(replace(case, "p1", &both), attached);
    // Without the original, nothing could bring the clip back.
    case.change(&|world| {
        let clips = &mut world.projects[0].root.clips;
        clips[0].proxy = None;
        clips[1].linked_audio.clear();
    });
    std::fs::remove_file(media.path("a.wav")).unwrap();
    std::fs::remove_file(media.path("copy-b.wav")).unwrap();
    let missing = tried(&[Swap::FileMissing, Swap::FileMissing]);
    assert_eq!(replace(case, "p1", &both), missing);
    assert_eq!(
        case.world().projects[0].timelines,
        before.projects[0].timelines
    );
    assert_eq!(path_of(case, 0), media.path("a.wav"));
}

fn a_clip_that_is_not_the_expected_one_is_left_alone(case: &mut dyn Case) {
    let media = Media::new();
    media.edited(case);
    let before = case.world().projects;
    // Deleted, pointed elsewhere by the person, already on the copy.
    let mut done = media.swap("b", "b.wav");
    std::mem::swap(&mut done.from, &mut done.to);
    let clips = [media.swap("gone", "a.wav"), media.swap("a", "b.wav"), done];
    let expected = tried(&[Swap::Changed, Swap::Changed, Swap::Already]);
    assert_eq!(replace(case, "p1", &clips), expected);
    assert_eq!(case.world().projects, before);
}

fn clips_are_replaced_in_the_right_project_only(case: &mut dyn Case) {
    let media = Media::new();
    media.edited(case);
    let swap = [media.swap("a", "a.wav")];
    // A copy of the project: same name, same clips.
    case.change(&|world| {
        let mut copy = world.projects[0].clone();
        copy.id = "p2".to_owned();
        world.projects.push(copy);
        world.current_project = Some("p2".to_owned());
    });
    let before = case.world().projects;
    assert_eq!(replace(case, "p1", &swap), Replacing::OtherProject);
    case.change(&|world| world.current_project = None);
    assert_eq!(replace(case, "p1", &swap), Replacing::OtherProject);
    for database in [local(), library("autre", Some("127.0.0.2"))] {
        case.change(&|world| {
            world.current_project = Some("p1".to_owned());
            world.database = database.clone();
        });
        assert_eq!(replace(case, "p1", &swap), Replacing::OtherLibrary);
    }
    assert_eq!(case.world().projects, before);
}

fn a_clip_is_replaced_and_every_timeline_stays(case: &mut dyn Case) {
    let media = Media::new();
    media.edited(case);
    let before = case.world().projects;
    let both = [media.swap("a", "a.wav"), media.swap("b", "b.wav")];
    let replaced = tried(&[Swap::Replaced, Swap::Replaced]);
    assert_eq!(replace(case, "p1", &both), replaced);
    assert_eq!(path_of(case, 0), media.path("copy-a.wav"));
    assert_eq!(path_of(case, 1), media.path("copy-b.wav"));
    let after = case.world().projects;
    assert_eq!(after[0].timelines, before[0].timelines);
    assert_eq!(after[0].root.clips[0].color.as_deref(), Some("Orange"));
    let again = tried(&[Swap::Already, Swap::Already]);
    assert_eq!(replace(case, "p1", &both), again);
}

fn projects_of_a_local_database_are_withheld(case: &mut dyn Case) {
    with_clips(case);
    case.change(&|world| {
        let project = &mut world.projects[0];
        project.timelines.push(Timeline {
            id: "t1".to_owned(),
            name: "Montage".to_owned(),
            items: Vec::new(),
        });
        project.current_timeline = Some("t1".to_owned());
    });
    let index = ClipIndex::default();
    let mut watch = Watch {
        counted: None,
        clips: Some(&index),
        timeline: true,
        local_projects: false,
        team_project: None,
        renders: None,
    };
    let local_databases = [
        (DatabaseKind::Disk, None),
        (DatabaseKind::PostgreSql, Some("127.0.0.1")),
        (DatabaseKind::PostgreSql, None),
        (DatabaseKind::Other, Some("192.168.1.10")),
    ];
    for (kind, address) in local_databases {
        let database = Database {
            kind,
            name: "Local Database".to_owned(),
            address: address.map(str::to_owned),
        };
        case.change(&|world| world.database = database.clone());
        let seen = case.observe(watch);
        assert_eq!(seen.database.unwrap(), database);
        assert!(seen.project_withheld, "{database:?}");
        assert_eq!(seen.project, None);
        assert!(seen.clips.is_empty() && !seen.more_clips);
        assert_eq!(seen.timeline, None);
    }

    watch.local_projects = true;
    let seen = case.observe(watch);
    assert!(!seen.project_withheld);
    assert_eq!(seen.project.as_ref().unwrap().name, "Film");
    assert_eq!(seen.clips.len(), 3);
    assert_eq!(seen.timeline.unwrap().name, "Montage");

    // Nothing to withhold.
    watch.local_projects = false;
    case.change(&|world| world.current_project = None);
    assert!(!case.observe(watch).project_withheld);
}

fn library(name: &str, address: Option<&str>) -> Database {
    Database {
        kind: DatabaseKind::PostgreSql,
        name: name.to_owned(),
        address: address.map(str::to_owned),
    }
}

fn ours() -> Database {
    library("banc", Some("127.0.0.2"))
}

fn local() -> Database {
    Database {
        kind: DatabaseKind::Disk,
        name: "Mes projets".to_owned(),
        address: None,
    }
}

/// On a local library, with these others declared.
fn on_local(case: &mut dyn Case, others: &[Database]) {
    case.change(&|world| {
        world.database = local();
        world.other_databases = others.to_vec();
    });
}

fn join(case: &mut dyn Case, how: Join) -> Joining {
    case.bridge().join(&ours(), how).unwrap()
}

fn current(case: &mut dyn Case) -> Database {
    case.observe(Watch::default()).database.unwrap()
}

fn the_library_is_selected_when_no_project_is_open(case: &mut dyn Case) {
    on_local(case, &[library("films", Some("192.168.1.10"))]);
    assert_eq!(join(case, Join::WhenIdle), Joining::NotDeclared);
    assert_eq!(current(case), local());

    // The person declares it.
    case.change(&|world| world.other_databases.push(ours()));
    assert_eq!(join(case, Join::Look), Joining::NotSelected);
    assert_eq!(current(case), local());
    assert_eq!(join(case, Join::WhenIdle), Joining::Joined);
    assert_eq!(current(case), ours());

    // Already there: an open project does not matter.
    case.change(&|world| {
        world.open_new("p1", "Film");
    });
    for how in [Join::Look, Join::WhenIdle, Join::CloseProject] {
        assert_eq!(join(case, how), Joining::Joined);
    }
    assert!(case.observe(Watch::default()).project.is_some());

    // Written with its port.
    on_local(case, &[library("banc", Some("127.0.0.2:5432"))]);
    case.change(&|world| world.current_project = None);
    assert_eq!(join(case, Join::WhenIdle), Joining::Joined);
}

fn an_open_project_is_never_closed_unasked(case: &mut dyn Case) {
    // Whichever library it belongs to.
    for current in [local(), library("films", Some("192.168.1.10"))] {
        with_clips(case);
        case.change(&|world| {
            world.database = current.clone();
            world.other_databases = vec![ours()];
            world.unsaved = false;
        });
        let watch = Watch {
            local_projects: true,
            ..Watch::default()
        };
        let still_open = |case: &mut dyn Case| {
            let seen = case.observe(watch);
            assert_eq!(seen.database.as_ref(), Some(&current));
            assert_eq!(seen.project.unwrap().id, "p1");
        };
        assert_eq!(join(case, Join::WhenIdle), Joining::ProjectOpen);
        still_open(case);

        // The person agreed, but the project would be lost.
        case.change(&|world| world.unsaved = true);
        assert_eq!(join(case, Join::CloseProject), Joining::ProjectNotSaved);
        still_open(case);

        case.change(&|world| world.unsaved = false);
        assert_eq!(join(case, Join::CloseProject), Joining::Joined);
        let seen = case.observe(watch);
        assert_eq!((seen.database, seen.project), (Some(ours()), None));
    }
}

fn a_library_that_is_not_ours_is_left_alone(case: &mut dyn Case) {
    let mut disk = ours();
    disk.kind = DatabaseKind::Disk;
    for other in [
        library("banc", Some("127.0.0.1")),
        library("banc", Some("192.168.1.10")),
        library("Banc", Some("127.0.0.2")),
        disk,
    ] {
        on_local(case, std::slice::from_ref(&other));
        assert_eq!(
            join(case, Join::CloseProject),
            Joining::NotDeclared,
            "{other:?}"
        );
        assert_eq!(current(case), local());
    }
    // Resolve does not say where it is: listed, or in use.
    on_local(case, &[library("banc", None)]);
    assert_eq!(join(case, Join::CloseProject), Joining::Unrecognized);
    assert_eq!(current(case), local());
    case.change(&|world| {
        world.database = library("banc", None);
        world.other_databases = vec![local()];
    });
    assert_eq!(join(case, Join::CloseProject), Joining::Unrecognized);
}

fn a_library_that_resolve_does_not_open(case: &mut dyn Case) {
    on_local(case, &[ours()]);
    case.change(&|world| world.library_unreachable = true);
    assert_eq!(join(case, Join::WhenIdle), Joining::NotSelected);
    assert_eq!(current(case), local());
}

fn the_project_resolve_starts_with_counts_as_none(case: &mut dyn Case) {
    let untitled = |world: &mut World| {
        *world = World::default();
        world.open_new("u1", "Untitled Project").saved = false;
        // Banc would not see that saving fails: Resolve shows a dialog.
        world.unsaved = true;
    };
    case.change(&untitled);
    let opening = open(case, new(), Leave::Never);
    assert!(
        matches!(opening, Opening::Opened { created: true, .. }),
        "{opening:?}"
    );

    case.change(&untitled);
    case.change(&|world| {
        world.database = local();
        world.other_databases = vec![ours()];
    });
    assert_eq!(join(case, Join::WhenIdle), Joining::Joined);

    // Someone started to work in it.
    for with_timeline in [true, false] {
        case.change(&untitled);
        case.change(&|world| {
            let project = &mut world.projects[0];
            if with_timeline {
                project.timelines.push(timeline());
            } else {
                project.root.add_clip("c1", "a.mov", Some(RUSH));
            }
        });
        assert_eq!(open(case, new(), Leave::Never), Opening::ProjectOpen);
        assert_eq!(open(case, new(), Leave::Agreed), Opening::ProjectNotSaved);
        assert_eq!(case.world().current_project.as_deref(), Some("u1"));
    }
}

const PROVISIONAL: &str = "Film (3f2a9c1b)";

fn new() -> Target {
    Target::New {
        name: PROVISIONAL.to_owned(),
    }
}

fn known(id: &str, name: &str) -> Target {
    Target::Known {
        id: id.to_owned(),
        name: name.to_owned(),
    }
}

fn order(target: Target, leave: Leave) -> Order {
    Order {
        library: ours(),
        target,
        leave,
    }
}

fn open(case: &mut dyn Case, target: Target, leave: Leave) -> Opening {
    case.bridge().open(&order(target, leave)).unwrap()
}

/// Identifier and name of the project opened, and whether it is new.
fn opened(case: &mut dyn Case, target: Target, leave: Leave) -> (String, String, bool) {
    match open(case, target, leave) {
        Opening::Opened { project, created } => {
            let seen = case.observe(Watch::default()).project.unwrap();
            assert_eq!(seen, project, "it is the open one");
            (project.id, project.name, created)
        }
        other => panic!("{other:?}"),
    }
}

fn timeline() -> Timeline {
    Timeline {
        id: "t1".to_owned(),
        name: "Montage".to_owned(),
        items: Vec::new(),
    }
}

/// Projects of the library, none open.
fn with_projects(case: &mut dyn Case, projects: &[(&str, &str, &str)]) {
    case.change(&|world| {
        for (id, name, folder) in projects {
            world.open_new(id, name).folder = (*folder).to_owned();
        }
        world.current_project = None;
    });
}

fn a_project_is_created_once(case: &mut dyn Case) {
    // Another project has the name: it is neither opened nor changed.
    with_projects(case, &[("p1", "Film", "")]);
    let (id, name, created) = opened(case, new(), Leave::Never);
    assert_eq!((name.as_str(), created), (PROVISIONAL, true));
    assert_ne!(id, "p1");

    // Again while it is open, then after a restart of Resolve, then from a
    // workstation that would not know of the first one.
    assert_eq!(
        opened(case, new(), Leave::Never),
        (id.clone(), name.clone(), false)
    );
    case.change(&|world| world.current_project = None);
    assert_eq!(opened(case, new(), Leave::Never), (id.clone(), name, false));
    assert_eq!(case.world().projects.len(), 2);

    // Someone put it in a folder.
    case.change(&|world| {
        world.current_project = None;
        world.projects[1].folder = "2026".to_owned();
    });
    assert_eq!(opened(case, new(), Leave::Never).0, id);
}

fn a_project_is_known_by_its_identifier(case: &mut dyn Case) {
    with_projects(
        case,
        &[
            // The name was given to another project.
            ("p1", "Film", ""),
            ("p2", "Pub", ""),
            ("p3", "Film v2", "2026"),
            ("p4", "Film", "Archives"),
        ],
    );
    for (id, name) in [("p1", "Film"), ("p3", "Film v2"), ("p4", "Film")] {
        case.change(&|world| world.current_project = None);
        let found = opened(case, known(id, "Film"), Leave::Never);
        assert_eq!(found, (id.to_owned(), name.to_owned(), false));
    }
    // Already open, opened by hand for instance: nothing to leave.
    let found = opened(case, known("p4", "Another name"), Leave::Never);
    assert_eq!(found.0, "p4");

    // Deleted in Resolve. A project with its name is not taken for it.
    case.change(&|world| world.current_project = None);
    let gone = open(case, known("p9", "Film"), Leave::Never);
    assert_eq!(gone, Opening::NotFound);
    let world = case.world();
    assert_eq!(
        world.current_project, None,
        "the search leaves nothing open"
    );
    assert_eq!(world.projects.len(), 4, "and creates nothing");
}

fn a_project_that_cannot_be_opened(case: &mut dyn Case) {
    with_projects(case, &[("p1", "Film", ""), ("p2", PROVISIONAL, "")]);
    case.change(&|world| {
        world.projects[0].locked = true;
        world.projects[1].locked = true;
    });
    let refused = open(case, known("p1", "Film"), Leave::Never);
    assert_eq!(refused, Opening::NotLoaded);
    assert_eq!(open(case, new(), Leave::Never), Opening::NotLoaded);
    assert_eq!(case.world().projects.len(), 2, "no second one");
}

/// A colleague probably has it open, and works in the others.
fn a_project_in_use_stops_the_search(case: &mut dyn Case) {
    with_projects(
        case,
        &[
            ("p1", "Film", ""),
            ("p2", "Pub", ""),
            ("p3", "Clip", "2026"),
        ],
    );
    case.change(&|world| world.projects[0].locked = true);
    let answer = open(case, known("p1", "Film"), Leave::Never);
    assert_eq!(answer, Opening::NotLoaded);
    assert!(case.world().opened.is_empty(), "no other one is opened");

    // The person agreed to leave theirs, for nothing: it stays open.
    case.change(&|world| world.current_project = Some("p2".to_owned()));
    let answer = open(case, known("p1", "Film"), Leave::Agreed);
    assert_eq!(answer, Opening::NotLoaded);
    let world = case.world();
    assert_eq!(world.current_project.as_deref(), Some("p2"));
    assert!(world.opened.is_empty());

    // Another project has the name too: it is looked at, and nothing else.
    case.change(&|world| {
        world.projects[2].name = "Film".to_owned();
        world.current_project = None;
    });
    let answer = open(case, known("p1", "Film"), Leave::Never);
    assert_eq!(answer, Opening::NotLoaded);
    let world = case.world();
    assert_eq!(world.opened, ["p3"]);
    assert_eq!(world.current_project, None);
    // Unless it is the right one.
    let (id, ..) = opened(case, known("p3", "Film"), Leave::Never);
    assert_eq!(id, "p3");
}

fn nothing_is_opened_in_another_library(case: &mut dyn Case) {
    with_projects(case, &[("p1", "Film", "")]);
    for other in [
        local(),
        library("films", Some("127.0.0.2")),
        library("banc", None),
    ] {
        case.change(&|world| {
            world.database = other.clone();
            world.other_databases = vec![ours()];
        });
        let before = case.world();
        for target in [known("p1", "Film"), new()] {
            assert_eq!(open(case, target, Leave::Agreed), Opening::OtherLibrary);
        }
        case.change(&|world| world.current_project = Some("p1".to_owned()));
        let settled = case.bridge().set_up(&setup("p1")).unwrap();
        assert_eq!(settled, Settled::OtherProject);
        case.change(&|world| world.current_project = None);
        assert_eq!(case.world(), before);
    }
}

fn leaving_a_project_takes_an_agreement(case: &mut dyn Case) {
    with_projects(case, &[("p1", "Film", ""), ("p2", "Pub", "")]);
    let current = Some("p2".to_owned());
    case.change(&|world| world.current_project = Some("p2".to_owned()));
    let only = |id: &str| Leave::Only { id: id.to_owned() };
    for target in [known("p1", "Film"), new()] {
        for leave in [Leave::Never, only("p1")] {
            assert_eq!(open(case, target.clone(), leave), Opening::ProjectOpen);
        }
        case.change(&|world| world.unsaved = true);
        for leave in [Leave::Agreed, only("p2")] {
            let opening = open(case, target.clone(), leave);
            assert_eq!(opening, Opening::ProjectNotSaved);
        }
        case.change(&|world| world.unsaved = false);
        assert_eq!(case.world().current_project, current);
    }
    assert_eq!(opened(case, known("p1", "Film"), only("p2")).0, "p1");
    assert_eq!(opened(case, known("p2", "Pub"), Leave::Agreed).0, "p2");
}

fn export(case: &mut dyn Case, id: &str, name: &str, file: &Path) -> Exported {
    let order = Export {
        library: ours(),
        project: id.to_owned(),
        name: name.to_owned(),
        save: true,
        file: file.to_owned(),
    };
    case.bridge().export(&order).unwrap()
}

fn import(case: &mut dyn Case, file: &Path, names: &[&str]) -> Imported {
    let order = Import {
        library: ours(),
        file: file.to_owned(),
        names: names.iter().map(|&name| name.to_owned()).collect(),
    };
    case.bridge().import(&order).unwrap()
}

fn is_exported(name: &str) -> Exported {
    Exported::Exported {
        name: name.to_owned(),
    }
}

fn a_project_is_exported_open_or_closed(case: &mut dyn Case) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("film.drp");
    // The second one is in a folder of the project manager.
    with_projects(case, &[("p1", "Film", ""), ("p2", "Pub", "Clients")]);
    for open in [Some("p1"), Some("p2"), None] {
        case.change(&|world| world.current_project = open.map(str::to_owned));
        for (id, name) in [("p1", "Film"), ("p2", "Pub")] {
            let _ = std::fs::remove_file(&file);
            assert_eq!(export(case, id, name, &file), is_exported(name));
            assert!(file.metadata().unwrap().len() > 0);
        }
        assert_eq!(case.world().current_project.as_deref(), open);
    }
    // Renamed while open: the identifier is enough.
    case.change(&|world| world.current_project = Some("p1".to_owned()));
    assert_eq!(export(case, "p1", "Old name", &file), is_exported("Film"));
    assert!(case.world().opened.is_empty(), "nothing was opened");
}

fn only_the_right_project_is_exported(case: &mut dyn Case) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("film.drp");
    with_projects(case, &[("p1", "Film", ""), ("p2", "Pub", "")]);
    assert_eq!(export(case, "p3", "Gone", &file), Exported::NotFound);
    // The open project has the name, not the identifier.
    case.change(&|world| world.current_project = Some("p2".to_owned()));
    assert_eq!(export(case, "p1", "Pub", &file), Exported::NotFound);
    case.change(&|world| world.unsaved = true);
    assert_eq!(export(case, "p2", "Pub", &file), Exported::NotSaved);
    case.change(&|world| world.no_export = true);
    assert_eq!(export(case, "p1", "Film", &file), Exported::NotExported);
    case.change(&|world| {
        world.no_export = false;
        world.projects[1].name = "Film".to_owned();
        world.projects[1].folder = "Clients".to_owned();
        world.current_project = None;
    });
    assert_eq!(export(case, "p1", "Film", &file), Exported::NotFound);
    on_local(case, &[ours()]);
    assert_eq!(export(case, "p1", "Film", &file), Exported::OtherLibrary);
    assert!(!file.exists());
}

fn a_version_comes_back_as_a_new_project(case: &mut dyn Case) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("film.drp");
    with_projects(case, &[("p1", "Film", "")]);
    case.change(&|world| {
        let film = &mut world.projects[0];
        film.timelines.push(timeline());
        let path = Some("/Volumes/Banc/Film/Rushes/A001.mov");
        film.root.add_clip("c1", "A001.mov", path);
        world.current_project = Some("p1".to_owned());
    });
    export(case, "p1", "Film", &file);
    let before = case.world();
    let restored = Imported::Imported {
        name: "Film (version 1)".to_owned(),
    };
    assert_eq!(import(case, &file, &["Film (version 1)"]), restored);
    let after = case.world();
    assert_eq!(after.projects[0], before.projects[0], "left as it was");
    assert_eq!(after.current_project, before.current_project);
    assert_ne!(after.projects[1].id, "p1");
    assert_eq!(after.projects[1].timelines, before.projects[0].timelines);
    assert_eq!(after.projects[1].root, before.projects[0].root);
}

fn nothing_is_imported_over_a_project_or_elsewhere(case: &mut dyn Case) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("film.drp");
    with_projects(case, &[("p1", "Film", ""), ("p2", "Old", "Clients")]);
    export(case, "p1", "Film", &file);
    // A name taken in another folder counts too.
    assert_eq!(import(case, &file, &["Film", "Old"]), Imported::NoName);
    case.change(&|world| world.no_import = true);
    assert_eq!(import(case, &file, &["New"]), Imported::NotImported);
    case.change(&|world| world.no_import = false);
    on_local(case, &[ours()]);
    assert_eq!(import(case, &file, &["New"]), Imported::OtherLibrary);
    assert_eq!(case.world().projects.len(), 2);
}

fn setting(key: Key, value: &str) -> Setting {
    Setting {
        key,
        value: value.to_owned(),
    }
}

fn setup(project: &str) -> Setup {
    Setup {
        library: ours(),
        project: project.to_owned(),
        provisional: PROVISIONAL.to_owned(),
        name: "Film".to_owned(),
        imported: false,
        first: vec![setting(Key::FrameRate, "25"), setting(Key::Width, "3840")],
        always: vec![
            setting(Key::CacheFolder, "/Users/léa/Cache"),
            setting(Key::RenderFolder, r"B:\Film\Exports"),
        ],
        keep: Vec::new(),
    }
}

/// The name, and each setting with what became of it.
fn settle(case: &mut dyn Case, setup: &Setup) -> (String, Vec<(Key, SettingOutcome)>) {
    match case.bridge().set_up(setup).unwrap() {
        Settled::Done { name, settings } => {
            let settings = settings.into_iter().map(|one| (one.key, one.outcome));
            (name, settings.collect())
        }
        Settled::OtherProject => panic!("another project"),
    }
}

fn a_new_project_gets_its_settings_then_its_name(case: &mut dyn Case) {
    let (id, ..) = opened(case, new(), Leave::Never);
    let expected = vec![
        (Key::FrameRate, SettingOutcome::Applied),
        (Key::Width, SettingOutcome::Applied),
        (Key::CacheFolder, SettingOutcome::Applied),
        (Key::RenderFolder, SettingOutcome::Accepted),
    ];
    let done = settle(case, &setup(&id));
    assert_eq!(done, ("Film".to_owned(), expected));
    let project = case.world().projects.remove(0);
    assert_eq!((project.id, project.name), (id.clone(), "Film".to_owned()));
    assert_eq!(project.settings["timelineFrameRate"], "25");
    assert_eq!(
        project.settings["perfCacheClipsLocation"],
        "/Users/léa/Cache"
    );
    assert_eq!(project.settings["TargetDir"], r"B:\Film\Exports");

    // From then on, the person's own choices stay, and so does a new name.
    case.change(&|world| {
        let project = &mut world.projects[0];
        project.name = "Film v2".to_owned();
        let settings = &mut project.settings;
        settings.insert("timelineFrameRate".to_owned(), "24".to_owned());
        settings.insert("perfCacheClipsLocation".to_owned(), "/other".to_owned());
    });
    let (name, settings) = settle(case, &setup(&id));
    assert_eq!((name.as_str(), settings.len()), ("Film v2", 2));
    let project = case.world().projects.remove(0);
    assert_eq!(project.settings["timelineFrameRate"], "24");
    assert_eq!(
        project.settings["perfCacheClipsLocation"],
        "/Users/léa/Cache"
    );
}

fn a_name_already_taken_is_left_to_its_project(case: &mut dyn Case) {
    for folder in ["", "2026"] {
        case.change(&|world| *world = World::default());
        with_projects(case, &[("p1", "Film", folder)]);
        let before = case.world().projects.remove(0);
        let (id, ..) = opened(case, new(), Leave::Never);
        assert_eq!(settle(case, &setup(&id)).0, PROVISIONAL);
        let world = case.world();
        assert_eq!(world.projects[0], before);
        assert_eq!(world.projects[1].name, PROVISIONAL);
    }
}

fn a_project_that_holds_something_keeps_its_own_settings(case: &mut dyn Case) {
    for with_timeline in [true, false] {
        case.change(&|world| {
            *world = World::default();
            let project = world.open_new("p1", PROVISIONAL);
            let rate = ("timelineFrameRate".to_owned(), "24".to_owned());
            project.settings.extend([rate]);
            if with_timeline {
                project.timelines.push(timeline());
            } else {
                project.root.add_clip("c1", "a.mov", Some(RUSH));
            }
        });
        let (name, settings) = settle(case, &setup("p1"));
        assert_eq!(name, PROVISIONAL);
        let keys: Vec<_> = settings.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, [Key::CacheFolder, Key::RenderFolder]);
        let project = case.world().projects.remove(0);
        assert_eq!(project.settings["timelineFrameRate"], "24");
        assert!(!project.settings.contains_key("timelineResolutionWidth"));
    }
}

fn an_imported_project_gets_its_name_and_keeps_its_settings(case: &mut dyn Case) {
    let import = |case: &mut dyn Case| {
        let project = world_with(case);
        settle(
            case,
            &Setup {
                imported: true,
                ..setup(&project)
            },
        )
    };
    let (name, settings) = import(case);
    assert_eq!(name, "Film");
    let keys: Vec<_> = settings.iter().map(|(key, _)| *key).collect();
    assert_eq!(keys, [Key::CacheFolder, Key::RenderFolder]);

    // The name is another project's.
    case.change(&|world| *world = World::default());
    with_projects(case, &[("p2", "Film", "")]);
    assert_eq!(import(case).0, PROVISIONAL);
}

/// An open project with its provisional name and a clip.
fn world_with(case: &mut dyn Case) -> String {
    case.change(&|world| {
        let project = world.open_new("p1", PROVISIONAL);
        project.root.add_clip("c1", "a.mov", Some(RUSH));
    });
    "p1".to_owned()
}

fn a_refused_setting_does_not_stop_the_others(case: &mut dyn Case) {
    let (id, ..) = opened(case, new(), Leave::Never);
    case.change(&|world| {
        world.fixed_settings = ["timelineFrameRate", "timelineResolutionWidth", "TargetDir"]
            .map(str::to_owned)
            .to_vec();
        // It cannot change, and has the right value, written otherwise.
        let settings = &mut world.projects[0].settings;
        settings.insert("timelineResolutionWidth".to_owned(), "3840.0".to_owned());
    });
    let (name, settings) = settle(case, &setup(&id));
    assert_eq!(name, "Film");
    assert_eq!(
        settings,
        [
            (Key::FrameRate, SettingOutcome::Refused),
            (Key::Width, SettingOutcome::Applied),
            (Key::CacheFolder, SettingOutcome::Applied),
            (Key::RenderFolder, SettingOutcome::Refused),
        ]
    );
}

/// Writing it again could empty the gallery, or disturb a colleague.
fn a_folder_already_right_is_not_written(case: &mut dyn Case) {
    let folders = [
        (Key::StillsFolder, "/Users/Shared/Banc/stills"),
        (Key::CacheFolder, r"C:\Users\Public\Banc\cache"),
    ];
    // As Resolve may write them back.
    let kept = ["/Users/Shared/Banc/stills/", "C:/Users/Public/Banc/cache"];
    case.change(&|world| {
        let project = world.open_new("p1", "Film");
        for ((key, _), value) in folders.iter().zip(kept) {
            let name = key.name().to_owned();
            project.settings.insert(name, value.to_owned());
        }
    });
    let before = case.world().projects;
    let always = folders.map(|(key, value)| setting(key, value)).to_vec();
    let setup = Setup {
        always,
        ..setup("p1")
    };
    let (_, settings) = settle(case, &setup);
    let applied = folders.map(|(key, _)| (key, SettingOutcome::Applied));
    assert_eq!(settings, applied);
    assert_eq!(case.world().projects, before);
}

/// A Mac opens a project where a PC put its folders.
fn a_folder_of_another_system_is_kept_on_request(case: &mut dyn Case) {
    let (cache, stills) = (Key::CacheFolder, Key::StillsFolder);
    let theirs = r"C:\Users\Public\Banc\";
    let ours = "/Users/Shared/Banc/";
    case.change(&|world| {
        let project = world.open_new("p1", "Film");
        for key in [cache, stills] {
            let name = key.name().to_owned();
            project
                .settings
                .insert(name, format!("{theirs}{}", key.code()));
        }
    });
    let mut setup = Setup {
        always: [cache, stills]
            .map(|key| setting(key, &format!("{ours}{}", key.code())))
            .to_vec(),
        keep: vec![cache, stills],
        ..setup("p1")
    };
    let before = case.world().projects;
    let (_, settings) = settle(case, &setup);
    let kept = SettingOutcome::Kept;
    assert_eq!(settings, [(cache, kept), (stills, kept)]);
    assert_eq!(case.world().projects, before);

    setup.keep = vec![stills];
    let (_, settings) = settle(case, &setup);
    assert_eq!(settings, [(cache, SettingOutcome::Applied), (stills, kept)]);
    let project = case.world().projects.remove(0);
    assert_eq!(project.settings[cache.name()], format!("{ours}cache"));
    assert_eq!(project.settings[stills.name()], format!("{theirs}stills"));

    // Another folder of this system is not protected.
    case.change(&|world| {
        let settings = &mut world.projects[0].settings;
        settings.insert(stills.name().to_owned(), "/Users/lea/Stills".to_owned());
    });
    let (_, settings) = settle(case, &setup);
    assert_eq!(settings[1], (stills, SettingOutcome::Applied));
}

fn settings_are_for_the_open_project_only(case: &mut dyn Case) {
    with_projects(case, &[("p1", PROVISIONAL, ""), ("p2", "Pub", "")]);
    let settled = case.bridge().set_up(&setup("p1")).unwrap();
    assert_eq!(settled, Settled::OtherProject, "none open");
    case.change(&|world| world.current_project = Some("p2".to_owned()));
    let before = case.world();
    let settled = case.bridge().set_up(&setup("p1")).unwrap();
    assert_eq!(settled, Settled::OtherProject);
    assert_eq!(case.world(), before);
}

fn renders<'a>(finished: &'a BTreeSet<String>) -> Watch<'a> {
    Watch {
        renders: Some(finished),
        team_project: Some("p1"),
        ..Watch::default()
    }
}

fn job(id: &str, percent: u8) -> Job {
    let settings = [
        ("TargetDir", "/Users/lea/Movies".to_owned()),
        ("OutputFilename", format!("{id}.mov")),
    ];
    Job {
        id: id.to_owned(),
        timeline: "Montage été".to_owned(),
        settings: settings
            .map(|(name, value)| (name.to_owned(), value.into()))
            .into(),
        percent,
        ..Job::default()
    }
}

fn the_render_queue_is_read(case: &mut dyn Case) {
    case.change(&|world| {
        world.rendering = Some("another".to_owned());
        world.open_new("p1", "Film").render.jobs = vec![
            Job {
                took_ms: Some(2204),
                ..job("done", 100)
            },
            job("cancelled", 40),
            Job {
                failed: true,
                ..job("failed", 100)
            },
            Job {
                silent: true,
                ..job("silent", 0)
            },
            Job {
                settings: BTreeMap::new(),
                ..job("nowhere", 0)
            },
        ];
    });
    let none = BTreeSet::new();
    assert_eq!(case.observe(Watch::default()).renders, None, "not asked");
    let seen = case.observe(renders(&none)).renders.unwrap();
    assert!(seen.rendering);
    let all = ["done", "cancelled", "failed", "silent", "nowhere"];
    assert_eq!(seen.queue, all);
    assert_eq!(seen.jobs.iter().map(|j| &*j.id).collect::<Vec<_>>(), all);
    let states: Vec<_> = seen.jobs.iter().map(|j| (j.percent, j.failed)).collect();
    let expected = [
        (Some(100), false),
        (Some(40), false),
        (Some(100), true),
        (None, false),
        (Some(0), false),
    ];
    assert_eq!(states, expected);
    let finished: Vec<_> = seen.jobs.iter().map(|j| j.is_finished()).collect();
    assert_eq!(finished, [true, false, false, false, false]);
    let path = Path::new("/Users/lea/Movies").join("done.mov");
    assert_eq!(seen.jobs[0].path.as_deref(), path.to_str());
    assert_eq!(seen.jobs[0].timeline, "Montage été");
    assert_eq!(seen.jobs[0].took_ms, Some(2204));
    assert_eq!(seen.jobs[4].path, None);

    // Known to be finished: still in the queue, not described again.
    let finished = BTreeSet::from(["done".to_owned()]);
    let seen = case.observe(renders(&finished)).renders.unwrap();
    assert_eq!(seen.queue, all);
    assert_eq!(seen.jobs[0].id, "cancelled");
}

/// What a real Resolve does (docs/resolve-behavior.md).
fn a_render_hides_the_library(case: &mut dyn Case) {
    with_clips(case);
    let before = case.observe(Watch::default());
    assert!(before.is_on(&ours()) && !before.is_rendering());
    let project = before.project.unwrap();
    let none = BTreeSet::new();
    let index = ClipIndex::default();
    let watch = Watch {
        clips: Some(&index),
        timeline: true,
        ..renders(&none)
    };
    let full = case.observe(watch);
    assert_eq!(full.project.as_ref(), Some(&project));

    for library in [ours(), local()] {
        case.change(&|world| {
            world.rendering = Some("theirs".to_owned());
            world.database = library.clone();
        });
        // Nobody can place this project: it may be one of the person's own.
        for known in [None, Some("another")] {
            let watch = Watch {
                team_project: known,
                ..watch
            };
            let seen = case.observe(watch);
            assert!(seen.is_rendering() && !seen.is_on(&ours()));
            assert_eq!((&seen.database, &seen.project), (&None, &None));
            assert!(seen.project_withheld);
            assert!(seen.clips.is_empty() && seen.timeline.is_none() && seen.renders.is_none());
        }
        // This one was seen in the team's library before the render.
        let seen = case.observe(watch);
        assert_eq!(seen.database, None);
        assert_eq!(seen.project.as_ref(), Some(&project));
        assert!(!seen.project_withheld);
        assert!(seen.renders.unwrap().rendering);
        assert_eq!((&seen.clips, &seen.timeline), (&full.clips, &full.timeline));
    }
    // The end tells the library again: it was another one all along.
    case.change(&|world| world.rendering = None);
    let seen = case.observe(watch);
    assert_eq!((seen.database, seen.project), (Some(local()), None));
}

fn nothing_changes_during_a_render(case: &mut dyn Case) {
    let rendering = |world: &mut World| world.rendering = Some("theirs".to_owned());
    nothing_changes(case, &rendering, &BridgeError::Rendering);
}

fn nothing_changes_while_a_dialog_waits(case: &mut dyn Case) {
    let dialog = |world: &mut World| world.dialog = true;
    nothing_changes(case, &dialog, &BridgeError::DialogOpen);
    assert_eq!(BridgeError::DialogOpen.code(), "dialog_open");
    let none = BTreeSet::new();
    let bridge = case.bridge();
    // Unlike a render, it hides why.
    let seen = bridge.observe(&renders(&none)).map(drop);
    assert_eq!(seen, Err(BridgeError::DialogOpen));
    assert_eq!(bridge.quit().map(drop), Err(BridgeError::DialogOpen));
}

fn nothing_changes(case: &mut dyn Case, hide: &dyn Fn(&mut World), expected: &BridgeError) {
    with_projects(case, &[("p1", "Film", ""), ("p2", "Pub", "")]);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Film.drp");
    case.change(&|world| {
        world.current_project = Some("p1".to_owned());
        hide(world);
    });
    let before = case.world();
    let bridge = case.bridge();
    let place = banc_resolve::rushes::Place {
        library: ours(),
        project: "p1".to_owned(),
    };
    let answers = [
        bridge.join(&ours(), Join::CloseProject).map(drop),
        bridge
            .open(&order(known("p1", "Film"), Leave::Agreed))
            .map(drop),
        bridge
            .open(&order(known("p2", "Pub"), Leave::Agreed))
            .map(drop),
        bridge.set_up(&setup("p1")).map(drop),
        bridge
            .export(&Export {
                library: ours(),
                project: "p1".to_owned(),
                name: "Film".to_owned(),
                save: true,
                file: file.clone(),
            })
            .map(drop),
        bridge
            .import(&Import {
                library: ours(),
                file: file.clone(),
                names: vec!["Film 2".to_owned()],
            })
            .map(drop),
        bridge
            .sources(&Sources {
                library: ours(),
                project: "p1".to_owned(),
            })
            .map(drop),
        bridge
            .replace(&Replace {
                library: ours(),
                project: "p1".to_owned(),
                clips: Vec::new(),
            })
            .map(drop),
        bridge.rushes(&place).map(drop),
        bridge.media(&place).map(drop),
    ];
    for (index, answer) in answers.into_iter().enumerate() {
        assert_eq!(answer, Err(expected.clone()), "{index}");
    }
    assert_eq!(BridgeError::Rendering.code(), "rendering");
    assert!(!file.exists());
    assert_eq!(case.world(), before);
}

/// Resolve says nothing, and does not render: that is no render.
#[test]
fn a_silent_library_is_an_error() {
    let error = fails_with("silent_library");
    assert_eq!(error, BridgeError::DialogOpen);
}

/// Open on another workstation: the dialog that Resolve shows is not
/// answered, and the next calls say that it waits.
fn a_project_in_use_opens_a_dialog(case: &mut dyn Case) {
    with_projects(case, &[("p1", "Film", "")]);
    case.change(&|world| {
        world.current_project = None;
        world.projects[0].in_use = true;
    });
    let opened = order(known("p1", "Film"), Leave::Never);
    let error = case.bridge().open(&opened).unwrap_err();
    assert!(matches!(error, BridgeError::TimedOut(_)), "{error}");
    assert_eq!(case.world().current_project, None);
    let again = case.bridge().open(&opened).map(drop);
    assert_eq!(again, Err(BridgeError::DialogOpen));
}

#[test]
fn a_project_in_use_opens_a_dialog_of_the_fake() {
    a_project_in_use_opens_a_dialog(&mut FakeBridge::default());
}

#[test]
fn a_project_in_use_opens_a_dialog_of_the_script() {
    let limit = Duration::from_secs(3);
    a_project_in_use_opens_a_dialog(&mut Simulated::with(None, vec![python()], limit));
}

#[test]
fn a_render_that_starts_or_ends_during_the_reading() {
    let none = BTreeSet::new();
    let mut case = simulated("render_starts");
    with_clips(&mut case);
    let seen = case.observe(renders(&none));
    assert_eq!(seen.database, Some(ours()), "asked before the start");
    assert!(seen.project.is_some());

    // The library is asked again, since it can be told now.
    let mut case = simulated("render_ends");
    with_clips(&mut case);
    case.change(&|world| world.rendering = Some("theirs".to_owned()));
    let seen = case.observe(renders(&none));
    assert_eq!(seen.database, Some(ours()));
    assert!(!seen.is_rendering() && seen.project.is_some());
}

fn an_unknown_render_queue_is_not_an_empty_one(case: &mut dyn Case) {
    let none = BTreeSet::new();
    assert_eq!(case.observe(renders(&none)).renders, None, "no project");
    case.change(&|world| {
        world.open_new("p1", "Film");
    });
    let empty = Renders::default();
    assert_eq!(case.observe(renders(&none)).renders, Some(empty));
    case.change(&|world| world.no_render_list = true);
    assert_eq!(case.observe(renders(&none)).renders, None);
    case.change(&|world| {
        world.no_render_list = false;
        world.database.address = None;
    });
    let seen = case.observe(renders(&none));
    assert!(seen.project_withheld);
    assert_eq!(seen.renders, None, "of a local database");
}

fn a_long_render_queue_stays_cheap(case: &mut dyn Case) {
    case.change(&|world| {
        let jobs = (0..RENDERS_PER_CALL + 5).map(|n| job(&format!("{n:04}"), 0));
        world.open_new("p1", "Film").render.jobs = jobs.collect();
    });
    let none = BTreeSet::new();
    let seen = case.observe(renders(&none)).renders.unwrap();
    assert_eq!(seen.queue.len(), RENDERS_PER_CALL + 5);
    assert_eq!(seen.jobs.len(), RENDERS_PER_CALL);
    assert_eq!(seen.jobs[0].id, "0005", "the last ones");
}

#[test]
fn reading_the_render_queue_changes_nothing() {
    let mut case = Simulated::new();
    the_render_queue_is_read(&mut case);
    assert!(case.calls().is_empty(), "{:?}", case.calls());
}

fn errors_are_told_apart(case: &mut dyn Case) {
    with_clips(case);
    for (fault, code) in [
        (Fault::Closed, "resolve_closed"),
        (Fault::ScriptingDisabled, "scripting_disabled"),
        (Fault::Refuses, "refused"),
    ] {
        case.change(&|world| world.fault = Some(fault));
        let error = case.bridge().observe(&Watch::default()).unwrap_err();
        assert_eq!(error.code(), code, "{error}");
        let error = case.bridge().join(&ours(), Join::WhenIdle).unwrap_err();
        assert_eq!(error.code(), code, "{error}");
        let error = case.bridge().open(&order(new(), Leave::Never)).unwrap_err();
        assert_eq!(error.code(), code, "{error}");
        let error = case.bridge().set_up(&setup("p1")).unwrap_err();
        assert_eq!(error.code(), code, "{error}");
    }
    // It works again as soon as the cause is gone.
    case.change(&|world| world.fault = None);
    assert!(case.observe(Watch::default()).project.is_some());
}

// Errors that depend on how each bridge was made.

fn python_missing(case: &mut dyn Case) {
    case.change(&|world| world.fault = Some(Fault::PythonMissing));
    let error = case.bridge().observe(&Watch::default()).unwrap_err();
    assert_eq!(error.code(), "python_missing", "{error}");
    // Found as soon as it is installed.
    case.change(&|world| world.fault = None);
    case.observe(Watch::default());
}

fn timed_out(case: &mut dyn Case) {
    case.change(&|world| world.fault = Some(Fault::Hangs));
    let start = Instant::now();
    let error = case.bridge().observe(&Watch::default()).unwrap_err();
    assert!(matches!(error, BridgeError::TimedOut(_)), "{error}");
    assert!(start.elapsed() < Duration::from_secs(30));
}

#[test]
fn python_missing_on_both() {
    python_missing(&mut FakeBridge::default());
    python_missing(&mut Simulated::new());
}

#[test]
fn timed_out_on_both() {
    timed_out(&mut FakeBridge::default());
    let limit = Duration::from_secs(3);
    timed_out(&mut Simulated::with(None, vec![python()], limit));
}

// What only the script can meet.

fn fails_with(fault: &str) -> BridgeError {
    let mut case = Simulated::with(Some(fault), vec![python()], Duration::from_secs(60));
    with_clips(&mut case);
    case.bridge.observe(&Watch::default()).unwrap_err()
}

#[test]
fn a_python_that_does_not_work_is_passed_over() {
    let missing = PathBuf::from("/nowhere/python3");
    let mut case = Simulated::with(None, vec![missing, python()], Duration::from_secs(60));
    with_clips(&mut case);
    assert!(case.observe(Watch::default()).project.is_some());
}

#[test]
fn no_python_loads_the_module() {
    let error = fails_with("not_loadable");
    assert!(matches!(&error, BridgeError::PythonMissing(_)), "{error}");
    assert!(error.to_string().contains("module dependencies"), "{error}");
}

#[test]
fn a_library_that_prints_does_not_spoil_the_answer() {
    let mut case = Simulated::with(Some("noise"), vec![python()], Duration::from_secs(60));
    with_clips(&mut case);
    assert!(case.observe(Watch::default()).project.is_some());
}

#[test]
fn a_crash_gives_its_last_words() {
    let error = fails_with("crash");
    assert_eq!(
        error,
        BridgeError::Failed("a native library crashed".to_owned())
    );
}

#[test]
fn a_change_during_the_call_gives_nothing() {
    for fault in ["project_switched", "database_switched"] {
        let error = fails_with(fault);
        assert!(matches!(&error, BridgeError::Refused(_)), "{error}");
        assert!(error.to_string().contains("during the call"), "{error}");
    }
}

#[test]
fn one_call_at_a_time_in_the_session() {
    let mut case = Simulated::with(None, vec![python()], Duration::from_secs(2));
    let lock = case.dir.path().join("state/bridge.lock");
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let other = std::fs::File::create(&lock).unwrap();
    other.lock().unwrap();
    let error = case.bridge.observe(&Watch::default()).unwrap_err();
    assert!(matches!(error, BridgeError::TimedOut(_)), "{error}");
}

#[test]
fn looking_for_the_library_changes_nothing() {
    let mut case = Simulated::new();
    with_clips(&mut case);
    on_local(&mut case, &[ours()]);
    assert_eq!(join(&mut case, Join::Look), Joining::NotSelected);
    assert_eq!(join(&mut case, Join::WhenIdle), Joining::ProjectOpen);
    assert!(case.calls().is_empty());
    assert_eq!(join(&mut case, Join::CloseProject), Joining::Joined);
    assert_eq!(case.calls(), ["SaveProject", "SetCurrentDatabase"]);
}

fn simulated(fault: &str) -> Simulated {
    Simulated::with(Some(fault), vec![python()], Duration::from_secs(60))
}

#[test]
fn reading_the_files_of_a_timeline_changes_nothing() {
    let mut case = Simulated::new();
    the_files_of_a_timeline_and_of_those_inside(&mut case);
    assert!(case.calls().is_empty(), "{:?}", case.calls());
}

#[test]
fn a_project_closed_during_a_replacement_is_told_as_unknown() {
    let media = Media::new();
    let mut case = simulated("project_leaves");
    media.edited(&mut case);
    let both = [media.swap("a", "a.wav"), media.swap("b", "b.wav")];
    assert_eq!(replace(&mut case, "p1", &both), tried(&[Swap::Unchecked]));
    assert_eq!(
        case.calls(),
        ["ReplaceClip"],
        "nothing more in another project"
    );
}

#[test]
fn a_replacement_only_calls_replace_clip() {
    let media = Media::new();
    let mut case = Simulated::new();
    media.edited(&mut case);
    replace(&mut case, "p1", &[media.swap("a", "a.wav")]);
    assert_eq!(case.calls(), ["ReplaceClip"], "nor saves, nor opens");
}

#[test]
fn a_project_created_by_another_at_the_same_time_is_the_one() {
    let mut case = simulated("created_by_another");
    let (_, name, created) = opened(&mut case, new(), Leave::Never);
    assert_eq!((name.as_str(), created), (PROVISIONAL, false));
    assert_eq!(case.world().projects.len(), 1);
    assert_eq!(case.calls(), ["CreatedByAnother", "LoadProject"]);
}

#[test]
fn nothing_changes_once_the_person_goes_to_another_library() {
    for target in [new(), known("p1", "Film")] {
        let mut case = simulated("library_leaves");
        with_projects(&mut case, &[("p1", "Film", "")]);
        let order = order(target, Leave::Agreed);
        let error = case.bridge.open(&order).unwrap_err();
        assert!(error.to_string().contains("during the call"), "{error}");
        assert!(case.calls().is_empty());
    }
}

#[test]
fn a_project_is_saved_before_it_is_left() {
    let mut case = Simulated::new();
    with_projects(&mut case, &[("p1", "Film", ""), ("p2", "Pub", "")]);
    case.change(&|world| world.current_project = Some("p2".to_owned()));
    open(&mut case, known("p1", "Film"), Leave::Never);
    assert!(case.calls().is_empty());
    opened(&mut case, known("p1", "Film"), Leave::Agreed);
    assert_eq!(case.calls(), ["SaveProject", "LoadProject"]);
}

// The self-test, on the simulated Resolve.

fn checked<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["name"] == name)
        .unwrap()
}

#[test]
fn the_self_test_leaves_resolve_as_it_was() {
    for local in [false, true] {
        let mut case = Simulated::new();
        with_clips(&mut case);
        if local {
            case.change(&|world| {
                world.database = Database {
                    kind: DatabaseKind::Disk,
                    name: "Local Database".to_owned(),
                    address: None,
                };
            });
        }
        let before = read(&case.file);
        let report = case.bridge.check().unwrap();
        let mut after = read(&case.file);
        // Its own project, then the first one again.
        assert_eq!(after.opened.pop().as_deref(), Some("p1"));
        after.opened.clear();
        assert_eq!(after, before);

        // Saved before it was closed.
        assert_eq!(case.calls()[..2], ["SaveProject", "CreateProject"]);
        for check in report["checks"].as_array().unwrap() {
            // The .drp of the simulated Resolve is not a zip.
            let zipless = check["name"] == "drp_version";
            assert!(
                check["status"] == "works" || check["facts"]["reason"].is_string() || zipless,
                "{check:#}"
            );
        }
        for name in [
            "replace_clip",
            "media_storage",
            "asset_bins",
            "import_beside",
            "clip_metadata",
            "clip_notes",
            "proxy_command",
            "render_command",
            "review",
            "existing_media",
            "link_originals",
            "during_render",
        ] {
            assert_eq!(checked(&report, name)["status"], "works", "{report:#}");
        }
        let sources = &checked(&report, "timeline_sources")["facts"];
        assert_eq!(sources["nested_opened"], true);
        assert_eq!(sources["compound_opened"], false);
        assert_eq!(
            checked(&report, "render")["facts"]["status_text"],
            "Terminer"
        );
        assert_eq!(checked(&report, "render_queue")["status"], "works");
        let calls = &checked(&report, "during_render")["facts"]["calls"];
        for (call, kinds) in [
            ("GetCurrentDatabase", "value > nothing > value"),
            ("GetDatabaseList", "value > nothing > value"),
            ("GetCurrentPage", "value > nothing > value"),
            ("SaveProject", "true > nothing > true"),
            ("ImportMedia", "value > nothing > value"),
            ("AddRenderJob", "value > empty > value"),
            ("GetUniqueId", "value > value > value"),
            ("GetRenderJobList", "value > value > value"),
        ] {
            assert_eq!(calls[call], kinds, "{call}");
        }
        assert_eq!(report["cleanup"]["temporary_project_deleted"], true);
        assert_eq!(report["cleanup"]["previous_project_reopened"], true);
        assert_eq!(report["cleanup"]["temporary_files_deleted"], true);

        // Nothing of the user's in a report that gets shared.
        let text = report.to_string();
        for private in ["Film", "theme", "Local Database", "banc-bridge-check-"] {
            assert!(!text.contains(private), "{private}: {text}");
        }
    }
}

/// The project without a name of a Resolve just started: to save it would open
/// a dialog.
#[test]
fn the_self_test_leaves_a_blank_project_unsaved() {
    let mut case = Simulated::new();
    case.change(&|world| world.open_new("new", "Untitled Project").saved = false);
    let report = case.bridge.check().unwrap();
    assert_eq!(case.calls()[0], "CreateProject");
    assert_eq!(report["cleanup"]["previous_project_reopened"], Value::Null);
    assert_eq!(report["cleanup"]["dialog_waits"], false);
    assert_eq!(report["library_lost"], serde_json::json!([]));
}

/// As on the Mac: an error of Resolve in a dialog, in the middle.
#[test]
fn the_self_test_tells_after_which_call_a_dialog_came() {
    let mut case = simulated("dialog_with:CreateEmptyTimeline");
    with_clips(&mut case);
    let report = case.bridge.check().unwrap();
    assert_eq!(checked(&report, "proxy_command")["status"], "failed");
    assert_eq!(checked(&report, "render_command")["status"], "not_tried");
    let lost = report["library_lost"].as_array().unwrap();
    assert_eq!(
        (lost.len(), &lost[0]["check"]),
        (1, &"proxy_command".into())
    );
    let calls = lost[0]["last_calls"].as_array().unwrap();
    let last = calls.last().unwrap().as_str().unwrap();
    assert!(last.starts_with("CreateEmptyTimeline "), "{last}");
    let cleanup = &report["cleanup"];
    assert_eq!(cleanup["dialog_waits"], true);
    assert_eq!(cleanup["previous_project_reopened"], false);
    assert_eq!(cleanup["leftover_projects"].as_array().unwrap().len(), 1);
    assert_eq!(case.calls().last().unwrap(), "CreateEmptyTimeline");
}

/// The first check that renders: nothing changes between the start of the
/// render and the moment the library disappears.
#[test]
fn the_self_test_sees_a_dialog_that_comes_during_a_render() {
    let mut case = simulated("dialog_with:Rendered");
    with_clips(&mut case);
    let report = case.bridge.check().unwrap();
    let lost = &report["library_lost"][0];
    assert_eq!(lost["check"], "render", "{report:#}");
    let last = lost["last_calls"].as_array().unwrap().last().unwrap();
    assert!(last.as_str().unwrap().starts_with("StartRendering "));
    assert_eq!(report["cleanup"]["dialog_waits"], true);
}

/// What happened on the first real one: a check that failed during its render
/// spoiled all the others, and the project of the person stayed closed.
#[test]
fn the_self_test_waits_for_the_end_of_its_renders() {
    let mut case = simulated("status_lost");
    with_clips(&mut case);
    case.change(&|world| {
        // Never over by itself, and in a folder of the project manager.
        world.render_fault = Some(RenderFault::Stuck);
        world.projects[0].folder = "Clients".to_owned();
    });
    let before = read(&case.file);
    let report = case.bridge.check().unwrap();
    assert_eq!(checked(&report, "render")["status"], "failed");
    for name in ["media_storage", "asset_bins", "open_project", "versions"] {
        assert_eq!(checked(&report, name)["status"], "works", "{report:#}");
    }
    assert_eq!(report["cleanup"]["temporary_project_deleted"], true);
    assert_eq!(report["cleanup"]["previous_project_reopened"], true);
    let mut after = read(&case.file);
    after.opened.clear();
    assert_eq!(after, before);
}

#[test]
fn the_self_test_does_not_start_during_a_render() {
    let mut case = Simulated::new();
    with_clips(&mut case);
    case.change(&|world| world.rendering = Some("theirs".to_owned()));
    let error = case.bridge.check().unwrap_err();
    assert_eq!(error, BridgeError::Rendering);
    assert!(case.calls().is_empty());
}

#[test]
fn the_self_test_counts_how_often_a_job_is_asked_for() {
    let mut case = Simulated::new();
    with_clips(&mut case);
    case.change(&|world| world.jobs_refused = 1);
    let report = case.bridge.check().unwrap();
    let render = checked(&report, "render");
    assert_eq!(
        (&render["status"], &render["facts"]["tries_to_add_the_job"]),
        (&"works".into(), &2.into())
    );
}

#[test]
fn the_self_test_stops_if_the_project_cannot_be_saved() {
    let mut case = Simulated::with(Some("unsaved"), vec![python()], Duration::from_secs(60));
    with_clips(&mut case);
    let error = case.bridge.check().unwrap_err();
    assert!(matches!(&error, BridgeError::Refused(_)), "{error}");
    assert!(case.calls().is_empty());
}

#[test]
fn the_self_test_sees_a_timeline_that_moves() {
    let mut case = Simulated::with(
        Some("timeline_moves"),
        vec![python()],
        Duration::from_secs(60),
    );
    let report = case.bridge.check().unwrap();
    let check = checked(&report, "replace_clip");
    assert_eq!(check["status"], "differs");
    assert_eq!(check["facts"]["timeline_unchanged"], false);
    // No project was open.
    assert_eq!(report["cleanup"]["previous_project_reopened"], Value::Null);
    assert!(read(&case.file).projects.is_empty());
}
