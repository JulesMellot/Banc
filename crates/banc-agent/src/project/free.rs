//! Frees space on this workstation, file by file, when a person asks.
//!
//! The only code of Banc that deletes a file of a project. Everything here is
//! made so that in doubt the file stays: it must be the one that was shown,
//! with the content of the current revision, and other machines must prove
//! at that very moment that they hold it. For each file, in this order:
//!
//! 1. the index marks it as freed, before anything goes;
//! 2. it is opened without following a link, and read whole;
//! 3. the service gets the proofs, stops serving it, and has the server
//!    withdraw this machine's copy ([`Request::Release`]);
//! 4. it is deleted, if it is still the file that was read.
//!
//! Cut anywhere before the last step, the file is there, and the next
//! synchronization removes the mark and announces the file again.

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::Context;
use banc_blobs::Hash;
use banc_platform::volume::{is_present, open_file, remove_file, Seen};
use banc_proto::folders::Layout;
use banc_proto::local::{
    Content, PlacedFile, ReleaseCheck, Request, Response, Standing, DEPOT_WAIT, RELEASE_PAGE,
};
use banc_proto::project::{self, valid_path, Class, Project, Reply, INDEX, LOCAL_DIR, OPENED};
use serde::{Deserialize, Serialize};

use super::{
    ask, ask_server, folder_of, ingest, lock, place, scan, Index, Known, Progress, ProjectError,
    Remote, Result, Scan, Stamp, QUIET,
};

const CLASSES: [Class; 4] = [Class::Original, Class::Export, Class::Proxy, Class::Media];

pub struct Options {
    /// A file written more recently than this stays.
    pub settle: Duration,
    /// Whether Resolve runs. `None`: the system cannot tell.
    pub resolve: fn() -> Option<bool>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            settle: QUIET,
            resolve: banc_platform::machine::resolve_state,
        }
    }
}

/// A file as the person saw it in the list. What is there at the click must
/// still be this one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub path: String,
    pub hash: Hash,
    #[serde(flatten)]
    stamp: Stamp,
}

/// Why a file stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    NotPublished,
    /// Not the current revision, or not the file that was shown.
    Changed,
    /// Written a moment ago.
    Busy,
    /// Nobody receives a retired file: it would not come back.
    Retired,
    /// Not a plain file with a single name.
    Link,
    NoDepot,
    DepotSilent,
    /// An original with no other copy besides the depot's.
    OnlyCopy,
    OtherSilent,
    /// Another workstation gave up its copy at the same time.
    Contested,
    /// Nobody could tell: offline, or an older server.
    Unknown,
    /// Resolve was opened meanwhile.
    InUse,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub path: String,
    pub size: u64,
    pub reason: Reason,
    /// The machine to switch on.
    pub machine: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub class: Class,
    pub here_files: usize,
    pub here_bytes: u64,
    /// In the whole project.
    pub team_files: usize,
    pub team_bytes: u64,
}

/// What can be freed, for a person to read before anything happens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub usage: Vec<Usage>,
    pub files: Vec<Shown>,
    pub kept: Vec<Kept>,
    /// Unix time, to the day.
    pub opened_at: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Freed {
    pub files: usize,
    pub bytes: u64,
    pub kept: Vec<Kept>,
}

/// What the workstation alone can say of a file, without reading it.
fn judge(
    stamp: Stamp,
    age: Option<Duration>,
    known: Option<Known>,
    team: Option<Remote>,
    settle: Duration,
) -> Result<Remote, Reason> {
    let team = team.ok_or(Reason::NotPublished)?;
    if team.retired {
        return Err(Reason::Retired);
    }
    // Never compared with the team's, or not since it changed.
    let known = known.filter(|known| known.stamp == stamp);
    if known.is_none_or(|known| known.version.hash != team.version.hash) || stamp.size != team.size
    {
        return Err(Reason::Changed);
    }
    // Without a date, nothing would tell that it changes meanwhile.
    if stamp.modified.is_none() {
        return Err(Reason::Failed);
    }
    if age.is_some_and(|age| age < settle) {
        return Err(Reason::Busy);
    }
    Ok(team)
}

