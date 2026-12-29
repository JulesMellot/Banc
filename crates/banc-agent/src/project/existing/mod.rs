//! The files of a Resolve project that was begun without Banc (section 6 of
//! the plan, "A project already in progress"): what each of them becomes
//! here, shown to a person first, then copied, verified and published.
//!
//! Runs as the user, and has no copy of its own: camera files take the way
//! of the cards ([`super::ingest`]), all the others that of the files
//! imported from elsewhere ([`super::consolidate`]). Both remember what they
//! did, so asking again after a cut copies only what is missing. The sources
//! are only ever read.

mod rushes;
mod search;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context;
use banc_proto::existing::{
    Copied, End, Kind, Place, Plan, Planned, Progress, Request, Source, Wanted, Why,
};
use banc_proto::folders::{Folder, Layout};
use banc_proto::project::{valid_path, Project, INDEX, LOCAL_DIR};

use super::consolidate::{
    self, consolidate, folder_for, has_copy, Delay, Item, Outcome, Render, Skip,
};
use super::ingest::plan::{fits, Card};
use super::ingest::{self, Order, Team};
use super::originals::{inside, Sequence};
use super::{check_open, folder_of, sync, Index, Issue, IssueKind, ProjectError, Result, Stamp};
use rushes::{Disk, Group, Groups};

/// Nobody remembers the day nor the camera: they get a place of their own,
/// `Rushes/D01/CamREPRISE` or `01_RUSHES/D01/CAM_REPRISE`, one folder per card or folder of the disk.
const DAY: u16 = 1;
const CAMERA: &str = "REPRISE";
/// Copied before the progress is said and the copies are published.
const AT_ONCE: usize = 50;
const BYTES_AT_ONCE: u64 = 2 << 30;
const RETRY: Duration = Duration::from_secs(1);

fn why(delay: Delay) -> Why {
    match delay {
        Delay::Busy => Why::Busy,
        Delay::NoSpace => Why::NoSpace,
        Delay::Unreadable => Why::Unreadable,
        Delay::Disk => Why::Disk,
        Delay::NotPublished => Why::NotPublished,
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub files: consolidate::Options,
    pub sync: super::Options,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            files: consolidate::Options::agreed(),
            sync: super::Options {
                by_hand: true,
                ..super::Options::default()
            },
        }
    }
}

// ------------------------------------------------------------------ the look

/// What becomes of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Way {
    Known(Place),
    /// With its group. Without links; the first image of a sequence.
    Rush(PathBuf),
    /// By the rules of the consolidation.
    File {
        real: PathBuf,
        stamp: Stamp,
        kind: Kind,
    },
    /// The same, once its original has its place.
    Proxy {
        real: PathBuf,
        stamp: Stamp,
    },
}

#[derive(Default)]
struct Survey {
    disk: Disk,
    ways: Vec<Way>,
    groups: Groups,
    /// Cards with a name that cannot be copied.
    refused: BTreeSet<PathBuf>,
    videos: BTreeMap<PathBuf, bool>,
}

fn source_of(wanted: &Wanted) -> &str {
    wanted.at.as_deref().unwrap_or(&wanted.path)
}

/// A path without links, and the images if it is a sequence.
fn real(disk: &Disk, raw: &str) -> std::result::Result<(PathBuf, Option<Group>), Place> {
    let left = |reason| Place::Left { reason };
    let path = Path::new(raw);
    if !path.is_absolute() {
        return Err(Place::Missing);
    }
    let refused = |error: std::io::Error| match error.kind() {
        std::io::ErrorKind::PermissionDenied => left(Why::Unreadable),
        _ => Place::Missing,
    };
    let plain = banc_platform::fs::plain_path;
    let missing = match path.canonicalize() {
        Ok(real) => return Ok((plain(real), None)),
        Err(error) => refused(error),
    };
    let Some(sequence) = Sequence::of(raw) else {
        return Err(missing);
    };
    let first = Path::new(&sequence.first_image())
        .canonicalize()
        .map_err(refused)?;
    let first = plain(first);
    let folder = first.parent().ok_or(Place::Missing)?;
    let images = disk.images(folder, raw).ok_or(left(Why::PartOfSequence))?;
    Ok((first, Some(images)))
}

