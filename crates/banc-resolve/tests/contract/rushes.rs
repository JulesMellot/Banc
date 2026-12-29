//! Rushes, their proxies, and the render queue of a person.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use banc_resolve::fake::{Job, Media, RenderFault, World};
use banc_resolve::rushes::*;
use serde_json::json;

use super::*;

const NAME: &str = "Banc proxy 1";

/// A project on the disk, open in Resolve, that a person works in.
struct Bench {
    dir: tempfile::TempDir,
}

impl Bench {
    fn new(case: &mut dyn Case) -> Self {
        let bench = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        fs::create_dir_all(bench.output()).unwrap();
        case.change(&|world| {
            world.page = "color".to_owned();
            world.presets.insert("Client".to_owned(), json!({ "a": 1 }));
            let project = world.open_new("p1", "Film");
            let target = ("TargetDir".to_owned(), "/exports".to_owned());
            project.settings.extend([target]);
            let settings = [
                ("format", json!("mp4")),
                ("codec", json!("H264")),
                ("mode", json!(1)),
                ("FormatWidth", json!(3840)),
                ("CustomName", json!("Client 3")),
            ];
            let settings = settings.map(|(name, value)| (name.to_owned(), value));
            project.render.settings.extend(settings);
            // Added by hand, to be rendered tonight.
            project.render.jobs.push(Job {
                id: "theirs".to_owned(),
                name: "Job 1".to_owned(),
                timeline: "Montage".to_owned(),
                settings: project.render.settings.clone(),
                ..Job::default()
            });
            project.timelines.push(timeline());
            project.current_timeline = Some(timeline().id);
            project.root.bins.push(Bin {
                name: "Sélection".to_owned(),
                ..Bin::default()
            });
            project.current_bin = "Sélection".to_owned();
        });
        bench
    }

    /// Of the project, with the names of `path`.
    fn at(&self, path: &str) -> PathBuf {
        let root = self.dir.path().join("Film");
        path.split('/').fold(root, |at, name| at.join(name))
    }

    fn output(&self) -> PathBuf {
        self.at(".banc/proxies/1/Proxy")
    }

    fn write(&self, path: &str) -> String {
        Media::default().write(&self.at(path)).unwrap();
        self.at(path).to_str().unwrap().to_owned()
    }

    /// A clip of the Media Pool.
    fn rush(&self, case: &mut dyn Case, id: &str, name: &str) -> String {
        let path = self.write(&format!("Rushes/D03/CamA/{name}"));
        case.change(&|world| world.projects[0].root.add_clip(id, name, Some(&path)));
        path
    }

    fn import(&self, files: &[&str]) -> ImportRushes {
        ImportRushes {
            place: place("p1"),
            roots: vec![
                self.at("").to_str().unwrap().to_owned(),
                "/Volumes/Banc/Film".to_owned(),
                r"B:\Film".to_owned(),
            ],
            folders: vec![Folder {
                folder: self.at("Rushes/D03/CamA"),
                deep: true,
                bins: vec!["D03".to_owned(), "CamA".to_owned()],
                files: files
                    .iter()
                    .map(|name| format!("Rushes/D03/CamA/{name}"))
                    .collect(),
                fresh: files
                    .iter()
                    .map(|name| format!("Rushes/D03/CamA/{name}"))
                    .collect(),
                metadata: BTreeMap::new(),
            }],
            quiet: true,
            seconds: 60,
        }
    }

    /// The assets of folders of the project, each with its bins.
    fn assets(&self, folders: &[(&str, &[&str])]) -> ImportRushes {
        let folder = |(folder, files): &(&str, &[&str])| Folder {
            folder: self.at(folder),
            deep: false,
            bins: folder.split('/').map(str::to_owned).collect(),
            files: files
                .iter()
                .map(|name| format!("{folder}/{name}"))
                .collect(),
            fresh: files
                .iter()
                .map(|name| format!("{folder}/{name}"))
                .collect(),
            metadata: BTreeMap::new(),
        };
        ImportRushes {
            folders: folders.iter().map(folder).collect(),
            ..self.import(&[])
        }
    }

    fn start(&self, id: &str, path: &str) -> StartProxy {
        StartProxy {
            place: place("p1"),
            tag: NAME.to_owned(),
            clip: id.to_owned(),
            path: path.to_owned(),
            output: self.output(),
            codec: "DNXHRLB",
            width: 1920,
            height: 1080,
        }
    }

    fn sweep(&self, stop: bool) -> SweepProxy {
        SweepProxy {
            place: place("p1"),
            tag: NAME.to_owned(),
            output: self.output(),
            page: Some("color".to_owned()),
            stop,
        }
    }

    fn attach(&self, clip: &str, path: &str, file: PathBuf, link: bool) -> AttachProxies {
        AttachProxies {
            place: place("p1"),
            tag: NAME.to_owned(),
            output: self.output(),
            proxies: vec![Proxy {
                clip: clip.to_owned(),
                path: path.to_owned(),
                file,
            }],
            link,
        }
    }
}

fn place(project: &str) -> Place {
    Place {
        library: ours(),
        project: project.to_owned(),
    }
}

fn started(case: &mut dyn Case, order: &StartProxy) -> String {
    match case.bridge().start_proxy(order).unwrap() {
        Starting::Started { job, page } => {
            assert_eq!(page.as_deref(), Some("color"));
            job
        }
        other => panic!("{other:?}"),
    }
}

fn not_started(case: &mut dyn Case, order: &StartProxy) -> NotStarted {
    match case.bridge().start_proxy(order).unwrap() {
        Starting::NotStarted { reason } => reason,
        other => panic!("{other:?}"),
    }
}

/// Looks until the render is over.
fn follow(case: &mut dyn Case, job: &str) -> Progress {
    let order = FollowProxy {
        place: place("p1"),
        job: job.to_owned(),
    };
    for _ in 0..5 {
        match case.bridge().follow_proxy(&order).unwrap() {
            Following::Job(progress) if !progress.running => return progress,
            Following::Job(_) => {}
            other => panic!("{other:?}"),
        }
    }
    panic!("the render does not end");
}

