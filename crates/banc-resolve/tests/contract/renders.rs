//! The renders that someone asked: a temporary project, and only it.

use std::path::Path;

use banc_resolve::fake::{Job, Media, Project, RenderFault};
use banc_resolve::renders::*;
use banc_resolve::rushes::{FollowProxy, Following, Place};
use serde_json::json;

use super::*;

const NAME: &str = "Banc render 7-1-ab12";

contract!(
    timelines_and_presets_are_listed_by_name,
    a_clip_that_cannot_be_opened_asks_for_every_file,
    a_timeline_is_rendered_in_one_file,
    the_jobs_of_the_author_are_not_started,
    what_is_missing_starts_nothing,
    only_a_temporary_project_is_rendered,
    a_temporary_project_is_removed_open_or_closed,
    only_our_own_project_is_removed,
    a_removal_during_a_render_needs_the_identifier,
    a_job_that_resolve_refuses_once_is_added,
    resolve_closes_only_when_nobody_works_there,
);

fn place(project: &str) -> Place {
    Place {
        library: ours(),
        project: project.to_owned(),
    }
}

/// The project of a version: two timelines, a preset, and a job that its
/// author left in the queue.
fn fill(project: &mut Project, media: &Path) {
    project
        .root
        .add_clip("c1", "A001.mov", Some(media.to_str().unwrap()));
    let item = |clip: &str| Item {
        track: TrackKind::Video,
        track_index: 1,
        start: 0,
        end: 100,
        source_start: None,
        source_end: None,
        clip: Some(clip.to_owned()),
    };
    for (id, name) in [("t1", "Montage"), ("t2", "Pub 16/9")] {
        project.timelines.push(Timeline {
            id: id.to_owned(),
            name: name.to_owned(),
            items: vec![item("c1")],
        });
    }
    project.current_timeline = Some("t1".to_owned());
    project.render.jobs.push(Job {
        id: "theirs".to_owned(),
        name: "Job 1".to_owned(),
        timeline: "Pub 16/9".to_owned(),
        settings: [("TargetDir".to_owned(), json!("/exports"))].into(),
        ..Job::default()
    });
}

fn open_render(case: &mut dyn Case, dir: &Path) {
    let media = dir.join("A001.mov");
    Media::default().write(&media).unwrap();
    case.change(&|world| {
        world.open_new("p1", "Film");
        world.presets.insert("ProRes".to_owned(), json!({ "a": 1 }));
        fill(world.open_new("temp", NAME), &media);
    });
}

fn start(dir: &Path) -> StartRender {
    StartRender {
        place: place("temp"),
        timeline: "Pub 16/9".to_owned(),
        preset: "ProRes".to_owned(),
        folder: dir.to_owned(),
        file: "Film v3".to_owned(),
        reload: false,
    }
}

fn remove(name: &str) -> RemoveProject {
    RemoveProject {
        library: ours(),
        name: name.to_owned(),
        id: None,
        close: true,
    }
}

/// Its identifier is known: Banc saw it open.
fn remove_open(name: &str, id: &str) -> RemoveProject {
    RemoveProject {
        id: Some(id.to_owned()),
        ..remove(name)
    }
}

fn look(case: &mut dyn Case, timeline: Option<&str>) -> Contents {
    let order = Look {
        place: place("temp"),
        timeline: timeline.map(str::to_owned),
    };
    match case.bridge().look_at_renders(&order).unwrap() {
        Looked::Found(contents) => contents,
        other => panic!("{other:?}"),
    }
}

fn names(world: &World) -> Vec<&str> {
    world.projects.iter().map(|one| one.name.as_str()).collect()
}

fn timelines_and_presets_are_listed_by_name(case: &mut dyn Case) {
    let dir = tempfile::tempdir().unwrap();
    open_render(case, dir.path());
    let before = case.world();
    let found = look(case, None);
    assert_eq!(found.timelines, ["Montage", "Pub 16/9"]);
    assert_eq!(found.current.as_deref(), Some("Montage"));
    assert_eq!(found.presets, ["ProRes"]);
    assert_eq!(found.sources, None);
    let media = dir.path().join("A001.mov").to_str().unwrap().to_owned();
    assert_eq!(look(case, Some("Pub 16/9")).sources, Some(vec![media]));
    assert_eq!(look(case, Some("Pub")).sources, None);
    assert_eq!(case.world(), before);

    // Two of the same name: nobody knows which one.
    case.change(&|world| world.projects[1].timelines[0].name = "Pub 16/9".to_owned());
    assert_eq!(look(case, Some("Pub 16/9")).sources, None);

    let elsewhere = Look {
        place: place("p1"),
        timeline: None,
    };
    let looked = case.bridge().look_at_renders(&elsewhere).unwrap();
    assert_eq!(looked, Looked::OtherProject);
    case.change(&|world| world.database = local());
    let looked = case.bridge().look_at_renders(&elsewhere).unwrap();
    assert_eq!(looked, Looked::OtherLibrary);
}

