//! What is on the card, and whether all of it can be copied. Nothing is
//! written before this has the answer.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use banc_blobs::Hash;
use banc_proto::folders::{Folder, Layout};
use banc_proto::project::{valid_path, Class};
use serde::{Deserialize, Serialize};

use super::super::cameras::{self, Places};
use super::super::{is_clutter, Stamp};

/// Of a clip. Cards have small files in common: indexes, settings.
const CLIP: u64 = 1024 * 1024;

/// A path in `folder`, without it. The case does not count.
fn below<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let start = path.get(..folder.len())?;
    let rest = path.get(folder.len()..)?.strip_prefix('/')?;
    start.eq_ignore_ascii_case(folder).then_some(rest)
}

/// The folder of a new card: `01_RUSHES/D03/CAM_A/CARD_02`. `used` is every path
/// known, of files and of folders. A number is never given twice, not even
/// one that was skipped: its files may be on their way from another
/// workstation. `None` after the last one.
pub fn next_card<'a>(
    layout: Layout,
    camera: &str,
    used: impl IntoIterator<Item = &'a str>,
) -> Option<String> {
    let numbers = used
        .into_iter()
        .filter_map(|path| layout.card_number(below(path, camera)?.split('/').next()?));
    let next = numbers.max().unwrap_or(0) + 1;
    Some(format!("{camera}/{}", layout.card(next)?))
}

