//! How each family of cameras arranges its card, read from `cameras.json`:
//! what tells its card, what its names say, and where the proxy of a clip is.
//!
//! One engine for all of them, and pure: it only reads names. Adding a camera
//! is one entry there and one listing in `samples/`, see `docs/cameras.md`.

mod listing;
mod names;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use std::time::SystemTime;

use banc_proto::folders::PROXY;
use banc_proto::proxies::is_movie;
use serde::Deserialize;

use super::Stamp;
pub use listing::of as listing;
pub use names::Named;
use names::Pattern;

/// A shooting day ends at 4:00 on the clock of the camera.
const NIGHT: u16 = 4;

static CAMERAS: LazyLock<Vec<Camera>> = LazyLock::new(|| {
    // Checked by the tests. Without it, a card is still copied whole.
    serde_json::from_str(include_str!("cameras.json")).unwrap_or_default()
});

/// An entry also has fields for its readers only: `models`, `source`,
/// `unconfirmed`.
#[derive(Debug, Deserialize)]
pub struct Camera {
    pub id: String,
    pub name: String,
    /// Made by the camera at the top of the card, or in `PRIVATE`.
    #[serde(default)]
    folders: Vec<Top>,
    /// The clips may be right at the top of the card.
    #[serde(default)]
    at_top: bool,
    /// Words of a folder that people name after this camera.
    #[serde(default)]
    called: Vec<String>,
    /// Extensions of the clips.
    #[serde(default)]
    clips: Vec<String>,
    /// Of a clip, without its extension.
    #[serde(default)]
    names: Vec<Pattern>,
    /// Of a card, or of a folder that someone made for it.
    #[serde(default)]
    labels: Vec<Pattern>,
    /// Extensions of what the camera writes beside a clip.
    #[serde(default)]
    companions: Vec<String>,
    #[serde(default)]
    proxies: Vec<Rule>,
}

/// A folder of a camera, in lower case.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Top {
    name: String,
    /// A clip in it does not go without the files beside it.
    #[serde(default)]
    whole: bool,
    /// Others have a folder of this name: it only counts with one of these in
    /// it, or with this file beside it.
    #[serde(default)]
    with_folder: Vec<String>,
    #[serde(default)]
    beside_file: Option<String>,
}

impl Top {
    fn is_sure(&self) -> bool {
        self.with_folder.is_empty() && self.beside_file.is_none()
    }
}

/// How a proxy finds its original.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    /// From the folder of the original: `.`, `Name`, or `../Name` for a
    /// folder beside it. `*` stands for anything.
    folder: String,
    /// Around the name of the original, which may have a prefix of its own.
    #[serde(default)]
    prefix: String,
    #[serde(default)]
    original_prefix: String,
    #[serde(default)]
    suffix: String,
    extensions: Vec<String>,
    /// Extensions of the originals.
    originals: Vec<String>,
    /// Only for an original that has a name of this camera: the rest of the
    /// rule is too common.
    #[serde(default)]
    named: bool,
    /// The originals may be on the other card of the camera. Banc does not
    /// link two cards.
    #[serde(default)]
    other_card: bool,
}

// ------------------------------------------------------------------ the names

pub(super) fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

/// The name of a file without its extension, and its extension in lower case.
fn parts(path: &str) -> (&str, String) {
    let name = split(path).1;
    name.rsplit_once('.')
        .map_or((name, String::new()), |(stem, end)| {
            (stem, end.to_lowercase())
        })
}

fn has(list: &[String], word: &str) -> bool {
    list.iter().any(|one| one == word)
}

/// `*` stands for anything, at one end.
fn is_like(pattern: &str, name: &str) -> bool {
    let (pattern, name) = (pattern.to_lowercase(), name.to_lowercase());
    match (pattern.strip_prefix('*'), pattern.strip_suffix('*')) {
        (Some(end), _) => name.len() > end.len() && name.ends_with(end),
        (_, Some(start)) => name.starts_with(start),
        _ => name == pattern,
    }
}