fn is_named_rushes(folder: &Path) -> bool {
    let mut names = folder.iter().map(|name| name.to_string_lossy());
    names.any(|name| name.to_lowercase().starts_with("rush"))
}

impl Survey {
    fn new(volume: &Path, project: &Project, request: &Request) -> Self {
        let mut survey = Self::default();
        let in_banc = volume.canonicalize().map(banc_platform::fs::plain_path);
        let in_banc = in_banc.unwrap_or_else(|_| volume.to_owned());
        for wanted in &request.files {
            let way = survey.way(volume, &in_banc, project, request, wanted);
            survey.ways.push(way);
        }
        survey.groups.merge();
        survey
    }

    fn way(
        &mut self,
        volume: &Path,
        in_banc: &Path,
        project: &Project,
        request: &Request,
        wanted: &Wanted,
    ) -> Way {
        let left = |reason| Way::Known(Place::Left { reason });
        let raw = source_of(wanted);
        let (path, images) = match real(&self.disk, raw) {
            Ok(found) => found,
            Err(place) => return Way::Known(place),
        };
        let is_inside = inside(raw, &[&volume.to_string_lossy()], &project.name).is_some();
        if is_inside || path.starts_with(in_banc.join(&project.name)) {
            return Way::Known(Place::Inside);
        }
        let Ok(stamp) = Stamp::of(&path) else {
            return left(Why::NotAFile);
        };
        if wanted.proxy_of.is_some() {
            return Way::Proxy { real: path, stamp };
        }
        if self.groups.holding(&path).is_some() {
            return Way::Rush(path);
        }
        let mut group = images.or_else(|| self.disk.group_of(&path));
        if group.is_none() && folder_for(&path) == Ok(Folder::Media) {
            let folder = path.parent().unwrap_or(&path).to_owned();
            let name = folder.to_string_lossy();
            let are_rushes = match &request.rushes {
                Some(chosen) => chosen.contains(&*name),
                None => is_named_rushes(&folder),
            };
            if !path.starts_with(in_banc) {
                self.videos.insert(folder, are_rushes);
                group = are_rushes.then(|| self.disk.loose(&path)).flatten();
            }
        }
        if let Some(group) = group {
            if path.starts_with(in_banc) || in_banc.starts_with(&group.root) {
                return left(Why::OtherProject);
            }
            let Some(group) = self.without_problem(project.layout, group, &path) else {
                return left(Why::BadName);
            };
            self.groups.add(group);
            return Way::Rush(path);
        }
        let kind = match folder_for(&path) {
            Ok(Folder::Audio) => Kind::Audio,
            Ok(Folder::Graphics) => Kind::Graphics,
            Ok(_) => Kind::Video,
            Err(Skip::UnknownType) => return left(Why::UnknownType),
            Err(_) => return left(Why::NotAFile),
        };
        Way::File {
            real: path,
            stamp,
            kind,
        }
    }

    /// The names of a card must exist on the three systems. If one does not,
    /// the clip goes alone. `None` if it is the one.
    fn without_problem(&mut self, layout: Layout, group: Group, path: &Path) -> Option<Group> {
        if !self.refused.contains(&group.root) {
            if has_good_names(layout, &group) {
                return Some(group);
            }
            if group.only.is_none() {
                self.refused.insert(group.root);
            }
        }
        self.disk
            .loose(path)
            .filter(|group| has_good_names(layout, group))
    }
}

fn has_good_names(layout: Layout, group: &Group) -> bool {
    let camera = layout.camera(DAY, CAMERA).unwrap_or_default();
    // As long as the folder of a card can be.
    let folder = format!("{camera}/{}", layout.card(999).unwrap_or_default());
    match &group.only {
        Some(only) => only
            .iter()
            .all(|name| valid_path(&format!("{folder}/{name}"))),
        None => Card::read(&group.root, &folder).is_ok_and(|card| card.problems.is_empty()),
    }
}

/// Never a whole card for Banc, even if it is one: nobody is told to format
/// the disk of a project.
fn order(source: PathBuf, only: Option<BTreeSet<String>>) -> Order {
    Order {
        source,
        day: DAY,
        camera: CAMERA.to_owned(),
        only,
        loose: true,
        existing: true,
        rushes_later: false,
    }
}

