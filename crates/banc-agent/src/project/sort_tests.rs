use std::time::Duration;

use super::*;

/// 2026-03-02, in days since 1970.
const MONDAY: i64 = 20_514;

fn stamp(date: i64) -> Stamp {
    let noon = Duration::from_secs(date as u64 * 24 * 3600 + 12 * 3600);
    Stamp {
        size: 10,
        modified: Some(SystemTime::UNIX_EPOCH + noon),
    }
}

fn dropped(name: &str, files: &[&str]) -> Dropped {
    Dropped {
        root: format!("/home/{name}").into(),
        name: (!name.is_empty()).then(|| name.to_owned()),
        is_disk: false,
        above: vec!["home".to_owned()],
        files: files
            .iter()
            .map(|f| ((*f).to_owned(), stamp(MONDAY)))
            .collect(),
    }
}

fn sorted(drops: &[Dropped]) -> Vec<Group> {
    let groups = sort(drops, &Days::default());
    // Never a file twice, never one forgotten.
    let mut found: Vec<_> = groups
        .iter()
        .flat_map(|group| group.files.clone())
        .collect();
    found.sort();
    let every = drops.iter().enumerate();
    let mut every: Vec<_> = every
        .flat_map(|(at, drop)| drop.files.keys().map(move |path| (at, path.clone())))
        .collect();
    every.sort();
    assert_eq!(found, every);
    for group in &groups {
        assert_eq!(group.bytes, 10 * group.files.len() as u64);
        assert!(group.kind.may_go().contains(&group.kind.proposed()));
    }
    groups
}

/// Kind, folder and number of files of each group.
fn seen(groups: &[Group]) -> Vec<(Kind, &str, usize)> {
    groups
        .iter()
        .map(|group| (group.kind, &*group.root, group.files.len()))
        .collect()
}

fn one(name: &str, files: &[&str]) -> Vec<(Kind, String, usize)> {
    let groups = sorted(&[dropped(name, files)]);
    let seen = seen(&groups).into_iter();
    seen.map(|(kind, root, n)| (kind, root.to_owned(), n))
        .collect()
}

#[test]
fn cards_are_known_by_the_folders_that_cameras_make() {
    for files in [
        // Sony, with the folder that it also makes for pictures.
        &[
            "PRIVATE/M4ROOT/CLIP/C0001.MP4",
            "PRIVATE/M4ROOT/CLIP/C0001M01.XML",
            "PRIVATE/M4ROOT/MEDIAPRO.XML",
            "PRIVATE/M4ROOT/THMBNL/C0001T01.JPG",
            "DCIM/100MSDCF/DSC0001.JPG",
            "AVF_INFO/AVIN0001.BNP",
        ][..],
        &["M4ROOT/CLIP/C0001.MP4"],
        &["PRIVATE/XDROOT/Clip/A.MXF"],
        &[
            "PRIVATE/AVCHD/BDMV/STREAM/00000.MTS",
            "PRIVATE/AVCHD/BDMV/INDEX.BDM",
        ],
        &["BPAV/CLPR/A_01/A_01.MP4"],
        &["Clip/C0001.MXF", "Sub/C0001S01.MXF", "MEDIAPRO.XML"],
        &[
            "CONTENTS/CLIP/0001.XML",
            "CONTENTS/VIDEO/0001.MXF",
            "CONTENTS/AUDIO/000100.MXF",
        ],
        &["CONTENTS/CLIPS001/A001C001.CRM"],
        // In any case.
        &["dcim/100GOPRO/GX010001.MP4", "dcim/100GOPRO/GX010001.THM"],
        // A folder that someone made on the card, without media of its own.
        &["DCIM/100CANON/MVI_0001.MP4", "LUTS/film.cube", "notes.txt"],
    ] {
        assert_eq!(
            one("CARD", files),
            [(Kind::Card, String::new(), files.len())],
            "{files:?}"
        );
    }
    // An application of macOS is no card.
    let app = one(
        "Outils",
        &[
            "Truc.app/Contents/MacOS/truc",
            "Truc.app/Contents/Info.plist",
        ],
    );
    assert_eq!(app, [(Kind::Other, String::new(), 2)]);
}

