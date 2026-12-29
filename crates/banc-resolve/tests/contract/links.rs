//! Clips made from their proxies that get the originals of the camera.

use std::path::PathBuf;

use banc_resolve::fake::Media;
use banc_resolve::links::*;
use banc_resolve::rushes::Place;

use super::*;

contract!(
    a_clip_on_its_proxy_gets_its_original,
    a_resolve_without_the_function_gets_there_too,
    a_clip_that_moves_goes_back_to_its_proxy,
    a_clip_that_does_not_come_back_is_told,
    what_a_file_says_of_itself_may_change,
    only_the_same_pictures_are_linked,
    another_framing_takes_an_agreement,
    a_clip_that_is_not_as_expected_is_left_alone,
    a_quiet_link_leaves_a_selection_alone,
    originals_are_linked_in_the_right_project_only,
    a_render_counts_the_clips_on_their_proxies,
);

const FILM: &str = "Rushes/D01/CamA";

/// Clips on their proxies in two timelines, with their originals beside.
struct Shoot(tempfile::TempDir);

impl Shoot {
    fn new(case: &mut dyn Case, count: usize) -> Self {
        let shoot = Self(tempfile::tempdir().unwrap());
        for number in 0..count {
            let small = Media {
                width: 1920,
                height: 1080,
                ..Media::default()
            };
            small.write(&shoot.proxy(number)).unwrap();
            Media::default().write(&shoot.original(number)).unwrap();
        }
        case.change(&|world| {
            let project = world.open_new("p1", "Film");
            let ids: Vec<_> = (0..count).map(|number| format!("c{number}")).collect();
            for (number, id) in ids.iter().enumerate() {
                let path = shoot.proxy(number);
                let path = path.to_str().unwrap();
                project
                    .root
                    .add_clip(id, &format!("{number}.mp4"), Some(path));
                project.root.clips[number].color = Some("Orange".to_owned());
            }
            let items: Vec<_> = ids.iter().map(|id| Some(id.as_str())).collect();
            project.timelines = vec![
                showing("t1", "Film", &items),
                showing("t2", "Autre", &items),
            ];
        });
        shoot
    }

    fn at(&self, file: String) -> PathBuf {
        let folders = FILM.split('/').chain(file.split('/'));
        folders.fold(self.0.path().to_owned(), |at, name| at.join(name))
    }

    fn proxy(&self, number: usize) -> PathBuf {
        self.at(format!("Proxy/{number}.mp4"))
    }

    fn original(&self, number: usize) -> PathBuf {
        self.at(format!("{number}.mov"))
    }

    fn order(&self, count: usize) -> LinkOriginals {
        let one = |number| OnProxy {
            id: format!("c{number}"),
            from: self.proxy(number).to_str().unwrap().to_owned(),
            original: self.original(number),
            proxy: self.proxy(number),
        };
        LinkOriginals {
            place: Place {
                library: ours(),
                project: "p1".to_owned(),
            },
            clips: (0..count).map(one).collect(),
            quiet: true,
            agreed: false,
            seconds: 60,
        }
    }
}

fn link(case: &mut dyn Case, order: &LinkOriginals) -> (Vec<Linked>, Vec<String>) {
    match case.bridge().link_originals(order).unwrap() {
        Linking::Tried { outcomes, graded } => (outcomes, graded),
        other => panic!("{other:?}"),
    }
}

/// What the clip should be, and nothing else in Resolve changed.
fn is_linked(case: &dyn Case, before: &World, shoot: &Shoot, count: usize) {
    let mut expected = before.clone();
    let clips = expected.projects[0].root.clips.iter_mut();
    for (number, clip) in clips.enumerate().take(count) {
        clip.path = Some(shoot.original(number).to_str().unwrap().to_owned());
        clip.proxy = Some(shoot.proxy(number).to_str().unwrap().to_owned());
    }
    assert_eq!(case.world(), expected);
}

fn a_clip_on_its_proxy_gets_its_original(case: &mut dyn Case) {
    let shoot = Shoot::new(case, 4);
    let before = case.world();
    let (outcomes, graded) = link(case, &shoot.order(4));
    assert_eq!(outcomes, [Linked::Linked; 4]);
    assert!(graded.is_empty());
    is_linked(case, &before, &shoot, 4);
    // Asked again: nothing to do.
    let mut again = shoot.order(1);
    assert_eq!(link(case, &again).0, [Linked::Already]);
    // A grade made on the picture of the proxy is told.
    case.change(&|world| *world = before.clone());
    case.change(&|world| world.graded = true);
    again.clips = shoot.order(1).clips;
    assert_eq!(link(case, &again).1, ["c0"]);
}