fn a_clip_that_cannot_be_opened_asks_for_every_file(case: &mut dyn Case) {
    let dir = tempfile::tempdir().unwrap();
    open_render(case, dir.path());
    case.change(&|world| {
        let project = &mut world.projects[1];
        project.root.add_clip("c2", "Multicam", None);
        project.root.add_clip("c3", "B001.mov", Some("/B001.mov"));
        project.timelines[1].items[0].clip = Some("c2".to_owned());
    });
    let mut found = look(case, Some("Pub 16/9")).sources.unwrap();
    found.sort_unstable();
    let media = dir.path().join("A001.mov").to_str().unwrap().to_owned();
    assert_eq!(found, ["/B001.mov".to_owned(), media]);
}

fn a_timeline_is_rendered_in_one_file(case: &mut dyn Case) {
    for reload in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        open_render(case, dir.path());
        let output = dir.path().join("render");
        std::fs::create_dir(&output).unwrap();
        let order = StartRender {
            reload,
            ..start(&output)
        };
        let started = case.bridge().start_render(&order).unwrap();
        let RenderStart::Started { job } = started else {
            panic!("{started:?}");
        };
        let world = case.world();
        let project = world.projects.iter().find(|one| one.id == "temp").unwrap();
        assert_eq!(project.current_timeline.as_deref(), Some("t2"));
        let ours = project.render.jobs.iter().find(|one| one.id == job);
        let settings = &ours.unwrap().settings;
        assert_eq!(settings["CustomName"], "Film v3");
        assert_eq!(settings["a"], 1, "the preset is used");

        let follow = FollowProxy {
            place: place("temp"),
            job,
        };
        let mut looks = 0;
        loop {
            match case.bridge().follow_proxy(&follow).unwrap() {
                Following::Job(progress) if progress.running => looks += 1,
                Following::Job(progress) => {
                    assert_eq!((progress.percent, progress.failed), (100, false));
                    break;
                }
                other => panic!("{other:?}"),
            }
            assert!(looks < 5);
        }
        assert_eq!(std::fs::read_dir(&output).unwrap().count(), 1);
        case.change(&|world| *world = World::default());
    }
}

fn the_jobs_of_the_author_are_not_started(case: &mut dyn Case) {
    let dir = tempfile::tempdir().unwrap();
    open_render(case, dir.path());
    let started = case.bridge().start_render(&start(dir.path())).unwrap();
    let RenderStart::Started { job } = started else {
        panic!("{started:?}");
    };
    let world = case.world();
    assert_eq!(world.rendering.as_ref(), Some(&job));
    let jobs = &world.projects[1].render.jobs;
    assert_eq!((jobs.len(), jobs[0].id.as_str()), (2, "theirs"));
    let again = case.bridge().start_render(&start(dir.path())).unwrap();
    let reason = NotRendered::Rendering;
    assert_eq!(again, RenderStart::NotStarted { reason });
    assert_eq!(case.world().projects[1].render.jobs.len(), 2);
}

fn what_is_missing_starts_nothing(case: &mut dyn Case) {
    let dir = tempfile::tempdir().unwrap();
    open_render(case, dir.path());
    let refused = |case: &mut dyn Case, order: StartRender, reason| {
        let started = case.bridge().start_render(&order).unwrap();
        assert_eq!(started, RenderStart::NotStarted { reason });
        assert_eq!(case.world().rendering, None);
    };
    let timeline = StartRender {
        timeline: "Autre".to_owned(),
        ..start(dir.path())
    };
    refused(case, timeline, NotRendered::Timeline);
    let preset = StartRender {
        preset: "Client".to_owned(),
        ..start(dir.path())
    };
    refused(case, preset, NotRendered::Preset);
    case.change(&|world| world.render_fault = Some(RenderFault::SettingsLost));
    refused(case, start(dir.path()), NotRendered::Refused);
    case.change(&|world| world.render_fault = Some(RenderFault::Refused));
    refused(case, start(dir.path()), NotRendered::Refused);
    case.change(&|world| {
        world.render_fault = None;
        world.projects[1].locked = true;
    });
    let reload = StartRender {
        reload: true,
        ..start(dir.path())
    };
    refused(case, reload, NotRendered::NotReloaded);
}