#[test]
fn cards_are_found_inside_a_bigger_folder() {
    let drops = [dropped(
        "Tournage",
        &[
            "J2/CamA/Carte 1/PRIVATE/M4ROOT/CLIP/C0001.MP4",
            "J2/CamA/Carte 2/PRIVATE/M4ROOT/CLIP/C0001.MP4",
            "J2/B-cam/DCIM/100CANON/MVI_0001.MP4",
            "J3/CamA/DCIM/100CANON/MVI_0001.MP4",
            "Son/J2/ZOOM0001.WAV",
            "Logos/client.png",
            "scenario.docx",
        ],
    )];
    let groups = sorted(&drops);
    let day_and_camera = |group: &Group| (group.day, group.camera.clone(), group.camera_known);
    assert_eq!(
        seen(&groups),
        [
            (Kind::Card, "J2/B-cam", 1),
            (Kind::Card, "J2/CamA/Carte 1", 1),
            (Kind::Card, "J2/CamA/Carte 2", 1),
            (Kind::Card, "J3/CamA", 1),
            (Kind::Sound, "", 1),
            (Kind::Image, "", 1),
            (Kind::Other, "", 1),
        ]
    );
    let said: Vec<_> = groups[..4].iter().map(day_and_camera).collect();
    let expected = [(2, "B"), (2, "A"), (2, "A"), (3, "A")];
    assert_eq!(
        said,
        expected.map(|(day, camera)| (day, camera.to_owned(), true))
    );
    assert!(groups[..4]
        .iter()
        .all(|group| group.day_from == DayFrom::Name));
    assert_eq!(
        groups[6].kind.proposed(),
        Goes::Nowhere,
        "asked, not decided"
    );
}

#[test]
fn a_card_mixed_with_other_things_is_no_whole_card() {
    // Someone copied a card into a folder of theirs. Only a whole card can
    // be formatted.
    for (files, expected) in [
        (
            &["DCIM/100CANON/MVI_0001.MP4", "Musiques/theme.mp3"][..],
            vec![(Kind::Rushes, "", 1), (Kind::Sound, "", 1)],
        ),
        (
            &["DCIM/100CANON/MVI_0001.MP4", "affiche.png"],
            vec![(Kind::Rushes, "", 1), (Kind::Image, "", 1)],
        ),
        (
            &["DCIM/100CANON/MVI_0001.MP4", "B/DCIM/100CANON/MVI_0001.MP4"],
            vec![(Kind::Card, "B", 1), (Kind::Rushes, "", 1)],
        ),
    ] {
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(kind, root, n)| (kind, root.to_owned(), n))
            .collect();
        assert_eq!(one("Sauvegarde", files), expected, "{files:?}");
    }
}

#[test]
fn a_piece_of_a_card_is_never_a_card() {
    for (name, above, files) in [
        (
            "CLIP",
            &["M4ROOT", "PRIVATE", "SONY"][..],
            &["C0001.MP4", "C0001M01.XML"][..],
        ),
        ("PRIVATE", &["SONY"], &["M4ROOT/CLIP/C0001.MP4"]),
        ("DCIM", &["EOS"], &["100CANON/film.MP4"]),
        // A clip dropped by itself.
        ("", &["100CANON", "DCIM", "EOS"], &["film.MP4"]),
    ] {
        let drop = Dropped {
            above: above.iter().map(|name| (*name).to_owned()).collect(),
            ..dropped(name, files)
        };
        let groups = sorted(&[drop]);
        assert_eq!(groups.len(), 1, "{name}");
        assert_eq!(groups[0].kind, Kind::Rushes, "{name}");
        assert_eq!(groups[0].guess, Some(Guess::Piece), "{name}");
        assert_eq!(groups[0].files.len(), files.len(), "{name}");
    }
}