/// `Ok` only for enough proofs.
fn verdict(standing: Standing) -> Result<(), (Reason, Option<String>)> {
    Err(match standing {
        Standing::Safe => return Ok(()),
        Standing::NoDepot => (Reason::NoDepot, None),
        Standing::DepotSilent { machine } => (Reason::DepotSilent, Some(machine)),
        Standing::OnlyCopy => (Reason::OnlyCopy, None),
        Standing::OtherSilent { machine } => (Reason::OtherSilent, Some(machine)),
        Standing::Contested => (Reason::Contested, None),
        Standing::Unknown => (Reason::Unknown, None),
    })
}

/// Refuses while the project may be open in Resolve on this workstation.
/// Resolve itself is not asked: the session helper already tells the server
/// once a minute what is open. Nothing told means nothing known.
async fn in_use(socket: &Path, project: i64, resolve: fn() -> Option<bool>) -> Result<()> {
    if resolve() == Some(false) {
        return Ok(());
    }
    let unknown = || {
        ProjectError::new(
            "resolve_unknown",
            "Resolve is open, and nothing says on which project",
        )
    };
    let Response::Status(status) = ask(socket, &Request::Status).await? else {
        return Err(ProjectError::unexpected());
    };
    let me = status.enrollment.ok_or_else(unknown)?.machine_id;
    let told = ask_server(socket, project::Request::Presence).await;
    let Ok(Reply::Presence { present, .. }) = told else {
        return Err(unknown());
    };
    match present.iter().find(|one| one.machine_id == me) {
        Some(one) if one.project == project => Err(ProjectError::new(
            "project_in_resolve",
            "this project is open in Resolve",
        )),
        Some(_) => Ok(()),
        None => Err(unknown()),
    }
}

/// Looks, and changes nothing.
pub async fn plan(
    socket: &Path,
    volume: &Path,
    project: &Project,
    options: &Options,
    mut progress: impl FnMut(Progress),
) -> Result<Plan> {
    let root = folder_of(volume, &project.name)?;
    in_use(socket, project.id, options.resolve).await?;
    let mut index = Index::of(project, &root)?;
    index.refresh(socket, project.id).await?;
    let here = if root.is_dir() {
        scan(&root)?
    } else {
        Scan::default()
    };
    let mut plan = Plan {
        usage: usage(&here, &index),
        files: Vec::new(),
        kept: Vec::new(),
        opened_at: opened_at(&root),
    };
    let mut asked = Vec::new();
    // An empty file frees nothing.
    for (path, stamp) in here.files.iter().filter(|(_, stamp)| stamp.size > 0) {
        let known = index.here.get(path).copied();
        let team = index.team.get(path).copied();
        match judge(*stamp, stamp.age(), known, team, options.settle) {
            Ok(remote) => asked.push(Shown {
                path: path.clone(),
                hash: remote.version.hash,
                stamp: *stamp,
            }),
            Err(reason) => plan.kept.push(Kept {
                path: path.clone(),
                size: stamp.size,
                reason,
                machine: None,
            }),
        }
    }
    let total = asked.len();
    let mut done = 0;
    let mut left = asked.into_iter().peekable();
    while let Some(first) = left.peek() {
        progress(Progress {
            done,
            total,
            path: first.path.clone(),
        });
        let page: Vec<Shown> = left.by_ref().take(RELEASE_PAGE).collect();
        let request = Request::CanRelease {
            files: page
                .iter()
                .map(|file| check(project.layout, file))
                .collect(),
            wait_ms: DEPOT_WAIT.as_millis() as u64,
        };
        let Response::Standings { standings } = ask(socket, &request).await? else {
            return Err(ProjectError::unexpected());
        };
        if standings.len() != page.len() {
            return Err(ProjectError::unexpected());
        }
        done += page.len();
        for (file, standing) in page.into_iter().zip(standings) {
            match verdict(standing) {
                Ok(()) => plan.files.push(file),
                Err((reason, machine)) => plan.kept.push(file.kept(reason, machine)),
            }
        }
    }
    plan.kept.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(plan)
}

fn check(layout: Layout, file: &Shown) -> ReleaseCheck {
    ReleaseCheck {
        content: Content {
            hash: file.hash,
            size: file.stamp.size,
        },
        original: layout.class_of(&file.path) == Class::Original,
    }
}

