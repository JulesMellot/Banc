//! What is on the card, and whether all of it can be copied. Nothing is
//! written before this has the answer.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use banc_proto::project::valid_path;
use serde::Serialize;

use super::super::{is_clutter, Stamp};

/// `Rushes/D03/CamA`, or `None` for a day or a camera that cannot be.
///
/// Capitals only: two spellings of a camera would be one folder on macOS and
/// Windows, and two on Linux.
pub fn folder(day: u16, camera: &str) -> Option<String> {
    let valid = (1..=999).contains(&day)
        && (1..=8).contains(&camera.len())
        && camera.bytes().all(|c| c.is_ascii_alphanumeric());
    valid.then(|| format!("Rushes/D{day:02}/Cam{}", camera.to_ascii_uppercase()))
}

/// The bins of a folder made by [`folder`], in the Media Pool of Resolve:
/// `D03` then `CamA`. The only place that names them.
pub fn bins(folder: &str) -> Vec<String> {
    folder.split('/').skip(1).map(str::to_owned).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// A name that does not exist on the three systems.
    BadName,
    /// Two names of the card that differ only by their case.
    Twins,
    /// The project has another file at this place.
    Taken,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// On the card.
    pub path: String,
    pub kind: ProblemKind,
}

impl Problem {
    fn new(path: &str, kind: ProblemKind) -> Self {
        Self {
            path: path.to_owned(),
            kind,
        }
    }
}

/// The files of the source, by their path in it.
#[derive(Debug, Default, PartialEq)]
pub struct Card {
    pub files: BTreeMap<String, Stamp>,
    /// Hidden files and links. They are named to the person, who may know
    /// better.
    pub left_out: Vec<String>,
    pub problems: Vec<Problem>,
}

/// What macOS, Windows and Linux write by themselves on a card. Nobody
/// misses them.
fn is_from_the_system(name: &str) -> bool {
    const NAMES: [&str; 11] = [
        ".apdisk",
        ".DocumentRevisions-V100",
        ".DS_Store",
        ".fseventsd",
        ".Spotlight-V100",
        ".TemporaryItems",
        ".Trashes",
        "$RECYCLE.BIN",
        "desktop.ini",
        "System Volume Information",
        "Thumbs.db",
    ];
    name.starts_with("._")
        || name.starts_with(".Trash-")
        || NAMES.iter().any(|known| name.eq_ignore_ascii_case(known))
}

impl Card {
    /// Reads names, sizes and dates. `folder` is where the files would go: a
    /// path may be too long once there.
    pub fn read(source: &Path, folder: &str) -> io::Result<Self> {
        let mut card = Self::default();
        let mut folders = vec![(source.to_owned(), String::new())];
        while let Some((from, prefix)) = folders.pop() {
            for entry in fs::read_dir(&from)? {
                let entry = entry?;
                let name = entry.file_name();
                let shown = name.to_string_lossy();
                if is_from_the_system(&shown) {
                    continue;
                }
                let kind = entry.file_type()?;
                let path = format!("{prefix}{shown}");
                if is_clutter(&shown) || !(kind.is_file() || kind.is_dir()) {
                    card.left_out.push(path);
                } else if name.to_str().is_none() || !valid_path(&format!("{folder}/{path}")) {
                    card.problems
                        .push(Problem::new(&path, ProblemKind::BadName));
                } else if kind.is_dir() {
                    folders.push((entry.path(), format!("{path}/")));
                } else {
                    card.files.insert(path, Stamp::of(&entry.path())?);
                }
            }
        }
        card.left_out.sort();
        card.find_twins();
        Ok(card)
    }

    fn find_twins(&mut self) {
        // Of the folders too: `Clip/a.mov` and `CLIP/b.mov` are one folder
        // on two systems and two on the third.
        let mut seen: BTreeMap<String, &str> = BTreeMap::new();
        let mut twins = Vec::new();
        for path in self.files.keys() {
            let ends = path.match_indices('/').map(|(at, _)| at);
            for end in ends.chain([path.len()]) {
                let part = &path[..end];
                let first = seen.entry(part.to_lowercase()).or_insert(part);
                if *first != part && twins.last().map(String::as_str) != Some(part) {
                    twins.push(part.to_owned());
                }
            }
        }
        twins.sort();
        twins.dedup();
        let twins = twins
            .iter()
            .map(|path| Problem::new(path, ProblemKind::Twins));
        self.problems.extend(twins);
    }

    pub fn bytes(&self) -> u64 {
        self.files.values().map(|stamp| stamp.size).sum()
    }
}

/// The files of the project, by the lower case of their path: where the case
/// does not count, two files cannot differ by it.
#[derive(Debug, Default)]
pub struct Taken(BTreeMap<String, Vec<(String, u64)>>);

impl Taken {
    pub fn add(&mut self, path: &str, size: u64) {
        let places = self.0.entry(path.to_lowercase()).or_default();
        places.push((path.to_owned(), size));
    }

    /// The next name for another card of this camera: A, then A2, A3, where
    /// the project has nothing yet. `None` if it would be too long.
    pub fn next_camera(&self, day: u16, camera: &str) -> Option<String> {
        let camera = camera.to_ascii_uppercase();
        let name = camera.trim_end_matches(|c: char| c.is_ascii_digit());
        let number: u32 = camera[name.len()..].parse().unwrap_or(1);
        (number.checked_add(1)?..)
            .map(|number| format!("{name}{number}"))
            .map_while(|next| Some((folder(day, &next)?, next)))
            .find(|(folder, _)| !self.has_files_in(folder))
            .map(|(_, next)| next)
    }