/// The folder of the card that a file belongs to, and its path in it. A file
/// right under the camera was copied by an older version of Banc.
pub fn card_of<'a>(layout: Layout, camera: &str, path: &'a str) -> Option<(&'a str, &'a str)> {
    if !path.starts_with(camera) {
        return None;
    }
    let inside = below(path, camera)?;
    match inside.split_once('/') {
        Some((name, file)) if layout.card_number(name).is_some() => {
            Some((&path[..camera.len() + 1 + name.len()], file))
        }
        _ => Some((&path[..camera.len()], inside)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// A name that does not exist on the three systems.
    BadName,
    /// Two names of the card that differ only by their case.
    Twins,
    /// The project has another file at this place.
    Taken,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Card {
    pub files: BTreeMap<String, Stamp>,
    /// Hidden files and links. They are named to the person, who may know
    /// better.
    pub left_out: Vec<String>,
    pub problems: Vec<Problem>,
    /// The proxies of the camera go where Resolve finds them.
    pub places: Places,
}

/// What macOS, Windows and Linux write by themselves on a card. Nobody
/// misses them.
pub(in super::super) fn is_from_the_system(name: &str) -> bool {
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
    /// Reads names, sizes and dates. `folder` is the one of the camera: a
    /// path may be too long once there. [`Card::misplaced`] looks again once
    /// the folder of the card is known.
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

    /// The same for these files of the source and no other. One that is gone,
    /// or a link, is an error.
    pub fn of(source: &Path, folder: &str, only: &BTreeSet<String>) -> io::Result<Self> {
        let mut card = Self::default();
        for path in only {
            if valid_path(&format!("{folder}/{path}")) {
                let file = super::on_disk(source, path);
                card.files.insert(path.clone(), Stamp::of(&file)?);
            } else {
                card.problems.push(Problem::new(path, ProblemKind::BadName));
            }
        }
        card.find_twins();
        Ok(card)
    }

    /// Puts the proxies that the camera made beside their originals.
    pub fn arranged(mut self) -> Self {
        self.places = cameras::places(self.files.keys().map(String::as_str));
        self
    }

    /// The place of a file, in the folder of the card.
    pub fn place<'a>(&'a self, path: &'a str) -> &'a str {
        self.places.of(path)
    }

    /// The card as this folder has it: older versions of Banc left each proxy
    /// where the camera had put it, and it does not come twice.
    pub fn as_in(&self, held: &Held) -> Cow<'_, Self> {
        let stays = |path: &String| held.files.contains_key(path);
        if !self.places.moved.keys().any(stays) {
            return Cow::Borrowed(self);
        }
        let mut card = self.clone();
        let paths: Vec<&str> = self.files.keys().map(String::as_str).collect();
        card.places.moved.retain(|path, _| !stays(path));
        card.places.separate(&paths);
        Cow::Owned(card)
    }

    /// Whether the source still has the same files.
    pub fn is_still(&self, other: &Self) -> bool {
        (&self.files, &self.left_out, &self.problems)
            == (&other.files, &other.left_out, &other.problems)
    }

    /// The files whose path is too long in this folder.
    pub fn misplaced(&self, folder: &str) -> Vec<Problem> {
        let paths = self.files.keys();
        paths
            .filter(|path| !valid_path(&format!("{folder}/{}", self.place(path))))
            .map(|path| Problem::new(path, ProblemKind::BadName))
            .collect()
    }

    /// What tells this list of files, sizes and dates from any other.
    /// `None` for a date that cannot be written.
    pub fn mark(&self) -> Option<Hash> {
        let list = serde_json::to_vec(&self.files).ok()?;
        Some(Hash::of(&list))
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

    /// The proxies that the camera made come first: an editor can start with
    /// them while the rushes are copied. Then by name.
    pub fn in_order(&self) -> Vec<(&String, Stamp)> {
        let mut files: Vec<_> = self.files.iter().map(|(path, at)| (path, *at)).collect();
        files.sort_by_key(|(path, _)| !is_proxy(self.place(path)));
        files
    }

    pub fn proxies(&self) -> usize {
        let places = self.files.keys().map(|path| self.place(path));
        places.filter(|path| is_proxy(path)).count()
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

    /// Whether a file of the card has its place under another spelling:
    /// `carte01` and `Carte01` are two folders on Linux only.
    pub fn has_twins(&self, card: &Card, folder: &str) -> bool {
        card.files.keys().any(|path| {
            let target = format!("{folder}/{}", card.place(path));
            let places = self.0.get(&target.to_lowercase());
            places.is_some_and(|places| places.iter().any(|(place, _)| *place != target))
        })
    }

    /// The files of the card whose place holds something else for sure. The
    /// same size is only settled by reading both.
    pub fn problems(&self, card: &Card, folder: &str) -> Vec<Problem> {
        card.files
            .iter()
            .filter(|(path, stamp)| {
                let target = format!("{folder}/{}", card.place(path));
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

/// A file of a card, as it was copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Known {
    pub size: u64,
    /// `None` for a file that only the disk knows.
    pub hash: Option<Hash>,
}

/// What a folder of the project has of a card.
#[derive(Debug, Default)]
pub struct Held {
    pub files: BTreeMap<String, Known>,
    /// A report says that the card had this very list of files.
    pub same_list: bool,
    /// Older versions of Banc put several cards in it.
    pub shared: bool,
    /// Two workstations gave this folder to two cards.
    pub disputed: bool,
}

impl Held {
    /// The sources come from the surest: what the first one says of a file
    /// stays.
    pub fn add(&mut self, path: &str, known: Known) {
        let first = self.files.entry(path.to_owned()).or_insert(known);
        let differs = |(one, other)| one != other;
        self.disputed |= first.hash.zip(known.hash).is_some_and(differs);
    }

    /// The files of the card that this folder has too, by their path on it.
    pub fn common<'a>(&'a self, card: &'a Card) -> impl Iterator<Item = (&'a String, Known)> {
        let paths = card.files.keys();
        paths.filter_map(|path| Some((path, *self.files.get(card.place(path))?)))
    }

    /// Whether this can be a copy of the card, whole or cut. Their contents
    /// are still to be compared. In doubt it is another card: a copy too many
    /// costs space, and two cards in one folder cannot be told apart again.
    pub fn may_be_of(&self, card: &Card) -> bool {
        let same_size = |(path, known): (&String, Known)| card.files[path].size == known.size;
        if self.disputed || !self.common(card).all(same_size) {
            return false;
        }
        let places: BTreeSet<&str> = card.files.keys().map(|path| card.place(path)).collect();
        if places.iter().all(|path| self.files.contains_key(*path)) {
            return true;
        }
        // Banc makes proxies too, beside the rushes.
        let foreign = self
            .files
            .keys()
            .any(|path| !places.contains(path.as_str()) && class_of_rush(path) != Class::Proxy);
        if foreign {
            return self.shared && self.same_list;
        }
        self.same_list || self.common(card).any(|(_, known)| known.size >= CLIP)
    }
}

/// Of a path in a card. The same in every layout.
fn class_of_rush(path: &str) -> Class {
    let layout = Layout::default();
    layout.class_of(&format!("{}/{path}", layout.folder(Folder::Rushes)))
}

/// Known by the structure, not by the brand: in a folder `Proxy` of the card.
pub fn is_proxy(path: &str) -> bool {
    class_of_rush(path) == Class::Proxy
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
    fn each_card_gets_the_next_number() {
        let next = |used: &[&str]| next_card(Layout::Classic, FOLDER, used.iter().copied());
        assert_eq!(next(&[]).as_deref(), Some("Rushes/D03/CamA/Carte01"));
        for (used, number) in [
            // Copied by an older version of Banc.
            (&["Rushes/D03/CamA/CLIP/a.mov"][..], "01"),
            (&["Rushes/D03/CamA/Carte01/CLIP/a.mov"], "02"),
            // A folder alone, in another case.
            (&["rushes/d03/cama/CARTE01"], "02"),
            // Never a number that was skipped: it was used.
            (
                &["Rushes/D03/CamA/Carte04/a", "Rushes/D03/CamA/Carte02/a"],
                "05",
            ),
            (&["Rushes/D03/CamA/Carte99/a"], "100"),
            (&["Rushes/D03/CamA/Carte7/a"], "08"),
            // Another day, another camera, and what is not a number.
            (
                &[
                    "Rushes/D04/CamA/Carte05/a",
                    "Rushes/D03/CamB/Carte05/a",
                    "Rushes/D03/CamA2/Carte05/a",
                    "Rushes/D03/CamA/Carte/a",
                    "Rushes/D03/CamA/Carte+5/a",
                    "Rushes/D03/CamA/Carte05b/a",
                    "Rushes/D03/CamA/Carte20261224/a",
                    "Rushes/D03/CamA/CLIP/Carte05/a",
                    "Rushes/D03/CamAé",
                    "Rushes/D03/CamA/Carté5/a",
                ],
                "01",
            ),
        ] {
            let expected = format!("{FOLDER}/Carte{number}");
            assert_eq!(next(used), Some(expected), "{used:?}");
        }
        assert_eq!(next(&["Rushes/D03/CamA/Carte999/a"]), None);
    }

    #[test]
    fn a_file_belongs_to_its_card_or_to_the_camera() {
        for (path, expected) in [
            (
                "Rushes/D03/CamA/Carte02/CLIP/a.mov",
                Some(("Rushes/D03/CamA/Carte02", "CLIP/a.mov")),
            ),
            ("Rushes/D03/CamA/CLIP/a.mov", Some((FOLDER, "CLIP/a.mov"))),
            ("Rushes/D03/CamA/Carte02", Some((FOLDER, "Carte02"))),
            ("Rushes/D03/CamA2/a.mov", None),
            // Another folder where the case counts.
            ("rushes/D03/CamA/Carte02/a.mov", None),
        ] {
            assert_eq!(card_of(Layout::Classic, FOLDER, path), expected, "{path}");
        }
    }

    #[test]
    fn the_cards_of_the_numbered_folders() {
        let camera = "01_RUSHES/D03/CAM_A";
        let next = |used: &[&str]| next_card(Layout::Numbered, camera, used.iter().copied());
        assert_eq!(next(&[]).unwrap(), "01_RUSHES/D03/CAM_A/CARD_01");
        // Not one of ours: a card copied by hand has its own name.
        assert_eq!(
            next(&["01_RUSHES/D03/CAM_A/Carte07/a"]).unwrap(),
            "01_RUSHES/D03/CAM_A/CARD_01"
        );
        assert_eq!(
            next(&["01_rushes/D03/cam_a/card_02/a"]).unwrap(),
            "01_RUSHES/D03/CAM_A/CARD_03"
        );
        let path = "01_RUSHES/D03/CAM_A/CARD_02/CLIP/a.mov";
        assert_eq!(
            card_of(Layout::Numbered, camera, path),
            Some(("01_RUSHES/D03/CAM_A/CARD_02", "CLIP/a.mov"))
        );
    }

    #[test]
    fn a_folder_is_taken_for_the_card_only_without_a_doubt() {
        let stamp = |size| Stamp {
            size,
            modified: None,
        };
        let mut card = Card::default();
        for (path, size) in [("a.mov", CLIP), ("b.mov", CLIP), ("x.xml", 9)] {
            card.files.insert(path.to_owned(), stamp(size));
        }
        let copy = |files: &[(&str, u64)]| {
            let mut copy = Held::default();
            for (path, size) in files {
                let hash = None;
                copy.add(path, Known { size: *size, hash });
            }
            copy
        };
        let (a, b, x) = (("a.mov", CLIP), ("b.mov", CLIP), ("x.xml", 9));
        let other = ("z.mov", CLIP);
        for (files, expected, listed) in [
            // Whole, with the proxies made since, or with more than that.
            (&[a, b, x][..], true, true),
            (&[a, b, x, ("Proxy/a.mov", 1)], true, true),
            (&[a, b, x, other], true, true),
            // Cut. A small file proves nothing by itself.
            (&[a], true, true),
            (&[a, ("Proxy/a.mov", 1)], true, true),
            (&[x], false, true),
            (&[], false, true),
            // Another card, that has files in common with this one.
            (&[x, other], false, false),
            (&[a, other], false, false),
            (&[a, b, ("x.xml", 8)], false, false),
        ] {
            let mut copy = copy(files);
            assert_eq!(copy.may_be_of(&card), expected, "{files:?}");
            copy.same_list = true;
            assert_eq!(copy.may_be_of(&card), listed, "{files:?} with a report");
        }
        // Several cards went there before each had its folder.
        let mut old = copy(&[a, other]);
        old.shared = true;
        assert!(!old.may_be_of(&card));
        old.same_list = true;
        assert!(old.may_be_of(&card));

        let mut disputed = copy(&[b, x]);
        for hash in [Hash::of(b"ours"), Hash::of(b"theirs")] {
            let hash = Some(hash);
            disputed.add("a.mov", Known { size: CLIP, hash });
        }
        assert!(!disputed.may_be_of(&card));
    }

    #[test]
    fn a_path_is_measured_again_in_the_folder_of_the_card() {
        let mut card = Card::default();
        let stamp = Stamp {
            size: 1,
            modified: None,
        };
        // 512 bytes under the camera, 520 under its card.
        let deep = format!("{}/{}", vec!["d".repeat(120); 4].join("/"), "a".repeat(12));
        assert_eq!(FOLDER.len() + 1 + deep.len(), 512);
        card.files.insert(deep.clone(), stamp);
        assert_eq!(card.misplaced(FOLDER), []);
        let problem = Problem::new(&deep, ProblemKind::BadName);
        assert_eq!(card.misplaced("Rushes/D03/CamA/Carte01"), [problem]);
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
