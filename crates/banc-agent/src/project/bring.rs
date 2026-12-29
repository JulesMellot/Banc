//! Brings what a person dropped into a project: reads the names, sizes and
//! dates, shows what [`super::sort`] makes of them, and once the person
//! agrees copies the cards and the loose rushes with [`super::ingest`], the
//! rest with [`super::ingest::assets`].
//!
//! The sources are only read. What was agreed is written down first, in
//! `.banc/ingest/order.json`, and stays there until all of it is copied: a
//! copy that was cut goes on from there, with the same answers.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::Context;
use banc_blobs::Hash;
use banc_proto::folders::{Folder, Layout};
use banc_proto::project::Project;
use serde::{Deserialize, Serialize};

use super::ingest::assets::{self, Asset, Likely, Places};
use super::ingest::{self, folder_of_reports, Destination, Here, Order, Outcome, Problem};
use super::ingest::{plan::fits, plan::is_from_the_system, Progress, Team};
use super::keep::check_here;
use super::shoot::{self, Decision};
use super::sort::{self, target, DayFrom, Dropped, Goes, Group, Guess, Kind};
use super::{check_open, folder_of, is_clutter, ProjectError, Report, Result, Stamp};

pub use super::ingest::assets::{Copied, Failed, Renamed};

/// In the folder of the reports.
const ORDER: &str = "order.json";
const LOCK: &str = "order.lock";
/// Someone dropped a whole disk by mistake.
const MAX_FILES: usize = 500_000;
/// Named in an answer. The rest is counted.
const MAX_NAMED: usize = 20;
const EXAMPLES: usize = 4;

/// What a person dropped, and what they decided of it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Wish {
    pub sources: Vec<PathBuf>,
    /// One per group of the plan, in its order. Empty: what Banc proposes.
    #[serde(default)]
    pub choices: Vec<Choice>,
    /// Of the plan that the person saw.
    #[serde(default)]
    pub mark: Option<Hash>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub goes: Goes,
    #[serde(default)]
    pub day: u16,
    #[serde(default)]
    pub camera: String,
}

impl Choice {
    fn proposed(group: &Group) -> Self {
        Self {
            goes: group.kind.proposed(),
            day: group.day,
            camera: group.camera.clone(),
        }
    }
}

/// Why something that was dropped stays where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Hidden,
    Link,
    Unreadable,
    /// It cannot be written in the list of the team.
    BadName,
    /// In the Banc volume already, or around it.
    InBanc,
    /// Its folders and its name are too long for one of the systems.
    TooLong,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    pub path: String,
    pub reason: Reason,
}

/// A group of the plan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Shown {
    pub kind: Kind,
    /// Of the card or of the folder.
    pub name: Option<String>,
    /// `None` if the files come from several places.
    pub source: Option<String>,
    pub files: usize,
    pub bytes: u64,
    /// The first files.
    pub names: Vec<String>,
    /// Why Banc thinks that these are rushes. `None` if it is sure.
    pub guess: Option<Guess>,
    /// Some sounds go with the music, the voices or the effects because of
    /// the names of their folders.
    #[serde(default)]
    pub by_name: bool,
    pub day_from: DayFrom,
    pub camera_known: bool,
    pub may_go: Vec<Goes>,
    pub choice: Choice,
    /// For rushes that go somewhere.
    pub destination: Option<Destination>,
    /// Of the project, for the others.
    pub folders: Vec<String>,
    pub folders_total: usize,
    /// The project seems to have them.
    pub already: usize,
    /// Another file has their name: they get a number.
    pub renamed: usize,
    /// This group cannot be copied. The others can.
    pub problems: Vec<Problem>,
    pub problems_total: usize,
    pub error: Option<String>,
}

