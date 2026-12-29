//! What Resolve can receive from this workstation: the files of the project
//! that are here as the team has them, and that no clip ever had. The server
//! remembers which ones did (`banc_server::in_resolve`).
//!
//! A clip that Resolve would read wrong is worse than a clip that comes later:
//! a card or an image sequence that is not whole stays out. Only looks.
//!
//! A proxy whose original is on no machine that could import it becomes the
//! clip, one by one: on a shoot, the originals come days later. That clip
//! gets its original as soon as one is here ([`Link`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant};

use banc_blobs::Hash;
use banc_proto::clip::ClipFacts;
use banc_proto::folders::Layout;
use banc_proto::project::{self, Class, Project, ProxyClip, Reply};
use banc_proto::proxies::{key_of_original, key_of_proxy};
use banc_proto::review::is_picture;
use serde::{Deserialize, Serialize};

use super::cameras::is_card_folder;
use super::clips::Clips;
use super::consolidate::{AUDIO, CAMERA, GRAPHICS, VIDEO};
use super::ingest::{self, plan};
use super::notes::{Notes, ToPlace};
use super::sort::{has, PRIVATE};
use super::{ask_server, folder_of, place, scan, Index, ProjectError, Result, Stamp};

/// A card or a sequence that someone else publishes may still be on its way
/// after this long, in seconds. The next images would make another clip.
const SETTLED: u32 = 5 * 60;
/// Longest time to read the clips that no synchronization read yet. The others
/// come into Resolve without what their camera wrote.
const READING: Duration = Duration::from_secs(5);
/// Formats that Resolve reads as one clip for many files.
const FRAMES: &[&str] = &[
    "ari", "arx", "cin", "dng", "dpx", "exr", "png", "tga", "tif", "tiff",
];
/// Digits at the end of a name that number an image, at least.
const DIGITS: usize = 4;

/// A folder of the project that goes into one bin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Unit {
    /// `01_RUSHES/D03/CAM_A/CARD_01`. Empty for the project itself.
    pub folder: String,
    pub bins: Vec<String>,
    /// A card: what is below goes into the same bin.
    pub deep: bool,
    /// Every file that is here as the team has it. Those that a clip had once
    /// are there too: the sequence that they belong to may have grown.
    pub files: Vec<String>,
    /// Among them, those that no clip ever had.
    pub fresh: Vec<String>,
    /// What the cameras wrote in the fresh rushes, as far as it is known. Not
    /// for a proxy: its clip gets an original, and everything that a clip
    /// holds is compared then.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub facts: BTreeMap<String, ClipFacts>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Importable {
    pub units: Vec<Unit>,
    /// Folders whose rushes are on other machines, and not in Resolve yet.
    pub elsewhere: Vec<String>,
    /// Something has to settle first: look again in a few minutes.
    pub waiting: bool,
    /// The clips on their proxies, for the whole team.
    #[serde(default)]
    pub links: Vec<Link>,
    /// What the team says of clips, that their clips in Resolve do not have.
    #[serde(default)]
    pub notes: Vec<ToPlace>,
}

/// A clip that was made from a proxy, and that waits for its original.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub proxy: String,
    /// The original, if it is here as the team has it.
    pub original: Option<String>,
    /// Seconds since the clip was made.
    pub age: u32,
}

/// A file of the team that Resolve may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Candidate {
    /// On this workstation, with the content of the team.
    here: bool,
    /// Seconds since its publication, for one that no clip ever had.
    fresh: Option<u32>,
}

/// What the reports of the copies say of a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Report {
    /// Copied here, whole, and unchanged since.
    Whole,
    /// Cut, disputed, damaged, or of a project begun without Banc.
    Held,
}

