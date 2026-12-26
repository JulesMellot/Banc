//! Sorts what a person dropped on a project: the camera cards, wherever they
//! are in it, then the loose rushes, the sound, the images, the other videos,
//! and what Banc does not know. Pure: it reads names, sizes and dates that
//! someone else listed, and [`super::bring`] does the rest.
//!
//! Every file is in exactly one group. What is only a guess says so, and the
//! person has the last word. A card is recognized by the folders that cameras
//! make. The rest of the kinds follow the lists of [`super::consolidate`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::SystemTime;

use banc_proto::folders::{Folder, Layout};
use banc_proto::project::valid_path;
use serde::{Deserialize, Serialize};

use super::consolidate::{clean, AUDIO, CAMERA, CAMERA_FOLDERS, GRAPHICS, VIDEO};
use super::originals::same;
use super::Stamp;

/// Folders that cameras make at the top of a card, besides
/// [`CAMERA_FOLDERS`].
const CARD_FOLDERS: &[&str] = &["avf_info", "bpav", "dcim", "mp_root", "pana_grp"];
/// Holds one of the others.
pub(super) const PRIVATE: &str = "private";
/// Formats of one file per image: each clip has its folder.
const FRAMES: &[&str] = &["ari", "arx", "dng"];
/// What cameras write beside a clip.
const COMPANIONS: &[&str] = &["ale", "lrf", "lrv", "sidecar", "srt", "thm", "xml"];
/// Words of a folder that holds rushes.
const RUSHES: &[&str] = &["dailies", "footage", "rush", "rushes", "tournage"];
/// Cameras that people name by their kind.
const NAMED: &[&str] = &["dji", "drone", "gopro"];
/// How far above what was dropped a name still says something.
const ABOVE: usize = 4;
/// A larger number is a camera (D850), not a day of shooting.
const LAST_DAY: u16 = 99;
/// Dates before 2005 come from a camera whose clock was never set.
const FIRST_DATE: i64 = 12_784;
/// A shooting day ends at 3:00 UTC, in the middle of the night in Europe.
const NIGHT: u64 = 3 * 3600;

/// A folder, or files of one folder, as someone dropped them.
#[derive(Debug, Clone, Default)]
pub struct Dropped {
    pub root: PathBuf,
    /// Of the folder. `None` for files dropped by themselves.
    pub name: Option<String>,
    /// The top of a disk or of a card.
    pub is_disk: bool,
    /// The names of the folders above, the nearest first.
    pub above: Vec<String>,
    /// By their path in it, with `/`.
    pub(super) files: BTreeMap<String, Stamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A whole camera card: the only kind that can be formatted one day.
    Card,
    /// Rushes, without a whole card around them.
    Rushes,
    Video,
    Sound,
    Image,
    /// Of a type that Banc does not know.
    Other,
}

/// Why loose files pass for rushes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Guess {
    /// Their format.
    Format,
    /// A piece of a card.
    Piece,
    /// The names of the files, or what is beside them.
    Files,
    /// The name of a folder.
    Folder,
}

/// Where a group goes in the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Goes {
    Rushes,
    Audio,
    Graphics,
    Media,
    Nowhere,
}

impl Goes {
    /// The folder of the project. The rushes have theirs from
    /// [`super::ingest`].
    pub fn folder(self) -> Option<Folder> {
        match self {
            Self::Audio => Some(Folder::Audio),
            Self::Graphics => Some(Folder::Graphics),
            Self::Media => Some(Folder::Media),
            Self::Rushes | Self::Nowhere => None,
        }
    }
}

impl Kind {
    pub fn proposed(self) -> Goes {
        match self {
            Self::Card | Self::Rushes => Goes::Rushes,
            Self::Video => Goes::Media,
            Self::Sound => Goes::Audio,
            Self::Image => Goes::Graphics,
            Self::Other => Goes::Nowhere,
        }
    }