fn attached(case: &mut dyn Case, order: &AttachProxies) -> Attached {
    match case.bridge().attach_proxies(order).unwrap() {
        Attaching::Tried { outcomes } if outcomes.len() == 1 => outcomes[0],
        other => panic!("{other:?}"),
    }
}

fn imported(case: &mut dyn Case, order: &ImportRushes) -> RushesImported {
    match case.bridge().import_rushes(order).unwrap() {
        Importing::Done(done) => done,
        other => panic!("{other:?}"),
    }
}

/// The names in the bin of the camera.
fn in_bin(world: &World) -> Vec<String> {
    let root = &world.projects[0].root;
    let days: Vec<_> = root.bins.iter().filter(|bin| bin.name == "D03").collect();
    assert_eq!(days.len(), 1, "one bin for the day");
    assert_eq!(days[0].bins.len(), 1, "one bin for the camera");
    assert_eq!(days[0].bins[0].name, "CamA");
    let mut names: Vec<_> = days[0].bins[0]
        .clips
        .iter()
        .map(|clip| clip.name.clone())
        .collect();
    names.sort();
    names
}

contract!(
    a_card_in_its_own_folder_has_its_own_bin,
    nothing_is_done_in_another_project,
    nothing_starts_during_a_render,
    a_refusal_leaves_everything_as_it_was,
    settings_that_do_not_come_back_are_told,
    a_proxy_is_rendered_and_the_queue_stays,
    only_a_proxy_like_its_original_is_linked,
    a_render_that_fails_or_stops,
    a_render_is_stopped_only_if_it_is_ours,
    a_bin_that_holds_something_else_stays,
    rushes_come_into_their_bin_once,
    rushes_that_a_colleague_imported_are_known,
    what_does_not_come_in_is_listed,
    a_locked_bin_means_later,
    images_are_a_sequence_only_without_a_doubt,
    a_sequence_that_grows_is_the_same_one,
    a_sequence_that_a_person_deleted_stays_away,
    the_person_keeps_their_selection,
    images_that_are_there_one_by_one_stay_so,
    assets_come_into_the_bins_of_their_folders,
    the_clips_that_use_rushes,
    a_proxy_and_its_original_are_one_clip,
    what_the_camera_wrote_goes_in_empty_fields,
);

fn what_the_camera_wrote_goes_in_empty_fields(case: &mut dyn Case) {
    let given = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        let own = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()));
        own.collect()
    };
    let facts = given(&[("ISO", "800"), ("Lens Type", "35mm"), ("Strange", "1")]);
    for unknown in [vec![], vec!["Strange".to_owned()]] {
        let bench = Bench::new(case);
        case.change(&|world| world.unknown_metadata.clone_from(&unknown));
        let told = Media {
            metadata: given(&[("ISO", "400")]),
            ..Media::default()
        };
        told.write(&bench.at("Rushes/D03/CamA/A001.mov")).unwrap();
        bench.write("Rushes/D03/CamA/A002.mov");
        bench.write("Rushes/D03/CamA/A003.mov");
        // There before, by hand: its empty fields are not ours to fill.
        let path = bench.rush(case, "c4", "A004.mov");
        assert!(!path.is_empty());
        let mut order = bench.import(&["A001.mov", "A002.mov", "A003.mov", "A004.mov"]);
        for name in ["A001.mov", "A002.mov", "A004.mov"] {
            let path = format!("Rushes/D03/CamA/{name}");
            order.folders[0].metadata.insert(path, facts.clone());
        }
        let done = imported(case, &order);
        assert_eq!((done.imported, done.already), (3, 1));
        let world = case.world();
        let clips = world.projects.last().unwrap().root.all_clips();
        let of = |name: &str| {
            let clip = clips.iter().find(|clip| clip.name == name);
            clip.unwrap().metadata.clone()
        };
        let mut expected = facts.clone();
        if !unknown.is_empty() {
            expected.remove("Strange");
        }
        assert_eq!(of("A002.mov"), expected);
        // What Resolve read in the file is not written over.
        expected.remove("ISO");
        assert_eq!(of("A001.mov"), expected);
        assert_eq!(of("A003.mov"), given(&[]));
        assert_eq!(of("A004.mov"), given(&[]));
        case.change(&|world| world.projects.clear());
    }
}

fn nothing_is_done_in_another_project(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let path = bench.rush(case, "c1", "A001.mov");
    for (change, library) in [
        (
            (|world| {
                world.open_new("p2", "Film");
            }) as fn(&mut World),
            false,
        ),
        (|world| world.current_project = None, false),
        (
            |world| {
                world.current_project = Some("p1".to_owned());
                world.database.name = "autre".to_owned();
            },
            true,
        ),
    ] {
        case.change(&change);
        let before = case.world();
        let bridge = case.bridge();
        let job = FollowProxy {
            place: place("p1"),
            job: "theirs".to_owned(),
        };
        let answers = [
            format!("{:?}", bridge.import_rushes(&bench.import(&["A001.mov"]))),
            format!("{:?}", bridge.rushes(&place("p1"))),
            format!("{:?}", bridge.start_proxy(&bench.start("c1", &path))),
            format!("{:?}", bridge.follow_proxy(&job)),
            format!("{:?}", bridge.sweep_proxy(&bench.sweep(true))),
            format!(
                "{:?}",
                bridge.attach_proxies(&bench.attach("c1", &path, path.clone().into(), true))
            ),
        ];
        let expected = if library {
            "Ok(OtherLibrary)"
        } else {
            "Ok(OtherProject)"
        };
        assert_eq!(answers, [expected; 6]);
        assert_eq!(case.world(), before);
    }
}

