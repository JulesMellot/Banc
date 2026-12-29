//! Copies a camera card into a project (section 6 of the plan, "Adding
//! rushes"), and says when the card can be formatted.
//!
//! Runs as the user, like the synchronization, which then publishes the
//! files. The card is only ever read. Each file is written under a temporary
//! name in `.banc/`, where the synchronization does not look, read back from
//! the disk, and only then given its place, which it never takes from
//! another file.
//!
//! Someone formats a card on the word of [`State::Safe`]. It is worked out
//! again each time from the disk, the index and the proofs of the depot, and
//! never stored.

pub(super) mod assets;
mod depot;
mod journal;
mod later;
mod live;
mod moved;
pub(super) mod plan;

use std::borrow::Cow;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use anyhow::Context;
use banc_blobs::Hash;
use banc_proto::folders::{Folder, Layout};
use banc_proto::local::{Content, Request, Response};
use banc_proto::project::{Project, INGESTS, LOCAL_DIR};
use banc_proto::proxies::is_movie;
use serde::{Deserialize, Serialize};

use super::importable::Report;
use super::keep::check_here;
use super::{ask, check_open, folder_of, place, scan, Index, ProjectError, Result, Stamp};
use depot::Questions;
use journal::{Copied, Ingest, Journal, Line, Started, Stopped};
use plan::{Card, Held, Known, Taken};

pub use later::send as send_rushes;
pub(super) use later::HeldBack;
pub use live::copy as copy_live;
pub use moved::move_to;
pub use plan::{Problem, ProblemKind};

/// Read and written at once. The only memory that a file costs.
const PIECE: usize = 1024 * 1024;
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// Paths named in an answer. The rest is counted.
const MAX_NAMED: usize = 20;
/// Reports shown for a project: several cards may come in one drop.
const MAX_SHOWN: usize = 24;
/// Time to ask the depot, for all the cards of a look. Someone waits for the
/// answer: what is not known by then is asked at the next look.
const BUDGET: Duration = Duration::from_secs(5);
/// A card that the depot confirmed this long ago is no news, in seconds: this
/// version of Banc has just been installed, or the computer was off.
const NO_NEWS: i64 = 2 * 24 * 3600;

/// Compared at both ends of a file, and files compared, to guess quickly
/// whether two cards are one.
const END: u64 = 64 * 1024;
const SAMPLE: usize = 16;

/// What a person asks. Banc gives the card its number.
#[derive(Debug, Clone)]
pub struct Order {
    /// A card, a disk or a folder.
    pub source: PathBuf,
    pub day: u16,
    pub camera: String,
    /// These files of the source, and no other.
    pub only: Option<BTreeSet<String>>,
    /// Rushes that are no whole card: the source must not be formatted.
    pub loose: bool,
    /// Rushes of a project that was begun without Banc: not in the list of the
    /// cards, nor imported into Resolve, where their clips are already.
    pub existing: bool,
    /// Only the proxies leave now, see [`later`].
    pub rushes_later: bool,
}

impl Order {
    /// A whole card.
    pub fn card(source: PathBuf, day: u16, camera: String) -> Self {
        Self {
            source,
            day,
            camera,
            only: None,
            loose: false,
            existing: false,
            rushes_later: false,
        }
    }

    pub(super) fn read(&self, source: &Path, folder: &str) -> io::Result<Card> {
        let card = match &self.only {
            Some(only) => Card::of(source, folder, only),
            None => Card::read(source, folder),
        }?;
        // The clips of an existing project know the files by their paths.
        Ok(if self.existing { card } else { card.arranged() })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    /// Of the work: each byte is read twice, from the card then from the copy.
    pub percent: u8,
    pub path: String,
}

/// How a copy ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing was copied.
    Refused(Vec<Problem>),
    /// Every file is here, not yet on the depot.
    Copied,
    /// The files already copied stay. The report says why it stopped.
    Stopped,
}

pub(super) fn now() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

pub(super) fn folder_of_reports(root: &Path) -> PathBuf {
    root.join(LOCAL_DIR).join(INGESTS)
}

/// The content of the files copied from cards, with what tells that they did
/// not change since. The synchronization does not read those again.
pub(super) fn copied(root: &Path) -> BTreeMap<String, (Stamp, Hash)> {
    let reports = folder_of_reports(root);
    let mut copied = journal::contents(&reports);
    copied.extend(assets::contents(&reports));
    copied
}

// ---------------------------------------------------------------- the copy

