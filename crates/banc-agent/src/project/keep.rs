//! What a person wants of a project on this workstation, followed by each
//! synchronization: what comes, what goes, and what the disk can take.
//!
//! The choice has a file of its own. It is written without waiting for the
//! synchronization that runs, which looks at it again before each file, and
//! it survives a lost index.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::Context;
use banc_platform::fs::Space;
use banc_proto::folders::Layout;
use banc_proto::local::{Request, Response};
use banc_proto::machine::{MachineRole, PersonRole};
use banc_proto::project::{valid_name, Choice, Class, Keep, Project, KEEP, LOCAL_DIR};
use serde::{Deserialize, Serialize};

use super::free::{Kept, Reason};
use super::{ask, check_open, folder_of, Index, ProjectError, Result};

const GB: u64 = 1_000_000_000;
/// Files that stay are named one by one up to here. The others are counted.
const NAMED: usize = 200;
/// The files of a list, a render most often, stay this long on a workstation
/// that keeps nothing.
pub(super) const ASKED_KEPT: Duration = Duration::from_secs(24 * 3600);

/// The choice made here. `None`: nobody chose, or the file cannot be read,
/// and then nothing goes because of it.
pub(super) fn load(root: &Path) -> Option<Choice> {
    let json = fs::read(root.join(LOCAL_DIR).join(KEEP)).ok()?;
    serde_json::from_slice(&json).ok()
}

/// What this workstation keeps of a project.
pub fn of(volume: &Path, name: &str) -> Keep {
    let choice = valid_name(name).then(|| load(&volume.join(name))).flatten();
    choice.unwrap_or_default().keep
}

/// Writes the choice. The next synchronization follows it, and the one that
/// runs stops for it.
pub fn choose(volume: &Path, project: &Project, keep: Keep) -> Result<Choice> {
    // Nothing comes any more in an archived one.
    if project.erased || keep != Keep::Nothing {
        check_open(project)?;
    }
    let name = &project.name;
    let root = folder_of(volume, name)?;
    let private = root.join(LOCAL_DIR);
    fs::create_dir_all(&private).context("creating the project folder")?;
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64);
    let last = load(&root).map_or(0, |choice| choice.number);
    let choice = Choice {
        keep,
        number: now.max(last + 1),
    };
    let write = || -> anyhow::Result<()> {
        let path = private.join(KEEP);
        // Two windows may choose at once: the last one wins, whole.
        let temporary = private.join(format!("{KEEP}.{}", std::process::id()));
        fs::write(&temporary, serde_json::to_vec(&choice)?)?;
        fs::rename(&temporary, &path)?;
        Ok(())
    };
    write().context("writing the choice")?;
    tracing::info!(name: "project_keep_chosen", ?keep, "{name}: this workstation keeps another part of the project");
    Ok(choice)
}

/// Refuses early what would only pass through this workstation: a card added
/// to a project that nobody works on here.
pub(super) fn check_here(root: &Path) -> Result<()> {
    if load(root).unwrap_or_default().keep == Keep::Nothing {
        return Err(offloaded());
    }
    Ok(())
}

/// Of an archived project, chooses to keep nothing, if the team signed it.
/// The word of the server is not enough: it only says what is archived. The
/// choice stays once the project is reopened, until someone comes back.
pub(super) async fn put_away(
    socket: &Path,
    volume: &Path,
    project: &Project,
    root: &Path,
) -> Result<()> {
    let kept = load(root).unwrap_or_default().keep;
    if project.archived_at.is_none() || project.erased || kept == Keep::Nothing {
        return Ok(());
    }
    let Response::Status(status) = ask(socket, &Request::Status).await? else {
        return Err(ProjectError::unexpected());
    };
    if status.packages.is_some_and(|report| report.frees_archived) {
        choose(volume, project, Keep::Nothing)?;
    }
    Ok(())
}

pub(super) fn offloaded() -> ProjectError {
    ProjectError::new(
        "project_offloaded",
        "this workstation keeps nothing of this project",
    )
}