fn nothing_starts_during_a_render(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let path = bench.rush(case, "c1", "A001.mov");
    case.change(&|world| world.rendering = Some("theirs".to_owned()));
    let before = case.world();
    let reason = not_started(case, &bench.start("c1", &path));
    assert_eq!(reason, NotStarted::Rendering);
    assert_eq!(case.world(), before);
}

fn a_refusal_leaves_everything_as_it_was(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let path = bench.rush(case, "c1", "A001.mov");
    let first = case.world();
    let color = |world: &mut World| {
        world.fixed_settings.push("colorScienceMode".to_owned());
        let settings = &mut world.projects[0].settings;
        settings.insert("colorScienceMode".to_owned(), "acescct".to_owned());
    };
    for (change, expected) in [
        (
            (|world| {
                world.projects[0].settings.remove("TargetDir");
            }) as fn(&mut World),
            NotStarted::NoTarget,
        ),
        (|world| world.bins_locked = true, NotStarted::Held),
        (color, NotStarted::Color),
        (
            |world| world.projects[0].root.clips[0].proxy = Some("/p.mov".to_owned()),
            NotStarted::Changed,
        ),
        (
            |world| world.projects[0].root.clips.clear(),
            NotStarted::Changed,
        ),
        (
            |world| world.render_fault = Some(RenderFault::Refused),
            NotStarted::Refused,
        ),
        (|world| world.unsaved = true, NotStarted::Refused),
    ] {
        case.change(&|world| world.clone_from(&first));
        case.change(&change);
        let before = case.world();
        let reason = not_started(case, &bench.start("c1", &path));
        assert_eq!(reason, expected);
        assert_eq!(case.world(), before, "{expected:?}");
    }
    case.change(&|world| world.clone_from(&first));
    let other = bench.start("c1", "/Volumes/Banc/Film/Rushes/D03/CamA/B001.mov");
    assert_eq!(not_started(case, &other), NotStarted::Changed);
    // The last two only have their neighbours: DNxHR HQX, ProRes 422 and Proxy.
    for codec in ["VP9", "DNXHRHQ", "PRORES422LT"] {
        let order = StartProxy {
            codec,
            ..bench.start("c1", &path)
        };
        assert_eq!(not_started(case, &order), NotStarted::NoCodec, "{codec}");
    }
    assert_eq!(case.world(), first);
}

fn settings_that_do_not_come_back_are_told(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let path = bench.rush(case, "c1", "A001.mov");
    case.change(&|world| world.render_fault = Some(RenderFault::SettingsLost));
    let before = case.world();
    let reason = not_started(case, &bench.start("c1", &path));
    assert_eq!(reason, NotStarted::SettingsLost);
    let after = case.world();
    assert_eq!(after.rendering, None);
    assert_eq!(after.presets, before.presets);
    let (was, is) = (&before.projects[0], &after.projects[0]);
    assert_eq!(is.render.jobs, was.render.jobs);
    assert_eq!((&is.root, &is.timelines), (&was.root, &was.timelines));
}

fn a_proxy_is_rendered_and_the_queue_stays(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let path = bench.rush(case, "c1", "A001.mov");
    let before = case.world();
    let job = started(case, &bench.start("c1", &path));
    let during = case.world();
    assert_eq!(during.rendering.as_ref(), Some(&job));
    let (was, is) = (&before.projects[0], &during.projects[0]);
    assert_eq!(is.render.settings, was.render.settings);
    assert_eq!(is.settings, was.settings);
    assert_eq!(during.presets, before.presets);
    assert_eq!(is.render.jobs.len(), 2);
    assert_eq!(is.render.jobs[0], was.render.jobs[0]);
    assert_eq!(is.current_timeline, was.current_timeline);
    assert_eq!(is.current_bin, was.current_bin);

    let progress = follow(case, &job);
    assert_eq!((progress.percent, progress.failed), (100, false));
    let file = bench.output().join("render_0001.mov");
    let media: Media = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!((media.width, media.height), (1920, 1080));

    let staged = bench.attach("c1", &path, file.clone(), false);
    assert_eq!(attached(case, &staged), Attached::Same);
    let swept = case.bridge().sweep_proxy(&bench.sweep(false)).unwrap();
    assert_eq!(swept, Sweeping::Clean);
    assert_eq!(case.world(), before);
    // Asked twice, as after a crash.
    let swept = case.bridge().sweep_proxy(&bench.sweep(false)).unwrap();
    assert_eq!(swept, Sweeping::Clean);
    assert_eq!(case.world(), before);

    let place = bench.at("Rushes/D03/CamA/Proxy/A001.mov");
    fs::create_dir_all(place.parent().unwrap()).unwrap();
    fs::rename(file, &place).unwrap();
    let last = bench.attach("c1", &path, place.clone(), true);
    assert_eq!(attached(case, &last), Attached::Linked);
    let mut expected = before;
    expected.projects[0].root.clips[0].proxy = Some(place.to_str().unwrap().to_owned());
    assert_eq!(case.world(), expected);
    assert_eq!(attached(case, &last), Attached::Already);
}

fn only_a_proxy_like_its_original_is_linked(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let path = bench.rush(case, "c1", "A001.mov");
    let proxy = bench.at("Rushes/D03/CamA/Proxy/A001.mov");
    let before = case.world();
    for media in [
        Media {
            frames: 99,
            ..Media::default()
        },
        Media {
            fps: 24.0,
            ..Media::default()
        },
        Media {
            start: "00:00:00:00".to_owned(),
            ..Media::default()
        },
    ] {
        media.write(&proxy).unwrap();
        let order = bench.attach("c1", &path, proxy.clone(), true);
        assert_eq!(attached(case, &order), Attached::Different);
        assert_eq!(case.world(), before);
    }
    Media::default().write(&proxy).unwrap();
    let other = bench.attach("c1", "/elsewhere/A001.mov", proxy.clone(), true);
    assert_eq!(attached(case, &other), Attached::Changed);
    case.change(&|world| world.bins_locked = true);
    let order = bench.attach("c1", &path, proxy, true);
    assert_eq!(attached(case, &order), Attached::Refused);
}