/// One copy at a time in a project. A copy that was killed lets go too.
fn lock(reports: &Path, exclusive: bool) -> io::Result<Option<File>> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(reports.join("lock"))?;
    let locked = if exclusive {
        file.try_lock()
    } else {
        file.try_lock_shared()
    };
    match locked {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

/// Also taken by [`super::free`]: a card being copied may rely on the files
/// that are there.
pub(super) fn lock_for_copy(reports: &Path) -> Result<File> {
    // A window that looks at the reports holds it for an instant.
    for _ in 0..20 {
        if let Some(lock) = lock(reports, true).context("locking the copies")? {
            return Ok(lock);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(ProjectError::new(
        "ingest_running",
        "a card is already being copied into this project",
    ))
}

fn unreadable(error: impl std::fmt::Display) -> ProjectError {
    ProjectError::new("ingest_source", format!("reading the source: {error}"))
}

/// The files that the team has in a project. The numbers of the cards that
/// others copied come from there.
#[derive(Clone)]
pub struct Team {
    files: BTreeMap<String, super::Remote>,
    /// Of the service, when the files of a card can go to the team at once.
    socket: Option<PathBuf>,
}

impl Team {
    /// Asks the server: the last synchronization here may be old.
    pub async fn fetch(socket: &Path, volume: &Path, project: &Project) -> Result<Self> {
        let mut index = Index::of(project, &folder_of(volume, &project.name)?)?;
        index.refresh(socket, project.id).await?;
        Ok(Self {
            files: index.team,
            socket: Some(socket.to_owned()),
        })
    }

    /// As of the last synchronization.
    #[cfg(test)]
    pub(super) fn known(volume: &Path, project: &Project) -> Result<Self> {
        let index = Index::of(project, &folder_of(volume, &project.name)?)?;
        Ok(Self {
            files: index.team,
            socket: None,
        })
    }
}

/// An order whose card was read.
struct Asked {
    root: PathBuf,
    source: PathBuf,
    /// The folder of the camera.
    camera: String,
    layout: Layout,
    card: Card,
}

impl Asked {
    fn new(volume: &Path, project: &Project, order: &Order) -> Result<Self> {
        check_open(project)?;
        let camera = project
            .layout
            .camera(order.day, &order.camera)
            .ok_or_else(|| {
                ProjectError::new(
                    "ingest_place",
                    "a day from 1 to 999, and a camera of 1 to 8 letters or digits",
                )
            })?;
        let root = folder_of(volume, &project.name)?;
        check_here(&root)?;
        let source = order.source.canonicalize().map_err(unreadable)?;
        let inside = volume.canonicalize().context("reading the volume")?;
        if source.starts_with(&inside) || inside.starts_with(&source) {
            return Err(ProjectError::new(
                "ingest_source_inside",
                "the source and the Banc volume are in one another",
            ));
        }
        // As the person knows it: the window shows it.
        let source = banc_platform::fs::plain_path(source);
        let card = order.read(&source, &camera).map_err(unreadable)?;
        if card.files.is_empty() && card.problems.is_empty() {
            return Err(ProjectError::new("ingest_empty", "no file to copy"));
        }
        Ok(Self {
            root,
            source,
            camera,
            layout: project.layout,
            card,
        })
    }

    fn destination(&self, survey: &Survey) -> Result<Destination> {
        for (folder, copy) in &survey.copies {
            if self.looks_like(folder, copy)? {
                return Ok(Destination {
                    folder: folder.clone(),
                    again: true,
                });
            }
        }
        Ok(Destination {
            folder: survey.next.clone(),
            again: false,
        })
    }

    /// Whether a folder may well have this card, from a few pieces of a few
    /// files. A wrong yes is found by the copy, which compares everything.
    fn looks_like(&self, folder: &str, copy: &Held) -> Result<bool> {
        if copy.same_list {
            return Ok(true);
        }
        let asked = self.card.as_in(copy);
        let every = copy.common(&asked).count().div_ceil(SAMPLE).max(1);
        for (path, known) in copy.common(&asked).step_by(every) {
            let there = place(&self.root, &format!("{folder}/{}", asked.place(path)))?;
            // Freed, or never fetched: nothing to compare here.
            let Ok(there) = ends(&there, known.size) else {
                continue;
            };
            let card = ends(&on_disk(&self.source, path), known.size).map_err(unreadable)?;
            if card != there {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn on_disk(source: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(source.to_owned(), |at, name| at.join(name))
}

/// The first and the last bytes of a file.
pub(super) fn ends(path: &Path, size: u64) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut read = Vec::new();
    Read::by_ref(&mut file).take(END).read_to_end(&mut read)?;
    file.seek(SeekFrom::Start(size.saturating_sub(END)))?;
    file.take(END).read_to_end(&mut read)?;
    Ok(read)
}

/// What the project has already, seen from a card.
struct Survey {
    here: BTreeMap<String, Stamp>,
    taken: Taken,
    /// The folders that may have this card, the likeliest first.
    copies: Vec<(String, Held)>,
    /// The folder of a new card.
    next: String,
}

/// The files of a project on this workstation.
#[derive(Clone, Default)]
pub struct Here(BTreeMap<String, Stamp>);

impl Here {
    pub fn read(volume: &Path, project: &Project) -> Result<Self> {
        Self::of(&folder_of(volume, &project.name)?)
    }

    fn of(root: &Path) -> Result<Self> {
        if root.is_dir() {
            Ok(Self(scan(root)?.files))
        } else {
            Ok(Self::default())
        }
    }
}

impl Survey {
    fn new(asked: &Asked, team: &Team) -> Result<Self> {
        Self::with(asked, team, Here::of(&asked.root)?, &[])
    }

    /// `promised`: the folders of the cards that go before this one.
    fn with(asked: &Asked, team: &Team, Here(here): Here, promised: &[String]) -> Result<Self> {
        let Asked {
            root,
            camera,
            layout,
            card,
            ..
        } = asked;
        let mut taken = Taken::default();
        let mut copies: BTreeMap<String, Held> = BTreeMap::new();
        let mut used = folders_in(root, camera)?;
        used.extend_from_slice(promised);
        let mut add = |path: &str, size, hash| {
            if let Some((folder, path)) = plan::card_of(*layout, camera, path) {
                let copy = copies.entry(folder.to_owned()).or_default();
                copy.add(path, Known { size, hash });
            }
        };
        // The reports first: a file damaged here since is still the one of
        // the card.
        let reports = journal::read_all(&folder_of_reports(root));
        for file in reports.iter().flat_map(|report| &report.files) {
            add(&file.path, file.stamp.size, Some(file.hash));
        }
        for (path, remote) in &team.files {
            taken.add(path, remote.size);
            add(path, remote.size, Some(remote.version.hash));
        }
        for (path, stamp) in &here {
            taken.add(path, stamp.size);
            add(path, stamp.size, None);
        }
        let mark = card.mark();
        for Started {
            folder,
            files,
            bytes,
            card: listed,
            ..
        } in reports.into_iter().map(|report| report.started)
        {
            let same_list = match listed {
                Some(listed) => mark == Some(listed),
                None => (files, bytes) == (card.files.len(), card.bytes()),
            };
            let file = format!("{folder}/file");
            let ours =
                plan::card_of(*layout, camera, &file).is_some_and(|(found, _)| found == folder);
            if ours && same_list {
                copies.entry(folder.clone()).or_default().same_list = true;
            }
            used.push(folder);
        }
        if let Some(copy) = copies.get_mut(camera) {
            copy.shared = true;
        }
        let paths = team.files.keys().chain(here.keys()).chain(&used);
        let next = plan::next_card(*layout, camera, paths.map(String::as_str))
            .ok_or_else(|| ProjectError::new("ingest_full", "no number left for this camera"))?;
        let mut copies: Vec<_> = copies.into_iter().rev().collect();
        copies.retain(|(folder, copy)| {
            let card = card.as_in(copy);
            copy.may_be_of(&card) && !taken.has_twins(&card, folder)
        });
        copies.sort_by_key(|(_, copy)| !copy.same_list);
        Ok(Self {
            here,
            taken,
            copies,
            next,
        })
    }
}

/// The folders of a camera on the disk, those without any file too.
fn folders_in(root: &Path, camera: &str) -> Result<Vec<String>> {
    let entries = match fs::read_dir(place(root, camera)?) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.context("reading the folder of the camera")?,
    };
    let names = entries.map(|entry| entry.map(|entry| entry.file_name()));
    let names: Vec<_> = names
        .collect::<io::Result<_>>()
        .context("reading the folder of the camera")?;
    let paths = names
        .iter()
        .map(|name| format!("{camera}/{}", name.to_string_lossy()));
    Ok(paths.collect())
}

/// Where a card would go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Destination {
    /// In the project: `01_RUSHES/D03/CAM_A/CARD_02`.
    pub folder: String,
    /// This card seems to be there already, whole or not. The copy compares
    /// them, and only adds what is missing.
    pub again: bool,
}

/// Looks only, and quickly: the copy has the last word.
pub fn destination(
    volume: &Path,
    project: &Project,
    order: &Order,
    team: &Team,
) -> Result<Destination> {
    let asked = Asked::new(volume, project, order)?;
    let survey = Survey::new(&asked, team)?;
    asked.destination(&survey)
}

/// What the cards of a project say of the next one.
#[derive(Debug, Default)]
pub struct Cameras {
    /// The camera of each card copied here, and its family, the oldest first.
    pub copied: Vec<(Option<String>, String)>,
    /// The folders `CAM_A` of the team, of every day.
    pub used: BTreeSet<String>,
}

pub(super) fn cameras(volume: &Path, project: &Project, team: &Team) -> Result<Cameras> {
    let root = folder_of(volume, &project.name)?;
    let reports = journal::read_all(&folder_of_reports(&root)).into_iter();
    let copied: Vec<_> = reports
        .map(|report| report.started)
        .filter(|started| !started.existing)
        .map(|started| (started.family, started.camera))
        .collect();
    let of_team = team.files.keys().filter_map(|path| {
        let day = project.layout.day_of(path)?;
        let folder = path.split('/').nth(2)?;
        // `CAM_` or `Cam`: what the layout writes before the name.
        let sample = project.layout.camera(day, "A")?;
        let before = sample.rsplit('/').next()?.strip_suffix('A')?;
        Some(folder.strip_prefix(before)?.to_owned())
    });
    let used = of_team.chain(copied.iter().map(|(_, camera)| camera.clone()));
    Ok(Cameras {
        used: used.collect(),
        copied,
    })
}

/// What the copy of a card among others would do.
#[derive(Debug)]
pub struct Preview {
    pub destination: Destination,
    /// Nothing is copied if there is one.
    pub problems: Vec<Problem>,
    /// To write.
    pub bytes: u64,
}

/// [`destination`], with what stops the copy and what it takes. `promised`:
/// the folders of the cards that go before this one.
pub fn preview(
    volume: &Path,
    project: &Project,
    order: &Order,
    team: &Team,
    here: &Here,
    promised: &[String],
) -> Result<Preview> {
    let asked = Asked::new(volume, project, order)?;
    let survey = Survey::with(&asked, team, here.clone(), promised)?;
    let destination = asked.destination(&survey)?;
    let folder = &destination.folder;
    let copy = survey.copies.iter().find(|(name, _)| name == folder);
    let card = copy.map_or(Cow::Borrowed(&asked.card), |(_, copy)| {
        asked.card.as_in(copy)
    });
    let mut problems = card.problems.clone();
    problems.extend(card.misplaced(folder));
    problems.extend(survey.taken.problems(&card, folder));
    let is_here = |path: &str| {
        survey
            .here
            .contains_key(&format!("{folder}/{}", card.place(path)))
    };
    let missing = card.files.iter().filter(|(path, _)| !is_here(path));
    let bytes = missing.map(|(_, stamp)| stamp.size).sum();
    Ok(Preview {
        destination,
        problems,
        bytes,
    })
}

/// What tells the shooting days of a project: the date of the cards copied
/// here, and the last day that anyone has rushes of.
pub(super) fn days(volume: &Path, project: &Project, team: &Team) -> Result<super::sort::Days> {
    let root = folder_of(volume, &project.name)?;
    let mut days = super::sort::Days::default();
    for report in journal::read_all(&folder_of_reports(&root)) {
        // All of an existing project is on day 1, whenever it was shot.
        if report.started.existing {
            continue;
        }
        // A copy keeps the date of its source.
        let dates = report
            .files
            .iter()
            .filter_map(|f| super::cameras::date_of(&f.path, f.stamp));
        if let Some(date) = dates.min() {
            days.known.insert(date, report.started.day);
        }
    }
    let on_disk = folders_in(&root, project.layout.folder(Folder::Rushes))?;
    let paths = team.files.keys().chain(&on_disk).map(String::as_str);
    days.last = paths.filter_map(|path| project.layout.day_of(path)).max();
    Ok(days)
}

/// The day and the camera of this very card, the same list of files, when it
/// was already copied here.
pub(super) fn before(root: &Path, source: &Path) -> Result<Option<(u16, String)>> {
    let last = last_copy(root, source)?.map(|report| report.started);
    Ok(last.map(|started| (started.day, started.camera)))
}

/// Whether this very card was already copied here to its end.
pub(super) fn is_copied(root: &Path, source: &Path) -> Result<bool> {
    let last = last_copy(root, source)?;
    Ok(last.is_some_and(|report| report.complete.is_some() && report.stopped.is_none()))
}

fn last_copy(root: &Path, source: &Path) -> Result<Option<Ingest>> {
    // Any folder does: only the list of the files counts here.
    let card = Card::read(source, "card").context("reading the card")?;
    let Some(mark) = card.mark() else {
        return Ok(None);
    };
    let ours = |one: &Started| one.card == Some(mark) && !one.loose && !one.existing;
    let mut reports = journal::read_all(&folder_of_reports(root)).into_iter();
    Ok(reports.rfind(|report| ours(&report.started)))
}

/// What a copy for an existing project left of this very list of files: its
/// folder, the bytes that are there, and whether that is all of them.
pub(super) fn already(root: &Path, card: &Card) -> Option<(String, u64, bool)> {
    let mark = card.mark()?;
    let reports = journal::read_all(&folder_of_reports(root));
    let ours = |one: &&Ingest| one.started.existing && one.started.card == Some(mark);
    let ingest = reports.iter().rev().find(ours)?;
    let is_there = |file: &&Copied| {
        let stamp = place(root, &file.path).ok().map(|path| Stamp::of(&path));
        matches!(stamp, Some(Ok(stamp)) if stamp == file.stamp)
    };
    let there: Vec<_> = ingest.files.iter().filter(is_there).collect();
    let bytes = there.iter().map(|file| file.stamp.size).sum();
    let whole = ingest.complete.is_some() && there.len() == card.files.len();
    Some((ingest.started.folder.clone(), bytes, whole))
}

/// Copies every file of the source and verifies the copies, in a folder for
/// this card alone, or in the one it already has. Blocks for as long as it
/// takes.
pub fn copy(
    volume: &Path,
    project: &Project,
    order: &Order,
    team: &Team,
    progress: impl FnMut(Progress),
) -> Result<Outcome> {
    copy_with((volume, project), order, team, progress, |_, _, _| {})
}

/// `verified` gets each file once it is at its place and read back, with the
/// report that says so, and the lock of the copy: whoever still works on the
/// file keeps it.
fn copy_with(
    (volume, project): (&Path, &Project),
    order: &Order,
    team: &Team,
    progress: impl FnMut(Progress),
    mut verified: impl FnMut(&Arc<File>, &Path, &Copied),
) -> Result<Outcome> {
    let asked = Asked::new(volume, project, order)?;
    let Asked {
        root, source, card, ..
    } = &asked;
    if !card.problems.is_empty() {
        return Ok(Outcome::Refused(card.problems.clone()));
    }
    let reports = folder_of_reports(root);
    fs::create_dir_all(&reports).context("creating the project folder")?;
    // Before the number is chosen: two copies would choose the same.
    let lock = Arc::new(lock_for_copy(&reports)?);
    let survey = Survey::new(&asked, team)?;

    let work = reports.join("tmp");
    let mut run = Run {
        source,
        root,
        folder: survey.next.clone(),
        work: &work,
        team: &team.files,
        seen: BTreeMap::new(),
        meter: Meter::new(card, progress),
        buffer: vec![0; PIECE],
    };
    let mut card = Cow::Borrowed(card);
    for (folder, copy) in &survey.copies {
        // Nothing is written before all that is there was compared.
        let there = asked.card.as_in(copy);
        if asked.looks_like(folder, copy)? && run.is_in(folder, copy, &there)? {
            run.folder.clone_from(folder);
            card = there;
            break;
        }
    }
    let card = &*card;
    let folder = run.folder.clone();
    let is_here = |path: &String| {
        survey
            .here
            .contains_key(&format!("{folder}/{}", card.place(path)))
    };
    let read_again = run.seen.keys().filter(|path| is_here(path));
    run.meter.read = read_again.map(|path| card.files[path].size).sum();

    let mut problems = card.misplaced(&folder);
    problems.extend(survey.taken.problems(card, &folder));
    if !problems.is_empty() {
        return Ok(Outcome::Refused(problems));
    }
    let missing = card.files.iter().filter(|(path, _)| !is_here(path));
    let needed = missing.map(|(_, stamp)| stamp.size).sum();
    let available = banc_platform::fs::available_space(volume).context("measuring the disk")?;
    if !plan::fits(needed, available) {
        return Err(ProjectError::new(
            "ingest_no_space",
            format!("{needed} bytes to copy, {available} available"),
        ));
    }

    // What a copy that was cut left. The lock is held.
    match fs::remove_dir_all(&work) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(anyhow::Error::from(error).into());
        }
        _ => {}
    }
    fs::create_dir(&work).context("creating the working folder")?;

    let started = Started {
        at: now(),
        source: source.clone(),
        day: order.day,
        camera: order.camera.to_ascii_uppercase(),
        folder: folder.clone(),
        files: card.files.len(),
        bytes: card.bytes(),
        left_out: card.left_out.clone(),
        card: card.mark(),
        loose: order.loose,
        existing: order.existing,
        proxies: card.proxies(),
        rushes_later: order.rushes_later,
        unlinked: card.places.unsure.clone(),
        family: super::cameras::family_of(card.files.keys().map(String::as_str))
            .map(|camera| camera.id.clone()),
    };
    let (mut journal, report) =
        Journal::create(&reports, &started).context("writing the report")?;
    let ended = run.copy(order, &asked.camera, card, &mut journal, &mut |file| {
        verified(&lock, &report, file);
    });
    let _ = fs::remove_dir_all(&work);
    let (line, outcome) = match ended {
        Ok(()) => (Line::Complete { at: now() }, Outcome::Copied),
        Err(stopped) => (Line::Stopped(stopped), Outcome::Stopped),
    };
    journal
        .add(&line)
        .and_then(|()| journal.sync())
        .context("writing the report")?;
    Ok(outcome)
}

struct Meter<F> {
    done: usize,
    total: usize,
    read: u64,
    size: u64,
    said: Option<Instant>,
    say: F,
}

impl<F: FnMut(Progress)> Meter<F> {
    fn new(card: &Card, say: F) -> Self {
        Self {
            done: 0,
            total: card.files.len(),
            read: 0,
            size: card.bytes(),
            said: None,
            say,
        }
    }

    fn read(&mut self, bytes: u64, path: &str) {
        self.read += bytes;
        if self.said.is_some_and(|at| at.elapsed() < PROGRESS_EVERY) {
            return;
        }
        self.said = Some(Instant::now());
        let percent = (u128::from(self.read) * 100)
            .checked_div(2 * u128::from(self.size))
            .map_or(100, |percent| percent.min(100) as u8);
        (self.say)(Progress {
            done: self.done,
            total: self.total,
            percent,
            path: path.to_owned(),
        });
    }
}

/// Why a file stops the copy.
enum Fault {
    /// The card cannot be read, or not as it was a moment ago.
    Source(anyhow::Error),
    Changed,
    /// Another content has this name.
    Taken,
    /// The copy read back is not what was written.
    Different,
    Disk(anyhow::Error),
}

impl Fault {
    fn stopped(self, path: &str) -> Stopped {
        let (code, message) = match self {
            Self::Source(error) => ("ingest_source", format!("{error:#}")),
            Self::Changed => (
                "ingest_source_changed",
                "the source changed during the copy".to_owned(),
            ),
            Self::Taken => (
                "ingest_conflict",
                "another content already has this name".to_owned(),
            ),
            Self::Different => (
                "ingest_verify",
                "the copy read back differs from the source".to_owned(),
            ),
            Self::Disk(error) => ("project_disk", format!("{error:#}")),
        };
        Stopped {
            code: code.to_owned(),
            path: path.to_owned(),
            message,
        }
    }
}

struct Run<'a, F> {
    source: &'a Path,
    root: &'a Path,
    folder: String,
    /// On the same disk as the project, so that a rename is enough.
    work: &'a Path,
    team: &'a BTreeMap<String, super::Remote>,
    /// The files of the card already read, to find its folder.
    seen: BTreeMap<String, Hash>,
    meter: Meter<F>,
    buffer: Vec<u8>,
}

impl<F: FnMut(Progress)> Run<'_, F> {
    /// Whether all that a folder has of the card is what the card has.
    fn is_in(&mut self, folder: &str, copy: &Held, card: &Card) -> Result<bool> {
        for (path, known) in copy.common(card) {
            let same = self.is_same((folder, card.place(path)), path, card.files[path], known);
            let same = same.map_err(|fault| {
                let stopped = fault.stopped(path);
                let message = format!("{path}: {}", stopped.message);
                ProjectError::new(&stopped.code, message)
            });
            if !same? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn is_same(
        &mut self,
        (folder, target): (&str, &str),
        path: &str,
        stamp: Stamp,
        known: Known,
    ) -> std::result::Result<bool, Fault> {
        let hash = match self.seen.get(path) {
            Some(hash) => *hash,
            None => {
                let from = on_disk(self.source, path);
                let hash = self.read_card(&from, path, stamp, None)?;
                self.seen.insert(path.to_owned(), hash);
                hash
            }
        };
        if let Some(known) = known.hash {
            return Ok(known == hash);
        }
        let there = place(self.root, &format!("{folder}/{target}")).map_err(Fault::Disk)?;
        Ok(self.read_back(&there, path)? == hash)
    }

    /// `camera` is its folder, where the card was read.
    fn copy(
        &mut self,
        order: &Order,
        camera: &str,
        card: &Card,
        journal: &mut Journal,
        verified: &mut dyn FnMut(&Copied),
    ) -> std::result::Result<(), Stopped> {
        let mut note = |line: &Line, path: &str| {
            let noted = journal.add(line);
            noted.map_err(|error| Fault::Disk(error.into()).stopped(path))
        };
        for (path, stamp) in card.in_order() {
            let copied = self.file(path, card.place(path), stamp);
            let copied = copied.map_err(|fault| fault.stopped(path))?;
            note(&Line::File(copied.clone()), path)?;
            verified(&copied);
            self.meter.done += 1;
        }
        // A camera that still records, a file added meanwhile: formatting
        // would lose it.
        let again = order
            .read(self.source, camera)
            .map_err(|error| Fault::Source(error.into()).stopped(""))?;
        if !again.is_still(card) {
            let changed = again
                .files
                .iter()
                .find(|(path, stamp)| card.files.get(*path) != Some(*stamp));
            let path = changed.map_or("", |(path, _)| path);
            return Err(Fault::Changed.stopped(path));
        }
        Ok(())
    }

    /// A file of the card, at its place in the folder and verified.
    fn file(&mut self, path: &str, at: &str, stamp: Stamp) -> std::result::Result<Copied, Fault> {
        let target = format!("{}/{at}", self.folder);
        let to = place(self.root, &target).map_err(Fault::Disk)?;
        let from = on_disk(self.source, path);
        let published = self.team.get(&target).map(|remote| remote.version.hash);
        let is_other = |hash| published.is_some_and(|published| published != hash);
        let hash = match Stamp::of(&to) {
            Ok(there) => {
                let hash = match self.seen.get(path) {
                    Some(hash) => *hash,
                    None => self.read_card(&from, path, stamp, None)?,
                };
                if self.read_there(&to, there, path)? != hash || is_other(hash) {
                    return Err(Fault::Taken);
                }
                hash
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let temporary = self.work.join("file");
                let hash = self.write(&from, &temporary, path, stamp)?;
                if is_other(hash) {
                    return Err(Fault::Taken);
                }
                let disk = |error: io::Error| Fault::Disk(error.into());
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent).map_err(disk)?;
                }
                match banc_platform::fs::rename_new(&temporary, &to) {
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                        return Err(Fault::Taken);
                    }
                    renamed => renamed.map_err(disk)?,
                }
                hash
            }
            // A folder, a link.
            Err(_) => return Err(Fault::Taken),
        };
        let stamp = Stamp::of(&to).map_err(|error| Fault::Disk(error.into()))?;
        Ok(Copied {
            path: target,
            hash,
            stamp,
            source: (at != path).then(|| path.to_owned()),
        })
    }

    /// Reads a file of the card, whole and unchanged, into `copy` if there
    /// is one.
    fn read_card(
        &mut self,
        from: &Path,
        path: &str,
        stamp: Stamp,
        mut copy: Option<&mut File>,
    ) -> std::result::Result<Hash, Fault> {
        let source = |error: io::Error| Fault::Source(error.into());
        let mut file = File::open(from).map_err(source)?;
        let mut hasher = blake3::Hasher::new();
        let mut size = 0;
        loop {
            let read = file.read(&mut self.buffer).map_err(source)?;
            if read == 0 {
                break;
            }
            let piece = &self.buffer[..read];
            hasher.update(piece);
            if let Some(copy) = &mut copy {
                copy.write_all(piece).map_err(|e| Fault::Disk(e.into()))?;
            }
            size += read as u64;
            self.meter.read(read as u64, path);
        }
        if size != stamp.size || Stamp::of(from).map_err(source)? != stamp {
            return Err(Fault::Changed);
        }
        Ok(hasher.finalize().into())
    }

    /// The content of a file already at its place. Always read again: a file
    /// damaged since an earlier copy may have kept its size and its date.
    fn read_there(
        &mut self,
        to: &Path,
        there: Stamp,
        path: &str,
    ) -> std::result::Result<Hash, Fault> {
        let hash = self.read_back(to, path)?;
        // Someone else is writing it.
        if Stamp::of(to).ok() != Some(there) {
            return Err(Fault::Taken);
        }
        Ok(hash)
    }

    fn read_back(&mut self, copy: &Path, path: &str) -> std::result::Result<Hash, Fault> {
        let mut hasher = blake3::Hasher::new();
        banc_platform::fs::read_back(copy, |piece| {
            hasher.update(piece);
            self.meter.read(piece.len() as u64, path);
        })
        .map_err(|error| Fault::Disk(error.into()))?;
        Ok(hasher.finalize().into())
    }

    /// Writes a copy under a temporary name, then reads it back.
    fn write(
        &mut self,
        from: &Path,
        temporary: &Path,
        path: &str,
        stamp: Stamp,
    ) -> std::result::Result<Hash, Fault> {
        let disk = |error: io::Error| Fault::Disk(error.into());
        let mut copy = File::create(temporary).map_err(disk)?;
        banc_platform::fs::avoid_cache(&copy);
        let hash = self.read_card(from, path, stamp, Some(&mut copy))?;
        if let Some(modified) = stamp.modified {
            // A date that the disk cannot hold is no reason to stop.
            let _ = copy.set_modified(modified);
        }
        copy.sync_all().map_err(disk)?;
        banc_platform::fs::avoid_cache(&copy);
        drop(copy);
        if self.read_back(temporary, path)? != hash {
            return Err(Fault::Different);
        }
        Ok(hash)
    }
}