    /// Where a person may send it.
    pub fn may_go(self) -> &'static [Goes] {
        match self {
            Self::Card => &[Goes::Rushes, Goes::Nowhere],
            Self::Rushes | Self::Video => &[Goes::Rushes, Goes::Media, Goes::Nowhere],
            Self::Sound => &[Goes::Audio, Goes::Nowhere],
            Self::Image => &[Goes::Graphics, Goes::Nowhere],
            Self::Other => &[Goes::Media, Goes::Nowhere],
        }
    }
}

/// Where the day of a group comes from, the surest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DayFrom {
    /// Of a folder.
    Name,
    /// Cards of the same date are already in the project.
    Project,
    /// The order of the dates of the files.
    Dates,
    Nothing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub kind: Kind,
    pub guess: Option<Guess>,
    /// Position of the drop that the files are in. The sounds, the images and
    /// the unknown files of all the drops go together.
    pub dropped: usize,
    /// The folder that the group is, in the drop. Empty for the drop itself.
    pub root: String,
    /// Position of the drop, and path in it.
    pub files: Vec<(usize, String)>,
    pub bytes: u64,
    pub day: u16,
    pub day_from: DayFrom,
    pub camera: String,
    /// Found in a name. Otherwise it is only the first letter.
    pub camera_known: bool,
}

impl Group {
    fn new(kind: Kind, dropped: usize, root: &str) -> Self {
        Self {
            kind,
            guess: None,
            dropped,
            root: root.to_owned(),
            files: Vec::new(),
            bytes: 0,
            day: 1,
            day_from: DayFrom::Nothing,
            camera: "A".to_owned(),
            camera_known: false,
        }
    }
}

/// What the project says of its shooting days.
#[derive(Debug, Clone, Default)]
pub struct Days {
    /// The day of the cards copied here, by the date of their files.
    pub known: BTreeMap<i64, u16>,
    /// The last one that the team has rushes of.
    pub last: Option<u16>,
}

/// The date of a file, in days since 1970.
pub(super) fn date_of(stamp: Stamp) -> Option<i64> {
    let since = stamp
        .modified?
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?;
    let date = (since.as_secs().saturating_sub(NIGHT) / (24 * 3600)) as i64;
    (date >= FIRST_DATE).then_some(date)
}

/// Every file of the drops, each in one group.
pub fn sort(dropped: &[Dropped], days: &Days) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for (number, drop) in dropped.iter().enumerate() {
        Sorter::new(drop, number).sort(&mut groups);
    }
    groups.sort_by(|a, b| (a.kind, a.dropped, &a.root).cmp(&(b.kind, b.dropped, &b.root)));
    for group in &mut groups {
        let size = |(drop, path): &(usize, String)| dropped[*drop].files[path].size;
        group.bytes = group.files.iter().map(size).sum();
    }
    propose(dropped, days, &mut groups);
    groups
}

// ----------------------------------------------------------------- one drop

fn lower(name: &str) -> String {
    name.to_lowercase()
}

/// The folder of a path, and its name.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

fn is_in(path: &str, folder: &str) -> bool {
    folder.is_empty()
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// The name of a file without its extension, and its extension in lower case.
fn parts(path: &str) -> (&str, String) {
    let name = split(path).1;
    name.rsplit_once('.')
        .map_or((name, String::new()), |(stem, end)| (stem, lower(end)))
}

pub(super) fn has(list: &[&str], path: &str) -> bool {
    list.contains(&&*parts(path).1)
}

pub(super) fn is_card_folder(name: &str) -> bool {
    let name = lower(name);
    CAMERA_FOLDERS.contains(&&*name) || CARD_FOLDERS.contains(&&*name)
}

struct Sorter<'a> {
    drop: &'a Dropped,
    number: usize,
    /// Every folder that has something in it, with the names of its folders.
    folders: BTreeMap<String, BTreeSet<String>>,
    left: BTreeSet<&'a str>,
}