impl Shown {
    pub fn can_go(&self) -> bool {
        self.problems_total == 0 && self.error.is_none()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub mark: Hash,
    pub groups: Vec<Shown>,
    pub left_out: Vec<LeftOut>,
    pub left_out_total: usize,
    /// Of the groups that go somewhere.
    pub files: usize,
    pub bytes: u64,
    /// To write.
    pub needed: u64,
    pub available: u64,
    pub fits: bool,
}

// ------------------------------------------------------------- the sources

/// Everything that was dropped.
#[derive(Debug, Default)]
struct Drops {
    dropped: Vec<Dropped>,
    left_out: Vec<LeftOut>,
    files: usize,
}

impl Drops {
    /// Reads names, sizes and dates.
    fn read(sources: &[PathBuf], volume: &Path) -> Result<Self> {
        let unreadable = |path: &Path, error: io::Error| {
            ProjectError::new("ingest_source", format!("{}: {error}", path.display()))
        };
        let volume = volume.canonicalize().context("reading the volume")?;
        let mut roots = BTreeSet::new();
        for source in sources {
            if !source.is_absolute() {
                return Err(ProjectError::new("bad_request", "a relative path"));
            }
            // A link that someone drops is followed: they chose it. Those
            // inside a folder are not.
            roots.insert(source.canonicalize().map_err(|e| unreadable(source, e))?);
        }
        let mut drops = Self::default();
        let mut loose: BTreeMap<PathBuf, Dropped> = BTreeMap::new();
        for real in &roots {
            // With a folder, what is in it.
            if real.ancestors().skip(1).any(|above| roots.contains(above)) {
                continue;
            }
            let root = banc_platform::fs::plain_path(real.clone());
            if real.starts_with(&volume) || volume.starts_with(real) {
                drops.leave(root.display().to_string(), Reason::InBanc);
                continue;
            }
            if real.is_dir() {
                let mut drop = Dropped {
                    name: name_of(&root),
                    is_disk: banc_platform::fs::is_mount_root(real),
                    above: names_above(&root),
                    root,
                    ..Dropped::default()
                };
                drops.walk(&mut drop)?;
                drops.dropped.push(drop);
                continue;
            }
            let stamp = Stamp::of(real).map_err(|e| unreadable(&root, e))?;
            let shown = root.display().to_string();
            let (Some(parent), Some(name)) = (root.parent(), root.file_name()) else {
                continue;
            };
            match name.to_str() {
                None => drops.leave(shown, Reason::BadName),
                Some(name) if is_from_the_system(name) => {}
                Some(name) if is_clutter(name) => drops.leave(shown, Reason::Hidden),
                Some(name) => {
                    let beside = loose.entry(parent.to_owned()).or_insert_with(|| Dropped {
                        root: parent.to_owned(),
                        above: name_of(parent)
                            .into_iter()
                            .chain(names_above(parent))
                            .collect(),
                        ..Dropped::default()
                    });
                    beside.files.insert(name.to_owned(), stamp);
                }
            }
        }
        drops.dropped.extend(loose.into_values());
        drops.dropped.retain(|drop| !drop.files.is_empty());
        Ok(drops)
    }

    fn leave(&mut self, path: String, reason: Reason) {
        self.left_out.push(LeftOut { path, reason });
    }

    fn walk(&mut self, drop: &mut Dropped) -> Result<()> {
        let mut folders = vec![(drop.root.clone(), String::new())];
        while let Some((folder, prefix)) = folders.pop() {
            let shown = |path: &str| inside(&drop.root, path).display().to_string();
            let Ok(entries) = fs::read_dir(&folder) else {
                self.leave(shown(prefix.trim_end_matches('/')), Reason::Unreadable);
                continue;
            };
            for entry in entries {
                let Ok((entry, kind)) = entry.and_then(|e| e.file_type().map(|kind| (e, kind)))
                else {
                    self.leave(shown(&prefix), Reason::Unreadable);
                    continue;
                };
                let name = entry.file_name();
                let lossy = name.to_string_lossy();
                if is_from_the_system(&lossy) {
                    continue;
                }
                let path = format!("{prefix}{lossy}");
                if is_clutter(&lossy) {
                    self.leave(shown(&path), Reason::Hidden);
                } else if name.to_str().is_none() {
                    self.leave(shown(&path), Reason::BadName);
                } else if kind.is_dir() {
                    folders.push((entry.path(), format!("{path}/")));
                } else if !kind.is_file() {
                    self.leave(shown(&path), Reason::Link);
                } else if let Ok(stamp) = Stamp::of(&entry.path()) {
                    drop.files.insert(path, stamp);
                    self.files += 1;
                    if self.files > MAX_FILES {
                        let message = format!("more than {MAX_FILES} files");
                        return Err(ProjectError::new("drop_too_many", message));
                    }
                } else {
                    self.leave(shown(&path), Reason::Unreadable);
                }
            }
        }
        Ok(())
    }