pub async fn look(socket: &Path, volume: &Path, project: &Project) -> Result<Importable> {
    let root = folder_of(volume, &project.name)?;
    let mut index = Index::of(project, &root)?;
    // Before the list: what is published meanwhile waits for the next look.
    let fresh = fresh(socket, project.id).await?;
    let proxies = proxies(socket, project.id).await;
    index.refresh(socket, project.id).await?;
    if ingest::is_copying(&root)? {
        return Ok(Importable {
            waiting: true,
            ..Importable::default()
        });
    }
    let here = scan(&root)?.files;
    let verified = ingest::copied(&root);
    let team = index.team.iter().filter(|(path, remote)| {
        !remote.retired
            && project.layout.class_of(path) != Class::Export
            // They come with their timeline, and only there.
            && !is_picture(path)
    });
    let candidates = team.map(|(path, remote)| {
        let known = index.here.get(path).map(|k| (k.stamp, k.version.hash));
        let theirs: Hash = remote.version.hash;
        let is_here = here.get(path).is_some_and(|stamp| {
            let is = |known: Option<(Stamp, Hash)>| known == Some((*stamp, theirs));
            is(known) || is(verified.get(path).copied())
        });
        let candidate = Candidate {
            here: is_here,
            fresh: fresh.get(path).copied(),
        };
        (path.as_str(), candidate)
    });
    let layout = project.layout;
    let is_proxy = |path: &str| layout.class_of(path) == Class::Proxy;
    let (small, files): (BTreeMap<_, _>, BTreeMap<_, _>) =
        candidates.partition(|(path, _)| is_proxy(path));
    let reports = ingest::reported(&root, &index);
    let mut found = sort(&files, &reports, layout);
    let unpublished = here.keys().filter(|path| !index.team.contains_key(*path));
    let unpublished = unpublished.filter_map(|path| key_of_original(layout, path));
    let on_proxies = Proxies {
        asked: &proxies,
        here: small
            .into_iter()
            .filter(|(_, file)| file.here)
            .map(|(path, _)| path)
            .collect(),
        originals: Originals::of(layout, &files),
        unpublished: unpublished.collect(),
    };
    on_proxies.sort(&reports, layout, &mut found);
    let clips = Clips::load(&root, project);
    let start = Instant::now();
    for unit in &mut found.units {
        for path in &unit.fresh {
            let budget = READING.saturating_sub(start.elapsed());
            if let Some(facts) = clips.facts_of(&root, &index, path, !budget.is_zero()) {
                unit.facts.insert(path.clone(), facts);
            }
        }
    }
    found.notes = notes(socket, project, &root).await;
    Ok(found)
}

/// Those that are known here, if the server does not say more.
async fn notes(socket: &Path, project: &Project, root: &Path) -> Vec<ToPlace> {
    let mut notes = Notes::load(root, project);
    let known = match notes.refresh(socket, project.id).await {
        Ok(true) => notes.save(root),
        Ok(false) => Ok(()),
        Err(error) => Err(error),
    };
    if let Err(error) = known {
        tracing::debug!("the notes of the clips: {error}");
    }
    notes.to_place()
}

/// The proxies that the team has and this workstation has not. Does not ask
/// the server.
pub fn away(volume: &Path, name: &str) -> Result<Vec<String>> {
    let root = folder_of(volume, name)?;
    let index = Index::load(&root.join(project::LOCAL_DIR).join(project::INDEX))?;
    let Index { team, layout, .. } = index.unwrap_or_default();
    let team = team.into_iter();
    let away = team.filter(|(path, remote)| {
        !remote.retired
            && layout.class_of(path) == Class::Proxy
            && place(&root, path).is_ok_and(|path| !path.exists())
    });
    Ok(away.map(|(path, _)| path).collect())
}