/// Whether this folder is one that only cameras make.
pub fn is_card_folder(name: &str) -> bool {
    let name = name.to_lowercase();
    let mut tops = CAMERAS.iter().flat_map(|camera| &camera.folders);
    tops.any(|top| top.is_sure() && top.name == name)
}

/// Whether a clip in this folder has other files that go with it.
pub fn is_whole_folder(name: &str) -> bool {
    let name = name.to_lowercase();
    let mut tops = CAMERAS.iter().flat_map(|camera| &camera.folders);
    tops.any(|top| top.whole && top.name == name)
}

/// [`is_card_folder`], for the names that others give too: `folders` are in
/// it, and `files` beside it.
pub fn is_card_folder_with<'a>(
    name: &str,
    folders: impl Iterator<Item = &'a String> + Clone,
    files: impl Iterator<Item = &'a str> + Clone,
) -> bool {
    let name = name.to_lowercase();
    let tops = CAMERAS.iter().flat_map(|camera| &camera.folders);
    tops.filter(|top| top.name == name).any(|top| {
        let inside = |wanted: &String| folders.clone().any(|folder| is_like(wanted, folder));
        top.is_sure()
            || top.with_folder.iter().any(inside)
            || top
                .beside_file
                .as_ref()
                .is_some_and(|wanted| files.clone().any(|file| file.eq_ignore_ascii_case(wanted)))
    })
}

/// What a camera writes beside a clip.
pub fn is_companion(path: &str) -> bool {
    let end = parts(path).1;
    CAMERAS.iter().any(|camera| has(&camera.companions, &end))
}

/// What the name of a clip says, without its extension.
pub fn read_name(stem: &str) -> Option<Named> {
    let mut patterns = CAMERAS.iter().flat_map(|camera| &camera.names);
    patterns.find_map(|pattern| pattern.read(stem))
}

/// The letter of the camera, from the name of a clip or of a card: `A001`.
pub fn letter_in(name: &str) -> Option<String> {
    let named = read_name(name).and_then(|named| named.camera);
    named.or_else(|| {
        let mut labels = CAMERAS.iter().flat_map(|camera| &camera.labels);
        labels.find_map(|label| label.read(name)?.camera)
    })
}

/// The camera that people name by its kind: `GOPRO`, `DRONE`.
pub fn called_in(name: &str) -> Option<String> {
    let name = name.to_lowercase();
    let mut words = CAMERAS.iter().flat_map(|camera| &camera.called);
    let word = words.find(|word| name.contains(word.as_str()))?;
    Some(word.to_uppercase())
}

/// Whether this file at the top of a card is a clip of a camera that makes no
/// folder.
pub fn is_clip_at_top(path: &str) -> bool {
    let (stem, end) = parts(path);
    let mut cameras = CAMERAS.iter().filter(|camera| camera.at_top);
    split(path).0.is_empty()
        && cameras.any(|camera| {
            has(&camera.clips, &end) && camera.names.iter().any(|name| name.read(stem).is_some())
        })
}

/// Whether the first names of a disk are those of a card: the folders at its
/// top with what is right in them, and the files beside. A quick look, before
/// anyone reads all of it.
pub fn may_be_a_card(folders: &BTreeMap<String, Vec<String>>, files: &[String]) -> bool {
    let beside = || files.iter().map(String::as_str);
    files.iter().any(|file| is_clip_at_top(file))
        || folders.iter().any(|(name, inside)| {
            let private = name.eq_ignore_ascii_case(super::sort::PRIVATE);
            is_card_folder_with(name, inside.iter(), beside())
                || (private && inside.iter().any(|name| is_card_folder(name)))
        })
}

/// The family that most clips of a card have the names of. The first one of
/// the file wins between two.
pub fn family_of<'a>(paths: impl Iterator<Item = &'a str>) -> Option<&'static Camera> {
    let mut found = vec![0_usize; CAMERAS.len()];
    for path in paths {
        let (stem, end) = parts(path);
        let is_one = |camera: &Camera| {
            has(&camera.clips, &end) && camera.names.iter().any(|name| name.read(stem).is_some())
        };
        if let Some(at) = CAMERAS.iter().position(is_one) {
            found[at] += 1;
        }
    }
    let most = found.iter().copied().max().filter(|most| *most > 0)?;
    CAMERAS.get(found.iter().position(|count| *count == most)?)
}