#[test]
fn camera_formats_are_rushes_with_what_goes_with_them() {
    let drops = [dropped(
        "Images",
        &[
            "CamA/A001_01.braw",
            "CamA/A001_01.sidecar",
            "CamA/Proxy/A001_01.mp4",
            "CamA/ambiance.wav",
            "CamA/notes.txt",
            // Frames: each clip is a folder, with its sound.
            "CamB/plan1/plan1_0001.dng",
            "CamB/plan1/plan1_0002.dng",
            "CamB/plan1/plan1.wav",
            "CamB/plan2/plan2_0001.dng",
            // Two magazines.
            "RED/A001.RDM/A001_C001.RDC/A001_C001_001.R3D",
            "RED/A001.RDM/A001_C001.RDC/A001_C001.RMD",
            "RED/A002.RDM/A002_C001.RDC/A002_C001_001.R3D",
        ],
    )];
    let groups = sorted(&drops);
    assert_eq!(
        seen(&groups),
        [
            (Kind::Rushes, "CamA", 3),
            (Kind::Rushes, "CamB", 4),
            (Kind::Rushes, "RED/A001.RDM", 2),
            (Kind::Rushes, "RED/A002.RDM", 1),
            (Kind::Sound, "", 1),
            (Kind::Other, "", 1),
        ]
    );
    let guesses: Vec<_> = groups[..4].iter().map(|group| group.guess).collect();
    let format = Some(Guess::Format);
    assert_eq!(guesses, [format, format, None, None]);
}

#[test]
fn a_whole_disk_of_footage_is_a_card() {
    let files = ["A001_01.braw", "A001_01.sidecar", "Proxy/A001_01.mp4"];
    let disk = |files: &[&str]| Dropped {
        is_disk: true,
        ..dropped("BMPCC", files)
    };
    assert_eq!(seen(&sorted(&[disk(&files)])), [(Kind::Card, "", 3)]);
    // The same in a folder: the rest of the card may be elsewhere.
    assert_eq!(one("BMPCC", &files), [(Kind::Rushes, String::new(), 3)]);
    let groups = sorted(&[disk(&["a.braw", "Musique/b.mp3"])]);
    assert_eq!(seen(&groups), [(Kind::Rushes, "", 1), (Kind::Sound, "", 1)]);
    let groups = sorted(&[disk(&["export.mov"])]);
    assert_eq!(seen(&groups), [(Kind::Video, "", 1)]);
}

#[test]
fn a_video_that_may_be_a_rush_is_a_guess() {
    for (name, files, expected) in [
        ("Stock", &["ville.mp4", "Mer/plage.mov"][..], None),
        (
            "Vrac",
            &["C0001.MP4", "C0002.MP4", "interview.mp4"],
            Some(Guess::Files),
        ),
        (
            "Vrac",
            &["DJI_0001.MP4", "DJI_0001.SRT"],
            Some(Guess::Files),
        ),
        ("Vrac", &["A001C003_250101_R1AB.mov"], Some(Guess::Files)),
        ("Vrac", &["scene.MP4", "sceneM01.XML"], Some(Guess::Files)),
        ("Rushes client", &["un.mp4"], Some(Guess::Folder)),
        ("Jour 2", &["un.mp4"], Some(Guess::Folder)),
        ("Camp d'été", &["un.mp4"], None),
    ] {
        let groups = sorted(&[dropped(name, files)]);
        assert_eq!(groups.len(), 1, "{name} {files:?}");
        assert_eq!(groups[0].guess, expected, "{name} {files:?}");
        let kind = if expected.is_some() {
            Kind::Rushes
        } else {
            Kind::Video
        };
        assert_eq!(groups[0].kind, kind);
        // A person may say otherwise.
        assert!(groups[0].kind.may_go().contains(&Goes::Rushes));
        assert!(groups[0].kind.may_go().contains(&Goes::Media));
    }
}