// ---------------------------------------------------------------- the word

/// Where a card stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Copying,
    /// Cut: the computer or the program stopped. To be asked again.
    Interrupted,
    Stopped,
    /// A copy here is not the file of the card any more.
    Changed,
    /// Every file is here. Some are not on the depot yet.
    Waiting,
    /// Two verified copies of every file: the card can be formatted.
    Safe,
    /// Files were freed here since, and only the depot proved that it has
    /// them: with the card, that makes two copies, and one without it.
    Freed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub state: State,
    pub started_at: i64,
    pub source: PathBuf,
    pub day: u16,
    pub camera: String,
    pub folder: String,
    pub files: usize,
    pub bytes: u64,
    /// The clips among the files copied so far, without their proxies.
    #[serde(default)]
    pub clips: usize,
    pub copied: usize,
    #[serde(default)]
    pub copied_bytes: u64,
    /// Known to the team at their place.
    pub published: usize,
    pub at_depot: usize,
    #[serde(default)]
    pub at_depot_bytes: u64,
    /// When the depot last confirmed a file.
    pub confirmed_at: Option<i64>,
    pub stopped: Option<Stopped>,
    /// The first ones, and how many in all.
    pub changed: Vec<String>,
    pub changed_total: usize,
    pub left_out: Vec<String>,
    pub left_out_total: usize,
    /// No whole card: even [`State::Safe`] does not allow to format.
    #[serde(default)]
    pub loose: bool,
    /// Those that the camera made, among the files.
    #[serde(default)]
    pub proxies: Part,
    /// The person sends the rushes later.
    #[serde(default)]
    pub rushes_later: bool,
    /// Copied, and not sent for that reason.
    #[serde(default)]
    pub held: usize,
    #[serde(default)]
    pub held_bytes: u64,
    /// Proxies of the camera whose original is in doubt: they stay where the
    /// camera put them.
    #[serde(default)]
    pub unlinked: Vec<String>,
    #[serde(default)]
    pub unlinked_total: usize,
}