/// A group and what is left to copy of it.
struct Part {
    order: Order,
    card: Card,
    files: usize,
    bytes: u64,
    /// Its folder, if it is all there.
    folder: Option<String>,
}

fn parts(layout: Layout, root: &Path, groups: &Groups) -> Result<Vec<Part>> {
    let folder = layout.camera(DAY, CAMERA).unwrap_or_default();
    let part = |(source, only): (&PathBuf, Option<&BTreeSet<String>>)| {
        let order = order(source.clone(), only.cloned());
        let card = order.read(source, &folder).map_err(|error| {
            let message = format!("reading {}: {error}", source.display());
            ProjectError::new("ingest_source", message)
        })?;
        let there = ingest::already(root, &card);
        let (bytes, folder) = match there {
            Some((folder, _, true)) => (0, Some(folder)),
            Some((_, there, false)) => (card.bytes().saturating_sub(there), None),
            None => (card.bytes(), None),
        };
        Ok(Part {
            order,
            files: card.files.len(),
            card,
            bytes,
            folder,
        })
    };
    groups.iter().map(part).collect()
}

/// Looks, and changes nothing. Blocks for as long as the search takes.
pub fn plan(volume: &Path, project: &Project, request: &Request) -> Result<Plan> {
    let root = folder_of(volume, &project.name)?;
    let survey = Survey::new(volume, project, request);
    let parts = parts(project.layout, &root, &survey.groups)?;
    let mut plan = Plan::default();
    for part in &parts {
        if part.folder.is_none() {
            plan.count += part.files;
            plan.bytes += part.bytes;
        }
        plan.cards.push(Source {
            folder: part.order.source.to_string_lossy().into_owned(),
            files: part.files,
            bytes: part.bytes,
            rushes: true,
        });
    }
    let mut seen = BTreeSet::new();
    let mut videos: BTreeMap<PathBuf, (usize, u64)> = BTreeMap::new();
    for (wanted, way) in request.files.iter().zip(&survey.ways) {
        let mut add = |real: &PathBuf, stamp: Stamp| {
            // Two paths may lead to one file.
            if seen.insert(real.clone()) && !has_copy(&root, source_of(wanted), stamp) {
                plan.count += 1;
                plan.bytes += stamp.size;
            }
        };
        let place = match way {
            Way::Known(place) => place.clone(),
            Way::Rush(real) => Place::Copy {
                to: Kind::Rushes,
                bytes: real.metadata().map_or(0, |found| found.len()),
            },
            Way::Proxy { .. } if !has_original(request, &survey, wanted) => Place::Left {
                reason: Why::NoOriginal,
            },
            Way::Proxy { real, stamp } => {
                if survey.groups.holding(real).is_none() {
                    add(real, *stamp);
                }
                Place::Copy {
                    to: Kind::Proxy,
                    bytes: stamp.size,
                }
            }
            Way::File { real, stamp, kind } => {
                add(real, *stamp);
                Place::Copy {
                    to: *kind,
                    bytes: stamp.size,
                }
            }
        };
        if let (Way::Rush(real) | Way::File { real, .. }, Place::Copy { bytes, .. }) = (way, &place)
        {
            let folder = real.parent().unwrap_or(real).to_owned();
            let sum = videos.entry(folder).or_default();
            *sum = (sum.0 + 1, sum.1 + bytes);
        }
        plan.files.push(Planned {
            path: wanted.path.clone(),
            place,
        });
    }
    for (folder, are_rushes) in &survey.videos {
        let (files, bytes) = videos.get(folder).copied().unwrap_or_default();
        plan.videos.push(Source {
            folder: folder.to_string_lossy().into_owned(),
            files,
            bytes,
            rushes: *are_rushes,
        });
    }
    // Shown once, where a person can choose.
    let shown = |card: &Source| plan.videos.iter().any(|video| video.folder == card.folder);
    let cards = std::mem::take(&mut plan.cards);
    plan.cards = cards.into_iter().filter(|card| !shown(card)).collect();
    plan.available = banc_platform::fs::available_space(volume).context("measuring the disk")?;
    plan.fits = fits(plan.bytes, plan.available);
    if let Some(folder) = &request.search {
        let missing: Vec<_> = plan
            .files
            .iter()
            .filter(|file| file.place == Place::Missing)
            .map(|file| file.path.as_str())
            .collect();
        let found = search::search(folder, &missing);
        plan.matches = found.matches;
        plan.search_cut = found.cut;
    }
    Ok(plan)
}