impl<'a> Sorter<'a> {
    fn new(drop: &'a Dropped, number: usize) -> Self {
        let mut folders: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        folders.entry(String::new()).or_default();
        for path in drop.files.keys() {
            let mut folder = split(path).0;
            while !folder.is_empty() {
                let (above, name) = split(folder);
                folders.entry(folder.to_owned()).or_default();
                let names = folders.entry(above.to_owned()).or_default();
                if !names.insert(name.to_owned()) {
                    break;
                }
                folder = above;
            }
        }
        Self {
            drop,
            number,
            folders,
            left: drop.files.keys().map(String::as_str).collect(),
        }
    }

    /// Moves to a group the files that are still to sort and that `wanted`
    /// takes. `None` if there is none.
    fn take(&mut self, kind: Kind, root: &str, wanted: impl Fn(&str) -> bool) -> Option<Group> {
        let taken: Vec<&str> = self.left.iter().copied().filter(|p| wanted(p)).collect();
        for path in &taken {
            self.left.remove(path);
        }
        let mut group = Group::new(kind, self.number, root);
        let files = taken.into_iter().map(|path| (self.number, path.to_owned()));
        group.files = files.collect();
        (!group.files.is_empty()).then_some(group)
    }

    fn sort(mut self, groups: &mut Vec<Group>) {
        self.cards(groups);
        self.camera_formats(groups);
        self.videos(groups);
        for (kind, list) in [
            (Kind::Sound, AUDIO),
            (Kind::Image, GRAPHICS),
            (Kind::Other, &[]),
        ] {
            let wanted = |path: &str| kind == Kind::Other || has(list, path);
            if let Some(found) = self.take(kind, "", wanted) {
                match groups.iter_mut().find(|group| group.kind == kind) {
                    Some(group) => group.files.extend(found.files),
                    None => groups.push(found),
                }
            }
        }
    }

    // ------------------------------------------------------------- the cards

    /// Whether the folder has what a camera makes at the top of a card.
    fn is_top_of_card(&self, folder: &str) -> bool {
        let names = &self.folders[folder];
        names
            .iter()
            .any(|name| self.is_made_by_a_camera(folder, name))
    }

    fn is_made_by_a_camera(&self, folder: &str, name: &str) -> bool {
        let below = |wanted: &dyn Fn(&str) -> bool| {
            let names = &self.folders[&join(folder, name)];
            names.iter().any(|name| wanted(&lower(name)))
        };
        match lower(name).as_str() {
            // Applications of macOS have such a folder too.
            "contents" => below(&|name| name == "clip" || name.starts_with("clips0")),
            PRIVATE => below(&is_card_folder),
            // An XDCAM disc.
            "clip" => {
                let index = |file: &str| {
                    let (at, name) = split(file);
                    at == folder && name.eq_ignore_ascii_case("mediapro.xml")
                };
                self.drop.files.keys().any(|file| index(file))
            }
            name => is_card_folder(name),
        }
    }

    /// The tops of the cards, none inside another.
    fn tops(&self) -> Vec<String> {
        let mut tops: Vec<String> = Vec::new();
        for folder in self.folders.keys().filter(|one| self.is_top_of_card(one)) {
            // `PRIVATE/M4ROOT`: the card is above both.
            let mut top = folder.as_str();
            loop {
                let (above, name) = split(top);
                let inner = lower(name) == PRIVATE || is_card_folder(name);
                if top.is_empty() || !(inner || self.is_made_by_a_camera(above, name)) {
                    break;
                }
                top = above;
            }
            if !tops.iter().any(|known| known == top) {
                tops.push(top.to_owned());
            }
        }
        tops
    }

    /// The names say that what was dropped is a piece of a card: the rest of
    /// it is not here.
    fn is_piece(&self) -> bool {
        let above = self.drop.above.iter().take(ABOVE);
        self.drop.name.iter().chain(above).any(|name| {
            is_card_folder(name) || lower(name) == PRIVATE || lower(name).ends_with(".rdm")
        })
    }