fn only_a_temporary_project_is_rendered(case: &mut dyn Case) {
    let dir = tempfile::tempdir().unwrap();
    open_render(case, dir.path());
    case.change(&|world| world.projects[1].name = "Film copie".to_owned());
    let before = case.world();
    let error = case.bridge().start_render(&start(dir.path())).unwrap_err();
    assert!(matches!(error, BridgeError::Refused(_)), "{error}");
    let elsewhere = StartRender {
        place: place("p1"),
        ..start(dir.path())
    };
    let started = case.bridge().start_render(&elsewhere).unwrap();
    assert_eq!(started, RenderStart::OtherProject);
    assert_eq!(case.world(), before);
}

fn a_temporary_project_is_removed_open_or_closed(case: &mut dyn Case) {
    let dir = tempfile::tempdir().unwrap();
    open_render(case, dir.path());
    // During its render.
    case.bridge().start_render(&start(dir.path())).unwrap();
    let left_open = RemoveProject {
        close: false,
        ..remove_open(NAME, "temp")
    };
    let kept = case.bridge().remove_project(&left_open).unwrap();
    assert_eq!(kept, Removing::Open);
    assert!(case.world().rendering.is_some());

    let open = remove_open(NAME, "temp");
    let removed = case.bridge().remove_project(&open).unwrap();
    assert_eq!(removed, Removing::Removed { was_open: true });
    let world = case.world();
    assert_eq!(names(&world), ["Film"]);
    assert_eq!((world.rendering, world.current_project), (None, None));
    let again = case.bridge().remove_project(&remove(NAME)).unwrap();
    assert_eq!(again, Removing::Absent);

    // Closed, in a folder of the project manager, while someone works.
    case.change(&|world| {
        world.open_new("temp", NAME).folder = "Rendus".to_owned();
        world.current_project = Some("p1".to_owned());
    });
    let removed = case.bridge().remove_project(&left_open).unwrap();
    assert_eq!(removed, Removing::Removed { was_open: false });
    let world = case.world();
    assert_eq!(names(&world), ["Film"]);
    assert_eq!(world.current_project.as_deref(), Some("p1"));
}

fn only_our_own_project_is_removed(case: &mut dyn Case) {
    let dir = tempfile::tempdir().unwrap();
    open_render(case, dir.path());
    let before = case.world();
    for name in ["Film", "banc render 1", TAG] {
        let error = case.bridge().remove_project(&remove(name)).unwrap_err();
        assert!(matches!(error, BridgeError::Refused(_)), "{name}: {error}");
    }
    let another = RemoveProject {
        id: Some("other".to_owned()),
        ..remove(NAME)
    };
    let kept = case.bridge().remove_project(&another).unwrap();
    assert_eq!(kept, Removing::Kept);
    let elsewhere = RemoveProject {
        library: library("other", Some("127.0.0.2")),
        ..remove(NAME)
    };
    let kept = case.bridge().remove_project(&elsewhere).unwrap();
    assert_eq!(kept, Removing::OtherLibrary);
    assert_eq!(case.world(), before);

    case.change(&|world| world.no_delete = true);
    let kept = case.bridge().remove_project(&remove(NAME)).unwrap();
    assert_eq!(kept, Removing::Kept);
}

/// Resolve does not say which library is open: a name proves nothing.
fn a_removal_during_a_render_needs_the_identifier(case: &mut dyn Case) {
    let dir = tempfile::tempdir().unwrap();
    open_render(case, dir.path());
    case.change(&|world| world.rendering = Some("theirs".to_owned()));
    let before = case.world();
    for order in [remove(NAME), remove_open(NAME, "other")] {
        let kept = case.bridge().remove_project(&order).unwrap();
        assert_eq!(kept, Removing::Kept);
    }
    assert_eq!(case.world(), before);

    // A person renders something else: later.
    case.change(&|world| world.current_project = Some("p1".to_owned()));
    let before = case.world();
    let order = remove_open(NAME, "temp");
    let error = case.bridge().remove_project(&order).unwrap_err();
    assert_eq!(error, BridgeError::Rendering);
    assert_eq!(case.bridge().quit().unwrap(), Quitting::ProjectOpen);
    assert_eq!(case.world(), before);

    // Its own render, in another library with the same project: stopped, and
    // nothing else.
    case.change(&|world| {
        world.current_project = Some("temp".to_owned());
        world.database = local();
    });
    let kept = case.bridge().remove_project(&order).unwrap();
    assert_eq!(kept, Removing::OtherLibrary);
    assert_eq!(names(&case.world()), ["Film", NAME]);
}