/// The date of a clip, in days since 1970: the one of its name first, since a
/// copy may have lost the date of the file. A name without a year takes the
/// nearest one to that date.
pub(super) fn date_of(path: &str, stamp: Stamp) -> Option<i64> {
    let file = super::sort::date_of(stamp);
    let Some(date) = read_name(parts(path).0).and_then(|named| named.date) else {
        return file;
    };
    let before = i64::from(date.hour.is_some_and(|hour| hour < NIGHT));
    let day = |year: i64| {
        let text = format!("{year:04}{:02}{:02}T000000Z", date.month, date.day);
        Some(banc_backup::dates::parse(&text)? / (24 * 3600) - before)
    };
    let found = match date.year {
        Some(year) => day(i64::from(year)),
        None => file.and_then(|file| {
            let year = banc_backup::dates::civil(file).0;
            let years = [year - 1, year, year + 1];
            let days = years.into_iter().filter_map(day);
            days.min_by_key(|day| (day - file).abs())
        }),
    };
    let known = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(i64::MAX, |now| (now.as_secs() / (24 * 3600)) as i64 + 2);
    // A camera whose clock was never set, or is wrong.
    found
        .filter(|day| (super::sort::FIRST_DATE..=known).contains(day))
        .or(file)
}

// ---------------------------------------------------------------- the proxies

/// Where the proxies of a card go in the project.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Places {
    /// By their path on the card. A file that is not there keeps its own.
    pub moved: BTreeMap<String, String>,
    /// They look like proxies, and Banc cannot tell of which clip of this card. They stay
    /// where the camera put them.
    pub unsure: Vec<String>,
}

/// The files of a card, whatever their case.
struct Listing<'a> {
    /// Each folder as it is spelled.
    folders: BTreeMap<String, &'a str>,
    /// By folder, then by name without extension.
    clips: BTreeMap<(String, String), Vec<&'a str>>,
}