    fn cards(&mut self, groups: &mut Vec<Group>) {
        if self.is_piece() {
            return;
        }
        let tops = self.tops();
        for top in &tops {
            // Its own cards, music, images: this is a folder of someone, in
            // which a card was copied. Then only what the camera made is
            // taken, and that is not said to be a whole card.
            let own: BTreeSet<String> = self.folders[top]
                .iter()
                .filter(|name| self.is_made_by_a_camera(top, name))
                .map(|name| join(top, name))
                .collect();
            let is_own = |path: &str| own.iter().any(|folder| is_in(path, folder));
            let nested = |path: &str| {
                let mut others = tops
                    .iter()
                    .filter(|other| *other != top && is_in(other, top));
                others.any(|other| is_in(path, other))
            };
            let is_foreign = |path: &str| {
                is_in(path, top)
                    && !is_own(path)
                    && (nested(path) || has(AUDIO, path) || has(GRAPHICS, path))
            };
            let foreign = self.left.iter().any(|path| is_foreign(path));
            let group = if foreign {
                self.take(Kind::Rushes, top, is_own)
            } else {
                self.take(Kind::Card, top, |path| is_in(path, top))
            };
            groups.extend(group);
        }
        // A card or a disk of a camera that makes no folder: all of it is
        // footage, right at its top.
        let is_footage = |path: &&str| has(CAMERA, path);
        let at_top = |path: &&str| split(path).0.is_empty();
        if self.drop.is_disk
            && self.left.len() == self.drop.files.len()
            && self
                .left
                .iter()
                .any(|path| is_footage(path) && at_top(path))
            && !self.left.iter().any(|p| has(AUDIO, p) || has(GRAPHICS, p))
        {
            groups.extend(self.take(Kind::Card, "", |_| true));
        }
    }

    // ------------------------------------------------------ the loose rushes

    /// The folder that a clip of a camera format is in, with the others of
    /// its card: a clip may be a folder itself.
    fn home<'p>(&self, path: &'p str) -> &'p str {
        let mut folder = split(path).0;
        // `A001.RDM/A001_C001.RDC/A001_C001_001.R3D`: a magazine.
        let mut at = folder;
        while !at.is_empty() {
            if lower(at).ends_with(".rdm") {
                return at;
            }
            if lower(at).ends_with(".rdc") {
                folder = split(at).0;
            }
            at = split(at).0;
        }
        if has(FRAMES, path) {
            folder = split(folder).0;
        }
        folder
    }

    fn camera_formats(&mut self, groups: &mut Vec<Group>) {
        let clips: Vec<&str> = self
            .left
            .iter()
            .copied()
            .filter(|p| has(CAMERA, p))
            .collect();
        let homes: BTreeSet<&str> = clips.iter().map(|path| self.home(path)).collect();
        // The deepest first: each clip goes with its nearest folder.
        for home in homes.into_iter().rev() {
            let ours: Vec<&str> = clips
                .iter()
                .copied()
                .filter(|p| self.home(p) == home)
                .collect();
            // Frames have a folder for each clip, with its sound.
            let folders: BTreeSet<&str> = ours
                .iter()
                .map(|path| split(path).0)
                .filter(|folder| *folder != home)
                .collect();
            let magazine = lower(home).ends_with(".rdm");
            let wanted = |path: &str| {
                (magazine && is_in(path, home))
                    || folders.iter().any(|folder| is_in(path, folder))
                    || ours.contains(&path)
                    || is_beside(path, home, &ours)
            };
            let group = self.take(Kind::Rushes, home, wanted);
            let guess = if magazine {
                None
            } else if self.is_piece() {
                Some(Guess::Piece)
            } else {
                Some(Guess::Format)
            };
            groups.extend(group.map(|group| Group { guess, ..group }));
        }
    }

    /// Why the videos of a folder may be rushes.
    fn looks_like_rushes(&self, folder: &str, videos: &[&str]) -> Option<Guess> {
        if self.is_piece() {
            return Some(Guess::Piece);
        }
        let named = videos.iter().filter(|path| is_camera_name(parts(path).0));
        let described = videos.iter().any(|path| {
            let stem = parts(path).0;
            let beside = |file: &&str| {
                let name = split(file).1;
                name.eq_ignore_ascii_case(&format!("{stem}M01.XML"))
                    || name.eq_ignore_ascii_case(&format!("{stem}.sidecar"))
            };
            self.left
                .iter()
                .any(|file| split(file).0 == folder && beside(file))
        });
        if described || 2 * named.count() >= videos.len() {
            return Some(Guess::Files);
        }
        let says_so = |name: &str| {
            let is_word = |word: &String| RUSHES.contains(&&**word);
            words(name).iter().any(is_word) || day_in(name).is_some() || camera_in(name).is_some()
        };
        self.names(folder).any(says_so).then_some(Guess::Folder)
    }

    /// The names of the folders of a path, the nearest first, then of those
    /// above the drop.
    fn names<'s>(&'s self, folder: &'s str) -> impl Iterator<Item = &'s str> {
        names(self.drop, folder)
    }

    fn videos(&mut self, groups: &mut Vec<Group>) {
        let mut by_folder: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for path in self.left.iter().copied().filter(|path| has(VIDEO, path)) {
            let (mut folder, _) = split(path);
            // The proxies go with their originals.
            let (above, name) = split(folder);
            let originals = |file: &&str| split(file).0 == above && has(VIDEO, file);
            if name.eq_ignore_ascii_case("proxy") && self.left.iter().any(originals) {
                folder = above;
            }
            by_folder.entry(folder).or_default().push(path);
        }
        for (folder, videos) in by_folder {
            if let Some(guess) = self.looks_like_rushes(folder, &videos) {
                let wanted =
                    |path: &str| videos.contains(&path) || is_beside(path, folder, &videos);
                let group = self.take(Kind::Rushes, folder, wanted);
                groups.extend(group.map(|group| Group {
                    guess: Some(guess),
                    ..group
                }));
            }
        }
        groups.extend(self.take(Kind::Video, "", |path| has(VIDEO, path)));
    }
}

