use std::path::Path;
use std::time::{Duration, SystemTime};

use banc_proto::folders::Layout;
use banc_proto::proxies::{key_of_original, key_of_proxy};

use super::super::sort::{sort, Days, Dropped, Kind};
use super::*;

/// 2026-08-15, noon. The files of every sample have this date, unless their
/// line says another one.
const NOON: u64 = 1_786_795_200;

fn stamp(at: u64) -> Stamp {
    Stamp {
        size: 10,
        modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(at)),
    }
}

/// A listing of `samples/`: what the names must say, an empty line, then one
/// path per line. `banc list-card` writes such lines, with the size and the
/// date after a tab, which count for nothing here.
struct Sample {
    camera: Option<String>,
    date: Option<String>,
    files: Vec<String>,
    moved: BTreeMap<String, String>,
    unsure: Vec<String>,
}

impl Sample {
    fn read(id: &str) -> Self {
        Self::of(&Self::text(id))
    }

    fn text(id: &str) -> String {
        let samples = "src/project/cameras/samples";
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(samples)
            .join(format!("{id}.txt"));
        std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("a sample for {id}, {}: {error}", path.display()))
    }

    fn of(text: &str) -> Self {
        let (head, list) = text.split_once("\n\n").expect("an empty line");
        let said = |key: &str| {
            let mut lines = head.lines();
            lines.find_map(|line| Some(line.strip_prefix(key)?.trim().to_owned()))
        };
        let mut sample = Self {
            camera: said("camera:"),
            date: said("date:"),
            files: Vec::new(),
            moved: BTreeMap::new(),
            unsure: Vec::new(),
        };
        let unsure = list
            .lines()
            .filter_map(|line| line.strip_prefix(listing::UNSURE));
        sample.unsure.extend(unsure.map(str::to_owned));
        for line in list
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
        {
            let line = line.split('\t').next().unwrap();
            let path = line.split_once(" -> ").map_or(line, |(path, target)| {
                sample.moved.insert(path.to_owned(), target.to_owned());
                path
            });
            sample.files.push(path.to_owned());
        }
        sample
    }
}

fn camera(id: &str) -> &'static Camera {
    CAMERAS.iter().find(|camera| camera.id == id).unwrap()
}

/// What the command prints can be kept as a sample.
#[test]
fn a_listing_is_a_sample() {
    for camera in CAMERAS.iter() {
        let sample = Sample::read(&camera.id);
        let files = sample.files.iter();
        let listed = listing::write(files.map(|path| (path.clone(), stamp(NOON))).collect());
        let again = Sample::of(&listed);
        assert_eq!(again.camera, sample.camera, "{}", camera.id);
        assert_eq!((again.date, again.moved), (sample.date, sample.moved));
        assert_eq!(again.unsure, sample.unsure);
        assert_eq!(again.files.len(), sample.files.len());
    }
    let odd = listing::write(BTreeMap::from([("a\nb\tc.mov".to_owned(), stamp(NOON))]));
    assert!(odd.contains("a?b?c.mov\t10\t2026-08-15\n"), "{odd}");
}

/// Everything that `docs/cameras.md` asks of an entry.
#[test]
fn every_entry_says_where_it_comes_from() {
    let entries: Vec<serde_json::Map<String, serde_json::Value>> =
        serde_json::from_str(include_str!("cameras.json")).unwrap();
    assert_eq!(entries.len(), CAMERAS.len());
    const KNOWN: [&str; 13] = [
        "id",
        "name",
        "models",
        "source",
        "unconfirmed",
        "folders",
        "at_top",
        "called",
        "clips",
        "names",
        "labels",
        "companions",
        "proxies",
    ];
    let mut ids = BTreeSet::new();
    for entry in &entries {
        let text = |key: &str| entry.get(key).and_then(|value| value.as_str());
        let id = text("id").unwrap();
        assert!(ids.insert(id), "{id} twice");
        for key in ["source", "unconfirmed"] {
            assert!(text(key).is_some_and(|t| t.len() > 5), "{id}: {key}");
        }
        for key in entry.keys() {
            assert!(KNOWN.contains(&key.as_str()), "{id}: {key} is not a field");
        }
    }
}

