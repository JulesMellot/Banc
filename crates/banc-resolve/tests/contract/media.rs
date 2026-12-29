//! A whole project read at once, and its clips given their copies: what an
//! ongoing project needs to come into Banc.

use std::fs;

use banc_resolve::bridge::ProxySwap;
use banc_resolve::fake::Media;
use banc_resolve::media::{Candidate, Compare, Comparing, Likeness, Pool, Used, TAG};
use banc_resolve::rushes::Place;
use serde_json::json;

use super::*;

contract!(
    everything_in_the_media_pool_is_listed,
    a_file_is_told_from_another_with_its_name,
    a_file_that_is_gone_is_known_by_what_resolve_remembers,
    what_cannot_be_compared,
    many_clips_are_replaced_at_once,
    one_clip_that_moves_among_many_is_found,
    a_clip_that_does_not_come_back_stops_the_others,
    a_proxy_follows_its_clip,
    a_proxy_may_be_left_behind,
    another_proxy_than_the_expected_one_is_left_alone,
    a_clip_without_its_file_gets_the_one_that_was_found,
);

fn place(project: &str) -> Place {
    Place {
        library: ours(),
        project: project.to_owned(),
    }
}

/// A folder with `files` clips, one after the other in one timeline.
struct Reel(tempfile::TempDir);

impl Reel {
    fn new(case: &mut dyn Case, count: usize) -> Self {
        let reel = Self(tempfile::tempdir().unwrap());
        case.change(&|world| {
            let project = world.open_new("p1", "Film");
            let mut items = Vec::new();
            for number in 0..count {
                let (id, name) = (format!("c{number}"), format!("{number}.mov"));
                Media::default()
                    .write(reel.0.path().join(&name).as_path())
                    .unwrap();
                Media::default()
                    .write(reel.0.path().join("copy").join(&name).as_path())
                    .unwrap();
                project.root.add_clip(&id, &name, Some(&reel.path(&name)));
                items.push(Some(id));
            }
            let items: Vec<_> = items.iter().map(Option::as_deref).collect();
            project.timelines = vec![
                showing("t1", "Film", &items),
                showing("t2", "Autre", &items),
            ];
            project.current_timeline = Some("t1".to_owned());
        });
        reel
    }

    fn path(&self, name: &str) -> String {
        self.0.path().join(name).to_str().unwrap().to_owned()
    }

    fn swaps(&self, count: usize) -> Vec<Replacement> {
        let swap = |number| Replacement {
            id: format!("c{number}"),
            from: self.path(&format!("{number}.mov")),
            to: self.path(&format!("copy/{number}.mov")),
            ..Replacement::default()
        };
        (0..count).map(swap).collect()
    }

    fn compare(&self, case: &mut dyn Case, file: &str, exact: bool) -> Likeness {
        let order = Compare {
            place: place("p1"),
            tag: TAG.to_owned(),
            files: vec![Candidate {
                clip: "c0".to_owned(),
                path: self.path("0.mov"),
                file: self.path(file).into(),
                exact,
            }],
        };
        let before = case.world();
        let answer = case.bridge().compare(&order).unwrap();
        assert_eq!(case.world(), before, "nothing stays in Resolve");
        match answer {
            Comparing::Compared { outcomes } if outcomes.len() == 1 => outcomes[0],
            other => panic!("{other:?}"),
        }
    }
}

fn everything_in_the_media_pool_is_listed(case: &mut dyn Case) {
    with_clips(case);
    case.change(&|world| {
        let project = &mut world.projects[0];
        project.root.clips[0].proxy = Some("/p/A001.mov".to_owned());
        project.root.bins[0].clips[0].linked_audio = vec!["/s/001.wav".to_owned()];
        project.root.add_clip("t", "Film", None);
        project.root.clips[1].timeline = Some("t1".to_owned());
        project.timelines = vec![showing("t1", "Film", &[None])];
    });
    let before = case.world();
    let Pool::Listed(mut media) = case.bridge().media(&place("p1")).unwrap() else {
        panic!("a list expected");
    };
    media.clips.sort_by(|a, b| a.id.cmp(&b.id));
    let used = |id: &str, name: &str, path: &str| Used {
        id: id.to_owned(),
        name: name.to_owned(),
        path: path.to_owned(),
        ..Used::default()
    };
    let expected = [
        Used {
            proxy: Some("/p/A001.mov".to_owned()),
            ..used("c1", "A001.mov", RUSH)
        },
        Used {
            sounds: vec!["/s/001.wav".to_owned()],
            ..used("c2", "theme.wav", r"C:\Users\lea\theme.wav")
        },
    ];
    assert_eq!(media.clips, expected);
    // The timeline is not one of them.
    assert_eq!(media.made, ["Montage"]);
    assert_eq!(media.timelines, 1);
    assert_eq!(case.world(), before);

    assert_eq!(
        case.bridge().media(&place("p2")).unwrap(),
        Pool::OtherProject
    );
    case.change(&|world| world.database = local());
    assert_eq!(
        case.bridge().media(&place("p1")).unwrap(),
        Pool::OtherLibrary
    );
}

