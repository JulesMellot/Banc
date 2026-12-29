//! What people said of an export, in the timeline it came from.

use banc_resolve::fake::{Mark, Media, Montage, Project, ReviewFault, VideoTrack};
use banc_resolve::renders::{RenderStart, StartRender};
use banc_resolve::review::*;
use banc_resolve::rushes::Place;
use serde_json::json;

use super::*;

const FIRST: i64 = 90_000;

contract!(
    a_numbered_project_has_its_own_folder_of_drawings,
    a_review_is_added_then_taken_away,
    drawings_at_the_same_moment_go_one_above_the_other,
    a_marker_is_replaced_and_no_other,
    what_a_person_put_beside_a_drawing_stays,
    a_name_alone_proves_nothing,
    without_a_track_only_the_markers_come,
    a_timeline_that_someone_holds_takes_nothing,
    a_clip_that_moves_stops_everything,
    only_the_timeline_that_was_looked_at,
    the_drawings_are_no_source_and_show_in_no_render,
);

fn place() -> Place {
    Place {
        library: ours(),
        project: "p1".to_owned(),
    }
}

fn item(track: u32, start: i64, end: i64, clip: &str) -> Item {
    Item {
        track: TrackKind::Video,
        track_index: track,
        start: FIRST + start,
        end: FIRST + end,
        source_start: Some(0),
        source_end: Some(end - start - 1),
        clip: Some(clip.to_owned()),
    }
}

fn fill(project: &mut Project) {
    project.root.add_clip("c1", "A001.mov", Some(RUSH));
    for (key, value) in [
        ("timelineFrameRate", "25"),
        ("timelineResolutionWidth", "1920"),
        ("timelineResolutionHeight", "1080"),
    ] {
        project.settings.insert(key.to_owned(), value.to_owned());
    }
    project.timelines.push(Timeline {
        id: "t1".to_owned(),
        name: "Montage".to_owned(),
        items: vec![item(1, 0, 500, "c1"), item(2, 100, 200, "c1")],
    });
    project.current_timeline = Some("t1".to_owned());
    let theirs = Mark {
        color: "Blue".to_owned(),
        name: "Son".to_owned(),
        note: "À refaire".to_owned(),
        duration: 1,
        custom: String::new(),
    };
    let montage = Montage {
        start: FIRST,
        markers: [("40".to_owned(), theirs)].into(),
        tracks: Vec::new(),
    };
    project.montages.insert("t1".to_owned(), montage);
}

fn open(case: &mut dyn Case) {
    case.change(&|world| fill(world.open_new("p1", "Film")));
}

fn look(case: &mut dyn Case) -> Box<Shown> {
    match case.bridge().look_at_review(&place()).unwrap() {
        ReviewLook::Found(shown) => shown,
        other => panic!("{other:?}"),
    }
}

fn picture(comment: i64, start: i64) -> NewPicture {
    NewPicture {
        path: format!("/Volumes/Banc/Film/Graphics/Banc review/comment-{comment}-1920x1080.png")
            .into(),
        start,
        length: 50,
    }
}

fn marker(comment: i64, frame: i64) -> NewMarker {
    NewMarker {
        frame,
        color: "Red".to_owned(),
        name: "Lou".to_owned(),
        note: "\"Trop\" sombre\n$(x) {y}".to_owned(),
        custom: format!("{MARK}{comment}:0a"),
        instead: None,
    }
}

fn bins() -> Vec<String> {
    vec!["Graphics".to_owned(), "Banc review".to_owned()]
}

fn adding(case: &mut dyn Case, pictures: Vec<NewPicture>, markers: Vec<NewMarker>) -> Adding {
    let order = AddReview {
        place: place(),
        timeline: "t1".to_owned(),
        bins: bins(),
        pictures,
        markers,
    };
    case.bridge().add_review(&order).unwrap()
}

fn removing(case: &mut dyn Case) -> Clearing {
    let order = RemoveReview {
        place: place(),
        timeline: "t1".to_owned(),
        bins: bins(),
    };
    case.bridge().remove_review(&order).unwrap()
}

fn added(pictures: &[bool], markers: &[bool]) -> Adding {
    Adding::Added {
        pictures: pictures.to_vec(),
        markers: markers.to_vec(),
    }
}