/// How far some files of a card are.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub files: usize,
    pub published: usize,
    pub at_depot: usize,
}

/// The rule of the word "you can format it", and the only place that says it:
/// every file of the card is verified here, and proved by the depot at the
/// place where the team has it now.
fn may_format(files: usize, changed: usize, at_depot: usize) -> bool {
    files > 0 && changed == 0 && at_depot == files
}

/// A clip of RED is a folder of several files.
fn count_clips<'a>(files: impl Iterator<Item = &'a Copied>) -> usize {
    let movies = files.map(|file| &*file.path).filter(|path| is_movie(path));
    let clips = movies.map(|path| match path.rsplit_once('/') {
        Some((folder, name)) if name.to_lowercase().ends_with(".r3d") => folder,
        _ => path,
    });
    clips.collect::<BTreeSet<_>>().len()
}

/// What can be told of a copy. `unchanged`: the file here is still what was
/// verified. `published`: the team has this content at this place.
fn judge(
    ingest: &Ingest,
    running: bool,
    unchanged: impl Fn(&Copied) -> bool,
    known: impl Fn(&Copied) -> bool,
) -> Summary {
    let published = |file: &Copied| ingest.published.contains(&file.path) || known(file);
    let changed: Vec<&Copied> = ingest.files.iter().filter(|f| !unchanged(f)).collect();
    let confirmed = |file: &&Copied| ingest.at_depot.contains(&file.hash) && published(file);
    let at_depot = ingest.files.iter().filter(confirmed).count();
    let weigh = |files: &mut dyn Iterator<Item = &Copied>| files.map(|file| file.stamp.size).sum();
    // Not from the memory of a publication: the server may have lost the path
    // since, or have another content there.
    let certain = |file: &&Copied| confirmed(file) && known(file);
    let certain = ingest.files.iter().filter(certain).count();
    let started = &ingest.started;
    let state = if ingest.stopped.is_some() {
        State::Stopped
    } else if ingest.complete.is_none() {
        if running {
            State::Copying
        } else {
            State::Interrupted
        }
    } else if !changed.is_empty() {
        State::Changed
    } else if may_format(started.files, changed.len(), certain) {
        State::Safe
    } else {
        State::Waiting
    };
    let is_proxy = |file: &&Copied| {
        let on_card = file.path.get(started.folder.len() + 1..);
        on_card.is_some_and(plan::is_proxy)
    };
    let proxies: Vec<_> = ingest.files.iter().filter(is_proxy).collect();
    let waits = |file: &&Copied| ingest.is_held() && !is_proxy(file) && !published(file);
    let held = ingest.files.iter().filter(waits);
    let (held, held_bytes) = held.fold((0, 0), |(files, bytes), file| {
        (files + 1, bytes + file.stamp.size)
    });
    let named = |paths: &mut dyn Iterator<Item = &String>| paths.take(MAX_NAMED).cloned().collect();
    Summary {
        state,
        started_at: started.at,
        source: started.source.clone(),
        day: started.day,
        camera: started.camera.clone(),
        folder: started.folder.clone(),
        files: started.files,
        bytes: started.bytes,
        clips: count_clips(ingest.files.iter().filter(|file| !is_proxy(file))),
        copied: ingest.files.len(),
        copied_bytes: weigh(&mut ingest.files.iter()),
        published: ingest.files.iter().filter(|file| published(file)).count(),
        at_depot,
        at_depot_bytes: weigh(&mut ingest.files.iter().filter(confirmed)),
        confirmed_at: ingest.confirmed,
        stopped: ingest.stopped.clone(),
        changed: named(&mut changed.iter().map(|file| &file.path)),
        changed_total: changed.len(),
        left_out: named(&mut started.left_out.iter()),
        left_out_total: started.left_out.len(),
        loose: started.loose,
        proxies: Part {
            files: started.proxies.max(proxies.len()),
            published: proxies.iter().filter(|file| published(file)).count(),
            at_depot: proxies.iter().filter(|file| confirmed(file)).count(),
        },
        rushes_later: ingest.is_held(),
        held,
        held_bytes,
        unlinked: named(&mut started.unlinked.iter()),
        unlinked_total: started.unlinked.len(),
    }
}