#[test]
fn every_entry_reads_its_sample() {
    for camera in CAMERAS.iter() {
        let id = &camera.id;
        let sample = Sample::read(id);
        let drop = Dropped {
            root: "/media/card".into(),
            is_disk: true,
            files: sample
                .files
                .iter()
                .map(|path| (path.clone(), stamp(NOON)))
                .collect(),
            ..Dropped::default()
        };
        let groups = sort(std::slice::from_ref(&drop), &Days::default());
        assert_eq!(groups.len(), 1, "{id}: {groups:?}");
        assert_eq!(groups[0].kind, Kind::Card, "{id}");
        assert_eq!(
            groups[0].camera_known.then(|| groups[0].camera.clone()),
            sample.camera,
            "{id}"
        );

        let paths = || sample.files.iter().map(String::as_str);
        if !camera.names.is_empty() {
            assert_eq!(family_of(paths()).unwrap().id, *id);
        }
        let dates = paths().filter_map(|path| date_of(path, stamp(NOON)));
        let (year, month, day) = banc_backup::dates::civil(dates.min().unwrap());
        assert_eq!(
            Some(format!("{year}-{month:02}-{day:02}")),
            sample.date,
            "{id}"
        );

        let places = places(paths());
        assert_eq!(places.moved, sample.moved, "{id}");
        assert_eq!(places.unsure, sample.unsure, "{id}");
        // The team pairs each of them with the original that is there.
        let layout = Layout::Numbered;
        let there = |path: &str| format!("01_RUSHES/D01/CAM_A/CARD_01/{path}");
        let originals: BTreeSet<_> = paths()
            .filter(|path| !places.moved.contains_key(*path))
            .filter_map(|path| key_of_original(layout, &there(path)))
            .collect();
        for target in places.moved.values() {
            let key = key_of_proxy(layout, &there(target)).unwrap();
            assert!(originals.contains(&key), "{id}: {target}");
        }
    }
}

#[test]
fn names_say_what_the_camera_wrote() {
    let read = |name: &str| read_name(name).unwrap();
    let named = read("A001_08151512_C001");
    let date = named.date.unwrap();
    assert_eq!((named.reel, named.clip), (Some(1), Some(1)));
    assert_eq!((date.year, date.month, date.day), (None, 8, 15));
    assert_eq!(date.hour, Some(15));
    assert_eq!(read("b_0012c003_260815_010203_a12RJ").camera.unwrap(), "B");
    assert_eq!(read("AB0012C003_260815_010203_a12RJ").camera.unwrap(), "AB");
    assert_eq!(
        read("BMPCC_2016-08-15_1512_C0002").date.unwrap().year,
        Some(2016)
    );
    // No month 13: these digits are something else.
    assert!(read_name("A001_13151512_C001").is_none());
    for other in ["interview", "C001", "scene 4", "ville", "Café_C0001", ""] {
        assert!(read_name(other).is_none(), "{other}");
    }
    assert_eq!(letter_in("C0001"), None);
    assert_eq!(letter_in("b002_0312XY").as_deref(), Some("B"));
}

#[test]
fn the_date_of_a_clip_is_the_one_of_its_name() {
    let day = |text: &str| {
        let text = format!("{text}T000000Z");
        banc_backup::dates::parse(&text).unwrap() / 86_400
    };
    let at = |text: &str| stamp(banc_backup::dates::parse(text).unwrap() as u64);
    let clip = "A001_12312350_C001.braw";
    // The year is the nearest one, also over New Year's Eve.
    assert_eq!(date_of(clip, at("20270101T080000Z")), Some(day("20261231")));
    assert_eq!(date_of(clip, at("20261231T225000Z")), Some(day("20261231")));
    // Copied by something that did not keep the dates.
    assert_eq!(
        date_of("A001_08151512_C001.braw", at("20260901T120000Z")),
        Some(day("20260815"))
    );
    // The night goes with the day before.
    assert_eq!(
        date_of("A001_08160214_C003.braw", at("20260816T001400Z")),
        Some(day("20260815"))
    );
    // Without a date anywhere, nothing is invented.
    let never = Stamp {
        size: 1,
        modified: None,
    };
    assert_eq!(date_of(clip, never), None);
    assert_eq!(date_of("DJI_20000101000000_0001.MP4", never), None);
}

fn placed(files: &[&str]) -> Places {
    places(files.iter().copied())
}