/// The items of the timeline: track, start and clip.
fn items(case: &dyn Case) -> Vec<(u32, i64, i64)> {
    let world = case.world();
    let items = world.projects[0].timelines[0].items.iter();
    items
        .map(|item| (item.track_index, item.start - FIRST, item.end - FIRST))
        .collect()
}

fn a_review_is_added_then_taken_away(case: &mut dyn Case) {
    open(case);
    let before = case.world();
    let empty = look(case);
    assert_eq!((empty.start, empty.frames), (FIRST, 500));
    assert_eq!((&*empty.rate, &*empty.width), ("25", "1920"));
    assert_eq!((empty.markers.len(), &empty.markers[0].custom), (1, &None));
    assert_eq!((empty.tracks.len(), empty.pictures.len()), (0, 0));

    // The frame of someone else's marker is taken.
    let markers = vec![marker(1, 10), marker(2, 40)];
    let answer = adding(case, vec![picture(1, 10)], markers);
    assert_eq!(answer, added(&[true], &[true, false]));
    let shown = look(case);
    let there = Picture {
        name: "comment-1-1920x1080.png".to_owned(),
        start: 10,
        end: 60,
        ours: true,
    };
    assert_eq!(shown.pictures, [there]);
    assert_eq!(
        shown.tracks,
        [Track {
            enabled: true,
            others: 0
        }]
    );
    assert_eq!(shown.frames, 500);
    assert_eq!(shown.markers.len(), 2);
    assert_eq!(shown.markers[0].note, marker(1, 10).note);
    assert_eq!(shown.markers[0].custom, Some(marker(1, 10).custom));
    let observed = case.observe(super::renders(&BTreeSet::new()));
    assert_eq!(observed.review_shown.as_deref(), Some("Montage"));

    assert_eq!(removing(case), Clearing::Removed { kept: 0, left: 0 });
    let after = case.world();
    assert_eq!(after.projects[0].timelines, before.projects[0].timelines);
    let montage = |world: &World| world.projects[0].montages["t1"].markers.clone();
    assert_eq!(montage(&after), montage(&before));
    assert_eq!(after.projects[0].montages["t1"].tracks.len(), 2);
    assert_eq!(after.projects[0].root.clips.len(), 1);
    assert_eq!(after.projects[0].root.bins[0].bins, []);
    assert_eq!(
        case.observe(super::renders(&BTreeSet::new())).review_shown,
        None
    );
    // Nothing is left to do.
    assert_eq!(removing(case), Clearing::Removed { kept: 0, left: 0 });
}

fn a_numbered_project_has_its_own_folder_of_drawings(case: &mut dyn Case) {
    open(case);
    let before = case.world();
    let path = "/Volumes/Banc/Film/03_GRAPHICS/Banc review/comment-1-1920x1080.png".into();
    let bins = vec!["03_GRAPHICS".to_owned(), "Banc review".to_owned()];
    let order = AddReview {
        place: place(),
        timeline: "t1".to_owned(),
        bins: bins.clone(),
        pictures: vec![NewPicture {
            path,
            ..picture(1, 10)
        }],
        markers: Vec::new(),
    };
    let answer = case.bridge().add_review(&order).unwrap();
    assert_eq!(answer, added(&[true], &[]));
    assert!(look(case).pictures[0].ours);
    let observed = case.observe(super::renders(&BTreeSet::new()));
    assert_eq!(observed.review_shown.as_deref(), Some("Montage"));
    let order = RemoveReview {
        place: place(),
        timeline: "t1".to_owned(),
        bins,
    };
    let answer = case.bridge().remove_review(&order).unwrap();
    assert_eq!(answer, Clearing::Removed { kept: 0, left: 0 });
    let after = case.world();
    assert_eq!(after.projects[0].timelines, before.projects[0].timelines);
}