    fn has_files_in(&self, folder: &str) -> bool {
        let start = format!("{}/", folder.to_lowercase());
        let mut from = self.0.range(start.clone()..);
        from.next()
            .is_some_and(|(path, _)| path.starts_with(&start))
    }

    /// The files of the card whose place holds something else for sure. The
    /// same size is only settled by reading both.
    pub fn problems(&self, card: &Card, folder: &str) -> Vec<Problem> {
        card.files
            .iter()
            .filter(|(path, stamp)| {
                let target = format!("{folder}/{path}");
                self.0.get(&target.to_lowercase()).is_some_and(|places| {
                    places
                        .iter()
                        .any(|(place, size)| *place != target || *size != stamp.size)
                })
            })
            .map(|(path, _)| Problem::new(path, ProblemKind::Taken))
            .collect()
    }
}

/// Whether a disk with this much space takes the copy, and what comes with
/// it: the system slows down on a full disk, and the metadata of the service
/// is often on the same one.
pub fn fits(needed: u64, available: u64) -> bool {
    const MARGIN: u64 = 256 * 1024 * 1024;
    needed == 0 || needed.saturating_add(needed / 100).saturating_add(MARGIN) <= available
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDER: &str = "Rushes/D03/CamA";

    fn card(paths: &[&str]) -> (tempfile::TempDir, Card) {
        let dir = tempfile::tempdir().unwrap();
        for path in paths {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"x").unwrap();
        }
        let card = Card::read(dir.path(), FOLDER).unwrap();
        (dir, card)
    }

    #[test]
    fn a_day_and_a_camera_make_a_folder() {
        assert_eq!(folder(3, "a").as_deref(), Some(FOLDER));
        assert_eq!(
            folder(120, "Drone").as_deref(),
            Some("Rushes/D120/CamDRONE")
        );
        for (day, camera) in [
            (0, "A"),
            (1000, "A"),
            (1, ""),
            (1, "../B"),
            (1, "É"),
            (1, "a b"),
        ] {
            assert_eq!(folder(day, camera), None, "{day} {camera}");
        }
    }

    #[test]
    fn what_a_system_left_is_ignored_and_other_hidden_files_are_named() {
        let (_dir, card) = card(&[
            "CLIP/A001.mov",
            "CLIP/._A001.mov",
            ".Trashes/501/old.mov",
            "System Volume Information/x",
            "Thumbs.db",
            ".camera/index.bin",
            "CLIP/~$notes.doc",
        ]);
        assert_eq!(card.files.keys().collect::<Vec<_>>(), ["CLIP/A001.mov"]);
        assert_eq!(card.left_out, [".camera", "CLIP/~$notes.doc"]);
        assert_eq!(card.problems, []);
    }

    #[test]
    fn names_that_a_system_refuses_are_found_first() {
        let deep = vec!["d".repeat(120); 4].join("/");
        let mut card = Card::default();
        assert!(valid_path(&deep), "fine on the card");
        assert!(!valid_path(&format!("{FOLDER}/{deep}/{}", "a".repeat(60))));
        for path in ["CLIP/a.mov", "Clip/b.mov", "CLIP/c.mov", "x.mov", "X.MOV"] {
            let stamp = Stamp {
                size: 1,
                modified: None,
            };
            card.files.insert(path.to_owned(), stamp);
        }
        card.find_twins();
        let twins = ["Clip", "x.mov"].map(|path| Problem::new(path, ProblemKind::Twins));
        assert_eq!(card.problems, twins);
    }

    #[test]
    fn a_place_already_taken_is_found_first() {
        let (_dir, card) = card(&["a.mov", "b.mov", "c.mov", "d.mov"]);
        let mut taken = Taken::default();
        taken.add("Rushes/D03/CamA/a.mov", 1);
        taken.add("Rushes/D03/CamA/b.mov", 2);
        taken.add("rushes/D03/CamA/c.mov", 1);
        taken.add("Rushes/D04/CamA/d.mov", 5);
        let problems = taken.problems(&card, FOLDER);
        let expected = ["b.mov", "c.mov"].map(|path| Problem::new(path, ProblemKind::Taken));
        assert_eq!(problems, expected);
    }

    #[test]
    fn another_card_of_the_same_camera_gets_the_next_free_name() {
        let mut taken = Taken::default();
        for camera in ["A", "A2", "a3", "A5", "B9", "B1", "DRONE"] {
            taken.add(&format!("Rushes/D03/Cam{camera}/CLIP/a.mov"), 1);
        }
        for (camera, next) in [
            ("A", Some("A4")),
            ("a2", Some("A4")),
            ("A5", Some("A6")),
            ("B", Some("B2")),
            ("B9", Some("B10")),
            ("Drone", Some("DRONE2")),
            // A camera that is a number.
            ("7", Some("8")),
            ("ABCDEFGH", None),
            ("99999999", None),
        ] {
            assert_eq!(taken.next_camera(3, camera).as_deref(), next, "{camera}");
        }
        assert_eq!(taken.next_camera(4, "A").as_deref(), Some("A2"));
    }

    #[test]
    fn a_disk_that_is_too_small_is_refused() {
        assert!(fits(0, 0), "everything is already here");
        assert!(!fits(1_000, 1_000));
        assert!(fits(1_000, 1 << 30));
        assert!(!fits(500_000_000_000, 504_000_000_000));
        assert!(fits(500_000_000_000, 506_000_000_000));
        assert!(!fits(u64::MAX, u64::MAX - 1));
    }
}