fn usage(here: &Scan, index: &Index) -> Vec<Usage> {
    CLASSES
        .into_iter()
        .map(|class| {
            let ours = here
                .files
                .iter()
                .filter(|(path, _)| index.layout.class_of(path) == class);
            let team = index
                .team
                .iter()
                .filter(|(path, remote)| !remote.retired && index.layout.class_of(path) == class);
            Usage {
                class,
                here_files: ours.clone().count(),
                here_bytes: ours.map(|(_, stamp)| stamp.size).sum(),
                team_files: team.clone().count(),
                team_bytes: team.map(|(_, remote)| remote.size).sum(),
            }
        })
        .collect()
}

fn opened_at(root: &Path) -> Option<i64> {
    let date = fs::metadata(root.join(LOCAL_DIR).join(OPENED)).ok()?;
    let since = date.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH);
    Some(since.ok()?.as_secs() as i64)
}

impl Shown {
    fn kept(self, reason: Reason, machine: Option<String>) -> Kept {
        Kept {
            path: self.path,
            size: self.stamp.size,
            reason,
            machine,
        }
    }
}

/// Deletes these files here, those that still can be. The others stay, each
/// with its reason.
pub async fn free(
    socket: &Path,
    volume: &Path,
    project: &Project,
    files: &[Shown],
    options: &Options,
    mut progress: impl FnMut(Progress),
) -> Result<Freed> {
    let root = folder_of(volume, &project.name)?;
    let private = root.join(LOCAL_DIR);
    // Held to the end: no synchronization and no copy of a card meanwhile.
    let _sync = lock(&private)?;
    let reports = ingest::folder_of_reports(&root);
    fs::create_dir_all(&reports).context("locking the copies")?;
    let _copies = ingest::lock_for_copy(&reports)?;
    in_use(socket, project.id, options.resolve).await?;

    let saved = private.join(INDEX);
    let mut index = Index::of(project, &root)?;
    index.refresh(socket, project.id).await?;
    // One that is already gone keeps the mark it has, or has not.
    let is_there = |path: &str| place(&root, path).is_ok_and(|full| full.is_file());
    for file in files.iter().filter(|file| is_there(&file.path)) {
        if let Some(remote) = index.team.get(&file.path) {
            index.freed.insert(file.path.clone(), remote.version);
        }
    }
    index.save(&saved)?;

    let mut freed = Freed::default();
    // What is true of every file left, once it is of one.
    let mut stopped: Option<(Reason, Option<String>)> = None;
    for (done, file) in files.iter().enumerate() {
        progress(Progress {
            done,
            total: files.len(),
            path: file.path.clone(),
        });
        let result = match &stopped {
            Some(stopped) => Err(stopped.clone()),
            None => free_one(socket, volume, project, &index, file, options).await,
        };
        match result {
            Ok(()) => {
                freed.files += 1;
                freed.bytes += file.stamp.size;
            }
            Err((reason, machine)) => {
                if matches!(
                    reason,
                    Reason::DepotSilent | Reason::Unknown | Reason::InUse
                ) {
                    stopped = Some((reason, machine.clone()));
                }
                if is_there(&file.path) {
                    index.freed.remove(&file.path);
                }
                freed.kept.push(file.clone().kept(reason, machine));
            }
        }
    }
    // Otherwise the next synchronization removes the marks that are wrong:
    // those files are there.
    if let Err(error) = index.save(&saved) {
        tracing::debug!("saving the index after freeing: {error:#}");
    }
    Ok(freed)
}