/// Whether a card is being copied into this project.
pub(super) fn is_copying(root: &Path) -> Result<bool> {
    let reports = folder_of_reports(root);
    if !reports.is_dir() {
        return Ok(false);
    }
    let lock = lock(&reports, false).context("looking at the copies")?;
    Ok(lock.is_none())
}

/// Whether the folders of the cards copied here are whole, and every file
/// still what was verified.
pub(super) fn reported(root: &Path, index: &Index) -> BTreeMap<String, Report> {
    let mut found = BTreeMap::new();
    for mut ingest in journal::read_all(&folder_of_reports(root)) {
        // The clip of one card would show another one to the others.
        ingest.find_dispute(|path| team_hash(index, path));
        let whole = ingest.complete.is_some()
            && ingest.stopped.is_none()
            // The clips of an existing project are in its own bins.
            && !ingest.started.existing
            && ingest.files.iter().all(|file| is_unchanged(root, index, file));
        let report = found.entry(ingest.started.folder).or_insert(Report::Held);
        if whole {
            *report = Report::Whole;
        }
    }
    found
}

/// The rushes of a project that was begun without Banc: they have their
/// clips already.
pub(super) fn from_resolve(root: &Path) -> impl Iterator<Item = (String, Hash)> {
    let reports = journal::read_all(&folder_of_reports(root)).into_iter();
    let existing = reports.filter(|report| report.started.existing);
    existing
        .flat_map(|report| report.files)
        .map(|file| (file.path, file.hash))
}