/// Whether a file goes with the clips of a folder: another video of the
/// camera, a proxy, a description.
fn is_beside(path: &str, folder: &str, clips: &[&str]) -> bool {
    let (at, name) = split(path);
    let (above, last) = split(at);
    if above == folder && last.eq_ignore_ascii_case("proxy") {
        return has(VIDEO, path);
    }
    if at != folder {
        return false;
    }
    let formats = clips.iter().any(|clip| has(CAMERA, clip));
    let name = lower(name);
    let of_a_clip = || {
        clips
            .iter()
            .any(|clip| name.starts_with(&lower(parts(clip).0)))
    };
    (formats && has(VIDEO, path)) || (has(COMPANIONS, path) && of_a_clip())
}

/// The names that cameras give: `C0001`, `DJI_0001`, `A001C003`...
fn is_camera_name(stem: &str) -> bool {
    let name = stem.to_ascii_uppercase();
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let numbered = |prefix: &str, least: usize| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| digits(rest) >= least)
    };
    let known = [
        ("C", 4),
        ("DSC", 4),
        ("DSC_", 4),
        ("GH", 6),
        ("GOPR", 4),
        ("GP", 6),
        ("GX", 6),
        ("IMG_", 4),
        ("MAH", 4),
        ("MVI_", 4),
        ("P", 7),
        ("PXL_", 8),
        ("VID_", 8),
    ];
    known.iter().any(|(prefix, least)| numbered(prefix, *least))
        || name.starts_with("DJI_")
        || (reel(stem).is_some() && name[4..].trim_start_matches('_').starts_with('C'))
}

// ---------------------------------------------------------- day and camera