async fn free_one(
    socket: &Path,
    volume: &Path,
    project: &Project,
    index: &Index,
    file: &Shown,
    options: &Options,
) -> Result<(), (Reason, Option<String>)> {
    let no = |reason: Reason| (reason, None);
    let gone = |error: io::Error| {
        no(match error.kind() {
            io::ErrorKind::NotFound => Reason::Changed,
            io::ErrorKind::InvalidInput => Reason::Link,
            _ => Reason::Failed,
        })
    };
    if !valid_path(&file.path) || !is_present(volume) {
        return Err(no(Reason::Failed));
    }
    let full = place(&volume.join(&project.name), &file.path).map_err(|_| no(Reason::Failed))?;
    let stamp = Stamp::of(&full).map_err(gone)?;
    let known = index.here.get(&file.path).copied();
    let team = index.team.get(&file.path).copied();
    let team = judge(stamp, stamp.age(), known, team, options.settle).map_err(no)?;
    if stamp != file.stamp || team.version.hash != file.hash {
        return Err(no(Reason::Changed));
    }

    let relative = format!("{}/{}", project.name, file.path);
    let open = open_file(volume, &relative).map_err(gone)?;
    let seen = read(&open, file).map_err(|_| no(Reason::Failed))?;
    let seen = seen.ok_or(no(Reason::Changed))?;

    // Reading a rush takes minutes: Resolve may have been opened since.
    in_use(socket, project.id, options.resolve)
        .await
        .map_err(|_| no(Reason::InUse))?;
    let request = Request::Release {
        file: PlacedFile {
            project: project.name.clone(),
            path: file.path.clone(),
            hash: file.hash,
        },
        size: seen.size,
        project: project.id,
        revision: team.version.revision,
        layout: project.layout,
    };
    match ask(socket, &request).await {
        Ok(Response::Standings { mut standings }) if standings.len() == 1 => {
            verdict(standings.remove(0))?;
        }
        // An older agent, or one that stopped.
        _ => return Err(no(Reason::Unknown)),
    }
    remove_file(volume, &relative, &open, seen).map_err(|error| {
        no(match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::InvalidInput => Reason::Changed,
            _ => Reason::Failed,
        })
    })
}

/// Reads the open file whole. `None`: not the one that was shown, or it
/// changed on the way.
fn read(open: &File, file: &Shown) -> io::Result<Option<Seen>> {
    let expected = Seen {
        size: file.stamp.size,
        modified: file.stamp.modified,
    };
    if Seen::of(&open.metadata()?) != expected {
        return Ok(None);
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(open)?;
    let same = Hash::from(hasher.finalize()) == file.hash;
    Ok((same && Seen::of(&open.metadata()?) == expected).then_some(expected))
}

#[cfg(test)]
mod tests {
    use super::super::Version;
    use super::*;

    #[test]
    fn in_doubt_a_file_stays() {
        let at = |second| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(second));
        let stamp = Stamp {
            size: 5,
            modified: at(100),
        };
        let version = |content: &[u8], revision| Version {
            hash: Hash::of(content),
            revision,
        };
        let known = |content, stamp| {
            Some(Known {
                version: version(content, 1),
                stamp,
            })
        };
        let team = |content, retired| {
            Some(Remote {
                version: version(content, 2),
                size: 5,
                retired,
            })
        };
        let old = Some(Duration::from_secs(500));
        let judge = |stamp, age, known, team| {
            judge(stamp, age, known, team, QUIET).map(|remote| remote.version.revision)
        };
        let ours = known(b"music", stamp);
        let same = team(b"music", false);
        assert_eq!(judge(stamp, old, ours, same), Ok(2));
        assert_eq!(judge(stamp, old, ours, None), Err(Reason::NotPublished));
        assert_eq!(judge(stamp, old, None, same), Err(Reason::Changed));
        assert_eq!(
            judge(stamp, old, ours, team(b"music", true)),
            Err(Reason::Retired)
        );
        assert_eq!(
            judge(stamp, old, ours, team(b"other", false)),
            Err(Reason::Changed),
            "someone published another revision"
        );
        let touched = Stamp {
            modified: at(101),
            ..stamp
        };
        assert_eq!(judge(touched, old, ours, same), Err(Reason::Changed));
        let recent = Some(Duration::from_secs(5));
        assert_eq!(judge(stamp, recent, ours, same), Err(Reason::Busy));
        let undated = Stamp {
            modified: None,
            ..stamp
        };
        let known = known(b"music", undated);
        assert_eq!(judge(undated, None, known, same), Err(Reason::Failed));
    }

    #[test]
    fn only_one_word_lets_a_file_go() {
        let machine = || "nas".to_owned();
        for standing in [
            Standing::NoDepot,
            Standing::DepotSilent { machine: machine() },
            Standing::OnlyCopy,
            Standing::OtherSilent { machine: machine() },
            Standing::Contested,
            Standing::Unknown,
            // From a newer agent.
            serde_json::from_str(r#"{"state":"invented_later"}"#).unwrap(),
        ] {
            assert!(verdict(standing.clone()).is_err(), "{standing:?}");
        }
        assert!(verdict(Standing::Safe).is_ok());
    }
}