fn team_hash(index: &Index, path: &str) -> Option<Hash> {
    index.team.get(path).map(|remote| remote.version.hash)
}

fn is_unchanged(root: &Path, index: &Index, file: &Copied) -> bool {
    place(root, &file.path).is_ok_and(|path| match Stamp::of(&path) {
        Ok(stamp) => stamp == file.stamp,
        // Freed on purpose, once a depot had proved it.
        Err(error) => {
            error.kind() == io::ErrorKind::NotFound
                && index.freed.get(&file.path).map(|gone| gone.version.hash) == Some(file.hash)
        }
    })
}

/// Whether no workstation proved that it has this file, freed here.
fn is_only_at_depot(root: &Path, index: &Index, file: &Copied) -> bool {
    index.freed.get(&file.path).is_some_and(|gone| {
        !gone.doubled && place(root, &file.path).is_ok_and(|path| !path.exists())
    })
}

/// The files of the cards that nobody was told they can format yet. They
/// stay here: the word needs two copies besides the card.
pub(super) fn awaited(root: &Path) -> BTreeSet<String> {
    let mut cards: Vec<Ingest> = Vec::new();
    for ingest in journal::read_all(&folder_of_reports(root))
        .into_iter()
        .rev()
    {
        let started = &ingest.started;
        if !started.existing
            && !started.loose
            && !ingest.told
            && !cards.iter().any(|later| ingest.is_covered_by(later))
        {
            cards.push(ingest);
        }
    }
    let files = cards.into_iter().flat_map(|card| card.files);
    files.map(|file| file.path).collect()
}