// ---------------------------------------------------------------- decisions

/// Whether a file that is not here comes. `asked`: a person, or a render,
/// wants this one. `freed`: it was deleted here to free some space.
pub(super) fn fetches(keep: Keep, class: Class, asked: bool, freed: bool) -> bool {
    asked || (!freed && keep.wants(class))
}

/// Whether files come here without anyone asking for them. Not where a
/// camera assistant works, unless someone chose to keep everything: this
/// workstation brings cards, and has no use for the rushes of the others.
/// The role comes from the server, unsigned: it never makes a file go.
pub(super) fn brings(keep: Keep, for_camera: bool) -> bool {
    !for_camera || keep == Keep::Everything
}

/// Whether a camera assistant works on this workstation. In doubt, no.
pub(super) async fn is_for_camera(socket: &Path) -> bool {
    let Ok(Response::Status(status)) = ask(socket, &Request::Status).await else {
        return false;
    };
    status.enrollment.is_some_and(|team| {
        team.machine_role == MachineRole::Workstation && team.person_role == PersonRole::Camera
    })
}

impl Index {
    /// Takes note of a choice that was not followed yet: what is wanted
    /// again is not freed any more, and what is here and not wanted has to
    /// go.
    pub(super) fn follow<'a>(
        &mut self,
        choice: Option<Choice>,
        here: impl Iterator<Item = &'a String>,
    ) {
        let Some(choice) = choice.filter(|choice| choice.number != self.followed) else {
            return;
        };
        self.followed = choice.number;
        let layout = self.layout;
        self.freed
            .retain(|path, _| !choice.keep.wants(layout.class_of(path)));
        self.asked.clear();
        self.to_free = here
            .filter(|path| !choice.keep.wants(layout.class_of(path)))
            .cloned()
            .collect();
    }

    /// The files of this folder that have to go. Without any project here,
    /// everything that lands goes in the end. Otherwise only what was here
    /// when the choice was made: a rush copied or asked for since then stays.
    pub(super) fn frees(&self, keep: Keep, path: &str, now: i64) -> bool {
        if keep.wants(self.layout.class_of(path)) {
            return false;
        }
        if keep != Keep::Nothing {
            return self.to_free.contains(path);
        }
        let kept = ASKED_KEPT.as_secs() as i64;
        // A date in the future comes from another clock.
        !self
            .asked
            .get(path)
            .is_some_and(|at| (0..kept).contains(&(now - at)))
    }
}

/// What stays free on the disk of the projects. Editing needs the proxies
/// and the sounds: for them, only enough for the system to go on. The rest
/// waits long before the disk is full.
pub(super) fn reserve(class: Class, total: u64) -> u64 {
    if class.is_automatic() {
        (total / 50).min(2 * GB)
    } else {
        (total / 10).min(50 * GB)
    }
}

/// Whether one more file can start. It takes twice its size until it is in
/// place, like each of those `on_the_way`, given by their size: what they
/// already wrote is counted twice, which errs on the safe side.
pub(super) fn has_room(class: Class, size: u64, on_the_way: u64, disk: Space) -> bool {
    let needed = size.saturating_add(on_the_way).saturating_mul(2);
    disk.available.saturating_sub(reserve(class, disk.total)) >= needed
}

/// The folders to look at after some files went, the deepest first: those
/// that held them, and with nothing kept, those that Banc makes in every
/// project.
pub(super) fn folders_to_look_at<'a>(
    layout: Layout,
    keep: Keep,
    freed: impl Iterator<Item = &'a String>,
) -> Vec<String> {
    let mut folders: BTreeSet<_> = freed.flat_map(|path| above(path)).collect();
    let made = layout.created().iter();
    // `02_AUDIO` is only made for those that it holds.
    let made: BTreeSet<_> = made
        .flat_map(|folder| std::iter::once(*folder).chain(above(folder)))
        .collect();
    if keep == Keep::Nothing {
        folders.extend(made);
    } else {
        folders.retain(|folder| !made.contains(folder));
    }
    let mut folders: Vec<_> = folders.into_iter().map(str::to_owned).collect();
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.matches('/').count()));
    folders
}