fn a_file_is_told_from_another_with_its_name(case: &mut dyn Case) {
    let reel = Reel::new(case, 1);
    assert_eq!(reel.compare(case, "copy/0.mov", true), Likeness::Same);
    let small = Media {
        width: 1920,
        height: 1080,
        ..Media::default()
    };
    small.write(reel.path("small.mov").as_ref()).unwrap();
    assert_eq!(reel.compare(case, "small.mov", true), Likeness::Different);
    assert_eq!(reel.compare(case, "small.mov", false), Likeness::Same);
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
            start: "02:00:00:00".to_owned(),
            ..Media::default()
        },
    ] {
        other.write(reel.path("other.mov").as_ref()).unwrap();
        assert_eq!(reel.compare(case, "other.mov", false), Likeness::Different);
    }
}

fn a_file_that_is_gone_is_known_by_what_resolve_remembers(case: &mut dyn Case) {
    let reel = Reel::new(case, 1);
    fs::remove_file(reel.path("0.mov")).unwrap();
    let whole = json!({ "frames": 100, "fps": 25.0, "start": "01:00:00:00",
                        "width": 3840, "height": 2160 });
    for (remembered, expected) in [
        (whole, Likeness::Same),
        (json!({ "frames": 7, "fps": 25.0 }), Likeness::Different),
        // A still, or a sound: nothing against it, and no proof.
        (json!({ "fps": 25.0 }), Likeness::Unknown),
    ] {
        case.change(&|world| {
            world.projects[0].root.clips[0].remembered = Some(remembered.clone());
        });
        assert_eq!(reel.compare(case, "copy/0.mov", true), expected);
    }
}

fn what_cannot_be_compared(case: &mut dyn Case) {
    let reel = Reel::new(case, 1);
    case.change(&|world| world.bins_locked = true);
    assert_eq!(reel.compare(case, "copy/0.mov", true), Likeness::Refused);
    case.change(&|world| {
        world.bins_locked = false;
        world.unreadable = vec!["0.mov".to_owned()];
    });
    assert_eq!(reel.compare(case, "copy/0.mov", true), Likeness::Unreadable);
    case.change(&|world| world.projects[0].root.clips[0].path = Some("/x.mov".to_owned()));
    assert_eq!(reel.compare(case, "copy/0.mov", true), Likeness::Changed);
}

fn many_clips_are_replaced_at_once(case: &mut dyn Case) {
    let reel = Reel::new(case, 120);
    let before = case.world().projects[0].timelines.clone();
    let expected = tried(&[Swap::Replaced; 120]);
    assert_eq!(replace(case, "p1", &reel.swaps(120)), expected);
    let project = &case.world().projects[0];
    assert_eq!(project.timelines, before);
    for (clip, swap) in project.root.clips.iter().zip(reel.swaps(120)) {
        assert_eq!(clip.path.as_ref(), Some(&swap.to));
    }
}

/// The clips before it are replaced, it is back on its file, and those after
/// it are not tried: as if they had come one by one.
fn one_clip_that_moves_among_many_is_found(case: &mut dyn Case) {
    let reel = Reel::new(case, 20);
    case.change(&|world| {
        world.replace_fault = Some(ReplaceFault::Moves);
        world.fault_clip = Some("c10".to_owned());
    });
    let before = case.world().projects[0].timelines.clone();
    let mut expected = vec![Swap::Replaced; 10];
    expected.push(Swap::Undone);
    assert_eq!(replace(case, "p1", &reel.swaps(20)), tried(&expected));
    assert_eq!(case.world().projects[0].timelines, before);
    for (number, swap) in reel.swaps(20).into_iter().enumerate() {
        let path = if number < 10 { swap.to } else { swap.from };
        assert_eq!(path_of(case, number), path, "{number}");
    }
}

fn a_clip_that_does_not_come_back_stops_the_others(case: &mut dyn Case) {
    let reel = Reel::new(case, 20);
    case.change(&|world| {
        world.replace_fault = Some(ReplaceFault::LosesColor);
        world.fault_clip = Some("c10".to_owned());
        world.projects[0].root.clips[10].color = Some("Orange".to_owned());
    });
    let Replacing::Tried { outcomes } = replace(case, "p1", &reel.swaps(20)) else {
        panic!("outcomes expected");
    };
    assert_eq!(outcomes.len(), 11);
    assert_eq!(outcomes[10], Swap::NotUndone);
    for number in 10..20 {
        assert_eq!(path_of(case, number), reel.path(&format!("{number}.mov")));
    }
    // What is said of each clip is what became of it.
    for (number, outcome) in outcomes[..10].iter().enumerate() {
        let folder = match outcome {
            Swap::Replaced => "copy/",
            Swap::Refused => "",
            other => panic!("{other:?}"),
        };
        let path = reel.path(&format!("{folder}{number}.mov"));
        assert_eq!(path_of(case, number), path);
    }
}