    /// What tells these files, sizes and dates from any others.
    fn mark(&self) -> Hash {
        let mut hasher = blake3::Hasher::new();
        for drop in &self.dropped {
            let root = drop.root.to_string_lossy();
            hasher.update(format!("{root:?}\n").as_bytes());
            for (path, Stamp { size, modified }) in &drop.files {
                let since = modified.map(|at| match at.duration_since(SystemTime::UNIX_EPOCH) {
                    Ok(after) => (true, after),
                    Err(before) => (false, before.duration()),
                });
                hasher.update(format!("{path:?} {size} {since:?}\n").as_bytes());
            }
        }
        hasher.finalize().into()
    }
}

/// A path with `/`, under a folder of this system. `join` alone would keep the
/// `/` on Windows, and add one at the end for the folder itself.
fn inside(root: &Path, path: &str) -> PathBuf {
    let mut whole = root.to_owned();
    whole.extend(path.split('/').filter(|name| !name.is_empty()));
    whole
}

fn name_of(path: &Path) -> Option<String> {
    Some(path.file_name()?.to_string_lossy().into_owned())
}

/// The nearest first.
fn names_above(path: &Path) -> Vec<String> {
    path.ancestors().skip(1).filter_map(name_of).collect()
}

// ---------------------------------------------------------------- the plan

/// What was dropped, sorted, with what the person decided.
struct Sorted {
    drops: Drops,
    groups: Vec<(Group, Choice)>,
    mark: Hash,
    layout: Layout,
}

impl Sorted {
    fn new(volume: &Path, project: &Project, wish: &Wish, team: &Team) -> Result<Self> {
        check_open(project)?;
        // An unplugged disk says so.
        check_here(&folder_of(volume, &project.name)?)?;
        let drops = Drops::read(&wish.sources, volume)?;
        if drops.dropped.is_empty() && drops.left_out.is_empty() {
            return Err(ProjectError::new("ingest_empty", "no file to copy"));
        }
        let mark = drops.mark();
        let groups = sort::sort(&drops.dropped, &ingest::days(volume, project, team)?);
        let changed = || ProjectError::new("drop_changed", "the files changed since the plan");
        if wish.mark.is_some_and(|seen| seen != mark) {
            return Err(changed());
        }
        let choices: Vec<Choice> = if wish.choices.is_empty() {
            groups.iter().map(Choice::proposed).collect()
        } else {
            wish.choices.clone()
        };
        if choices.len() != groups.len() {
            return Err(changed());
        }
        for (group, choice) in groups.iter().zip(&choices) {
            if !group.kind.may_go().contains(&choice.goes) {
                let message = format!("{:?} cannot go to {:?}", group.kind, choice.goes);
                return Err(ProjectError::new("bad_request", message));
            }
        }
        Ok(Self {
            groups: groups.into_iter().zip(choices).collect(),
            drops,
            mark,
            layout: project.layout,
        })
    }

    /// Of a group that goes with the rushes.
    fn order(&self, group: &Group, choice: &Choice) -> Order {
        let source = inside(&self.drops.dropped[group.dropped].root, &group.root);
        let order = Order::card(source, choice.day, choice.camera.clone());
        if group.kind == Kind::Card {
            return order;
        }
        let start = group.root.len() + usize::from(!group.root.is_empty());
        let files = group.files.iter().map(|(_, path)| path[start..].to_owned());
        Order {
            only: Some(files.collect()),
            loose: true,
            ..order
        }
    }