fn a_render_that_fails_or_stops(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let path = bench.rush(case, "c1", "A001.mov");
    for (fault, percent, failed) in [
        (RenderFault::Fails, 0, true),
        (RenderFault::Stopped, 50, false),
    ] {
        case.change(&|world| world.render_fault = Some(fault));
        let before = case.world();
        let job = started(case, &bench.start("c1", &path));
        let progress = follow(case, &job);
        assert_eq!((progress.percent, progress.failed), (percent, failed));
        case.bridge().sweep_proxy(&bench.sweep(true)).unwrap();
        assert_eq!(case.world(), before);
    }
    let gone = FollowProxy {
        place: place("p1"),
        job: "gone".to_owned(),
    };
    let found = case.bridge().follow_proxy(&gone).unwrap();
    assert_eq!(found, Following::Gone);
}

fn a_render_is_stopped_only_if_it_is_ours(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let path = bench.rush(case, "c1", "A001.mov");
    case.change(&|world| world.render_fault = Some(RenderFault::Stuck));
    let before = case.world();
    started(case, &bench.start("c1", &path));
    let during = case.world();
    // Nobody asked to stop.
    let swept = case.bridge().sweep_proxy(&bench.sweep(false)).unwrap();
    assert_eq!(swept, Sweeping::Rendering);
    assert_eq!(case.world(), during);
    let swept = case.bridge().sweep_proxy(&bench.sweep(true)).unwrap();
    assert_eq!(swept, Sweeping::Clean);
    assert_eq!(case.world(), before);

    case.change(&|world| {
        world.rendering = Some("theirs".to_owned());
        world.projects[0].render.jobs[0].percent = 10;
    });
    let before = case.world();
    let swept = case.bridge().sweep_proxy(&bench.sweep(true)).unwrap();
    assert_eq!(swept, Sweeping::Rendering);
    assert_eq!(case.world(), before);
}

fn a_bin_that_holds_something_else_stays(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let path = bench.rush(case, "c1", "A001.mov");
    let job = started(case, &bench.start("c1", &path));
    follow(case, &job);
    case.change(&|world| {
        let bins = &mut world.projects[0].root.bins;
        let bin = bins.iter_mut().find(|bin| bin.name == NAME).unwrap();
        bin.add_clip("c9", "theme.wav", Some("/theme.wav"));
    });
    let swept = case.bridge().sweep_proxy(&bench.sweep(false)).unwrap();
    assert_eq!(swept, Sweeping::Left);
    let project = case.world().projects.remove(0);
    let bin = project.root.bins.iter().find(|bin| bin.name == NAME);
    assert_eq!(bin.unwrap().clips.len(), 1);
    assert_eq!(project.render.jobs.len(), 1);
}

const CARD: [&str; 9] = [
    "CLIP/A001.mov",
    "CLIP/A002.mxf",
    "CLIP/INDEX.XML",
    "CLIP/Proxy/A001.mov",
    "SEQ/shot.0001.dpx",
    "SEQ/shot.0002.dpx",
    "SEQ/shot.0003.dpx",
    "SEQ/shot.0004.dpx",
    "SEQ/shot.0005.dpx",
];

fn card(bench: &Bench) {
    for name in CARD {
        bench.write(&format!("Rushes/D03/CamA/{name}"));
    }
}

fn rushes_come_into_their_bin_once(case: &mut dyn Case) {
    let bench = Bench::new(case);
    card(&bench);
    let before = case.world();
    let done = imported(case, &bench.import(&CARD));
    assert_eq!((done.imported, done.already, done.more), (3, 0, false));
    assert_eq!(done.refused, [""; 0]);
    let beside = ["CLIP/INDEX.XML", "CLIP/Proxy/A001.mov"];
    assert_eq!(
        done.unread,
        beside.map(|name| format!("Rushes/D03/CamA/{name}"))
    );
    assert_eq!(done.there.len(), 7, "the images of the sequence too");
    let world = case.world();
    let names = ["A001.mov", "A002.mxf", "shot.[0001-0005].dpx"];
    assert_eq!(in_bin(&world), names);
    // The person stays where they were.
    let (was, is) = (&before.projects[0], &world.projects[0]);
    assert_eq!(is.current_bin, was.current_bin);
    assert_eq!(is.current_timeline, was.current_timeline);
    assert_eq!((is.render == was.render, &world.page), (true, &before.page));

    let done = imported(case, &bench.import(&CARD));
    assert_eq!((done.imported, done.already), (0, 3));
    assert_eq!(case.world(), world);

    // A person sorted them.
    case.change(&|world| {
        let root = &mut world.projects[0].root;
        let day = root.bins.iter_mut().find(|bin| bin.name == "D03").unwrap();
        let moved = day.bins[0].clips.split_off(1);
        root.clips.extend(moved);
    });
    let world = case.world();
    imported(case, &bench.import(&CARD));
    assert_eq!(case.world(), world);
}

/// The first cards of a project may be right under the camera, copied by an
/// older version of Banc.
fn a_card_in_its_own_folder_has_its_own_bin(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let old = "CLIP/A001.mov";
    let new = "Carte01/CLIP/A001.mov";
    bench.write(&format!("Rushes/D03/CamA/{old}"));
    let before = bench.import(&[old]);
    assert_eq!(imported(case, &before).imported, 1);

    bench.write(&format!("Rushes/D03/CamA/{new}"));
    let mut order = bench.import(&[new]);
    order.folders[0].folder = bench.at("Rushes/D03/CamA/Carte01");
    order.folders[0].bins.push("Carte01".to_owned());
    let done = imported(case, &before);
    assert_eq!((done.imported, done.already), (0, 1), "nothing of the next");
    assert_eq!(imported(case, &order).imported, 1);
    let world = case.world();
    for order in [&before, &order] {
        let done = imported(case, order);
        assert_eq!((done.imported, done.already), (0, 1));
    }
    assert_eq!(case.world(), world);
    // The first clip stays in the bin of the camera.
    assert_eq!(in_bin(&world), ["A001.mov"]);
    let root = &world.projects[0].root;
    let day = root.bins.iter().find(|bin| bin.name == "D03").unwrap();
    let cards = &day.bins[0].bins;
    assert_eq!(cards.len(), 1);
    assert_eq!((&*cards[0].name, cards[0].clips.len()), ("Carte01", 1));
}

