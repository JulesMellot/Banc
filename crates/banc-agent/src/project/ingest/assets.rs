//! Copies the sounds, images and videos that someone dropped: verified like
//! the files of a card, but each on its own. One that cannot be read does not
//! hold up the others, and none takes the place of another file: the same
//! content is used, and another one gets a number.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::Context;
use banc_blobs::Hash;
use serde::{Deserialize, Serialize};

use super::super::originals::same;
use super::super::{place, Conflict, Remote, Result, Stamp};
use super::{folder_of_reports, lock_for_copy, Fault, Here, Meter, Progress, Run, Team, PIECE};

/// In the folder of the reports. Not one of them: no card.
const LOG: &str = "assets.log";

/// A file to copy.
#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub from: PathBuf,
    pub(in super::super) stamp: Stamp,
    /// The place it wants in the project.
    pub target: String,
}

/// A line of the log.
#[derive(Debug, Serialize, Deserialize)]
struct Line {
    path: String,
    hash: Hash,
    stamp: Stamp,
    /// It was there before someone else published this name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    was: Option<String>,
}

/// What each file had in it when it was copied.
pub(super) fn contents(reports: &Path) -> BTreeMap<String, (Stamp, Hash)> {
    let mut found = BTreeMap::new();
    let text = fs::read(reports.join(LOG)).unwrap_or_default();
    // A line that was cut costs one more read of its file.
    for line in text.split(|byte| *byte == b'\n') {
        if let Ok(line) = serde_json::from_slice::<Line>(line) {
            if let Some(was) = line.was {
                found.remove(&was);
            }
            found.insert(line.path, (line.stamp, line.hash));
        }
    }
    found
}

struct Log(File);

impl Log {
    fn open(reports: &Path) -> io::Result<Self> {
        let mut options = File::options();
        let file = options.append(true).create(true).open(reports.join(LOG));
        Ok(Self(file?))
    }

    /// The line break first, as in the reports.
    fn add(&mut self, line: &Line) -> io::Result<()> {
        let mut text = b"\n".to_vec();
        serde_json::to_writer(&mut text, line)?;
        self.0.write_all(&text)
    }
}

/// Follows the files that got another name when they were published.
pub(in super::super) fn follow(root: &Path, conflicts: &[Conflict]) -> io::Result<()> {
    let reports = folder_of_reports(root);
    let known = contents(&reports);
    for conflict in conflicts {
        let Some((_, hash)) = known.get(&conflict.path) else {
            continue;
        };
        let now = place(root, &conflict.kept_as).ok();
        if let Some(stamp) = now.and_then(|path| Stamp::of(&path).ok()) {
            Log::open(&reports)?.add(&Line {
                path: conflict.kept_as.clone(),
                hash: *hash,
                stamp,
                was: Some(conflict.path.clone()),
            })?;
        }
    }
    Ok(())
}

/// The names of the project, by what makes two of them the same on macOS or
/// Windows, with the size of each.
pub(in super::super) struct Places {
    files: BTreeMap<String, Vec<(String, u64)>>,
    folders: BTreeMap<String, String>,
}

/// What seems to become of a file, before it is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in super::super) enum Likely {
    New,
    /// A file of this size has its name.
    There,
    /// Another file has its name.
    Renamed,
}

impl Places {
    pub(in super::super) fn new(team: &Team, here: &Here) -> Self {
        let mut places = Self {
            files: BTreeMap::new(),
            folders: BTreeMap::new(),
        };
        // The disk first: its spelling is the one that a system shows.
        for (path, stamp) in &here.0 {
            places.add(path, stamp.size);
        }
        for (path, remote) in &team.0 {
            places.add(path, remote.size);
        }
        places
    }

    fn add(&mut self, path: &str, size: u64) {
        for (end, _) in path.match_indices('/') {
            let folder = &path[..end];
            let known = self.folders.entry(same(folder));
            known.or_insert_with(|| folder.to_owned());
        }
        let known = self.files.entry(same(path)).or_default();
        if !known.iter().any(|(one, _)| one == path) {
            known.push((path.to_owned(), size));
        }
    }

    /// The same path, in the folders that are there already under another
    /// spelling: they would be one on macOS and Windows.
    fn spelled(&self, path: &str) -> String {
        let (folders, file) = path.rsplit_once('/').unwrap_or(("", path));
        let mut at = String::new();
        for name in folders.split('/').filter(|name| !name.is_empty()) {
            let next = if at.is_empty() {
                name.to_owned()
            } else {
                format!("{at}/{name}")
            };
            at = self.folders.get(&same(&next)).cloned().unwrap_or(next);
        }
        format!("{at}/{file}")
    }

    /// Only from the names and the sizes. Remembers the name as taken.
    pub(in super::super) fn guess(&mut self, target: &str, size: u64) -> Likely {
        let path = self.spelled(target);
        let likely = match self.files.get(&same(&path)) {
            None => Likely::New,
            Some(known) if known.iter().any(|(_, one)| *one == size) => Likely::There,
            Some(_) => Likely::Renamed,
        };
        if likely == Likely::New {
            self.add(&path, size);
        }
        likely
    }
}