fn drawings_at_the_same_moment_go_one_above_the_other(case: &mut dyn Case) {
    open(case);
    let pictures = (1..=5).map(|comment| picture(comment, 10)).collect();
    let answer = adding(case, pictures, Vec::new());
    assert_eq!(answer, added(&[true, true, true, true, false], &[]));
    // Later, where there is room, on the first of them.
    assert_eq!(
        adding(case, vec![picture(6, 60)], Vec::new()),
        added(&[true], &[])
    );
    let expected = [
        (3, 10, 60),
        (4, 10, 60),
        (5, 10, 60),
        (6, 10, 60),
        (3, 60, 110),
    ];
    assert_eq!(items(case)[2..], expected);
    assert_eq!(removing(case), Clearing::Removed { kept: 0, left: 0 });
    assert_eq!(items(case).len(), 2);
}

fn a_marker_is_replaced_and_no_other(case: &mut dyn Case) {
    open(case);
    adding(case, Vec::new(), vec![marker(1, 10)]);
    let newer = NewMarker {
        color: "Green".to_owned(),
        custom: format!("{MARK}1:0b"),
        instead: Some(format!("{MARK}1:0a")),
        ..marker(1, 10)
    };
    assert_eq!(
        adding(case, Vec::new(), vec![newer.clone()]),
        added(&[], &[true])
    );
    // Not there any more.
    assert_eq!(
        adding(case, Vec::new(), vec![newer.clone()]),
        added(&[], &[false])
    );
    // Its new place is taken: the old one comes back.
    let taken = NewMarker {
        frame: 40,
        instead: Some(newer.custom.clone()),
        custom: format!("{MARK}1:0c"),
        ..newer
    };
    assert_eq!(adding(case, Vec::new(), vec![taken]), added(&[], &[false]));
    let markers = look(case).markers;
    assert_eq!(markers.len(), 2);
    assert_eq!((markers[0].frame, &*markers[0].color), (10, "Green"));
    assert_eq!((markers[1].frame, &*markers[1].color), (40, "Blue"));
}

fn what_a_person_put_beside_a_drawing_stays(case: &mut dyn Case) {
    open(case);
    adding(case, vec![picture(1, 10), picture(2, 200)], Vec::new());
    case.change(&|world| {
        let items = &mut world.projects[0].timelines[0].items;
        items.push(item(3, 300, 320, "c1"));
        // And a drawing on a track of theirs.
        items[3].track_index = 2;
    });
    let shown = look(case);
    assert_eq!(
        shown.tracks,
        [Track {
            enabled: true,
            others: 1
        }]
    );
    assert!(shown.pictures.iter().any(|one| !one.ours));
    assert_eq!(removing(case), Clearing::Removed { kept: 2, left: 0 });
    let left = [(1, 0, 500), (2, 100, 200), (2, 200, 250), (3, 300, 320)];
    assert_eq!(items(case), left);
}

fn a_name_alone_proves_nothing(case: &mut dyn Case) {
    open(case);
    case.change(&|world| {
        let project = &mut world.projects[0];
        project.timelines[0].items.push(item(3, 300, 320, "c1"));
        let names = ["Video 1", "Video 2", TRACK];
        let tracks = names.map(|name| VideoTrack {
            name: name.to_owned(),
            enabled: true,
        });
        project.montages.get_mut("t1").unwrap().tracks = tracks.into();
    });
    assert_eq!(look(case).tracks, []);
    adding(case, vec![picture(1, 10)], Vec::new());
    assert_eq!(items(case)[3], (4, 10, 60));
    assert_eq!(removing(case), Clearing::Removed { kept: 0, left: 0 });
    assert_eq!(items(case).last(), Some(&(3, 300, 320)));
    assert_eq!(
        case.world().projects[0].montages["t1"].tracks[2].name,
        TRACK
    );
}

fn without_a_track_only_the_markers_come(case: &mut dyn Case) {
    for fault in [ReviewFault::NoTrack, ReviewFault::Misplaced] {
        case.change(&|world| {
            world.projects.clear();
            world.review_fault = Some(fault);
        });
        open(case);
        let answer = adding(case, vec![picture(1, 10)], vec![marker(1, 10)]);
        assert_eq!(answer, added(&[false], &[true]), "{fault:?}");
        assert_eq!(items(case).len(), 2);
        assert_eq!(look(case).tracks, []);
    }
    case.change(&|world| {
        world.projects.clear();
        world.review_fault = None;
        world.bins_locked = true;
    });
    open(case);
    let answer = adding(case, vec![picture(1, 10)], vec![marker(1, 10)]);
    assert_eq!(answer, added(&[false], &[true]));
}