impl<'a> Listing<'a> {
    fn new(paths: &[&'a str]) -> Self {
        let mut folders = BTreeMap::new();
        let mut clips: BTreeMap<_, Vec<&str>> = BTreeMap::new();
        for path in paths {
            let stem = parts(path).0;
            let mut folder = split(path).0;
            if is_movie(path) {
                let key = (folder.to_lowercase(), stem.to_lowercase());
                clips.entry(key).or_default().push(path);
            }
            while folders.insert(folder.to_lowercase(), folder).is_none() && !folder.is_empty() {
                folder = split(folder).0;
            }
        }
        Self { folders, clips }
    }

    /// The folders that may have the original of a proxy in `folder`.
    fn folders_of(&self, rule: &Rule, folder: &'a str) -> Vec<&'a str> {
        let (above, name) = split(folder);
        if rule.folder == "." {
            vec![folder]
        } else if let Some(wanted) = rule.folder.strip_prefix("../") {
            if folder.is_empty() || !is_like(wanted, name) {
                return Vec::new();
            }
            let beside = |one: &&&str| !one.is_empty() && **one != folder && split(one).0 == above;
            self.folders.values().filter(beside).copied().collect()
        } else if !folder.is_empty() && is_like(&rule.folder, name) {
            vec![above]
        } else {
            Vec::new()
        }
    }

    fn clips(&self, folder: &str, stem: &str) -> impl Iterator<Item = &'a str> + '_ {
        let key = (folder.to_lowercase(), stem.to_lowercase());
        self.clips.get(&key).into_iter().flatten().copied()
    }

    /// The folder of the proxies of this one, as the card spells it: two
    /// folders that differ by their case are one on most disks.
    fn proxies_in(&self, folder: &str) -> String {
        let wanted = join(folder, PROXY);
        self.folders
            .get(&wanted.to_lowercase())
            .map_or(wanted, |known| (*known).to_owned())
    }
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// The name of the original, from the one of its proxy.
fn original_of(rule: &Rule, stem: &str) -> Option<String> {
    let rest = stem.get(rule.prefix.len()..)?;
    let end = rest.len().checked_sub(rule.suffix.len())?;
    let (name, suffix) = (rest.get(..end)?, rest.get(end..)?);
    (stem
        .get(..rule.prefix.len())?
        .eq_ignore_ascii_case(&rule.prefix)
        && suffix.eq_ignore_ascii_case(&rule.suffix)
        && !name.is_empty())
    .then(|| format!("{}{name}", rule.original_prefix))
}

/// Puts each proxy that the camera made in `Proxy/`, beside its original and
/// under its name: where Resolve looks by itself, and where
/// [`banc_proto::proxies`] pairs them. One whose original is not on this card
/// stays: in `Proxy/` it would pass for the proxy of a rush that comes later. Pure, and the same for the same list of names.
pub fn places<'a>(paths: impl Iterator<Item = &'a str>) -> Places {
    let mut paths: Vec<&str> = paths.collect();
    paths.sort_unstable();
    places_with(&CAMERAS, &paths)
}

fn places_with(cameras: &[Camera], paths: &[&str]) -> Places {
    let listing = Listing::new(paths);
    let mut places = Places::default();
    for path in paths {
        let (stem, end) = parts(path);
        let folder = split(path).0;
        let mut found: BTreeSet<&str> = BTreeSet::new();
        // Its original may be on the other card of the camera.
        let mut alone = false;
        for camera in cameras {
            for rule in camera.proxies.iter().filter(|r| has(&r.extensions, &end)) {
                let Some(name) = original_of(rule, stem) else {
                    continue;
                };
                let folders = listing.folders_of(rule, folder);
                if rule.other_card && (!folders.is_empty() || in_proxies(rule, folder)) {
                    alone = true;
                }
                for folder in folders {
                    found.extend(listing.clips(folder, &name).filter(|clip| {
                        let (stem, end) = parts(clip);
                        clip != path
                            && has(&rule.originals, &end)
                            && (!rule.named || camera.names.iter().any(|n| n.read(stem).is_some()))
                    }));
                }
            }
        }
        let extension = split(path).1.rsplit_once('.').map_or("", |(_, end)| end);
        let original = match found.first() {
            Some(original) if found.len() == 1 => *original,
            None if !alone => continue,
            _ => {
                places.unsure.push((*path).to_owned());
                continue;
            }
        };
        let (at, stem) = (split(original).0, parts(original).0);
        // Another clip of this name wants the same proxy.
        let twins = listing.clips(at, stem).filter(|clip| clip != path);
        if twins.count() > 1 {
            places.unsure.push((*path).to_owned());
            continue;
        }
        let target = format!("{}/{stem}.{extension}", listing.proxies_in(at));
        if target != *path {
            places.moved.insert((*path).to_owned(), target);
        }
    }
    places.separate(paths);
    places
}

/// Whether the folder alone tells the proxies of this rule.
fn in_proxies(rule: &Rule, folder: &str) -> bool {
    let wanted = rule.folder.strip_prefix("../");
    wanted.is_some_and(|wanted| is_like(wanted, split(folder).1))
}

impl Places {
    /// Never two files of a card at one place: they all stay where they are.
    pub(super) fn separate(&mut self, paths: &[&str]) {
        loop {
            let mut taken: BTreeMap<String, usize> = BTreeMap::new();
            for path in paths {
                *taken.entry(self.of(path).to_lowercase()).or_default() += 1;
            }
            let shared = |target: &String| taken[&target.to_lowercase()] > 1;
            let back: Vec<String> = self
                .moved
                .iter()
                .filter(|(_, target)| shared(target))
                .map(|(path, _)| path.clone())
                .collect();
            if back.is_empty() {
                self.unsure.sort();
                return;
            }
            for path in back {
                self.moved.remove(&path);
                self.unsure.push(path);
            }
        }
    }

    /// The place of a file of the card, in the folder of the card.
    pub fn of<'a>(&'a self, path: &'a str) -> &'a str {
        self.moved.get(path).map_or(path, String::as_str)
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