/// The position of the original of a proxy.
fn original_of(request: &Request, proxy: &Wanted) -> Option<usize> {
    let mut files = request.files.iter();
    files.position(|one| one.proxy_of.is_none() && Some(&one.path) == proxy.proxy_of.as_ref())
}

/// Whether the original of a proxy will be in the project.
fn has_original(request: &Request, survey: &Survey, proxy: &Wanted) -> bool {
    let way = original_of(request, proxy).and_then(|at| survey.ways.get(at));
    matches!(
        way,
        Some(Way::Rush(_) | Way::File { .. } | Way::Known(Place::Inside))
    )
}

// ------------------------------------------------------------------ the copy

/// The files of a request, on their way.
struct Work<'a, F> {
    socket: &'a Path,
    volume: &'a Path,
    project: &'a Project,
    options: &'a Options,
    done: u64,
    total: u64,
    say: F,
}

/// Copies what [`plan`] showed, and publishes it.
pub async fn copy(
    socket: &Path,
    volume: &Path,
    project: &Project,
    request: &Request,
    options: &Options,
    say: impl FnMut(Progress),
) -> Result<Vec<Copied>> {
    check_open(project)?;
    let root = folder_of(volume, &project.name)?;
    if !root.join(LOCAL_DIR).join(INDEX).is_file() {
        return Err(ProjectError::new(
            "project_unknown",
            "this project was never synchronized here",
        ));
    }
    let shown = plan(
        volume,
        project,
        &Request {
            search: None,
            ..request.clone()
        },
    )?;
    if !shown.fits {
        return Err(ProjectError::new(
            "existing_no_space",
            format!(
                "{} bytes to copy, {} available",
                shown.bytes, shown.available
            ),
        ));
    }
    let survey = Survey::new(volume, project, request);
    let mut work = Work {
        socket,
        volume,
        project,
        options,
        done: 0,
        total: shown.bytes,
        say,
    };
    let folders = work.cards(&root, &survey.groups).await?;
    let index = Index::load(&root.join(LOCAL_DIR).join(INDEX))?.unwrap_or_default();
    let cards = Cards {
        root: &root,
        groups: &survey.groups,
        folders,
        index,
    };
    let mut ends: Vec<Option<End>> = Vec::new();
    for way in &survey.ways {
        ends.push(match way {
            Way::Known(Place::Inside) => Some(End::Inside),
            Way::Known(Place::Left { reason }) => Some(End::Left { reason: *reason }),
            Way::Known(_) => Some(End::Missing),
            Way::Rush(real) => {
                let raw = source_of(&request.files[ends.len()]);
                Some(cards.end(real, raw))
            }
            Way::File { .. } | Way::Proxy { .. } => None,
        });
    }

    let mut batch = Vec::new();
    for (at, way) in survey.ways.iter().enumerate() {
        if let Way::File { stamp, .. } = way {
            batch.push((at, stamp.size, None));
        }
    }
    work.files(request, batch, &mut ends).await?;

    // Beside their originals, whose place is known now.
    let mut batch = Vec::new();
    for (at, (wanted, way)) in request.files.iter().zip(&survey.ways).enumerate() {
        let Way::Proxy { real, stamp } = way else {
            continue;
        };
        if survey.groups.holding(real).is_some() {
            let raw = source_of(wanted);
            ends[at] = Some(cards.end(real, raw));
            continue;
        }
        let target = match original_of(request, wanted).and_then(|at| ends[at].as_ref()) {
            Some(End::Ready { target, .. }) => Some(target.clone()),
            Some(End::Inside) => {
                let raw = wanted.proxy_of.as_deref().unwrap_or_default();
                inside(raw, &[&volume.to_string_lossy()], &project.name)
            }
            _ => None,
        };
        match target.as_deref().and_then(|target| target.rsplit_once('/')) {
            Some((folder, _)) => batch.push((at, stamp.size, Some(format!("{folder}/Proxy")))),
            None => {
                ends[at] = Some(End::Left {
                    reason: Why::NoOriginal,
                });
            }
        }
    }
    work.files(request, batch, &mut ends).await?;
    let ends = ends.into_iter().map(|end| end.unwrap_or(End::Missing));
    let paths = request.files.iter().map(|wanted| wanted.path.clone());
    Ok(paths
        .zip(ends)
        .map(|(path, result)| Copied { path, result })
        .collect())
}

