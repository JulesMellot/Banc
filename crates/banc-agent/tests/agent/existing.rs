//! The files of a project begun without Banc, with a real server and two
//! workstations. The sources stay as they were in every test.

use std::collections::BTreeSet;

use banc_agent::project::consolidate::Options as Files;
use banc_agent::project::existing::{copy, plan, Options as Existing};
use banc_proto::existing::{Copied, End, Kind, Place, Plan, Request as Asked, Wanted, Why};

use super::*;

fn options() -> Existing {
    let short = Duration::from_millis(20);
    Existing {
        files: Files {
            settle: short,
            quiet: Duration::ZERO,
            ..Files::agreed()
        },
        sync: Options {
            settle: short,
            quiet: short,
            ..Options::default()
        },
    }
}

fn files(paths: &[&str]) -> Asked {
    let wanted = |path: &&str| Wanted {
        path: (*path).to_owned(),
        ..Wanted::default()
    };
    Asked {
        files: paths.iter().map(wanted).collect(),
        ..Asked::default()
    }
}

/// A disk with a project begun elsewhere.
struct Old {
    studio: Studio,
}

impl Old {
    async fn open() -> Self {
        let studio = Studio::open().await;
        studio.sync(0, false).await;
        Self { studio }
    }

    fn at(&self, path: &str) -> String {
        // Before the rest is added: it may not exist yet, and Windows keeps
        // the long form of what it does not find.
        let root = self.studio.dir.path().canonicalize().unwrap();
        let mut at = banc_platform::fs::plain_path(root);
        at.push("old");
        at.extend(path.split('/'));
        at.to_str().unwrap().to_owned()
    }

    fn put(&self, path: &str, content: &[u8]) -> String {
        let at = self.at(path);
        std::fs::create_dir_all(Path::new(&at).parent().unwrap()).unwrap();
        std::fs::write(&at, content).unwrap();
        at
    }

    fn plan(&self, asked: &Asked) -> Plan {
        plan(&self.studio.volume(0), &self.studio.project, asked).unwrap()
    }

    async fn try_copy(&self, asked: &Asked) -> Result<Vec<Copied>, String> {
        let socket = &self.studio.agents[0].socket;
        let volume = self.studio.volume(0);
        copy(
            socket,
            &volume,
            &self.studio.project,
            asked,
            &options(),
            |_| {},
        )
        .await
        .map_err(|error| error.code)
    }

    async fn copy(&self, asked: &Asked) -> Vec<End> {
        let copied = self.try_copy(asked).await.unwrap();
        copied.into_iter().map(|one| one.result).collect()
    }

    fn ready(&self, target: &str) -> End {
        let file: PathBuf = self.studio.file(0, target).components().collect();
        End::Ready {
            target: target.to_owned(),
            file: file.to_str().unwrap().to_owned(),
        }
    }