fn a_resolve_without_the_function_gets_there_too(case: &mut dyn Case) {
    let shoot = Shoot::new(case, 2);
    case.change(&|world| world.no_full_link = true);
    let before = case.world();
    assert_eq!(link(case, &shoot.order(2)).0, [Linked::Linked; 2]);
    is_linked(case, &before, &shoot, 2);
}

fn a_clip_that_moves_goes_back_to_its_proxy(case: &mut dyn Case) {
    let shoot = Shoot::new(case, 4);
    case.change(&|world| {
        world.replace_fault = Some(ReplaceFault::Moves);
        world.fault_clip = Some("c2".to_owned());
    });
    let before = case.world();
    // One difference stops it: the last clip is not tried.
    let (outcomes, _) = link(case, &shoot.order(4));
    assert_eq!(outcomes, [Linked::Linked, Linked::Linked, Linked::Undone]);
    is_linked(case, &before, &shoot, 2);
}

fn a_clip_that_does_not_come_back_is_told(case: &mut dyn Case) {
    let shoot = Shoot::new(case, 2);
    for fault in [ReplaceFault::MovesForGood, ReplaceFault::LosesColor] {
        let before = case.world();
        case.change(&|world| world.replace_fault = Some(fault));
        assert_eq!(link(case, &shoot.order(2)).0, [Linked::NotUndone]);
        case.change(&|world| *world = before.clone());
    }
    case.change(&|world| world.replace_fault = Some(ReplaceFault::Refuses));
    let before = case.world();
    assert_eq!(link(case, &shoot.order(2)).0, [Linked::Refused; 2]);
    assert_eq!(case.world(), before);
}

fn what_a_file_says_of_itself_may_change(case: &mut dyn Case) {
    let shoot = Shoot::new(case, 1);
    let raw = Media {
        color_space: "Blackmagic Design Film Gen 5".to_owned(),
        ..Media::default()
    };
    raw.write(&shoot.original(0)).unwrap();
    assert_eq!(link(case, &shoot.order(1)).0, [Linked::Linked]);
}

fn only_the_same_pictures_are_linked(case: &mut dyn Case) {
    let shoot = Shoot::new(case, 1);
    let before = case.world();
    let start = "01:00:00:01".to_owned();
    for other in [
        Media {
            frames: 99,
            ..Media::default()
        },
        Media {
            fps: 24.0,
            ..Media::default()
        },
        Media {
            start,
            ..Media::default()
        },
    ] {
        other.write(&shoot.original(0)).unwrap();
        let mut order = shoot.order(1);
        // Whatever a person accepts.
        order.agreed = true;
        assert_eq!(link(case, &order).0, [Linked::Different], "{other:?}");
        assert_eq!(case.world(), before);
    }
    Media::default().write(&shoot.original(0)).unwrap();
    case.change(&|world| world.unreadable = vec!["0.mov".to_owned()]);
    assert_eq!(link(case, &shoot.order(1)).0, [Linked::Unreadable]);
    std::fs::remove_file(shoot.original(0)).unwrap();
    assert_eq!(link(case, &shoot.order(1)).0, [Linked::FileMissing]);
}

fn another_framing_takes_an_agreement(case: &mut dyn Case) {
    let shoot = Shoot::new(case, 1);
    let before = case.world();
    // The whole sensor, beside a proxy of 16:9.
    let open_gate = Media {
        width: 6048,
        height: 4032,
        ..Media::default()
    };
    let loud = Media {
        sound: 4,
        ..Media::default()
    };
    let quiet = Media {
        width: 1920,
        height: 1080,
        sound: 2,
        ..Media::default()
    };
    for (large, small) in [(&open_gate, &Media::default()), (&loud, &quiet)] {
        large.write(&shoot.original(0)).unwrap();
        small.write(&shoot.proxy(0)).unwrap();
        assert_eq!(link(case, &shoot.order(1)).0, [Linked::Doubt]);
        assert_eq!(case.world(), before);
    }
    // The same shape, that a person cropped or that shows its own pixels.
    Media::default().write(&shoot.original(0)).unwrap();
    case.change(&|world| {
        world.framing.insert("CropLeft".to_owned(), 12);
    });
    assert_eq!(link(case, &shoot.order(1)).0, [Linked::Doubt]);
    case.change(&|world| {
        world.framing.clear();
        let name = "timelineInputResMismatchBehavior".to_owned();
        let settings = &mut world.projects[0].settings;
        settings.insert(name, "centerCrop".to_owned());
    });
    assert_eq!(link(case, &shoot.order(1)).0, [Linked::Doubt]);
    let mut order = shoot.order(1);
    order.agreed = true;
    assert_eq!(link(case, &order).0, [Linked::Linked]);
    // In no timeline, nothing can move.
    case.change(&|world| {
        *world = before.clone();
        world.projects[0].timelines.clear();
    });
    open_gate.write(&shoot.original(0)).unwrap();
    assert_eq!(link(case, &shoot.order(1)).0, [Linked::Linked]);
}