/// The groups once copied, and what the team has.
struct Cards<'a> {
    root: &'a Path,
    groups: &'a Groups,
    folders: BTreeMap<PathBuf, Landed>,
    index: Index,
}

impl Cards<'_> {
    fn is_published(&self, target: &str) -> bool {
        // Written once the server took the file. The list of the team only
        // has it at the next synchronization.
        let Some(known) = self.index.here.get(target) else {
            return false;
        };
        let team = self.index.team.get(target);
        team.is_none_or(|team| !team.retired && team.version.hash == known.version.hash)
    }

    /// Where a file of a card is, once the team has it.
    fn end(&self, real: &Path, raw: &str) -> End {
        let left = |reason| End::Left { reason };
        let Some((source, relative)) = self.groups.holding(real) else {
            return left(Why::NotPublished);
        };
        let folder = match self.folders.get(source) {
            Some(Landed::Whole(folder)) => folder,
            Some(Landed::Cut(reason)) => return left(*reason),
            None => return left(Why::NotPublished),
        };
        let mut target = format!("{folder}/{relative}");
        if Path::new(raw).is_file() {
            if !self.is_published(&target) {
                return left(Why::NotPublished);
            }
        } else {
            // A sequence: `real` is its first image.
            let name = raw.rsplit(['/', '\\']).next().unwrap_or_default();
            let place = target.rsplit_once('/').map_or("", |(place, _)| place);
            let whole = Sequence::of(name).is_some_and(|sequence| {
                let images = self.index.here.keys().filter(|path| {
                    let image = path.strip_prefix(place);
                    let image = image.and_then(|image| image.strip_prefix('/'));
                    image.is_some_and(|image| sequence.holds(image)) && self.is_published(path)
                });
                images.count() as u64 == sequence.length()
            });
            if !whole {
                return left(Why::NotPublished);
            }
            target = format!("{place}/{name}");
        }
        let names = target.split('/');
        let file = names.fold(self.root.to_owned(), |at, name| at.join(name));
        match file.to_str() {
            Some(file) => End::Ready {
                file: file.to_owned(),
                target,
            },
            None => left(Why::BadName),
        }
    }
}

/// What the copy of a group left.
enum Landed {
    Whole(String),
    Cut(Why),
}