    fn cards(&self) -> Vec<String> {
        let folder = self.studio.file(0, "Rushes/D01/CamREPRISE");
        let entries = std::fs::read_dir(folder).into_iter().flatten();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

const CARD: &str = "Rushes/D01/CamREPRISE/Carte01";

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn each_file_goes_to_its_place_and_reaches_the_team() {
    let old = Old::open().await;
    let clip = old.put("SONY/PRIVATE/M4ROOT/CLIP/C0001.MP4", b"clip");
    old.put("SONY/PRIVATE/M4ROOT/CLIP/C0002.MP4", b"not used");
    let music = old.put("Sons/theme.wav", b"music");
    let stock = old.put("Stock/city.mov", b"stock");
    let proxy = old.put("Cache/C0001 proxy.mov", b"proxy");
    let notes = old.put("notes.xyz", b"?");
    let mut asked = files(&[&clip, &music, &stock, &notes, "/gone/voice.wav"]);
    asked.files.push(Wanted {
        path: proxy.clone(),
        proxy_of: Some(clip.clone()),
        at: None,
    });

    let shown = old.plan(&asked);
    let places: Vec<_> = shown.files.iter().map(|file| file.place.clone()).collect();
    let copied = |to, bytes| Place::Copy { to, bytes };
    let left = |reason| Place::Left { reason };
    let expected = [
        copied(Kind::Rushes, 4),
        copied(Kind::Audio, 5),
        copied(Kind::Video, 5),
        left(Why::UnknownType),
        Place::Missing,
        copied(Kind::Proxy, 5),
    ];
    assert_eq!(places, expected);
    assert_eq!((shown.count, shown.bytes, shown.fits), (5, 27, true));
    assert_eq!(shown.cards[0].folder, old.at("SONY"));
    assert_eq!((shown.cards[0].files, shown.cards[0].bytes), (2, 12));
    assert_eq!(shown.videos[0].folder, old.at("Stock"));
    // Looking writes nothing.
    assert_eq!(old.cards().len(), 0);

    let expected = [
        old.ready(&format!("{CARD}/PRIVATE/M4ROOT/CLIP/C0001.MP4")),
        old.ready("Audio/theme.wav"),
        old.ready("Media/city.mov"),
        End::Left {
            reason: Why::UnknownType,
        },
        End::Missing,
        old.ready(&format!("{CARD}/PRIVATE/M4ROOT/CLIP/Proxy/C0001 proxy.mov")),
    ];
    assert_eq!(old.copy(&asked).await, expected);
    // Asked again after a cut, it copies nothing more.
    assert_eq!(old.plan(&asked).bytes, 0);
    assert_eq!(old.copy(&asked).await, expected);
    assert_eq!(old.cards(), ["Carte01"]);
    assert_eq!(std::fs::read(&clip).unwrap(), b"clip");

    // The rushes stay on demand for the others.
    let (_, received, on_demand) = counts(&old.studio.sync(1, false).await);
    assert_eq!((received, on_demand), (3, 2));
    // No card of the project is told ready to be formatted, nor imported a
    // second time.
    let socket = &old.studio.agents[0].socket;
    let telling = banc_agent::project::ingest::Telling::Nothing;
    let volume = old.studio.volume(0);
    let cards = banc_agent::project::ingest::check(socket, &volume, "Film", telling)
        .await
        .unwrap();
    assert!(cards.is_empty(), "{cards:?}");
    nothing_for_resolve(&volume);
    // Nor by a notification, and nothing is written down as told.
    let news = banc_agent::project::ingest::Telling::News;
    let cards = banc_agent::project::ingest::check(socket, &volume, "Film", news)
        .await
        .unwrap();
    assert!(cards.is_empty(), "{cards:?}");
    old.studio.close().await;
}

/// The clips are in Resolve already: "Importer dans Resolve" has none to add,
/// and does not say that something waits.
fn nothing_for_resolve(volume: &std::path::Path) {
    let (cards, _) = banc_agent::project::ingest::ready(volume, "Film").unwrap();
    assert!(cards.is_empty(), "{cards:?}");
    let assets = banc_agent::project::ingest::ready_assets(volume, "Film").unwrap();
    assert!(assets.is_empty(), "{assets:?}");
    let private = volume.join("Film").join(banc_proto::project::LOCAL_DIR);
    let reports = private.join(banc_proto::project::INGESTS);
    assert!(reports.is_dir());
    assert!(!reports.join(banc_proto::project::ARRIVED).exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_person_says_which_videos_are_rushes() {
    let old = Old::open().await;
    let one = old.put("Interview/one.mov", b"one");
    let two = old.put("Rushs/two.mov", b"two");
    old.put("Interview/other.mov", b"not of this project");
    let mut asked = files(&[&one, &two]);
    let shown = old.plan(&asked);
    let guessed: Vec<_> = shown.videos.iter().map(|video| video.rushes).collect();
    assert_eq!(guessed, [false, true]);
    asked.rushes = Some(BTreeSet::from([old.at("Interview")]));
    let expected = [
        old.ready(&format!("{CARD}/one.mov")),
        old.ready("Media/two.mov"),
    ];
    assert_eq!(old.copy(&asked).await, expected);
    assert!(!old.studio.file(0, &format!("{CARD}/other.mov")).exists());
    old.studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn an_image_sequence_is_copied_with_all_its_images() {
    let old = Old::open().await;
    for (name, content) in [("a.01.dpx", b"1"), ("a.02.dpx", b"2"), ("b.01.dpx", b"3")] {
        old.put(&format!("Plans/{name}"), content);
    }
    let whole = old.at("Plans/a.[01-02].dpx");
    let cut = old.at("Plans/b.[01-02].dpx");
    let asked = files(&[&whole, &cut]);
    let expected = [
        old.ready(&format!("{CARD}/a.[01-02].dpx")),
        End::Left {
            reason: Why::PartOfSequence,
        },
    ];
    assert_eq!(old.copy(&asked).await, expected);
    assert_eq!(old.studio.read(0, &format!("{CARD}/a.02.dpx")), b"2");
    old.studio.close().await;
}

/// The memory of what was done stops at each step of the copy.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_cut_copy_goes_on_in_the_same_folder() {
    let old = Old::open().await;
    let clip = old.put("RED/A001.RDM/A001_C001.RDC/A001_C001_001.R3D", b"clip");
    old.put("RED/A001.RDM/A001_C002.RDC/A001_C002_001.R3D", b"other");
    let music = old.put("theme.wav", b"music");
    let asked = files(&[&clip, &music]);
    let expected = old.copy(&asked).await;
    let reports = old.studio.file(0, ".banc/ingest");
    let report = |entry: std::io::Result<std::fs::DirEntry>| {
        let path = entry.unwrap().path();
        path.extension()
            .is_some_and(|end| end == "jsonl")
            .then_some(path)
    };
    let report = std::fs::read_dir(reports)
        .unwrap()
        .find_map(report)
        .unwrap();
    let lines = std::fs::read_to_string(&report).unwrap();
    let lines: Vec<_> = lines.lines().collect();
    // The order, then one line per file, then its end.
    for kept in 2..lines.len() {
        std::fs::write(&report, lines[..kept].join("\n")).unwrap();
        std::fs::write(old.studio.file(0, ".banc/consolidation/copies.json"), b"").unwrap();
        assert_eq!(old.copy(&asked).await, expected, "{kept} lines");
        assert_eq!(old.cards(), ["Carte01"], "{kept} lines");
    }
    let audio = std::fs::read_dir(old.studio.file(0, "Audio")).unwrap();
    assert_eq!(audio.count(), 1);
    old.studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn nothing_is_copied_without_enough_space() {
    let old = Old::open().await;
    let large = old.at("large.wav");
    std::fs::create_dir_all(old.at("")).unwrap();
    let file = std::fs::File::create(&large).unwrap();
    // A file with a hole: larger than any disk, and empty on this one.
    let Ok(()) = file.set_len(8 << 40) else {
        eprintln!("this disk has no file of this size");
        return old.studio.close().await;
    };
    let small = old.put("small.wav", b"small");
    let asked = files(&[&small, &large]);
    let shown = old.plan(&asked);
    assert!(!shown.fits, "{shown:?}");
    assert_eq!(
        old.try_copy(&asked).await,
        Err("existing_no_space".to_owned())
    );
    assert!(!old.studio.file(0, "Audio/small.wav").exists());
    old.studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_file_found_elsewhere_takes_the_place_of_the_missing_one() {
    let old = Old::open().await;
    let found = old.put("Archive/theme.wav", b"music");
    let mut asked = files(&["/gone/theme.wav"]);
    asked.search = Some(old.at("Archive").into());
    let shown = old.plan(&asked);
    assert_eq!(shown.files[0].place, Place::Missing);
    let matches: Vec<_> = shown
        .matches
        .iter()
        .map(|one| (&*one.path, &*one.at))
        .collect();
    assert_eq!(matches, [("/gone/theme.wav", &*found)]);
    asked.files[0].at = Some(found);
    assert_eq!(old.copy(&asked).await, [old.ready("Audio/theme.wav")]);
    old.studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_file_of_banc_is_not_copied_from_banc() {
    let old = Old::open().await;
    let studio = &old.studio;
    studio.write(0, "Audio/here.wav", b"here");
    let volume = studio.volume(0);
    let other = volume.join("Autre/Rushes/D01/CamA/Carte01/A001.braw");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    std::fs::write(&other, b"rush").unwrap();
    let here = studio.file(0, "Audio/here.wav");
    let asked = files(&[here.to_str().unwrap(), other.to_str().unwrap()]);
    let expected = [
        End::Inside,
        End::Left {
            reason: Why::OtherProject,
        },
    ];
    assert_eq!(old.copy(&asked).await, expected);
    old.studio.close().await;
}