fn a_clip_that_is_not_as_expected_is_left_alone(case: &mut dyn Case) {
    let shoot = Shoot::new(case, 3);
    case.change(&|world| {
        let clips = &mut world.projects[0].root.clips;
        // Relinked by a person, given a proxy, and deleted.
        clips[0].path = Some("/elsewhere/0.mov".to_owned());
        clips[1].proxy = Some("/elsewhere/1.mov".to_owned());
        clips.remove(2);
    });
    let before = case.world();
    let expected = [Linked::Changed, Linked::Attached, Linked::Changed];
    assert_eq!(link(case, &shoot.order(3)).0, expected);
    assert_eq!(case.world(), before);
}

fn a_quiet_link_leaves_a_selection_alone(case: &mut dyn Case) {
    let shoot = Shoot::new(case, 2);
    case.change(&|world| world.selected = vec!["c0".to_owned(), "c1".to_owned()]);
    let mut order = shoot.order(2);
    let answer = case.bridge().link_originals(&order).unwrap();
    assert_eq!(answer, Linking::Selecting);
    order.quiet = false;
    assert_eq!(link(case, &order).0, [Linked::Linked; 2]);
}

fn originals_are_linked_in_the_right_project_only(case: &mut dyn Case) {
    let shoot = Shoot::new(case, 1);
    let mut order = shoot.order(1);
    order.place.project = "p2".to_owned();
    let answer = case.bridge().link_originals(&order).unwrap();
    assert_eq!(answer, Linking::OtherProject);
    order.place.library.name = "another".to_owned();
    let answer = case.bridge().link_originals(&order).unwrap();
    assert_eq!(answer, Linking::OtherLibrary);
}

fn a_render_counts_the_clips_on_their_proxies(case: &mut dyn Case) {
    let shoot = Shoot::new(case, 3);
    link(case, &shoot.order(1));
    case.change(&|world| {
        for (id, timeline, percent) in [("j1", "Film", 40), ("j2", "Autre", 0), ("j3", "Gone", 9)] {
            world.projects[0].render.jobs.push(Job {
                id: id.to_owned(),
                timeline: timeline.to_owned(),
                percent,
                ..Job::default()
            });
        }
    });
    let nothing = BTreeSet::new();
    let mut counts = |counted: Option<&BTreeSet<String>>| {
        let seen = case.observe(Watch {
            renders: Some(&nothing),
            counted,
            ..Watch::default()
        });
        let jobs = seen.renders.unwrap().jobs.into_iter();
        jobs.map(|job| job.on_proxies).collect::<Vec<_>>()
    };
    // Those that render, and whose timeline is still there.
    assert_eq!(counts(Some(&nothing)), [Some(2), None, None]);
    assert_eq!(counts(Some(&BTreeSet::from(["j1".to_owned()]))), [None; 3]);
    assert_eq!(counts(None), [None; 3]);
}

#[test]
fn a_cut_link_loses_nothing() {
    // After the bin, the looks, the change itself, and the last sweep.
    for cut in 1..12 {
        let fault = format!("cut_after:{cut}");
        let mut case = Simulated::with(Some(&fault), vec![python()], Duration::from_secs(60));
        let shoot = Shoot::new(&mut case, 1);
        let before = case.world();
        if case.bridge().link_originals(&shoot.order(1)).is_ok() {
            continue;
        }
        // The next one, on a Resolve that works, ends the work.
        let mut next = Simulated::new();
        let left = case.world();
        next.change(&|world| *world = left.clone());
        let (outcomes, _) = link(&mut next, &shoot.order(1));
        assert!(
            matches!(outcomes[..], [Linked::Linked | Linked::Already]),
            "{cut}"
        );
        let mut expected = before;
        expected.projects[0].current_bin = next.world().projects[0].current_bin.clone();
        is_linked(&next, &expected, &shoot, 1);
    }
}