/// The folders that hold this one, up to the project.
fn above(path: &str) -> impl Iterator<Item = &str> {
    path.rmatch_indices('/').map(|(at, _)| &path[..at])
}

// ---------------------------------------------------------------- the report

/// What a synchronization freed to follow the choice, and what stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Offload {
    pub files: usize,
    pub bytes: u64,
    /// Among them, those that only the depot has now.
    pub alone: usize,
    /// The first ones that stay, each with its reason.
    pub kept: Vec<Kept>,
    pub kept_files: usize,
    pub kept_bytes: u64,
    /// Something may go later without anyone: the depot is off, or Resolve
    /// is open.
    pub waiting: bool,
}

impl Offload {
    pub(super) fn keep(&mut self, file: Kept) {
        self.kept_files += 1;
        self.kept_bytes += file.size;
        self.waiting |= file.reason.passes();
        if self.kept.len() < NAMED {
            self.kept.push(file);
        }
    }
}

impl Reason {
    /// Whether time alone may let the file go.
    fn passes(self) -> bool {
        match self {
            Self::Busy
            | Self::NoDepot
            | Self::DepotSilent
            | Self::Contested
            | Self::Unknown
            | Self::InUse
            | Self::Copying
            | Self::Card => true,
            Self::NotPublished
            | Self::Changed
            | Self::Retired
            | Self::Link
            | Self::Empty
            | Self::Failed => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use banc_blobs::Hash;

    use super::super::{Gone, Version};
    use super::*;

    const RUSH: &str = "Rushes/D01/CamA/A001.mov";
    const PROXY: &str = "Rushes/D01/CamA/Proxy/A001.mov";
    const MUSIC: &str = "Audio/a.wav";
    const EXPORT: &str = "Exports/v1.mov";
    /// The same four, in a project with the numbered folders.
    const NUMBERED: [&str; 4] = [
        "01_RUSHES/D01/CAM_A/CARD_01/A001.mov",
        "01_RUSHES/D01/CAM_A/CARD_01/Proxy/A001.mov",
        "02_AUDIO/MUSIC/a.wav",
        "05_EXPORTS/v1.mov",
    ];
    const ALL: [Keep; 3] = [Keep::Everything, Keep::Proxies, Keep::Nothing];

    fn index(freed: &[&str]) -> Index {
        let gone = Gone {
            version: Version {
                hash: Hash::of(b"x"),
                revision: 1,
            },
            doubled: false,
        };
        Index {
            freed: freed
                .iter()
                .map(|path| ((*path).to_owned(), gone))
                .collect(),
            ..Index::default()
        }
    }

    fn names(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|path| (*path).to_owned()).collect()
    }

    #[test]
    fn what_comes_by_itself() {
        let classic = (Layout::Classic, [RUSH, PROXY, MUSIC, EXPORT]);
        for (layout, paths) in [classic, (Layout::Numbered, NUMBERED)] {
            let comes =
                |keep, freed| paths.map(|path| fetches(keep, layout.class_of(path), false, freed));
            assert_eq!(comes(Keep::Everything, false), [true; 4]);
            assert_eq!(comes(Keep::Proxies, false), [false, true, true, false]);
            assert_eq!(comes(Keep::Nothing, false), [false; 4]);
            for keep in ALL {
                assert_eq!(comes(keep, true), [false; 4], "freed by hand");
            }
        }
        for keep in ALL {
            for class in [Class::Original, Class::Media] {
                assert!(fetches(keep, class, true, true), "someone asks");
            }
        }
    }

    #[test]
    fn a_choice_is_followed_once() {
        let later = "Rushes/D02/CamA/A001.mov";
        follows_once(Layout::Classic, [RUSH, PROXY, MUSIC, EXPORT], later);
        let later = "01_RUSHES/D02/CAM_A/CARD_01/A001.mov";
        follows_once(Layout::Numbered, NUMBERED, later);
    }

    fn follows_once(layout: Layout, paths: [&str; 4], later: &str) {
        let [rush, proxy, music, export] = paths;
        let here = names(&paths);
        let mut index = Index {
            layout,
            ..index(&[rush, proxy])
        };
        let choose = |index: &mut Index, keep, number| {
            index.follow(Some(Choice { keep, number }), here.iter());
        };
        index.follow(None, here.iter());
        assert!(index.to_free.is_empty(), "nobody chose: nothing goes");

        choose(&mut index, Keep::Proxies, 1);
        let freed: Vec<_> = index.freed.keys().map(String::as_str).collect();
        assert_eq!(freed, [rush], "the proxy comes back");
        assert!(index.frees(Keep::Proxies, rush, 0) && index.frees(Keep::Proxies, export, 0));
        assert!(!index.frees(Keep::Proxies, proxy, 0) && !index.frees(Keep::Proxies, music, 0));
        // A card copied since then.
        assert!(!index.frees(Keep::Proxies, later, 0));

        // Freed, then asked for again: the same choice does not take it.
        index.to_free.clear();
        choose(&mut index, Keep::Proxies, 1);
        assert!(!index.frees(Keep::Proxies, rush, 0));
        // Made again, it does.
        choose(&mut index, Keep::Proxies, 2);
        assert!(index.frees(Keep::Proxies, rush, 0));

        choose(&mut index, Keep::Everything, 3);
        assert!(index.freed.is_empty() && index.to_free.is_empty());
        for path in [rush, proxy, music, export] {
            assert!(!index.frees(Keep::Everything, path, 0));
        }
        choose(&mut index, Keep::Nothing, 4);
        for path in [rush, proxy, music, export, later] {
            assert!(index.frees(Keep::Nothing, path, 0), "{path}");
        }
    }

    #[test]
    fn a_file_asked_for_stays_a_while_on_a_workstation_that_keeps_nothing() {
        let mut index = index(&[]);
        let day = ASKED_KEPT.as_secs() as i64;
        index.asked.insert(RUSH.to_owned(), 1_000);
        assert!(!index.frees(Keep::Nothing, RUSH, 1_000));
        assert!(!index.frees(Keep::Nothing, RUSH, 999 + day));
        assert!(index.frees(Keep::Nothing, RUSH, 1_000 + day));
        assert!(index.frees(Keep::Nothing, RUSH, 0), "another clock");
        assert!(index.frees(Keep::Nothing, MUSIC, 1_000));
    }

    #[test]
    fn a_disk_is_never_filled() {
        let disk = |available| Space {
            available,
            total: 1_000 * GB,
        };
        let rush = |size, busy, available| has_room(Class::Original, size, busy, disk(available));
        assert!(rush(10 * GB, 0, 70 * GB));
        assert!(!rush(10 * GB, 0, 69 * GB), "50 stay free");
        assert!(!rush(10 * GB, 1, 70 * GB), "others are on their way");
        assert!(!rush(1, 0, 10 * GB));
        // Editing needs the proxies more than the system needs that room.
        assert!(has_room(Class::Proxy, GB, 0, disk(10 * GB)));
        assert!(!has_room(Class::Media, 5 * GB, 0, disk(10 * GB)));
        assert!(!rush(u64::MAX, u64::MAX, u64::MAX));
        assert_eq!(reserve(Class::Original, 100 * GB), 10 * GB);
        assert_eq!(reserve(Class::Export, 8_000 * GB), 50 * GB);
        assert_eq!(reserve(Class::Proxy, 8_000 * GB), 2 * GB);
    }

    #[test]
    fn only_the_folders_of_freed_files_are_looked_at() {
        let look = |layout, keep, freed: &[&str]| {
            let freed = names(freed);
            folders_to_look_at(layout, keep, freed.iter())
        };
        let freed = [RUSH, "Rushes/D01/CamA/Proxy/A002.mov", EXPORT];
        assert_eq!(
            look(Layout::Classic, Keep::Proxies, &freed),
            ["Rushes/D01/CamA/Proxy", "Rushes/D01/CamA", "Rushes/D01"]
        );
        let folders = look(Layout::Classic, Keep::Nothing, &freed);
        assert_eq!(folders.len(), 3 + Layout::Classic.created().len());
        assert_eq!(folders[0], "Rushes/D01/CamA/Proxy", "the deepest first");
        assert!(!folders.contains(&"Audio/mine".to_owned()));
    }

    #[test]
    fn the_numbered_folders_go_only_with_nothing_kept() {
        let mine = "02_AUDIO/MUSIC/Mine/a.wav";
        let look = |keep| {
            let freed = names(&[NUMBERED[0], mine, NUMBERED[3]]);
            folders_to_look_at(Layout::Numbered, keep, freed.iter())
        };
        let own = [
            "01_RUSHES/D01/CAM_A/CARD_01",
            "01_RUSHES/D01/CAM_A",
            "02_AUDIO/MUSIC/Mine",
            "01_RUSHES/D01",
        ];
        assert_eq!(look(Keep::Proxies), own);
        let folders = look(Keep::Nothing);
        let at = |folder: &str| folders.iter().position(|one| one == folder);
        for folder in Layout::Numbered.created().iter().chain(&own) {
            assert!(at(folder).is_some(), "{folder}");
        }
        assert_eq!(folders.len(), 4 + 7 + 1, "and 02_AUDIO itself");
        for sounds in ["MUSIC", "VOICE", "SFX"] {
            assert!(at(&format!("02_AUDIO/{sounds}")) < at("02_AUDIO"));
        }
    }

    #[test]
    fn a_choice_that_cannot_be_read_frees_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let project = |archived: Option<i64>| -> Project {
            serde_json::from_value(serde_json::json!({
                "id": 1, "uid": "u", "name": "Film", "files": 0, "bytes": 0, "at_depot": 0,
                "created_at": 0, "archived_at": archived,
            }))
            .unwrap()
        };
        let volume = dir.path();
        assert_eq!(of(volume, "Film"), Keep::Proxies);
        assert_eq!(of(volume, "../Film"), Keep::Proxies);
        let first = choose(volume, &project(None), Keep::Nothing).unwrap();
        let second = choose(volume, &project(None), Keep::Nothing).unwrap();
        assert!(second.number > first.number);
        assert_eq!(of(volume, "Film"), Keep::Nothing);
        assert!(check_here(&volume.join("Film")).is_err());

        let error = choose(volume, &project(Some(5)), Keep::Everything).unwrap_err();
        assert_eq!(error.code, "project_archived");
        choose(volume, &project(Some(5)), Keep::Nothing).unwrap();

        let file = volume.join("Film").join(LOCAL_DIR).join(KEEP);
        for broken in [&b"{"[..], br#"{"keep":"invented_later","number":9}"#] {
            fs::write(&file, broken).unwrap();
            assert_eq!(load(&volume.join("Film")), None);
            assert_eq!(of(volume, "Film"), Keep::Proxies);
        }
        // Lost, the index does not take the choice for a new one.
        let known = choose(volume, &project(None), Keep::Proxies).unwrap();
        let mut index = Index::of(&project(None), &volume.join("Film")).unwrap();
        index.follow(Some(known), names(&[RUSH]).iter());
        assert!(index.to_free.is_empty());
    }

    #[test]
    fn a_long_list_is_counted_and_not_named() {
        let mut offload = Offload::default();
        for number in 0..NAMED + 5 {
            offload.keep(Kept {
                path: number.to_string(),
                size: 2,
                reason: Reason::Retired,
                machine: None,
            });
        }
        assert_eq!(offload.kept.len(), NAMED);
        assert_eq!((offload.kept_files, offload.kept_bytes), (205, 410));
        assert!(!offload.waiting, "time changes nothing");
        offload.keep(Kept {
            path: String::new(),
            size: 0,
            reason: Reason::DepotSilent,
            machine: None,
        });
        assert!(offload.waiting);
    }
}