/// The files that no clip ever had, with their age.
async fn fresh(socket: &Path, project: i64) -> Result<BTreeMap<String, u32>> {
    let mut found = BTreeMap::new();
    let mut after = 0;
    loop {
        let request = project::Request::NotInResolve { project, after };
        let Reply::NotInResolve { files } = ask_server(socket, request).await? else {
            return Err(ProjectError::unexpected());
        };
        let Some(last) = files.last() else {
            return Ok(found);
        };
        if last.position <= after {
            return Err(ProjectError::unexpected());
        }
        after = last.position;
        found.extend(files.into_iter().map(|file| (file.path, file.age)));
    }
}

/// The proxies that are a clip, or may become one. None from a server that
/// does not know them: nothing would keep an original from becoming a second
/// clip.
async fn proxies(socket: &Path, project: i64) -> Vec<ProxyClip> {
    let mut found: Vec<ProxyClip> = Vec::new();
    loop {
        let after = found.last().map_or(0, |last| last.position);
        let request = project::Request::ProxyClips { project, after };
        let Ok(Reply::ProxyClips { proxies }) = ask_server(socket, request).await else {
            return Vec::new();
        };
        if proxies.last().is_none_or(|last| last.position <= after) {
            return found;
        }
        found.extend(proxies);
    }
}

/// The originals of the team, by what they share with their proxies.
struct Originals<'a>(BTreeMap<String, Vec<(&'a str, bool)>>);

impl<'a> Originals<'a> {
    fn of(layout: Layout, files: &BTreeMap<&'a str, Candidate>) -> Self {
        let mut found: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (path, file) in files {
            if let Some(key) = key_of_original(layout, path) {
                found.entry(key).or_default().push((*path, file.here));
            }
        }
        Self(found)
    }

    fn with(&self, key: &str) -> &[(&'a str, bool)] {
        self.0.get(key).map_or(&[], Vec::as_slice)
    }
}

struct Proxies<'a> {
    asked: &'a [ProxyClip],
    /// The proxies of this workstation, as the team has them.
    here: BTreeSet<&'a str>,
    originals: Originals<'a>,
    /// Keys of the originals that are here, and that the team does not have yet.
    unpublished: BTreeSet<String>,
}

impl Proxies<'_> {
    fn sort(&self, reports: &BTreeMap<String, Report>, layout: Layout, found: &mut Importable) {
        let mut asked: Vec<_> = self.asked.iter().collect();
        asked.sort_by(|a, b| a.path.cmp(&b.path));
        let mut taken = BTreeSet::new();
        let mut units: BTreeMap<&str, Unit> = BTreeMap::new();
        for proxy in asked {
            let Some(key) = key_of_proxy(layout, &proxy.path) else {
                continue;
            };
            let originals = self.originals.with(&key);
            if proxy.clip {
                // With two of them, nobody knows which one the camera made it from.
                let original = match originals {
                    [(path, true)] => Some((*path).to_owned()),
                    _ => None,
                };
                found.links.push(Link {
                    proxy: proxy.path.clone(),
                    original,
                    age: proxy.age,
                });
                continue;
            }
            let Some((folder, name)) = proxy.path.rsplit_once('/') else {
                continue;
            };
            let beside = folder.rsplit_once('/').map_or("", |(beside, _)| beside);
            let beside = format!("{beside}/{name}");
            let (card, _) = unit_of(layout, &beside);
            if !self.here.contains(&*proxy.path) || reports.get(card) == Some(&Report::Held) {
                continue;
            }
            match originals {
                // Soon in the catalog, and it comes itself.
                [] if self.unpublished.contains(&key) => {
                    found.waiting = true;
                    continue;
                }
                [] => {}
                // Whoever has it may be about to import it.
                [(_, false)] if proxy.age < SETTLED => {
                    found.waiting = true;
                    continue;
                }
                [(_, false)] => {}
                _ => continue,
            }
            if !taken.insert(key) {
                continue;
            }
            let unit = units.entry(folder).or_insert_with(|| Unit {
                folder: folder.to_owned(),
                bins: layout.bins(card),
                deep: false,
                files: Vec::new(),
                fresh: Vec::new(),
                facts: BTreeMap::new(),
            });
            unit.files.push(proxy.path.clone());
            unit.fresh.push(proxy.path.clone());
        }
        found.units.extend(units.into_values());
    }
}