fn rushes_that_a_colleague_imported_are_known(case: &mut dyn Case) {
    let bench = Bench::new(case);
    card(&bench);
    case.change(&|world| {
        let root = &mut world.projects[0].root;
        for (id, path) in [
            ("m1", "/Volumes/Banc/Film/Rushes/D03/CamA/CLIP/A001.mov"),
            ("m2", r"B:\Film\Rushes\D03\CamA\CLIP\A002.mxf"),
            (
                "m3",
                "/Volumes/Banc/Film/Rushes/D03/CamA/SEQ/shot.[0001-0005].dpx",
            ),
            ("m4", "/Volumes/Banc/Pub/Rushes/D03/CamA/CLIP/A003.mov"),
        ] {
            root.add_clip(id, id, Some(path));
        }
    });
    let before = case.world();
    let done = imported(case, &bench.import(&CARD));
    assert_eq!((done.imported, done.already), (0, 3));
    assert_eq!(case.world(), before, "nor an empty bin");
}

fn what_does_not_come_in_is_listed(case: &mut dyn Case) {
    let bench = Bench::new(case);
    card(&bench);
    case.change(&|world| world.unreadable.push("A002.mxf".to_owned()));
    let done = imported(case, &bench.import(&CARD));
    assert_eq!(done.imported, 2);
    assert_eq!(done.refused, ["Rushes/D03/CamA/CLIP/A002.mxf"]);
    assert_eq!(in_bin(&case.world()).len(), 2);
    let mut order = bench.import(&CARD);
    let fresh = &mut order.folders[0].fresh;
    fresh.retain(|path| !done.refused.contains(path));
    let done = imported(case, &order);
    assert_eq!((done.imported, done.already), (0, 2));
    assert_eq!(done.refused, [""; 0], "not tried again");
}

fn a_locked_bin_means_later(case: &mut dyn Case) {
    let bench = Bench::new(case);
    card(&bench);
    case.change(&|world| world.bins_locked = true);
    let before = case.world();
    let done = imported(case, &bench.import(&CARD));
    assert_eq!(
        (done.imported, done.later),
        (0, vec![vec!["D03".to_owned(), "CamA".to_owned()]])
    );
    assert_eq!(case.world(), before);
}

/// Images of the camera's folder, by their numbers.
fn images(bench: &Bench, before: &str, numbers: &[&str], after: &str) -> Vec<String> {
    let names = numbers
        .iter()
        .map(|number| format!("{before}{number}{after}"));
    names
        .inspect(|name| {
            bench.write(&format!("Rushes/D03/CamA/{name}"));
        })
        .collect()
}

fn import_all(case: &mut dyn Case, bench: &Bench, files: &[String]) -> RushesImported {
    let files: Vec<_> = files.iter().map(String::as_str).collect();
    imported(case, &bench.import(&files))
}

const FIVE: [&str; 5] = ["0001", "0002", "0003", "0004", "0005"];

fn images_are_a_sequence_only_without_a_doubt(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let mut files = Vec::new();
    for (before, numbers, after) in [
        // Two sequences around a hole, the second one too short.
        (
            "hole.",
            &["0001", "0002", "0003", "0004", "0005", "0007", "0008"][..],
            ".dpx",
        ),
        // Of a camera, a phone, or a format of photos.
        ("DSC_", &FIVE, ".png"),
        ("IMG_", &FIVE, ".png"),
        ("photo.", &FIVE, ".jpg"),
        // Too few digits, a date, a sign of the patterns, a small series.
        ("logo", &["01", "02", "03", "04", "05"], ".png"),
        (
            "plan ",
            &["20261201", "20261202", "20261203", "20261204", "20261205"],
            ".png",
        ),
        ("100%.", &FIVE, ".png"),
        ("short.", &FIVE[..4], ".png"),
        // Several lengths of numbers.
        (
            "wide.",
            &["099998", "099999", "100000", "100001", "100002"],
            ".png",
        ),
    ] {
        files.extend(images(&bench, before, numbers, after));
    }
    let done = import_all(case, &bench, &files);
    let world = case.world();
    let sequences: Vec<_> = in_bin(&world)
        .into_iter()
        .filter(|name| name.contains('['))
        .collect();
    assert_eq!(
        sequences,
        ["hole.[0001-0005].dpx", "wide.[099998-100002].png"]
    );
    assert_eq!(done.imported, files.len() - 2 * 4);
    assert_eq!((done.refused.len(), done.unread.len()), (0, 0));

    let done = import_all(case, &bench, &files);
    assert_eq!((done.imported, done.already), (0, files.len() - 2 * 4));
    assert_eq!(case.world(), world);
}

fn a_sequence_that_grows_is_the_same_one(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let mut files = images(&bench, "shot.", &FIVE, ".dpx");
    assert_eq!(import_all(case, &bench, &files).imported, 1);
    let world = case.world();
    files.extend(images(&bench, "shot.", &["0006", "0007"], ".dpx"));
    let done = import_all(case, &bench, &files);
    assert_eq!((done.imported, done.already), (0, 1));
    assert_eq!(case.world(), world);
}