fn a_job_that_resolve_refuses_once_is_added(case: &mut dyn Case) {
    let dir = tempfile::tempdir().unwrap();
    open_render(case, dir.path());
    case.change(&|world| world.jobs_refused = 1);
    let started = case.bridge().start_render(&start(dir.path())).unwrap();
    assert!(
        matches!(started, RenderStart::Started { .. }),
        "{started:?}"
    );
    let world = case.world();
    assert_eq!(world.jobs_refused, 0);
    assert_eq!(world.projects[1].render.jobs.len(), 2, "never two of ours");
}

/// The job is there although Resolve gave nothing: no second one.
#[test]
fn a_job_added_in_silence_is_not_added_twice() {
    let dir = tempfile::tempdir().unwrap();
    let mut case = simulated("job_added_in_silence");
    open_render(&mut case, dir.path());
    let started = case.bridge.start_render(&start(dir.path())).unwrap();
    assert!(
        matches!(started, RenderStart::Started { .. }),
        "{started:?}"
    );
    let added = case
        .calls()
        .iter()
        .filter(|call| *call == "AddRenderJob")
        .count();
    assert_eq!(added, 1);
}

fn resolve_closes_only_when_nobody_works_there(case: &mut dyn Case) {
    case.change(&|world| {
        world.open_new("p1", "Film");
    });
    let before = case.world();
    assert_eq!(case.bridge().quit().unwrap(), Quitting::ProjectOpen);
    // Work that nobody saved yet.
    case.change(&|world| {
        world.projects[0].saved = false;
        world.projects[0].timelines.push(timeline());
    });
    assert_eq!(case.bridge().quit().unwrap(), Quitting::ProjectOpen);
    case.change(&|world| *world = before.clone());

    case.change(&|world| world.current_project = None);
    assert_eq!(case.bridge().quit().unwrap(), Quitting::Quitting);
    let error = case.bridge().observe(&Watch::default()).unwrap_err();
    assert_eq!(error, BridgeError::ResolveClosed);
    // Closed already.
    assert_eq!(case.bridge().quit().unwrap(), Quitting::Quitting);
}

#[test]
fn a_render_does_not_change_the_project_of_a_person() {
    let dir = tempfile::tempdir().unwrap();
    for changes in 1..=5 {
        let mut case = Simulated::with(
            Some(&format!("leaves_after:{changes}")),
            vec![python()],
            Duration::from_secs(60),
        );
        open_render(&mut case, dir.path());
        assert!(case.bridge.start_render(&start(dir.path())).is_err());
        assert_eq!(case.calls().len(), changes, "{:?}", case.calls());
    }
    let mut case = Simulated::new();
    open_render(&mut case, dir.path());
    case.bridge.start_render(&start(dir.path())).unwrap();
    // The temporary one, for Resolve to have nothing to save as it renders.
    let calls = case.calls();
    assert_eq!(
        calls.iter().filter(|call| *call == "SaveProject").count(),
        1
    );
    assert_eq!(calls[calls.len() - 2..], ["SaveProject", "StartRendering"]);
}

/// Whatever call was the last one, the project goes the next time.
#[test]
fn a_removal_that_is_cut_is_finished_by_the_next_call() {
    let dir = tempfile::tempdir().unwrap();
    for cut in 1..=3 {
        let fault = format!("cut_after:{cut}");
        let mut case = Simulated::with(Some(&fault), vec![python()], Duration::from_secs(60));
        open_render(&mut case, dir.path());
        case.change(&|world| world.rendering = Some("theirs".to_owned()));
        let order = remove_open(NAME, "temp");
        assert!(case.bridge.remove_project(&order).is_err());
        let mut next = Simulated::new();
        let world = case.world();
        next.change(&|there| *there = world.clone());
        next.bridge.remove_project(&order).unwrap();
        assert_eq!(names(&next.world()), ["Film"], "cut {cut}");
    }
}