/// Who reads an answer of [`check`], and what it changes. A card is told to
/// be safe once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Telling {
    /// Only a look.
    Nothing,
    /// A person has the answer in front of them.
    Seen,
    /// For a notification: only the safe cards that nobody was told about,
    /// and those that only wait for the depot's proof.
    News,
}

/// The last cards copied into a project, the newest first. Asks the depot
/// about the files it did not confirm yet, for a few seconds.
pub async fn check(
    socket: &Path,
    volume: &Path,
    name: &str,
    telling: Telling,
) -> Result<Vec<Summary>> {
    check_within(socket, volume, name, BUDGET, telling).await
}

/// [`check`], with the time to ask the depot.
pub async fn check_within(
    socket: &Path,
    volume: &Path,
    name: &str,
    budget: Duration,
    telling: Telling,
) -> Result<Vec<Summary>> {
    let root = folder_of(volume, name)?;
    let reports = folder_of_reports(&root);
    if !reports.is_dir() {
        return Ok(Vec::new());
    }
    // Before reading: a copy that ends meanwhile has then written its end.
    let running = lock(&reports, false)
        .context("looking for a copy")?
        .is_none();
    let mut ingests = journal::read_all(&reports);
    let newest = ingests.last().map(|ingest| ingest.file.clone());
    ingests.retain(|ingest| !ingest.started.existing);
    let index = Index::load(&root.join(LOCAL_DIR).join(super::INDEX))?.unwrap_or_default();
    for ingest in &mut ingests {
        ingest.find_dispute(|path| team_hash(&index, path));
    }
    let published = |file: &Copied| {
        let known = index.here.get(&file.path);
        known.is_some_and(|known| known.version.hash == file.hash)
    };
    let mut shown: Vec<Ingest> = Vec::new();
    for ingest in ingests.into_iter().rev() {
        if telling == Telling::News && ingest.started.loose {
            // Only a card that can be formatted is news.
            if !ingest.told {
                tell(&ingest)?;
            }
            continue;
        }
        if shown.len() < MAX_SHOWN && !shown.iter().any(|later| ingest.is_covered_by(later)) {
            shown.push(ingest);
        } else if telling == Telling::News && !ingest.told {
            // Copied again since, or too far behind.
            tell(&ingest)?;
        }
    }
    confirm(socket, &mut shown, published, budget).await?;
    let mut summaries = Vec::new();
    for ingest in &shown {
        // After the depot answered, which may have taken a while.
        let unchanged = |file: &Copied| is_unchanged(&root, &index, file);
        let running = running && newest.as_ref() == Some(&ingest.file);
        let mut summary = judge(ingest, running, unchanged, published);
        let alone = |file: &Copied| is_only_at_depot(&root, &index, file);
        if matches!(summary.state, State::Safe | State::Waiting) && ingest.files.iter().any(alone) {
            summary.state = State::Freed;
        }
        let mut wanted = telling != Telling::News;
        if telling != Telling::Nothing && summary.state == State::Safe && !ingest.told {
            // Written first: said once at most, whatever stops.
            tell(ingest)?;
            let since = now() - summary.confirmed_at.unwrap_or_default();
            wanted |= since < NO_NEWS;
        }
        wanted |= summary.state == State::Waiting && summary.published == summary.files;
        if wanted {
            summaries.push(summary);
        }
    }
    Ok(summaries)
}