#[test]
fn assets_of_several_drops_go_together_by_type() {
    let drops = [
        dropped("Musiques", &["Jazz/Thème.WAV", "a.mp3", "pochette.JPG"]),
        dropped("", &["b.aiff", "logo.svg", "LISEZMOI"]),
    ];
    let groups = sorted(&drops);
    assert_eq!(
        seen(&groups),
        [
            (Kind::Sound, "", 3),
            (Kind::Image, "", 2),
            (Kind::Other, "", 1)
        ]
    );
    assert_eq!(sorted(&[dropped("Vide", &[])]), []);
}

#[test]
fn the_folders_of_a_person_are_kept() {
    let assets = dropped("Musiques", &[]);
    let of =
        |drop: &Dropped, path: &str, folder: Folder| target(Layout::Classic, drop, path, folder);
    let audio = |path: &str| of(&assets, path, Folder::Audio).unwrap();
    assert_eq!(audio("a.wav"), "Audio/Musiques/a.wav");
    assert_eq!(audio("Jazz/a.wav"), "Audio/Musiques/Jazz/a.wav");
    // Already sorted by someone.
    assert_eq!(
        of(&dropped("audio", &[]), "a/b.wav", Folder::Audio).unwrap(),
        "Audio/a/b.wav"
    );
    assert_eq!(
        of(&dropped("Pack", &[]), "Audio/b.wav", Folder::Audio).unwrap(),
        "Audio/Pack/b.wav"
    );
    // By itself, or from the top of a disk.
    assert_eq!(
        of(&dropped("", &[]), "b.wav", Folder::Audio).unwrap(),
        "Audio/b.wav"
    );
    let disk = Dropped {
        is_disk: true,
        ..dropped("SANDISK", &[])
    };
    assert_eq!(
        of(&disk, "Jazz/b.wav", Folder::Audio).unwrap(),
        "Audio/Jazz/b.wav"
    );
    // Names that a system refuses, and accents written in two pieces.
    assert_eq!(
        audio("Prise: 2?/a|b.wav"),
        "Audio/Musiques/Prise_ 2_/a_b.wav"
    );
    assert_eq!(
        audio("Fin. /CON/aux.wav"),
        "Audio/Musiques/Fin/_CON/_aux.wav"
    );
    assert_eq!(audio("e\u{301}te\u{301}/a.wav"), "Audio/Musiques/été/a.wav");
    assert_eq!(
        of(&assets, "LISEZMOI", Folder::Media).unwrap(),
        "Media/Musiques/LISEZMOI"
    );
    let deep = vec!["d".repeat(120); 5].join("/");
    assert_eq!(of(&assets, &format!("{deep}/a.wav"), Folder::Audio), None);
}

/// Only a name puts a sound with the music, the voices or the effects.
#[test]
fn sounds_go_by_the_names_of_their_folders() {
    for (drop, path, expected) in [
        ("Musiques", "a.wav", "02_AUDIO/MUSIC/a.wav"),
        ("Musiques", "Jazz/a.wav", "02_AUDIO/MUSIC/Jazz/a.wav"),
        ("Pack", "SFX/portes/a.wav", "02_AUDIO/SFX/Pack/portes/a.wav"),
        ("Voix off", "a.wav", "02_AUDIO/VOICE/Voix off/a.wav"),
        ("02_AUDIO", "a.wav", "02_AUDIO/a.wav"),
        ("Audio", "Ambiances/a.wav", "02_AUDIO/Ambiances/a.wav"),
        // Two answers are none.
        ("Musiques", "Voix/a.wav", "02_AUDIO/Musiques/Voix/a.wav"),
        // The name of a file proves nothing.
        ("", "musique.wav", "02_AUDIO/musique.wav"),
    ] {
        let drop = dropped(drop, &[]);
        let found = target(Layout::Numbered, &drop, path, Folder::Audio);
        assert_eq!(found.as_deref(), Some(expected));
    }
    let logos = target(
        Layout::Numbered,
        &dropped("Logos", &[]),
        "a.png",
        Folder::Graphics,
    );
    assert_eq!(logos.as_deref(), Some("03_GRAPHICS/Logos/a.png"));
}