fn with_proxy(case: &mut dyn Case, reel: &Reel) {
    for name in ["proxy.mov", "copy/Proxy/0.mov"] {
        Media::default().write(reel.path(name).as_ref()).unwrap();
    }
    case.change(&|world| {
        world.projects[0].root.clips[0].proxy = Some(reel.path("proxy.mov"));
    });
}

fn proxied(reel: &Reel, to: Option<&str>) -> Vec<Replacement> {
    let mut swaps = reel.swaps(1);
    swaps[0].proxy = Some(ProxySwap {
        from: reel.path("proxy.mov"),
        to: to.map(|to| reel.path(to)),
    });
    swaps
}

fn a_proxy_follows_its_clip(case: &mut dyn Case) {
    let reel = Reel::new(case, 1);
    with_proxy(case, &reel);
    let swap = proxied(&reel, Some("copy/Proxy/0.mov"));
    // Something moves: the clip gets its own proxy again.
    case.change(&|world| world.replace_fault = Some(ReplaceFault::Moves));
    let before = case.world().projects;
    assert_eq!(replace(case, "p1", &swap), tried(&[Swap::Undone]));
    assert_eq!(case.world().projects, before);

    case.change(&|world| world.replace_fault = None);
    assert_eq!(replace(case, "p1", &swap), tried(&[Swap::Replaced]));
    let clip = &case.world().projects[0].root.clips[0];
    assert_eq!(clip.path, Some(reel.path("copy/0.mov")));
    assert_eq!(clip.proxy, Some(reel.path("copy/Proxy/0.mov")));
}

fn a_proxy_may_be_left_behind(case: &mut dyn Case) {
    let reel = Reel::new(case, 1);
    with_proxy(case, &reel);
    let swap = proxied(&reel, None);
    assert_eq!(replace(case, "p1", &swap), tried(&[Swap::Replaced]));
    assert_eq!(path_of(case, 0), reel.path("copy/0.mov"));
}

fn another_proxy_than_the_expected_one_is_left_alone(case: &mut dyn Case) {
    let reel = Reel::new(case, 1);
    with_proxy(case, &reel);
    let swap = proxied(&reel, Some("copy/Proxy/0.mov"));
    fs::remove_file(reel.path("copy/Proxy/0.mov")).unwrap();
    assert_eq!(replace(case, "p1", &swap), tried(&[Swap::FileMissing]));
    case.change(&|world| {
        world.projects[0].root.clips[0].proxy = Some("/p/other.mov".to_owned());
    });
    let before = case.world();
    assert_eq!(replace(case, "p1", &swap), tried(&[Swap::Attached]));
    assert_eq!(case.world(), before);
}

fn a_clip_without_its_file_gets_the_one_that_was_found(case: &mut dyn Case) {
    let reel = Reel::new(case, 1);
    fs::remove_file(reel.path("0.mov")).unwrap();
    case.change(&|world| {
        world.projects[0].root.clips[0].remembered =
            Some(json!({ "frames": 100, "fps": 25.0, "start": "01:00:00:00" }));
    });
    let mut swap = reel.swaps(1);
    assert_eq!(replace(case, "p1", &swap), tried(&[Swap::FileMissing]));
    swap[0].offline = true;
    assert_eq!(replace(case, "p1", &swap), tried(&[Swap::Replaced]));
    assert_eq!(path_of(case, 0), reel.path("copy/0.mov"));
}

#[test]
fn a_comparison_that_was_cut_leaves_nothing_after_the_next() {
    let mut whole = Simulated::new();
    let reel = Reel::new(&mut whole, 1);
    assert_eq!(reel.compare(&mut whole, "copy/0.mov", true), Likeness::Same);
    let steps = whole.calls().len();
    for cut in 1..=steps {
        let mut case = simulated(&format!("cut_after:{cut}"));
        write(&case.file, &whole.world());
        let order = Compare {
            place: place("p1"),
            tag: TAG.to_owned(),
            files: vec![Candidate {
                clip: "c0".to_owned(),
                path: reel.path("0.mov"),
                file: reel.path("copy/0.mov").into(),
                exact: true,
            }],
        };
        case.bridge().compare(&order).unwrap_err();
        let mut next = Simulated::new();
        write(&next.file, &case.world());
        next.bridge().compare(&order).unwrap();
        assert_eq!(next.world(), whole.world(), "cut after {cut}");
    }
}

/// Reading every timeline is what costs: a handful of times for hundreds of
/// clips, and not once for each.
#[test]
#[ignore = "a measure, run by hand"]
fn how_long_five_hundred_clips_take() {
    for count in [50, 200, 500] {
        let mut case = Simulated::new();
        let reel = Reel::new(&mut case, count);
        let start = Instant::now();
        let outcomes = replace(&mut case, "p1", &reel.swaps(count));
        let Replacing::Tried { outcomes } = outcomes else {
            panic!("outcomes expected");
        };
        println!("{count}: {} in {:?}", outcomes.len(), start.elapsed());
    }
}