#[test]
fn a_doubt_leaves_the_file_where_it_is() {
    // Two rushes would share one proxy.
    let two = placed(&["A001.braw", "A001.mov", "A001.mp4"]);
    assert_eq!(
        (two.moved.len(), two.unsure),
        (0, vec!["A001.mp4".to_owned()])
    );
    let two = placed(&["A001.braw", "A001.mov", "Proxy/A001.mp4"]);
    assert_eq!(two.unsure, ["Proxy/A001.mp4"]);
    // Two proxies would go to one place.
    let both = placed(&["A001.braw", "A001.mp4", "Proxy/A001.MP4"]);
    assert_eq!(both.moved.len(), 0);
    assert_eq!(both.unsure, ["A001.mp4", "Proxy/A001.MP4"]);
    // No original here, or a file that is no proxy.
    for files in [
        &["M4ROOT/SUB/C0001S03.MP4", "M4ROOT/CLIP/C0002.MP4"][..],
        &["interview.mov", "interview.mp4"],
        &["M4ROOT/CLIP/C0001.MP4", "M4ROOT/CLIP/C0001S03.MP4"],
        &["DCIM/1/GX010001.MP4", "DCIM/1/GL010001.LRV"],
        &["DCIM/1/DJI_0001.MP4", "DCIM/1/DJI_0001.LRF"],
    ] {
        assert_eq!(placed(files), Places::default(), "{files:?}");
    }
}

#[test]
fn a_folder_of_proxies_keeps_its_spelling() {
    let places = placed(&["a.braw", "b.braw", "proxy/a.mp4", "b.mp4"]);
    assert_eq!(places.of("b.mp4"), "proxy/b.mp4");
    assert_eq!(places.of("proxy/a.mp4"), "proxy/a.mp4");
}

/// No two files of a card at one place, whatever the names, and the same
/// answer whatever their order.
#[test]
fn every_file_of_a_card_has_its_own_place() {
    let folders = [
        "",
        "Proxy/",
        "proxy/",
        "Clip/",
        "Sub/",
        "1_PRXY/",
        "Clip/Proxy/",
    ];
    let names = ["A1", "a1", "A1S03", "A1_Proxy", "A1_proxys03"];
    let ends = ["mp4", "MP4", "braw", "mov", "nev"];
    let mut all = Vec::new();
    for folder in folders {
        for name in names {
            all.extend(ends.map(|end| format!("{folder}{name}.{end}")));
        }
    }
    for step in 1..60 {
        let mut some: Vec<&str> = all
            .iter()
            .skip(step % 7)
            .step_by(step)
            .map(|p| &**p)
            .collect();
        // On a card, two names never differ by their case only.
        let mut seen = BTreeSet::new();
        some.retain(|path| seen.insert(path.to_lowercase()));
        let places = placed(&some);
        let targets: BTreeSet<_> = some.iter().map(|p| places.of(p).to_lowercase()).collect();
        assert_eq!(targets.len(), some.len(), "{some:?}");
        some.reverse();
        assert_eq!(placed(&some).moved, places.moved);
    }
}

/// None of the cameras known today needs a prefix. The next one may.
#[test]
fn a_rule_may_have_a_prefix_on_both_sides() {
    let camera: Camera = serde_json::from_str(
        r#"{ "id": "x", "name": "X", "proxies": [{ "folder": "../Low", "prefix": "LRV_",
            "original_prefix": "VID_", "suffix": "-p", "extensions": ["mp4"],
            "originals": ["mov"] }] }"#,
    )
    .unwrap();
    let places = places_with(
        &[camera],
        &["High/VID_7.mov", "Low/lrv_7-P.mp4", "Low/LRV_.mp4"],
    );
    assert_eq!(
        places.moved,
        BTreeMap::from([(
            "Low/lrv_7-P.mp4".to_owned(),
            "High/Proxy/VID_7.mp4".to_owned()
        )])
    );
}

#[test]
fn a_pattern_that_means_nothing_is_refused() {
    for text in [
        "{reel}", "{reel:0}", "{lens:3}", "a*b", "{reel:3", "{any:+}",
    ] {
        assert!(Pattern::try_from(text.to_owned()).is_err(), "{text}");
    }
    assert_eq!(camera("dji").called, ["dji", "drone"]);
}