#[test]
fn days_and_cameras_that_names_say() {
    for (name, day) in [
        ("D03", Some(3)),
        ("j2", Some(2)),
        ("Jour 4", Some(4)),
        ("JOUR_12 - plage", Some(12)),
        ("2026-03-02 day05", Some(5)),
        ("Nikon D850", None),
        ("D0", None),
        ("Dossier", None),
        ("Journal", None),
        ("2 d", None),
    ] {
        assert_eq!(day_in(name), day, "{name}");
    }
    for (name, camera) in [
        ("CamA", Some("A")),
        ("cam_b", Some("B")),
        ("Caméra 2", Some("2")),
        ("came\u{301}ra C", Some("C")),
        ("B-Cam", Some("B")),
        ("CAM 01", Some("1")),
        ("Drone", Some("DRONE")),
        ("GoPro9", Some("GOPRO")),
        ("A001", Some("A")),
        ("b002_0312XY", Some("B")),
        ("C0001", None),
        ("Camp", None),
        ("Campagne", None),
        ("Cam", None),
        ("Musiques", None),
    ] {
        assert_eq!(camera_in(name).as_deref(), camera, "{name}");
    }
    // From the names of the clips, if they agree.
    let camera = |files: &[&str]| {
        let groups = sorted(&[dropped("Vrac", files)]);
        (groups[0].camera.clone(), groups[0].camera_known)
    };
    assert_eq!(
        camera(&["B001_C001.braw", "B001_C002.braw"]),
        ("B".to_owned(), true)
    );
    assert_eq!(
        camera(&["B001_C001.braw", "C002_C002.braw"]),
        ("A".to_owned(), false)
    );
    assert_eq!(
        camera(&["DCIM/100GOPRO/GX010001.MP4"]),
        ("GOPRO".to_owned(), true)
    );
}

/// The days said for cards of these dates.
fn days(dates: &[Option<i64>], days: &Days) -> Vec<(u16, DayFrom)> {
    let drops: Vec<_> = dates
        .iter()
        .map(|date| {
            let mut drop = dropped("X", &["DCIM/1/MVI_0001.MP4"]);
            for stamp_of in drop.files.values_mut() {
                *stamp_of = date.map_or(
                    Stamp {
                        size: 10,
                        modified: None,
                    },
                    stamp,
                );
            }
            drop
        })
        .collect();
    let groups = sort(&drops, days).into_iter();
    groups.map(|group| (group.day, group.day_from)).collect()
}

#[test]
fn days_follow_the_dates_and_what_the_project_has() {
    use DayFrom::{Dates, Nothing, Project};
    let dates = [
        Some(MONDAY + 4),
        Some(MONDAY),
        Some(MONDAY + 1),
        Some(MONDAY),
        None,
    ];
    let first = days(&dates, &Days::default());
    assert_eq!(
        first,
        [(3, Dates), (1, Dates), (2, Dates), (1, Dates), (1, Nothing)]
    );

    let known = Days {
        known: BTreeMap::from([(MONDAY, 2)]),
        last: Some(2),
    };
    let next = days(&[Some(MONDAY), Some(MONDAY + 7), Some(MONDAY - 1)], &known);
    assert_eq!(next, [(2, Project), (3, Dates), (2, Nothing)]);
    // Another workstation copied them: their dates are not known here.
    let theirs = Days {
        known: BTreeMap::new(),
        last: Some(4),
    };
    assert_eq!(days(&[Some(MONDAY)], &theirs), [(4, Nothing)]);
    // A camera whose clock was never set.
    assert_eq!(days(&[Some(3_652)], &Days::default()), [(1, Nothing)]);
}

#[test]
fn a_night_belongs_to_the_day_before() {
    let at = |hour: u64| Stamp {
        size: 1,
        modified: Some(
            SystemTime::UNIX_EPOCH + Duration::from_secs(MONDAY as u64 * 86_400 + hour * 3600),
        ),
    };
    assert_eq!(date_of(at(23)), Some(MONDAY));
    assert_eq!(date_of(at(24 + 2)), Some(MONDAY));
    assert_eq!(date_of(at(24 + 4)), Some(MONDAY + 1));
}
