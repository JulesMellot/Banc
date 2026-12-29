//! What Resolve can receive from this workstation: the files of the project
//! that are here as the team has them, and that no clip ever had. The server
//! remembers which ones did (`banc_server::in_resolve`).
//!
//! A clip that Resolve would read wrong is worse than a clip that comes later:
//! a card or an image sequence that is not whole stays out. Only looks.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use banc_blobs::Hash;
use banc_proto::folders::Layout;
use banc_proto::project::{self, Class, Project, Reply};
use banc_proto::review::is_picture;
use serde::{Deserialize, Serialize};

use super::cameras::is_card_folder;
use super::consolidate::{AUDIO, CAMERA, GRAPHICS, VIDEO};
use super::ingest::{self, plan};
use super::sort::{has, PRIVATE};
use super::{ask_server, folder_of, place, scan, Index, ProjectError, Result, Stamp};

/// A card or a sequence that someone else publishes may still be on its way
/// after this long, in seconds. The next images would make another clip.
const SETTLED: u32 = 5 * 60;
/// Formats that Resolve reads as one clip for many files.
const FRAMES: &[&str] = &[
    "ari", "arx", "cin", "dng", "dpx", "exr", "png", "tga", "tif", "tiff",
];
/// Digits at the end of a name that number an image, at least.
const DIGITS: usize = 4;

/// A folder of the project that goes into one bin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Importable {
    pub units: Vec<Unit>,
    /// Folders whose rushes are on other machines, and not in Resolve yet.
    pub elsewhere: Vec<String>,
    /// Something has to settle first: look again in a few minutes.
    pub waiting: bool,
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
            && !matches!(project.layout.class_of(path), Class::Export | Class::Proxy)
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
    Ok(sort(
        &candidates.collect(),
        &ingest::reported(&root, &index),
        project.layout,
    ))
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
}