/// An image of it had a clip: nothing of the sequence comes back.
fn a_sequence_that_a_person_deleted_stays_away(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let mut files = images(&bench, "shot.", &FIVE, ".dpx");
    files.push("logo.png".to_owned());
    bench.write("Rushes/D03/CamA/logo.png");
    let files: Vec<_> = files.iter().map(String::as_str).collect();
    let mut order = bench.import(&files);
    let had_a_clip = order.folders[0].fresh.remove(0);
    assert!(had_a_clip.ends_with("shot.0001.dpx"));
    let done = imported(case, &order);
    assert_eq!((done.imported, done.already, done.apart.len()), (1, 0, 4));
    assert_eq!(in_bin(&case.world()), ["logo.png"]);
    // Nor a clip alone.
    order.folders[0].fresh.clear();
    let world = case.world();
    assert_eq!(imported(case, &order), RushesImported::default());
    assert_eq!(case.world(), world);
}

fn the_person_keeps_their_selection(case: &mut dyn Case) {
    let bench = Bench::new(case);
    card(&bench);
    let select = |case: &mut dyn Case, clips: &[&str]| {
        case.change(&|world| {
            world.selected = clips.iter().map(|&clip| clip.to_owned()).collect();
        });
    };
    for clip in ["c1", "c2"] {
        case.change(&|world| world.projects[0].root.add_clip(clip, clip, None));
    }
    select(case, &["c1", "c2"]);
    let before = case.world();
    let mut order = bench.import(&CARD);
    let answer = case.bridge().import_rushes(&order).unwrap();
    assert_eq!(answer, Importing::Selecting);
    assert_eq!(case.world(), before);
    select(case, &["c1"]);
    assert_eq!(imported(case, &order).imported, 3);
    assert_eq!(case.world().selected, ["c1"]);

    // Someone clicked: they know that something happens.
    select(case, &["c1", "c2"]);
    bench.write("Rushes/D03/CamA/A009.mov");
    order = bench.import(&["A009.mov"]);
    order.quiet = false;
    assert_eq!(imported(case, &order).imported, 1);
}

/// What versions before this one imported.
fn images_that_are_there_one_by_one_stay_so(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let files = images(&bench, "shot.", &FIVE, ".dpx");
    let path = bench.at("Rushes/D03/CamA/shot.0002.dpx");
    case.change(&|world| {
        let root = &mut world.projects[0].root;
        root.add_clip("c1", "shot.0002.dpx", path.to_str());
    });
    let done = import_all(case, &bench, &files);
    assert_eq!((done.imported, done.already), (4, 1));
    assert!(in_bin(&case.world()).iter().all(|name| !name.contains('[')));
}

fn assets_come_into_the_bins_of_their_folders(case: &mut dyn Case) {
    let bench = Bench::new(case);
    for path in [
        "Audio/theme.wav",
        // A folder named like one that cameras make.
        "Audio/Musiques/Proxy/theme.wav",
        "Graphics/logo.png",
        // Of someone else: not verified.
        "Audio/brouillon.wav",
    ] {
        bench.write(path);
    }
    fs::write(bench.at("Graphics/logo.xyz"), b"x").unwrap();
    // A colleague has the logo.
    case.change(&|world| {
        let root = &mut world.projects[0].root;
        root.add_clip(
            "m1",
            "logo.png",
            Some("/Volumes/Banc/Film/Graphics/logo.png"),
        );
    });
    let before = case.world();
    let order = bench.assets(&[
        ("Audio", &["theme.wav"]),
        ("Audio/Musiques/Proxy", &["theme.wav"]),
        ("Graphics", &["logo.png", "logo.xyz"]),
    ]);
    let done = imported(case, &order);
    assert_eq!((done.imported, done.already, done.more), (2, 1, false));
    assert_eq!(done.unread, ["Graphics/logo.xyz"]);
    let world = case.world();
    let bin = |bins: &[Bin], name: &str| {
        let mut found = bins.iter().filter(|bin| bin.name == name);
        let bin = found
            .next()
            .unwrap_or_else(|| panic!("no bin {name}"))
            .clone();
        assert!(found.next().is_none(), "one bin {name}");
        bin
    };
    let root = &world.projects[0].root;
    let audio = bin(&root.bins, "Audio");
    assert_eq!((audio.clips.len(), &*audio.clips[0].name), (1, "theme.wav"));
    let music = bin(&bin(&audio.bins, "Musiques").bins, "Proxy");
    assert_eq!(music.clips.len(), 1);
    assert!(
        root.bins.iter().all(|bin| bin.name != "Graphics"),
        "nor an empty bin"
    );
    assert_eq!(
        world.projects[0].current_bin,
        before.projects[0].current_bin
    );
    assert_eq!(world.page, before.page);

    let done = imported(case, &order);
    assert_eq!((done.imported, done.already), (0, 3));
    assert_eq!(case.world(), world);
}

fn the_clips_that_use_rushes(case: &mut dyn Case) {
    let bench = Bench::new(case);
    let path = bench.rush(case, "c1", "A001.mov");
    let graded = bench.at("Rushes/D03/CamA/A002.mov");
    let lut = Media {
        lut: "film.cube".to_owned(),
        width: 0,
        height: 0,
        ..Media::default()
    };
    lut.write(&graded).unwrap();
    case.change(&|world| {
        let root = &mut world.projects[0].root;
        root.bins[0].add_clip("c2", "A002.mov", graded.to_str());
        root.bins[0].add_clip("c3", "theme.wav", Some("/music/theme.wav"));
        root.bins[0].add_clip("c4", "Montage", None);
        // Of a project with numbered folders, seen from another system.
        root.add_clip(
            "c5",
            "A003.mov",
            Some(r"B:\Pub\01_RUSHES\D01\CAM_A\CARD_01\A003.mov"),
        );
        root.add_clip("c6", "crush.mov", Some("/Volumes/Banc/Film/crush/a.mov"));
        root.bins[0].clips[0].proxy = Some("/p.mov".to_owned());
    });
    let before = case.world();
    let Listed::Clips { mut clips } = case.bridge().rushes(&place("p1")).unwrap() else {
        panic!("the project is open");
    };
    clips.sort_by(|a, b| a.id.cmp(&b.id));
    let first = Rush {
        id: "c1".to_owned(),
        name: "A001.mov".to_owned(),
        path,
        proxy: false,
        frames: Some(100),
        fps: Some(25.0),
        size: Some((3840, 2160)),
        lut: false,
    };
    let ids: Vec<_> = clips.iter().map(|clip| &*clip.id).collect();
    assert_eq!(ids, ["c1", "c2", "c5"]);
    assert_eq!(clips[0], first);
    assert_eq!((clips[1].proxy, clips[1].lut), (true, true));
    assert_eq!(clips[1].size, None);
    assert_eq!(case.world(), before);
}