/// `theme.wav`, `theme 2.wav`, `theme 3.wav`.
fn numbered(path: &str, number: u32) -> String {
    if number == 1 {
        return path.to_owned();
    }
    let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
    match file.rsplit_once('.') {
        Some((stem, end)) => format!("{folder}/{stem} {number}.{end}"),
        None => format!("{folder}/{file} {number}"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failed {
    /// Where it was.
    pub path: PathBuf,
    /// See `error.<code>` in the interface.
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Renamed {
    pub wanted: String,
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copied {
    pub copied: usize,
    /// The project had them, with the same content.
    pub already: usize,
    pub renamed: Vec<Renamed>,
    pub failed: Vec<Failed>,
}

struct Work<'a, F> {
    run: Run<'a, F>,
    places: Places,
}

/// Copies these files into the project. Blocks for as long as it takes.
pub(in super::super) fn copy(
    root: &Path,
    team: &Team,
    assets: &[Asset],
    progress: impl FnMut(Progress),
) -> Result<Copied> {
    let mut done = Copied::default();
    if assets.is_empty() {
        return Ok(done);
    }
    let reports = folder_of_reports(root);
    fs::create_dir_all(&reports).context("creating the project folder")?;
    let _lock = lock_for_copy(&reports)?;
    let folder = reports.join("tmp");
    // What a copy that was cut left. The lock is held.
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).context("creating the working folder")?;
    let mut log = Log::open(&reports).context("writing the report")?;
    let bytes: u64 = assets.iter().map(|asset| asset.stamp.size).sum();
    let mut work = Work {
        places: Places::new(team, &Here::of(root)?),
        run: Run {
            source: Path::new(""),
            root,
            folder: String::new(),
            work: &folder,
            team: &team.0,
            seen: BTreeMap::new(),
            meter: Meter {
                done: 0,
                total: assets.len(),
                read: 0,
                work: bytes.saturating_mul(2),
                said: None,
                say: progress,
            },
            buffer: vec![0; PIECE],
        },
    };
    for asset in assets {
        match work.bring(asset) {
            Ok((path, hash, is_new)) => {
                let stamp = place(root, &path).ok().and_then(|at| Stamp::of(&at).ok());
                if let Some(stamp) = stamp {
                    let was = None;
                    log.add(&Line {
                        path: path.clone(),
                        hash,
                        stamp,
                        was,
                    })
                    .context("writing the report")?;
                }
                if !is_new {
                    done.already += 1;
                } else {
                    done.copied += 1;
                    if path != work.places.spelled(&asset.target) {
                        let wanted = asset.target.clone();
                        done.renamed.push(Renamed { wanted, path });
                    }
                }
            }
            // Of this workstation: the next ones would fail too.
            Err(Fault::Disk(error)) => return Err(error.into()),
            Err(fault) => done.failed.push(Failed {
                path: asset.from.clone(),
                code: fault.stopped("").code,
            }),
        }
        work.run.meter.done += 1;
    }
    let _ = fs::remove_dir_all(&folder);
    log.0.sync_all().context("writing the report")?;
    if done.copied + done.already > 0 {
        super::arrived(&reports).context("writing the report")?;
    }
    Ok(done)
}

impl<F: FnMut(Progress)> Work<'_, F> {
    /// Gives the place of the file, its content, and whether it is new there.
    fn bring(&mut self, asset: &Asset) -> std::result::Result<(String, Hash, bool), Fault> {
        let disk = |error: io::Error| Fault::Disk(error.into());
        let Asset {
            from,
            stamp,
            target,
        } = asset;
        let wanted = self.places.spelled(target);
        let temporary = self.run.work.join("file");
        let mut hash = None;
        let mut is_written = false;
        let mut number = 1;
        loop {
            let path = numbered(&wanted, number);
            if let Some(known) = self.places.files.get(&same(&path)).cloned() {
                for (there, _) in known.iter().filter(|(_, size)| *size == stamp.size) {
                    let ours = match hash {
                        Some(hash) => hash,
                        None => self.run.read_card(from, target, *stamp, None)?,
                    };
                    hash = Some(ours);
                    if self.holds(there, ours)? {
                        return Ok((there.clone(), ours, false));
                    }
                }
                number += 1;
                continue;
            }
            if !is_written {
                hash = Some(self.run.write(from, &temporary, target, *stamp)?);
                is_written = true;
            }
            let to = place(self.run.root, &path).map_err(Fault::Disk)?;
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(disk)?;
            }
            match banc_platform::fs::rename_new(&temporary, &to) {
                // Someone made it since: the next name, if it is another file.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    let size = Stamp::of(&to).map_or(u64::MAX, |stamp| stamp.size);
                    self.places.add(&path, size);
                }
                renamed => {
                    renamed.map_err(disk)?;
                    self.places.add(&path, stamp.size);
                    return Ok((path, hash.unwrap_or_else(|| Hash::of(b"")), true));
                }
            }
        }
    }

    /// Whether the project has this content at this place. A retired file is
    /// not given to the others: it does not count.
    fn holds(&mut self, path: &str, hash: Hash) -> std::result::Result<bool, Fault> {
        let team: Option<&Remote> = self.run.team.get(path);
        if team.is_some_and(|remote| remote.retired) {
            return Ok(false);
        }
        let of_the_team = team.is_some_and(|remote| remote.version.hash == hash);
        let there = place(self.run.root, path).map_err(Fault::Disk)?;
        if there.exists() {
            Ok(self.run.read_back(&there, path)? == hash)
        } else {
            Ok(of_the_team)
        }
    }
}