    /// The files of a group that goes to a folder of the project. In `Err`,
    /// one whose path would be too long.
    fn assets<'a>(
        &'a self,
        group: &'a Group,
        folder: Folder,
    ) -> impl Iterator<Item = Result<Asset, String>> + 'a {
        group.files.iter().map(move |(number, path)| {
            let drop = &self.drops.dropped[*number];
            let from = inside(&drop.root, path);
            match target(self.layout, drop, path, folder) {
                Some(target) => Ok(Asset {
                    from,
                    stamp: drop.files[path],
                    target,
                }),
                None => Err(from.display().to_string()),
            }
        })
    }

    fn show(&self, group: &Group, choice: &Choice) -> Shown {
        let first = group.files.first().map(|(number, _)| *number);
        let alone = group.files.iter().all(|(number, _)| Some(*number) == first);
        let drop = first.filter(|_| alone).map(|n| &self.drops.dropped[n]);
        let name = match group.root.rsplit('/').next() {
            Some("") | None => drop.and_then(|drop| drop.name.clone()),
            Some(name) => Some(name.to_owned()),
        };
        let names = group.files.iter().take(EXAMPLES);
        Shown {
            kind: group.kind,
            name,
            source: drop.map(|drop| inside(&drop.root, &group.root).display().to_string()),
            files: group.files.len(),
            bytes: group.bytes,
            names: names
                .map(|(_, path)| path.rsplit('/').next().unwrap_or(path).to_owned())
                .collect(),
            guess: group.guess,
            by_name: false,
            day_from: group.day_from,
            camera_known: group.camera_known,
            may_go: group.kind.may_go().to_vec(),
            choice: choice.clone(),
            destination: None,
            folders: Vec::new(),
            folders_total: 0,
            already: 0,
            renamed: 0,
            problems: Vec::new(),
            problems_total: 0,
            error: None,
        }
    }

    fn plan(&self, volume: &Path, project: &Project, team: &Team) -> Result<Plan> {
        let here = Here::read(volume, project)?;
        let mut places = Places::new(team, &here);
        let mut promised = Vec::new();
        let mut left_out = self.drops.left_out.clone();
        let mut needed = 0_u64;
        let mut groups = Vec::new();
        for (group, choice) in &self.groups {
            let mut shown = self.show(group, choice);
            if choice.goes == Goes::Rushes {
                let order = self.order(group, choice);
                match ingest::preview(volume, project, &order, team, &here, &promised) {
                    Ok(preview) => {
                        shown.problems_total = preview.problems.len();
                        shown.problems = preview.problems;
                        shown.problems.truncate(MAX_NAMED);
                        if shown.can_go() {
                            needed += preview.bytes;
                            promised.push(preview.destination.folder.clone());
                        }
                        shown.destination = Some(preview.destination);
                    }
                    Err(error) => shown.error = Some(error.code),
                }
            } else if let Some(folder) = choice.goes.folder() {
                shown.by_name = group.files.iter().any(|(number, path)| {
                    let drop = &self.drops.dropped[*number];
                    let place = sort::folder_for(self.layout, drop, path, folder);
                    place != self.layout.folder(folder)
                });
                let mut folders = BTreeSet::new();
                for asset in self.assets(group, folder) {
                    let asset = match asset {
                        Ok(asset) => asset,
                        Err(path) => {
                            shown.files -= 1;
                            left_out.push(LeftOut {
                                path,
                                reason: Reason::TooLong,
                            });
                            continue;
                        }
                    };
                    match places.guess(&asset.target, asset.stamp.size) {
                        Likely::There => shown.already += 1,
                        likely => {
                            needed += asset.stamp.size;
                            shown.renamed += usize::from(likely == Likely::Renamed);
                        }
                    }
                    let folder = asset.target.rsplit_once('/').map(|(folder, _)| folder);
                    folders.insert(folder.unwrap_or_default().to_owned());
                }
                shown.folders_total = folders.len();
                shown.folders = folders.into_iter().take(MAX_NAMED).collect();
            }
            groups.push(shown);
        }
        let available = banc_platform::fs::available_space(volume).context("measuring the disk")?;
        let going = || {
            let groups = groups.iter();
            groups.filter(|one| one.choice.goes != Goes::Nowhere && one.can_go())
        };
        Ok(Plan {
            mark: self.mark,
            files: going().map(|group| group.files).sum(),
            bytes: going().map(|group| group.bytes).sum(),
            left_out_total: left_out.len(),
            left_out: left_out.into_iter().take(MAX_NAMED).collect(),
            needed,
            available,
            fits: fits(needed, available),
            groups,
        })
    }
}