// What only the script can meet.

/// An image that nobody verified is a hole.
#[test]
fn a_sequence_never_holds_an_image_that_is_not_verified() {
    let mut case = Simulated::new();
    let bench = Bench::new(&mut case);
    let files = images(&bench, "shot.", &FIVE, ".dpx");
    images(&bench, "shot.", &["0006"], ".dpx");
    assert_eq!(import_all(&mut case, &bench, &files).imported, 1);
    assert_eq!(in_bin(&case.world()), ["shot.[0001-0005].dpx"]);

    let mut case = Simulated::new();
    let bench = Bench::new(&mut case);
    let mut files = images(&bench, "shot.", &FIVE, ".dpx");
    files.remove(2);
    assert_eq!(import_all(&mut case, &bench, &files).imported, 4);
    assert_eq!(in_bin(&case.world()).len(), 4, "0003 is not there");
}

#[test]
fn a_sequence_that_resolve_refuses_comes_in_as_images() {
    let mut case = simulated("no_patterns");
    let bench = Bench::new(&mut case);
    let files = images(&bench, "shot.", &FIVE, ".dpx");
    let done = import_all(&mut case, &bench, &files);
    assert_eq!((done.imported, done.more), (5, false));
    assert_eq!(in_bin(&case.world()).len(), 5);
    let done = import_all(&mut case, &bench, &files);
    assert_eq!((done.imported, done.already), (0, 5));
}

/// The Mac needed six tries.
#[test]
fn a_job_that_resolve_is_slow_to_give() {
    let mut case = Simulated::new();
    let bench = Bench::new(&mut case);
    let path = bench.rush(&mut case, "c1", "A001.mov");
    case.change(&|world| world.jobs_refused = 6);
    started(&mut case, &bench.start("c1", &path));
    let calls = case.calls();
    let added = calls.iter().filter(|call| *call == "AddRenderJob").count();
    assert_eq!(added, 3, "one, and two only to compare the settings");
    assert_eq!(case.world().projects[0].render.jobs.len(), 2);
}

/// Added, but Resolve did not say so: found in the queue, never added again.
#[test]
fn a_job_added_in_silence_is_not_added_twice() {
    let mut case = simulated("job_added_in_silence");
    let bench = Bench::new(&mut case);
    let path = bench.rush(&mut case, "c1", "A001.mov");
    started(&mut case, &bench.start("c1", &path));
    let calls = case.calls();
    let added = calls.iter().filter(|call| *call == "AddRenderJob").count();
    assert_eq!(added, 3);
    assert_eq!(case.world().projects[0].render.jobs.len(), 2);
}

/// Another process of Banc, on the same Resolve.
fn again(cut: &Simulated, fault: Option<&str>) -> Simulated {
    let mut case = Simulated::with(fault, vec![python()], Duration::from_secs(60));
    let world = read(&cut.file);
    case.change(&|now| now.clone_from(&world));
    case
}

/// The script ends after each of the changes it makes, in turn.
#[test]
fn a_start_that_is_cut_anywhere_is_cleaned_by_the_next_call() {
    let mut first = Simulated::new();
    let bench = Bench::new(&mut first);
    let path = bench.rush(&mut first, "c1", "A001.mov");
    let before = first.world();
    let mut cuts = 0;
    loop {
        cuts += 1;
        let mut case = again(&first, Some(&format!("cut_after:{cuts}")));
        if case.bridge.start_proxy(&bench.start("c1", &path)).is_ok() {
            break;
        }
        let mut next = again(&case, None);
        let mut swept = Sweeping::Rendering;
        // Cut right after the start of the render: it goes on.
        for _ in 0..3 {
            swept = next.bridge.sweep_proxy(&bench.sweep(true)).unwrap();
            if swept != Sweeping::Rendering {
                break;
            }
        }
        assert_eq!(swept, Sweeping::Clean, "cut {cuts}: {:?}", case.calls());
        // Where the person was is known by the call that ended: the bin and
        // the timeline that are shown may differ. Nothing else does.
        let mut after = next.world();
        after.page.clone_from(&before.page);
        let (is, was) = (&mut after.projects[0], &before.projects[0]);
        is.current_bin.clone_from(&was.current_bin);
        is.current_timeline.clone_from(&was.current_timeline);
        assert_eq!(after, before, "cut {cuts}: {:?}", case.calls());
    }
    assert!(cuts > 20, "{cuts}");
}

#[test]
fn an_import_that_is_cut_is_finished_by_the_next_call() {
    let mut first = Simulated::new();
    let bench = Bench::new(&mut first);
    card(&bench);
    for cut in 1..=3 {
        let mut case = again(&first, Some(&format!("cut_after:{cut}")));
        assert!(case.bridge.import_rushes(&bench.import(&CARD)).is_err());
        let mut next = again(&case, None);
        imported(&mut next, &bench.import(&CARD));
        assert_eq!(in_bin(&next.world()).len(), 3, "cut {cut}");
    }
}