impl<F: FnMut(Progress)> Work<'_, F> {
    async fn cards(&mut self, root: &Path, groups: &Groups) -> Result<BTreeMap<PathBuf, Landed>> {
        let mut folders = BTreeMap::new();
        let mut copied = false;
        for part in parts(self.project.layout, root, groups)? {
            if let Some(folder) = part.folder {
                folders.insert(part.order.source, Landed::Whole(folder));
                // Copied, but maybe not published before the cut.
                copied = true;
                continue;
            }
            let team = Team::fetch(self.socket, self.volume, self.project).await?;
            let (done, total) = (self.done, self.total);
            let say = &mut self.say;
            let outcome =
                ingest::copy(self.volume, self.project, &part.order, &team, |progress| {
                    let part = u128::from(part.bytes) * u128::from(progress.percent) / 100;
                    say(Progress {
                        done: done.saturating_add(part as u64),
                        total,
                        path: progress.path,
                    });
                })?;
            self.done += part.bytes;
            let folder = match outcome {
                ingest::Outcome::Copied => {
                    copied = true;
                    match ingest::already(root, &part.card) {
                        Some((folder, _, true)) => Landed::Whole(folder),
                        // Changed or removed since.
                        _ => Landed::Cut(Why::Busy),
                    }
                }
                ingest::Outcome::Stopped => Landed::Cut(Why::Unreadable),
                ingest::Outcome::Refused(_) => Landed::Cut(Why::BadName),
            };
            folders.insert(part.order.source, folder);
        }
        if copied {
            self.publish().await?;
        }
        Ok(folders)
    }

    async fn publish(&mut self) -> Result<()> {
        let mut tries = 0;
        loop {
            let (done, total) = (self.done, self.total);
            let say = &mut self.say;
            let result = sync(
                self.socket,
                self.volume,
                self.project,
                &self.options.sync,
                |progress| {
                    say(Progress {
                        done,
                        total,
                        path: progress.path,
                    });
                },
            )
            .await;
            match result {
                Err(error) if error.code == "project_syncing" => {
                    tokio::time::sleep(RETRY).await;
                }
                // The date of a source that was written a moment ago.
                Ok(report) if tries < 3 && report.issues.iter().any(is_busy) => {
                    tries += 1;
                    tokio::time::sleep(self.options.sync.settle).await;
                }
                result => return result.map(|_| ()),
            }
        }
    }

    /// The files of `batch`, by position in the request, with their size and
    /// their folder if their type does not tell.
    async fn files(
        &mut self,
        request: &Request,
        batch: Vec<(usize, u64, Option<String>)>,
        ends: &mut [Option<End>],
    ) -> Result<()> {
        let mut batch = batch.into_iter().peekable();
        while batch.peek().is_some() {
            let (mut positions, mut items, mut bytes) = (Vec::new(), Vec::new(), 0);
            while let Some((at, size, folder)) =
                batch.next_if(|(_, size, _)| is_room(items.len(), bytes, *size))
            {
                bytes += size;
                positions.push(at);
                items.push(Item {
                    path: source_of(&request.files[at]).to_owned(),
                    agreed: true,
                    render: Render::default(),
                    folder,
                });
            }
            (self.say)(Progress {
                done: self.done,
                total: self.total,
                path: items
                    .first()
                    .map(|item| item.path.clone())
                    .unwrap_or_default(),
            });
            let found = loop {
                let options = &self.options.files;
                match consolidate(self.socket, self.volume, self.project, &items, options).await {
                    Err(error) if error.code == "project_syncing" => {
                        tokio::time::sleep(RETRY).await;
                    }
                    result => break result?,
                }
            };
            self.done = self.done.saturating_add(bytes).min(self.total);
            for (at, found) in positions.into_iter().zip(found) {
                ends[at] = Some(match found.outcome {
                    Outcome::Ready { target, file, .. } => End::Ready { target, file },
                    Outcome::Inside => End::Inside,
                    Outcome::Absent => End::Missing,
                    Outcome::Ask { .. } => End::Left { reason: Why::Busy },
                    Outcome::Later { reason } => End::Left {
                        reason: why(reason),
                    },
                    Outcome::Skipped { reason } => End::Left {
                        reason: match reason {
                            Skip::NotAFile => Why::NotAFile,
                            Skip::Sequence | Skip::Camera | Skip::UnknownType => Why::UnknownType,
                        },
                    },
                });
            }
        }
        Ok(())
    }
}

fn is_busy(issue: &Issue) -> bool {
    issue.kind == IssueKind::Busy
}

/// One file goes alone, whatever its size.
fn is_room(count: usize, bytes: u64, size: u64) -> bool {
    count == 0 || (count < AT_ONCE && bytes.saturating_add(size) <= BYTES_AT_ONCE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_files_go_alone_and_small_ones_together() {
        assert!(is_room(0, 0, u64::MAX));
        assert!(!is_room(1, 1, BYTES_AT_ONCE));
        assert!(is_room(AT_ONCE - 1, 1, 1));
        assert!(!is_room(AT_ONCE, 1, 1));
    }

    #[test]
    fn a_folder_named_after_rushes_holds_rushes() {
        assert!(is_named_rushes(Path::new("/disk/RUSHS J1/cam")));
        assert!(is_named_rushes(Path::new("/disk/Rushes")));
        assert!(!is_named_rushes(Path::new("/disk/Crush/stock")));
    }
}