/// What to do of a folder that a person chose as a card. Only looks.
pub fn card(
    volume: &Path,
    project: &Project,
    source: &Path,
    team: &Team,
) -> Result<(PathBuf, Decision)> {
    let wish = Wish {
        sources: vec![source.to_owned()],
        ..Wish::default()
    };
    let sorted = Sorted::new(volume, project, &wish, team)?;
    let in_banc = |left: &LeftOut| left.reason == Reason::InBanc;
    if sorted.drops.left_out.iter().any(in_banc) {
        let message = "the source and the Banc volume are in one another";
        return Err(ProjectError::new("ingest_source_inside", message));
    }
    let Some(drop) = sorted.drops.dropped.first() else {
        return Err(ProjectError::new("ingest_empty", "no file to copy"));
    };
    let groups: Vec<Group> = sorted.groups.into_iter().map(|(group, _)| group).collect();
    let cameras = ingest::cameras(volume, project, team)?;
    let mut decision = shoot::decide(&sorted.drops.dropped, &groups, &cameras);
    let source = match &decision {
        Decision::Copy { root, .. } | Decision::Ask { root, .. } => inside(&drop.root, root),
        Decision::Choose => return Ok((drop.root.clone(), decision)),
    };
    let before = ingest::before(&folder_of(volume, &project.name)?, &source)?;
    decision = shoot::as_before(decision, before);
    if let Decision::Ask { question, .. } = &mut decision {
        question.source.clone_from(&source);
    }
    Ok((source, decision))
}

/// What a copy would do. Only looks.
pub fn plan(volume: &Path, project: &Project, wish: &Wish, team: &Team) -> Result<Plan> {
    Sorted::new(volume, project, wish, team)?.plan(volume, project, team)
}

// ---------------------------------------------------------------- the copy

/// What was agreed, until all of it is copied.
#[derive(Debug, Serialize, Deserialize)]
struct Pending {
    at: i64,
    #[serde(flatten)]
    wish: Wish,
    /// Groups of the plan that are copied.
    done: BTreeSet<usize>,
}

fn read_pending(reports: &Path) -> Result<Option<Pending>> {
    match fs::read(reports.join(ORDER)) {
        // Of a version that wrote it otherwise: the person drops again.
        Ok(json) => Ok(serde_json::from_slice(&json).ok()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(anyhow::Error::from(error)
            .context("reading the agreed copy")
            .into()),
    }
}

impl Pending {
    fn save(&self, reports: &Path) -> Result<()> {
        let write = || -> anyhow::Result<()> {
            let temporary = reports.join("order.tmp");
            let file = File::create(&temporary)?;
            serde_json::to_writer(&file, self)?;
            file.sync_all()?;
            Ok(fs::rename(&temporary, reports.join(ORDER))?)
        };
        Ok(write().context("writing the agreed copy")?)
    }
}

/// Held for the whole copy. `None` if there is one.
fn lock(reports: &Path) -> Result<Option<File>> {
    let file = File::create(reports.join(LOCK)).context("locking the copy")?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(error)) => Err(anyhow::Error::from(error).into()),
    }
}

fn lock_or_refuse(reports: &Path) -> Result<File> {
    lock(reports)?.ok_or_else(|| {
        ProjectError::new(
            "ingest_running",
            "files are already being copied into this project",
        )
    })
}

