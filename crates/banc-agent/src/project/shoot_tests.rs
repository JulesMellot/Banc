use std::time::{Duration, SystemTime};

use super::super::sort::{sort, Days};
use super::super::Stamp;
use super::*;

fn dropped(files: &[&str]) -> Dropped {
    // 2026-08-15, noon.
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_786_795_200);
    let stamp = Stamp {
        size: 10,
        modified: Some(at),
    };
    Dropped {
        root: "/media/card".into(),
        is_disk: true,
        files: files.iter().map(|p| ((*p).to_owned(), stamp)).collect(),
        ..Dropped::default()
    }
}

fn cameras(copied: &[(&str, &str)]) -> Cameras {
    let copied = copied.iter();
    let copied: Vec<_> = copied
        .map(|(family, camera)| (Some((*family).to_owned()), (*camera).to_owned()))
        .collect();
    Cameras {
        used: copied.iter().map(|(_, camera)| camera.clone()).collect(),
        copied,
    }
}

fn decided(drop: Dropped, days: &Days, cameras: &Cameras) -> Decision {
    let drops = [drop];
    decide(&drops, &sort(&drops, days), cameras)
}

const SONY: &[&str] = &[
    "PRIVATE/M4ROOT/CLIP/C0001.MP4",
    "PRIVATE/M4ROOT/SUB/C0001S03.MP4",
];

fn copies(decision: &Decision) -> Option<(u16, &str)> {
    match decision {
        Decision::Copy { day, camera, .. } => Some((*day, camera)),
        _ => None,
    }
}

fn asks(decision: Decision) -> Question {
    match decision {
        Decision::Ask { question, .. } => question,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_card_that_says_everything_is_copied_at_once() {
    let braw = ["B001_08151512_C001.braw", "B001_08151512_C001.mp4"];
    let decision = decided(dropped(&braw), &Days::default(), &cameras(&[]));
    assert_eq!(copies(&decision), Some((1, "B")));
    // Also with other cards here, the next day.
    let days = Days {
        known: [(20_679, 3)].into(),
        last: Some(3),
    };
    let decision = decided(dropped(&braw), &days, &cameras(&[("sony", "A")]));
    assert_eq!(copies(&decision), Some((4, "B")));
}

#[test]
fn the_camera_is_asked_only_when_nothing_tells_it() {
    let days = Days {
        known: [(20_680, 2)].into(),
        last: Some(2),
    };
    let decide = |copied: &[(&str, &str)]| decided(dropped(SONY), &days, &cameras(copied));
    // The first card of the project.
    assert_eq!(copies(&decide(&[])), Some((2, "A")));
    // A second camera of the same model gives the same names: the last one of
    // the family is only proposed, even when it is alone.
    let one = asks(decide(&[("sony", "B"), ("blackmagic", "A")]));
    assert_eq!((&*one.camera, one.camera_known), ("B", false));
    assert!(one.day_known && one.is_card);
    let two = asks(decide(&[("sony", "B"), ("sony", "C")]));
    assert_eq!((&*two.camera, two.camera_known), ("C", false));
    assert!(two.day_known && two.is_card);
    // Used by a colleague only: nothing is known of its family here.
    let theirs = Cameras {
        used: ["A".to_owned()].into(),
        copied: Vec::new(),
    };
    let theirs = asks(decided(dropped(SONY), &days, &theirs));
    assert_eq!((&*theirs.camera, theirs.camera_known), ("B", false));
    // Another family: a letter that nobody has.
    let other = asks(decide(&[("blackmagic", "A")]));
    assert_eq!((&*other.camera, other.camera_known), ("B", false));
}

#[test]
fn the_day_is_asked_when_the_project_has_rushes_and_no_date() {
    // Of another workstation.
    let days = Days {
        known: Default::default(),
        last: Some(5),
    };
    let question = asks(decided(dropped(SONY), &days, &cameras(&[("sony", "A")])));
    assert_eq!((question.day, question.day_known), (5, false));
}

#[test]
fn names_and_folders_that_tell_the_camera_ask_nothing() {
    let copied = [("sony", "A"), ("arri", "A"), ("gopro", "A")];
    for (files, camera) in [
        (&["C001R2AB/C001C003_260815_R2AB.mxf"][..], "C"),
        (
            &["B002_C001_0815AB.RDM/B002_C001_0815AB.RDC/B002_C001_0815AB_001.R3D"],
            "B",
        ),
        (&["DCIM/100GOPRO/GX010001.MP4"], "GOPRO"),
    ] {
        let decision = decided(dropped(files), &Days::default(), &cameras(&copied));
        let found = match &decision {
            Decision::Copy { camera, .. } => camera.as_str(),
            Decision::Ask { question, .. } if question.camera_known => &question.camera,
            other => panic!("{files:?}: {other:?}"),
        };
        assert_eq!(found, camera, "{files:?}");
    }
}

#[test]
fn a_card_copied_before_keeps_its_place() {
    let before = Some((3, "C".to_owned()));
    let copied = cameras(&[("sony", "A"), ("sony", "C")]);
    let decide = |files: &[&str]| decided(dropped(files), &Days::default(), &copied);
    let kept = as_before(decide(SONY), before.clone());
    assert_eq!(copies(&kept), Some((3, "C")));
    assert_eq!(as_before(decide(SONY), None), decide(SONY));
    let disk = as_before(decide(&["Documents/a.pdf"]), before);
    assert_eq!(disk, Decision::Choose);
}

#[test]
fn a_camera_that_banc_does_not_know_is_one_question() {
    let files = ["VIDEO/0001.MP4", "VIDEO/0002.MP4", "SETTINGS/x.bin"];
    let question = asks(decided(dropped(&files), &Days::default(), &cameras(&[])));
    assert!(!question.is_card);
    assert_eq!((question.files, question.bytes), (3, 30));
    // The same in a folder is no card.
    let folder = Dropped {
        is_disk: false,
        ..dropped(&files)
    };
    let decision = decided(folder, &Days::default(), &cameras(&[]));
    assert_eq!(decision, Decision::Choose);
    // Clips of a camera in a folder: only the person knows if it is whole.
    let folder = Dropped {
        is_disk: false,
        ..dropped(&["A001_08151512_C001.braw", "A001_08151530_C002.braw"])
    };
    let question = asks(decided(folder, &Days::default(), &cameras(&[])));
    assert!(!question.is_card);
    assert_eq!(
        (question.camera.as_str(), question.camera_known),
        ("A", true)
    );
}

#[test]
fn what_is_not_only_a_card_is_never_copied_at_once() {
    for files in [
        // The disk of someone, with a card in it.
        &["Films/holidays.mov", "DCIM/100CANON/MVI_0001.MP4"][..],
        &["holidays.mov", "A001_08151512_C001.braw"],
        &["Card 1/DCIM/a.mp4", "Card 2/DCIM/a.mp4"],
        &["Card/DCIM/a.mp4", "Music/song.wav"],
        // Nothing to film with.
        &["Documents/a.pdf", "Pictures/b.jpg"],
        &["Documents/a.pdf"],
    ] {
        let decision = decided(dropped(files), &Days::default(), &cameras(&[]));
        assert_eq!(decision, Decision::Choose, "{files:?}");
    }
}