fn is_media(path: &str) -> bool {
    [AUDIO, CAMERA, GRAPHICS, VIDEO]
        .iter()
        .any(|list| has(list, path))
}

/// Folders that a camera makes, up to those of a single clip.
fn is_of_a_camera(name: &str) -> bool {
    let lower = name.to_lowercase();
    is_card_folder(name)
        || lower == PRIVATE
        || lower == "contents"
        || [".rdm", ".rdc"].iter().any(|end| lower.ends_with(end))
}

/// The folder that a file is imported with, and whether it is a card.
fn unit_of(layout: Layout, path: &str) -> (&str, bool) {
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    let up_to = |names: usize| {
        let end = folder.match_indices('/').nth(names - 1);
        end.map_or(folder, |(at, _)| &folder[..at])
    };
    let names: Vec<_> = folder.split('/').collect();
    if layout.day_of(path).is_some() && names.get(2).is_some_and(|name| layout.is_camera(name)) {
        let card = plan::card_of(layout, up_to(3), path);
        return (card.map_or(folder, |(card, _)| card), true);
    }
    match names.iter().skip(1).position(|name| is_of_a_camera(name)) {
        Some(at) => (up_to(at + 1), true),
        None => (folder, false),
    }
}

/// What the images of one sequence have in common.
fn sequence_of(path: &str) -> Option<(&str, String)> {
    if !has(FRAMES, path) {
        return None;
    }
    let (name, extension) = path.rsplit_once('.')?;
    let before = name.trim_end_matches(|c: char| c.is_ascii_digit());
    (name.len() - before.len() >= DIGITS).then(|| (before, extension.to_lowercase()))
}