fn forget(reports: &Path) -> Result<()> {
    match fs::remove_file(reports.join(ORDER)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(anyhow::Error::from(error)
            .context("forgetting the agreed copy")
            .into()),
        _ => Ok(()),
    }
}

/// A copy that did not end, or that runs.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Unfinished {
    pub at: i64,
    pub running: bool,
    pub sources: Vec<PathBuf>,
}

pub fn look(volume: &Path, name: &str) -> Result<Option<Unfinished>> {
    let reports = folder_of_reports(&folder_of(volume, name)?);
    let Some(pending) = read_pending(&reports)? else {
        return Ok(None);
    };
    Ok(Some(Unfinished {
        at: pending.at,
        running: lock(&reports)?.is_none(),
        sources: pending.wish.sources,
    }))
}

/// Does not go on with a copy. What it brought stays.
pub fn give_up(volume: &Path, name: &str) -> Result<()> {
    let reports = folder_of_reports(&folder_of(volume, name)?);
    if read_pending(&reports)?.is_none() {
        return Ok(());
    }
    let _lock = lock_or_refuse(&reports)?;
    forget(&reports)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    Copied,
    /// Nothing was copied: a name, or another file at its place.
    Refused,
    /// The report of the card says why.
    Stopped,
}

/// How a card, or loose rushes, ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    /// In the plan.
    pub group: usize,
    pub name: Option<String>,
    pub ended: Ended,
    pub code: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Brought {
    pub cards: Vec<Card>,
    pub assets: Copied,
    /// The first ones of `assets.failed` and `assets.renamed` are named.
    pub failed_total: usize,
    pub renamed_total: usize,
    /// The files are here, but not at the team.
    pub publish_error: Option<String>,
    /// All that was agreed and could be copied is.
    pub complete: bool,
}

/// Goes on with the copy that did not end.
pub async fn resume(
    volume: &Path,
    project: &Project,
    team: &Team,
    progress: impl FnMut(Progress),
    publish: impl AsyncFnMut() -> Result<Report>,
) -> Result<Brought> {
    let reports = folder_of_reports(&folder_of(volume, &project.name)?);
    let pending = read_pending(&reports)?
        .ok_or_else(|| ProjectError::new("drop_nothing", "no copy to go on with"))?;
    let _lock = lock_or_refuse(&reports)?;
    run(volume, project, team, pending, progress, publish).await
}

/// Copies what the person agreed to, the rushes first: they are the ones
/// that only exist on a card. `publish` gives the team what is copied; it is
/// called after each card, so that a long copy is safe card by card.
pub async fn copy(
    volume: &Path,
    project: &Project,
    wish: Wish,
    team: &Team,
    progress: impl FnMut(Progress),
    publish: impl AsyncFnMut() -> Result<Report>,
) -> Result<Brought> {
    let reports = folder_of_reports(&folder_of(volume, &project.name)?);
    fs::create_dir_all(&reports).context("creating the project folder")?;
    let _lock = lock_or_refuse(&reports)?;
    let pending = Pending {
        at: ingest::now(),
        wish,
        done: BTreeSet::new(),
    };
    run(volume, project, team, pending, progress, publish).await
}

/// How far a copy of several groups is, by the size of each.
struct Whole<F> {
    files: usize,
    bytes: u64,
    /// Of the groups that are over.
    past_files: usize,
    past_bytes: u64,
    say: F,
}

impl<F: FnMut(Progress)> Whole<F> {
    fn say(&mut self, bytes: u64, of_group: Progress) {
        let now = u128::from(bytes) * u128::from(of_group.percent);
        let percent = (u128::from(self.past_bytes) * 100 + now)
            .checked_div(u128::from(self.bytes))
            .map_or(100, |percent| percent.min(100) as u8);
        (self.say)(Progress {
            done: self.past_files + of_group.done,
            total: self.files,
            percent,
            path: of_group.path,
        });
    }