/// The time is over after each folder, or the person opens another bin.
#[test]
fn a_long_import_takes_several_calls() {
    for fault in [None, Some("moves_after:4")] {
        let mut case = Simulated::with(fault, vec![python()], Duration::from_secs(60));
        let bench = Bench::new(&mut case);
        let names: Vec<_> = (0..45).map(|number| format!("{number:02}.wav")).collect();
        for name in &names {
            bench.write(&format!("Audio/{name}"));
        }
        bench.write("Graphics/logo.png");
        let names: Vec<_> = names.iter().map(String::as_str).collect();
        let mut order = bench.assets(&[("Audio", &names), ("Graphics", &["logo.png"])]);
        order.seconds = if fault.is_some() { 60 } else { 0 };
        let mut calls = 0;
        loop {
            calls += 1;
            let done = imported(&mut case, &order);
            for folder in &mut order.folders {
                folder.fresh.retain(|path| !done.there.contains(path));
            }
            order.folders.retain(|folder| !folder.fresh.is_empty());
            assert!(!done.there.is_empty(), "each call brings something");
            assert_eq!(done.more, !order.folders.is_empty());
            if !done.more {
                break;
            }
        }
        assert!(calls > 1, "{fault:?}");
        let world = case.world();
        let root = &world.projects[0].root;
        assert!(root.clips.is_empty(), "nothing in the bin of the person");
        let clips = root.bins.iter().map(|bin| bin.clips.len());
        assert_eq!(clips.sum::<usize>(), 46);
        // Where they went, or where they were.
        assert_ne!(world.projects[0].current_bin, "Audio");
    }
}

#[test]
fn assets_that_are_cut_are_finished_by_the_next_call() {
    let mut first = Simulated::new();
    let bench = Bench::new(&mut first);
    bench.write("Audio/a.wav");
    bench.write("Audio/Voix/b.wav");
    let order = bench.assets(&[("Audio", &["a.wav"]), ("Audio/Voix", &["b.wav"])]);
    for cut in 1..=6 {
        let mut case = again(&first, Some(&format!("cut_after:{cut}")));
        assert!(case.bridge.import_rushes(&order).is_err(), "cut {cut}");
        let mut next = again(&case, None);
        imported(&mut next, &order);
        let world = next.world();
        let audio: Vec<_> = world.projects[0]
            .root
            .bins
            .iter()
            .filter(|b| b.name == "Audio")
            .collect();
        assert_eq!((audio.len(), audio[0].clips.len()), (1, 1), "cut {cut}");
        assert_eq!(
            (audio[0].bins.len(), audio[0].bins[0].clips.len()),
            (1, 1),
            "cut {cut}"
        );
    }
}

#[test]
fn only_our_job_is_started_and_deleted() {
    let mut case = Simulated::new();
    let bench = Bench::new(&mut case);
    let path = bench.rush(&mut case, "c1", "A001.mov");
    started(&mut case, &bench.start("c1", &path));
    let calls = case.calls();
    let count = |name: &str| calls.iter().filter(|call| *call == name).count();
    assert_eq!(count("StartRendering"), 1);
    assert_eq!(count("AddRenderJob"), 3, "two only to compare the settings");
    assert_eq!(count("DeleteRenderJob"), 2);
    // Between the last change and the render, and at no other time.
    assert_eq!(count("SaveProject"), 1);
    let save = calls.iter().position(|call| call == "SaveProject").unwrap();
    assert_eq!(calls[save + 1], "StartRendering");
}

#[test]
fn nothing_more_once_the_person_opens_another_project() {
    let mut first = Simulated::new();
    let bench = Bench::new(&mut first);
    let path = bench.rush(&mut first, "c1", "A001.mov");
    card(&bench);
    for changes in [1, 4, 9, 14, 20] {
        let fault = format!("leaves_after:{changes}");
        let mut case = again(&first, Some(&fault));
        assert!(case.bridge.start_proxy(&bench.start("c1", &path)).is_err());
        assert_eq!(case.calls().len(), changes, "{:?}", case.calls());
    }
    let mut case = again(&first, Some("leaves_after:2"));
    assert!(case.bridge.import_rushes(&bench.import(&CARD)).is_err());
    assert_eq!(case.calls().len(), 2, "{:?}", case.calls());
}

fn a_proxy_and_its_original_are_one_clip(case: &mut dyn Case) {
    const PROXY: &str = "Rushes/D03/CamA/Proxy/A001.mp4";
    const ORIGINAL: &str = "Rushes/D03/CamA/A001.mov";
    let bench = Bench::new(case);
    bench.write(PROXY);
    let order = |folder: &str, file: &str| {
        let mut order = bench.import(&[]);
        order.folders[0].folder = bench.at(folder);
        order.folders[0].deep = !folder.ends_with("Proxy");
        order.folders[0].files = vec![file.to_owned()];
        order.folders[0].fresh = vec![file.to_owned()];
        order
    };
    let proxies = order("Rushes/D03/CamA/Proxy", PROXY);
    let done = imported(case, &proxies);
    assert_eq!((done.imported, done.there), (1, vec![PROXY.to_owned()]));
    // In the bin of its card.
    assert_eq!(in_bin(&case.world()), ["A001.mp4"]);

    // The team was not told of it: the original makes no second clip.
    bench.write(ORIGINAL);
    let done = imported(case, &order("Rushes/D03/CamA", ORIGINAL));
    assert_eq!(
        (done.imported, done.proxied),
        (0, vec![ORIGINAL.to_owned()])
    );
    assert_eq!(done.there, [PROXY.to_lowercase()]);
    assert_eq!(in_bin(&case.world()), ["A001.mp4"]);

    // The reverse: the clip has its original, whichever system wrote it.
    case.change(&|world| {
        let root = &mut world.projects[0].root;
        let days = root.bins.iter_mut().filter(|bin| bin.name == "D03");
        let clips = days.flat_map(|day| &mut day.bins[0].clips);
        clips.for_each(|clip| {
            clip.path = Some(r"B:\Film\Rushes\D03\CamA\A001.mov".to_owned());
        });
    });
    let done = imported(case, &proxies);
    assert_eq!((done.imported, done.apart), (0, vec![PROXY.to_owned()]));
}