fn a_timeline_that_someone_holds_takes_nothing(case: &mut dyn Case) {
    open(case);
    case.change(&|world| world.review_fault = Some(ReviewFault::NoMarker));
    let answer = adding(case, Vec::new(), vec![marker(1, 10), marker(2, 20)]);
    assert_eq!(answer, added(&[], &[false, false]));
}

fn a_clip_that_moves_stops_everything(case: &mut dyn Case) {
    open(case);
    case.change(&|world| world.review_fault = Some(ReviewFault::MovesAClip));
    let answer = adding(case, vec![picture(1, 10)], vec![marker(1, 10)]);
    assert_eq!(answer, Adding::NotUndone);
    assert_eq!(look(case).markers.len(), 1);
    assert_eq!(items(case).len(), 2);
}

fn only_the_timeline_that_was_looked_at(case: &mut dyn Case) {
    open(case);
    let before = case.world();
    case.change(&|world| world.projects[0].current_timeline = None);
    assert_eq!(
        case.bridge().look_at_review(&place()).unwrap(),
        ReviewLook::NoTimeline
    );
    assert_eq!(
        adding(case, Vec::new(), vec![marker(1, 1)]),
        Adding::NoTimeline
    );
    case.change(&|world| {
        let id = "t2".to_owned();
        world.projects[0].timelines.push(Timeline {
            id: id.clone(),
            ..timeline()
        });
        world.projects[0].current_timeline = Some(id);
    });
    assert_eq!(
        adding(case, Vec::new(), vec![marker(1, 1)]),
        Adding::OtherTimeline
    );
    assert_eq!(removing(case), Clearing::OtherTimeline);
    case.change(&|world| world.current_project = None);
    assert_eq!(removing(case), Clearing::OtherProject);
    case.change(&|world| world.database.name = "autre".to_owned());
    assert_eq!(removing(case), Clearing::OtherLibrary);
    let after = case.world();
    assert_eq!(
        after.projects[0].montages["t1"].markers,
        before.projects[0].montages["t1"].markers
    );
}

fn the_drawings_are_no_source_and_show_in_no_render(case: &mut dyn Case) {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("A001.mov");
    Media::default().write(&media).unwrap();
    open(case);
    adding(case, vec![picture(1, 10), picture(2, 200)], Vec::new());
    let Sourced::Timeline(sources) = sources(case, "p1") else {
        panic!("a timeline is open");
    };
    assert_eq!(sources.paths, [RUSH]);

    case.change(&|world| {
        world.presets.insert("ProRes".to_owned(), json!({}));
        let mut copy = world.projects[0].clone();
        copy.id = "temp".to_owned();
        copy.name = "Banc render 1".to_owned();
        copy.root.clips[0].path = Some(media.to_string_lossy().into_owned());
        // Someone put a clip beside the first drawing.
        copy.timelines[0].items.push(item(3, 300, 320, "c1"));
        copy.timelines[0].items.push(item(4, 0, 10, "review-3"));
        let third = picture(3, 0).path;
        copy.root.add_clip("review-3", "3.png", third.to_str());
        world.projects.push(copy);
        world.current_project = Some("temp".to_owned());
    });
    let order = StartRender {
        place: Place {
            library: ours(),
            project: "temp".to_owned(),
        },
        timeline: "Montage".to_owned(),
        preset: "ProRes".to_owned(),
        folder: dir.path().to_owned(),
        file: "Film v1".to_owned(),
        reload: false,
    };
    case.change(&|world| world.review_fault = None);
    let started = case.bridge().start_render(&order).unwrap();
    assert!(
        matches!(started, RenderStart::Started { .. }),
        "{started:?}"
    );
    let world = case.world();
    let project = &world.projects[1];
    let enabled: Vec<_> = project.montages["t1"]
        .tracks
        .iter()
        .map(|t| t.enabled)
        .collect();
    assert_eq!(enabled, [true, true, true, false]);
    let on_third = project.timelines[0]
        .items
        .iter()
        .filter(|i| i.track_index == 3);
    assert_eq!(on_third.count(), 1);
}