fn sort(
    files: &BTreeMap<&str, Candidate>,
    reports: &BTreeMap<String, Report>,
    layout: Layout,
) -> Importable {
    let mut units: BTreeMap<(&str, bool), BTreeMap<&str, Candidate>> = BTreeMap::new();
    for (path, file) in files {
        units
            .entry(unit_of(layout, path))
            .or_default()
            .insert(path, *file);
    }
    let mut found = Importable::default();
    for ((folder, deep), mut files) in units {
        let report = reports.get(folder).copied();
        if files.values().all(|file| file.fresh.is_none()) || report == Some(Report::Held) {
            continue;
        }
        let is_missing = |(path, file): (&&str, &Candidate)| {
            !file.here && file.fresh.is_some() && is_media(path)
        };
        let is_new = |file: &Candidate| {
            report != Some(Report::Whole) && file.fresh.is_some_and(|age| age < SETTLED)
        };
        // Fetched only when a person asks: nothing to wait for here.
        let on_demand = files
            .keys()
            .all(|path| layout.class_of(path) == Class::Original);
        if on_demand && files.iter().any(is_missing) {
            found.elsewhere.push(folder.to_owned());
        }
        if deep {
            // A clip may be made of several files, that only the camera knows.
            if files.iter().any(is_missing) {
                continue;
            }
            if files.values().any(is_new) {
                found.waiting = true;
                continue;
            }
        }
        let mut partial = BTreeSet::new();
        for (path, file) in &files {
            let new = is_new(file);
            if let Some(sequence) = sequence_of(path).filter(|_| new || !file.here) {
                found.waiting |= new;
                partial.insert(sequence);
            }
        }
        files.retain(|path, file| {
            file.here && sequence_of(path).is_none_or(|sequence| !partial.contains(&sequence))
        });
        let fresh = files.iter().filter(|(_, file)| file.fresh.is_some());
        let fresh: Vec<_> = fresh.map(|(path, _)| (*path).to_owned()).collect();
        if !fresh.is_empty() {
            found.units.push(Unit {
                folder: folder.to_owned(),
                bins: layout.bins(folder),
                deep,
                files: files.into_keys().map(str::to_owned).collect(),
                fresh,
                facts: BTreeMap::new(),
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Candidate = Candidate {
        here: true,
        fresh: Some(3600),
    };
    const ONCE: Candidate = Candidate {
        here: true,
        fresh: None,
    };
    const AWAY: Candidate = Candidate {
        here: false,
        fresh: Some(3600),
    };
    const NEW: Candidate = Candidate {
        here: true,
        fresh: Some(10),
    };

    fn of(files: &[(&str, Candidate)]) -> Importable {
        sort(
            &files.iter().copied().collect(),
            &BTreeMap::new(),
            Layout::Classic,
        )
    }

    fn unit(folder: &str, bins: &[&str], deep: bool, files: &[&str]) -> Unit {
        let own = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
        let path = |name: &&str| match folder {
            "" => (*name).to_owned(),
            _ => format!("{folder}/{name}"),
        };
        let files: Vec<_> = files.iter().map(path).collect();
        Unit {
            folder: folder.to_owned(),
            bins: own(bins),
            deep,
            fresh: files.clone(),
            files,
            facts: BTreeMap::new(),
        }
    }

    #[test]
    fn a_file_goes_with_its_card_or_its_folder() {
        for (path, folder, deep) in [
            ("logo.png", "", false),
            ("Audio/Musiques/theme.wav", "Audio/Musiques", false),
            ("Rushes/x.mov", "Rushes", false),
            ("Rushes/Drone/x.mov", "Rushes/Drone", false),
            (
                "Rushes/D03/CamA/Carte01/CLIP/a.mov",
                "Rushes/D03/CamA/Carte01",
                true,
            ),
            ("Rushes/D03/CamA/CLIP/a.mov", "Rushes/D03/CamA", true),
            ("Rushes/D03/CamA/a.mov", "Rushes/D03/CamA", true),
            ("Rushes/D03/Son/a.wav", "Rushes/D03/Son", false),
            ("Rushes/Drone/DCIM/100MEDIA/a.mov", "Rushes/Drone", true),
            ("Rushes/Sony/Private/M4ROOT/CLIP/a.mp4", "Rushes/Sony", true),
            (
                "Rushes/Red/A001.RDM/A001_C001.RDC/a.R3D",
                "Rushes/Red",
                true,
            ),
            ("Rushes/DCIM/a.mov", "Rushes", true),
            ("Media/Été/a.mov", "Media/Été", false),
            ("DCIM/a.mov", "DCIM", false),
        ] {
            assert_eq!(unit_of(Layout::Classic, path), (folder, deep), "{path}");
        }
    }

    #[test]
    fn the_bins_follow_the_folders() {
        let found = of(&[
            ("logo.png", HERE),
            ("Audio/Musiques/theme.wav", HERE),
            ("Rushes/x.mov", HERE),
            ("Rushes/D03/CamA/Carte01/a.mov", HERE),
            ("Rushes/D03/CamA/Carte01/sub/a.xml", HERE),
        ]);
        let expected = [
            unit("", &[], false, &["logo.png"]),
            unit(
                "Audio/Musiques",
                &["Audio", "Musiques"],
                false,
                &["theme.wav"],
            ),
            unit("Rushes", &["Rushes"], false, &["x.mov"]),
            unit(
                "Rushes/D03/CamA/Carte01",
                &["D03", "CamA", "Carte01"],
                true,
                &["a.mov", "sub/a.xml"],
            ),
        ];
        assert_eq!(found.units, expected);
        assert!(!found.waiting && found.elsewhere.is_empty());
    }

    #[test]
    fn the_bins_of_a_numbered_project_have_its_names() {
        for (path, folder, deep) in [
            (
                "01_RUSHES/D03/CAM_A/CARD_01/CLIP/a.mov",
                "01_RUSHES/D03/CAM_A/CARD_01",
                true,
            ),
            ("01_RUSHES/D03/SON/a.wav", "01_RUSHES/D03/SON", false),
            ("02_AUDIO/MUSIC/a.wav", "02_AUDIO/MUSIC", false),
        ] {
            assert_eq!(unit_of(Layout::Numbered, path), (folder, deep), "{path}");
        }
        let files = [
            "01_RUSHES/D03/CAM_A/CARD_01/a.mov",
            "02_AUDIO/MUSIC/a.wav",
            "05_EXPORTS/v1.mov",
        ];
        let files = files.map(|path| (path, HERE)).into();
        let found = sort(&files, &BTreeMap::new(), Layout::Numbered);
        let bins: Vec<_> = found.units.iter().map(|unit| unit.bins.join("/")).collect();
        assert_eq!(bins[..2], ["01_RUSHES/D03/CAM_A/CARD_01", "02_AUDIO/MUSIC"]);
    }

    #[test]
    fn what_a_clip_had_once_is_not_fresh() {
        assert_eq!(of(&[("Audio/a.wav", ONCE)]), Importable::default());
        let found = of(&[("Audio/a.wav", ONCE), ("Audio/b.wav", HERE)]);
        assert_eq!(found.units[0].fresh, ["Audio/b.wav"]);
        assert_eq!(found.units[0].files.len(), 2);
    }

    #[test]
    fn rushes_that_are_elsewhere_are_named_and_hold_their_card() {
        let card = "Rushes/D03/CamA/Carte01";
        let paths = ["a.mov", "b.mov", "c.xml"].map(|name| format!("{card}/{name}"));
        let found = of(&[(&paths[0], HERE), (&paths[1], AWAY), (&paths[2], AWAY)]);
        assert!(found.units.is_empty() && !found.waiting);
        assert_eq!(found.elsewhere, [card]);
        // What is only beside a clip is not awaited.
        let found = of(&[(&paths[0], HERE), (&paths[2], AWAY)]);
        assert_eq!(found.units[0].fresh, [&*paths[0]]);
        assert!(found.elsewhere.is_empty());
        // Nor a clip that a person took out of the project.
        let gone = Candidate {
            here: false,
            ..ONCE
        };
        let found = of(&[(&paths[0], HERE), (&paths[1], gone)]);
        assert_eq!(found.units[0].fresh, [&*paths[0]]);
    }

    #[test]
    fn rushes_out_of_a_card_come_one_by_one() {
        let found = of(&[("Rushes/Drone/a.mov", HERE), ("Rushes/Drone/b.mov", AWAY)]);
        assert_eq!(found.units[0].files, ["Rushes/Drone/a.mov"]);
        assert_eq!(found.elsewhere, ["Rushes/Drone"]);
        // The sounds and images come by themselves.
        assert_eq!(of(&[("Audio/a.wav", AWAY)]), Importable::default());
    }

    #[test]
    fn a_sequence_waits_for_all_its_images() {
        let images = ["01", "02", "03"].map(|n| format!("Graphics/shot.00{n}.dpx"));
        let of = |states: [Candidate; 3]| {
            let mut files = vec![("Graphics/logo.png", HERE)];
            files.extend(images.iter().map(String::as_str).zip(states));
            of(&files)
        };
        assert_eq!(of([HERE; 3]).units[0].fresh.len(), 4);
        for (state, waiting) in [(AWAY, false), (NEW, true)] {
            let found = of([ONCE, HERE, state]);
            assert_eq!(found.units[0].files, ["Graphics/logo.png"], "{state:?}");
            assert_eq!(found.waiting, waiting);
        }
        assert_eq!(of([ONCE, ONCE, HERE]).units[0].files.len(), 4);
    }

    #[test]
    fn a_card_of_someone_else_settles_first() {
        let card = "Rushes/D03/CamA/Carte01";
        let path = format!("{card}/a.mov");
        let files = BTreeMap::from([(path.as_str(), NEW)]);
        let with = |report| {
            let reports = BTreeMap::from([(card.to_owned(), report)]);
            sort(&files, &reports, Layout::Classic)
        };
        let found = sort(&files, &BTreeMap::new(), Layout::Classic);
        assert!(found.units.is_empty() && found.waiting);
        // Copied here: nothing else will come.
        assert_eq!(with(Report::Whole).units.len(), 1);
        assert_eq!(with(Report::Held), Importable::default());
    }

    const CARD: &str = "01_RUSHES/D01/CAM_A/CARD_01";

    /// `clip` and `age` of the proxy `a.mp4`, and its originals by name.
    fn of_proxy(clip: bool, age: u32, originals: &[(&str, bool)], report: &[Report]) -> Importable {
        let proxy = format!("{CARD}/Proxy/a.mp4");
        let asked = [ProxyClip {
            path: proxy.clone(),
            clip,
            age,
            position: 1,
        }];
        let paths: Vec<_> = originals
            .iter()
            .map(|(name, here)| (format!("{CARD}/{name}"), *here))
            .collect();
        let files = paths.iter().map(|(path, here)| {
            let file = if *here { ONCE } else { AWAY };
            (path.as_str(), file)
        });
        let mut found = Importable::default();
        let proxies = Proxies {
            asked: &asked,
            here: BTreeSet::from([proxy.as_str()]),
            originals: Originals::of(Layout::Numbered, &files.collect()),
            unpublished: BTreeSet::new(),
        };
        let reports = report.iter().map(|one| (CARD.to_owned(), *one)).collect();
        proxies.sort(&reports, Layout::Numbered, &mut found);
        found
    }

    #[test]
    fn a_proxy_without_its_original_becomes_the_clip() {
        // On a shoot, at once: the original is not even published.
        let found = of_proxy(false, 0, &[], &[]);
        let unit = Unit {
            folder: format!("{CARD}/Proxy"),
            bins: CARD.split('/').map(str::to_owned).collect(),
            deep: false,
            files: vec![format!("{CARD}/Proxy/a.mp4")],
            fresh: vec![format!("{CARD}/Proxy/a.mp4")],
            facts: BTreeMap::new(),
        };
        assert_eq!(found.units, [unit]);
        // What is only beside a clip is no original.
        assert_eq!(of_proxy(false, 0, &[("a.wav", true)], &[]).units.len(), 1);
        // Another machine has it: it may be about to import it.
        let found = of_proxy(false, 10, &[("A.braw", false)], &[]);
        assert!(found.units.is_empty() && found.waiting);
        assert_eq!(
            of_proxy(false, 3600, &[("A.braw", false)], &[]).units.len(),
            1
        );
    }

    #[test]
    fn a_proxy_stays_out_when_in_doubt() {
        for originals in [
            &[("a.braw", true)][..],
            &[("a.braw", false), ("a.mov", false)],
        ] {
            let found = of_proxy(false, 3600, originals, &[]);
            assert_eq!(found, Importable::default(), "{originals:?}");
        }
        let held = of_proxy(false, 3600, &[], &[Report::Held]);
        assert_eq!(held, Importable::default());
    }

    #[test]
    fn a_clip_on_its_proxy_gets_the_one_original_that_is_here() {
        let original = |originals: &[(&str, bool)]| {
            let found = of_proxy(true, 9, originals, &[Report::Held]);
            assert!(found.units.is_empty() && found.links.len() == 1);
            found.links[0].original.clone()
        };
        assert_eq!(
            original(&[("a.braw", true)]),
            Some(format!("{CARD}/a.braw"))
        );
        assert_eq!(original(&[("a.braw", false)]), None);
        assert_eq!(original(&[("a.braw", true), ("a.mov", true)]), None);
        assert_eq!(original(&[]), None);
    }
}