fn tell(ingest: &Ingest) -> Result<()> {
    let mut journal = Journal::open(&ingest.file).context("writing the report")?;
    let told = Line::Told { at: now() };
    journal.add(&told).context("writing the report")?;
    journal.sync().context("writing the report")?;
    Ok(())
}

/// Asks the depot about the files that it did not confirm yet, and writes
/// down those that it proves to hold: the next look goes on from there.
async fn confirm(
    socket: &Path,
    ingests: &mut [Ingest],
    published: impl Fn(&Copied) -> bool,
    budget: Duration,
) -> Result<()> {
    let deadline = Instant::now() + budget;
    let waiting = ingests.iter().map(|ingest| {
        let mut asked = BTreeSet::new();
        // Before it is published, the depot has no reason to have it. A card
        // still being copied may have some there already.
        let sent = |file: &&Copied| ingest.published.contains(&file.path) || published(file);
        let files = ingest.files.iter().filter(sent);
        files
            .filter(|file| !ingest.at_depot.contains(&file.hash))
            .filter(|file| asked.insert(file.hash))
            .map(|file| Content {
                hash: file.hash,
                size: file.stamp.size,
            })
            .collect()
    });
    let mut questions = Questions::new(waiting);
    let mut journals: BTreeMap<usize, Journal> = BTreeMap::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let page = questions.next_page();
        if left.is_zero() || page.is_empty() {
            return Ok(());
        }
        let request = Request::AtDepot {
            files: page.iter().map(|(_, file)| *file).collect(),
            wait_ms: left.as_millis() as u64,
        };
        // Offline is not an error here: the card waits.
        let Ok(Response::AtDepot { held }) = ask(socket, &request).await else {
            return Ok(());
        };
        if held.len() != page.len() {
            return Err(ProjectError::unexpected());
        }
        let at = now();
        for ((number, file), _) in page
            .iter()
            .zip(&held)
            .filter(|(_, held)| **held == Some(true))
        {
            let ingest = &mut ingests[*number];
            let journal = match journals.entry(*number) {
                Entry::Occupied(open) => open.into_mut(),
                Entry::Vacant(place) => {
                    place.insert(Journal::open(&ingest.file).context("writing the report")?)
                }
            };
            let hash = file.hash;
            journal
                .add(&Line::AtDepot { hash, at })
                .context("writing the report")?;
            ingest.at_depot.insert(hash);
            ingest.confirmed = Some(at);
        }
        if !questions.answered(&page, &held) {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests;