/// In lower case, without accents on the words that count here.
fn words(name: &str) -> Vec<String> {
    let name = same(name).replace('é', "e");
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The shooting day that a name says: `D03`, `J2`, `Jour 4`, `day_05`.
fn day_in(name: &str) -> Option<u16> {
    let number = |text: &str| {
        let digits = !text.is_empty() && text.bytes().all(|c| c.is_ascii_digit());
        let number = text.parse().ok().filter(|_| digits)?;
        (1..=LAST_DAY).contains(&number).then_some(number)
    };
    let words = words(name);
    words.iter().enumerate().find_map(|(at, word)| {
        for prefix in ["jour", "day", "j", "d"] {
            match word.strip_prefix(prefix) {
                Some("") if prefix != "d" => return number(words.get(at + 1)?),
                Some(rest) if number(rest).is_some() => return number(rest),
                _ => {}
            }
        }
        None
    })
}

/// The letter of a reel: `A001`, `B002_0312XY`, `A001C003`.
fn reel(name: &str) -> Option<char> {
    let bytes = name.as_bytes();
    let letter = char::from(*bytes.first()?);
    let is_reel = letter.is_ascii_alphabetic()
        && bytes.get(1..4)?.iter().all(u8::is_ascii_digit)
        && !bytes.get(4).is_some_and(u8::is_ascii_digit);
    is_reel.then_some(letter)
}

/// The camera that a name says: `CamA`, `Caméra 2`, `B-cam`, `GoPro`, `A001`.
fn camera_in(name: &str) -> Option<String> {
    let words = words(name);
    let short = |word: &str| {
        let digits = word.bytes().all(|c| c.is_ascii_digit());
        let fits = word.len() == 1 || (digits && word.len() == 2);
        fits.then(|| word.trim_start_matches('0').to_uppercase())
            .filter(|word| !word.is_empty())
    };
    // Words of their own: camp, cams, came.
    let is_word = |rest: &str| ["e", "p", "s"].contains(&rest);
    let said = words.iter().enumerate().find_map(|(at, word)| {
        for prefix in ["camera", "cam"] {
            match word.strip_prefix(prefix) {
                Some("") => {
                    let before = at.checked_sub(1).map(|at| &words[at]);
                    let letter = |word: &&String| word.len() == 1;
                    let after = words.get(at + 1).and_then(|word| short(word));
                    return after.or_else(|| short(before.filter(letter)?));
                }
                Some(rest) if !is_word(rest) && short(rest).is_some() => return short(rest),
                _ => {}
            }
        }
        let named = NAMED.iter().find(|named| word.contains(**named));
        named.map(|named| named.to_uppercase())
    });
    said.or_else(|| reel(name).map(|letter| letter.to_uppercase().to_string()))
}

fn names<'a>(drop: &'a Dropped, folder: &'a str) -> impl Iterator<Item = &'a str> {
    let above = drop.above.iter().take(ABOVE).map(String::as_str);
    let inside = folder.rsplit('/').filter(|name| !name.is_empty());
    inside.chain(drop.name.as_deref()).chain(above)
}

/// Says a day and a camera for each group that may be rushes.
fn propose(dropped: &[Dropped], days: &Days, groups: &mut [Group]) {
    let mut known = days.known.clone();
    let mut dates: Vec<Option<i64>> = Vec::new();
    for group in groups.iter_mut() {
        let may_be = group.kind.may_go().contains(&Goes::Rushes);
        if !may_be {
            dates.push(None);
            continue;
        }
        let drop = &dropped[group.dropped];
        let clips = || {
            let files = group.files.iter().map(|(_, path)| path.as_str());
            files.filter(|path| has(VIDEO, path) || has(CAMERA, path))
        };
        let camera = names(drop, &group.root)
            .find_map(camera_in)
            .or_else(|| {
                // `DCIM/100GOPRO`.
                let folders: BTreeSet<&str> = clips().map(|path| split(path).0).collect();
                let mut names = folders.iter().flat_map(|folder| folder.split('/'));
                names.find_map(|name| {
                    let name = lower(name);
                    let named = NAMED.iter().find(|named| name.contains(**named));
                    named.map(|named| named.to_uppercase())
                })
            })
            .or_else(|| {
                let letters: BTreeSet<Option<char>> =
                    clips().map(|path| reel(split(path).1)).collect();
                match letters.first() {
                    Some(Some(letter)) if letters.len() == 1 => {
                        Some(letter.to_uppercase().to_string())
                    }
                    _ => None,
                }
            });
        let date = clips().filter_map(|path| date_of(drop.files[path])).min();
        let day = names(drop, &group.root).find_map(day_in);
        dates.push(date);
        // Such a folder must exist.
        if let Some(camera) = camera.filter(|camera| Layout::default().camera(1, camera).is_some())
        {
            group.camera = camera;
            group.camera_known = true;
        }
        if let Some(day) = day {
            group.day = day;
            group.day_from = DayFrom::Name;
            if let Some(date) = date {
                known.entry(date).or_insert(day);
            }
        }
    }
    let new: BTreeSet<i64> = groups
        .iter()
        .zip(&dates)
        .filter(|(group, _)| group.day_from == DayFrom::Nothing)
        .filter_map(|(_, date)| date.filter(|date| !known.contains_key(date)))
        .collect();
    let last = known.values().copied().chain(days.last).max();
    let latest = known.keys().next_back().copied();
    for (group, date) in groups.iter_mut().zip(dates) {
        if group.day_from != DayFrom::Nothing || !group.kind.may_go().contains(&Goes::Rushes) {
            continue;
        }
        (group.day, group.day_from) = match date {
            Some(date) if known.contains_key(&date) => (known[&date], DayFrom::Project),
            // Rushes of another workstation, whose dates are not known here.
            Some(_) if latest.is_none() && last.is_some() => (last.unwrap_or(1), DayFrom::Nothing),
            Some(date) if latest.is_none_or(|latest| date > latest) => {
                let after =
                    |one: &&i64| latest.is_none_or(|latest| **one > latest) && **one <= date;
                let rank = new.iter().filter(after).count() as u16;
                (last.unwrap_or(0).saturating_add(rank), DayFrom::Dates)
            }
            _ => (last.unwrap_or(1), DayFrom::Nothing),
        };
    }
}

// ---------------------------------------------------------------- the place

/// A name of folder, or of file without extension, that the three systems
/// take.
fn clean_name(name: &str) -> String {
    const END: &str = ".x";
    let cleaned = clean(&format!("{name}{END}"));
    cleaned.strip_suffix(END).unwrap_or(&cleaned).to_owned()
}

/// The folders that a person has around a file, the one they dropped
/// included, from the top.
fn own_folders<'a>(drop: &'a Dropped, path: &'a str) -> impl Iterator<Item = &'a str> {
    let own = drop.name.as_deref().filter(|_| !drop.is_disk);
    let folders = own.into_iter().chain(split(path).0.split('/'));
    folders.filter(|name| !name.is_empty())
}

/// The folder of the project that these files go to. A sound goes with the
/// music, the voices or the effects when a folder of the person says so:
/// that is a guess, and the plan says it.
pub(super) fn folder_for<'a>(
    layout: Layout,
    drop: &'a Dropped,
    path: &'a str,
    folder: Folder,
) -> &'static str {
    if folder == Folder::Audio {
        layout.sounds(own_folders(drop, path))
    } else {
        layout.folder(folder)
    }
}

/// The place in the project of a file that is no rush: `Audio/Musiques/Jazz/
/// theme.wav`, or `02_AUDIO/MUSIC/Jazz/theme.wav`. The folders of the person
/// are kept, unless they only say again where it goes. `None` if the path is
/// too long.
pub fn target(layout: Layout, drop: &Dropped, path: &str, folder: Folder) -> Option<String> {
    let file = split(path).1;
    let folder = folder_for(layout, drop, path, folder);
    let mut target = folder.to_owned();
    for (depth, name) in own_folders(drop, path).enumerate() {
        if depth > 1 || !layout.says_again(&same(name), folder) {
            target = format!("{target}/{}", clean_name(name));
        }
    }
    let file = if file.contains('.') {
        clean(file)
    } else {
        clean_name(file)
    };
    let target = format!("{target}/{file}");
    // With room for a number, if another file has this name.
    valid_path(&format!("{target}1234567")).then_some(target)
}

#[cfg(test)]
#[path = "sort_tests.rs"]
mod tests;