    fn passed(&mut self, files: usize, bytes: u64) {
        self.past_files += files;
        self.past_bytes += bytes;
    }
}

async fn run(
    volume: &Path,
    project: &Project,
    team: &Team,
    mut pending: Pending,
    progress: impl FnMut(Progress),
    mut publish: impl AsyncFnMut() -> Result<Report>,
) -> Result<Brought> {
    let root = folder_of(volume, &project.name)?;
    let reports = folder_of_reports(&root);
    let sorted = Sorted::new(volume, project, &pending.wish, team)?;
    let plan = sorted.plan(volume, project, team)?;
    if !plan.fits {
        let (needed, available) = (plan.needed, plan.available);
        let message = format!("{needed} bytes to copy, {available} available");
        return Err(ProjectError::new("ingest_no_space", message));
    }
    // With the answers written out: what Banc proposes may change meanwhile.
    pending.wish.mark = Some(sorted.mark);
    let choices = sorted.groups.iter().map(|(_, choice)| choice.clone());
    pending.wish.choices = choices.collect();
    pending.save(&reports)?;

    let mut brought = Brought {
        complete: true,
        ..Brought::default()
    };
    let mut whole = Whole {
        files: plan.files,
        bytes: plan.bytes,
        past_files: 0,
        past_bytes: 0,
        say: progress,
    };
    let mut last = None;
    for (number, ((group, choice), shown)) in sorted.groups.iter().zip(&plan.groups).enumerate() {
        if choice.goes != Goes::Rushes {
            continue;
        }
        let mut card = Card {
            group: number,
            name: shown.name.clone(),
            ended: Ended::Copied,
            code: shown.error.clone(),
        };
        if !shown.can_go() {
            card.ended = Ended::Refused;
            brought.cards.push(card);
            continue;
        }
        if !pending.done.contains(&number) {
            let order = sorted.order(group, choice);
            let copied = ingest::copy_live(volume, project, &order, team, |progress| {
                whole.say(group.bytes, progress);
            })
            .await;
            match copied {
                Ok(Outcome::Copied) => {
                    pending.done.insert(number);
                    pending.save(&reports)?;
                }
                Ok(Outcome::Refused(_)) => card.ended = Ended::Refused,
                Ok(Outcome::Stopped) => {
                    card.ended = Ended::Stopped;
                    brought.complete = false;
                }
                // The others may do better.
                Err(error) => {
                    card.ended = Ended::Stopped;
                    card.code = Some(error.code);
                    brought.complete = false;
                }
            }
            if card.ended != Ended::Refused {
                last = Some(publish().await);
            }
        }
        whole.passed(shown.files, shown.bytes);
        brought.cards.push(card);
    }

    let mut wanted = Vec::new();
    for (number, (group, choice)) in sorted.groups.iter().enumerate() {
        if let Some(folder) = choice.goes.folder() {
            if !pending.done.contains(&number) {
                wanted.extend(sorted.assets(group, folder).filter_map(Result::ok));
            }
        }
    }
    if !wanted.is_empty() {
        let bytes = wanted.iter().map(|asset| asset.stamp.size).sum();
        brought.assets = assets::copy(&root, team, &wanted, |progress| {
            whole.say(bytes, progress);
        })?;
        brought.complete &= brought.assets.failed.is_empty();
        let published = publish().await;
        if let Ok(report) = &published {
            assets::follow(&root, &report.conflicts).context("writing the report")?;
        }
        last = Some(published);
    }
    brought.failed_total = brought.assets.failed.len();
    brought.assets.failed.truncate(MAX_NAMED);
    brought.renamed_total = brought.assets.renamed.len();
    brought.assets.renamed.truncate(MAX_NAMED);
    // Only the last one counts: it publishes what the others could not.
    brought.publish_error = last.and_then(Result::err).map(|error| error.code);
    if brought.complete {
        forget(&reports)?;
    }
    Ok(brought)
}

#[cfg(test)]
#[path = "bring_tests.rs"]
mod tests;
