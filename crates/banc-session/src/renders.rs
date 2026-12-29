//! The renders that people start in Resolve, followed by the session helper
//! (section 9 of the plan). A finished one is brought into the folder of the exports and
//! published by `banc-agent project export`; this decides when. Nothing here
//! touches the render queue: it is only read, with the observation that
//! [`crate::presence`] makes every minute.
//!
//! Finished means 100%, without an error, and a file. The text of the status
//! is translated by Resolve and never read. A job is published if Banc saw it
//! before its end, or if its file was written since the last look at this
//! project: an old job stays where it is. See `docs/projects.md`.
//!
//! [`Pause`] follows from the same observation: while Resolve renders, this
//! workstation sends no file to the others.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, SystemTime};

use banc_proto::local::BUSY_LIMIT;
use banc_proto::news::Event;
use banc_proto::project::{valid_name, LOCAL_DIR, RENDERS, UNFINISHED};
use banc_resolve::bridge::{BridgeError, Observation, RenderJob, Renders};
use banc_resolve::rushes::TAG;
use serde::{Deserialize, Serialize};

use crate::consolidation::{
    folder_of, is_in_volume, read_json, spacing, write_json, Answered, Outcome,
};
use crate::notify::Teller;
use crate::originals::run_listed;
use crate::versions::{self, is_synchronized};

/// A small file is copied and published in the same look.
const JOB_WAIT: Duration = Duration::from_secs(20);
/// A file written before that is an old one, whatever happened since. In
/// seconds.
const RECENT: i64 = 7 * 24 * 3600;
/// Between two looks a render may start, and clocks and disks round. In
/// seconds.
const SLACK: i64 = 90;
/// Between two times that [`State::looked`] is written alone. In seconds.
const LOOKED_EVERY: i64 = 600;
/// Files beside a render that Banc counts, at most.
const MAX_BESIDE: usize = 1000;
/// Without an answer of Resolve, a render is believed to go on this long. In
/// seconds.
const UNSEEN: i64 = 3600;
/// Sound that Resolve can write beside the picture.
const AUDIO: &[&str] = &["aac", "aif", "aiff", "flac", "m4a", "mp3", "wav"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    pub path: String,
    pub timeline: Option<String>,
    /// How many of its clips were on their proxies. `None`: nobody knows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_proxies: Option<u32>,
}

/// What this needs from the workstation, replaced in tests.
pub trait Desk {
    /// Starts to bring these files into the exports of the project.
    fn export(&mut self, volume: &Path, name: &str, items: Vec<Item>) -> mpsc::Receiver<Answered>;
    /// Unix time.
    fn now(&self) -> i64;
}

// ---------------------------------------------------------------- the pause

/// Whether to tell the service that this workstation renders.
#[derive(Debug, Default)]
pub struct Pause {
    /// When Resolve last said that it renders.
    seen: Option<i64>,
}

impl Pause {
    /// For how long to say it, `Some(0)` when it is over. No answer is not
    /// "no render", for a time.
    pub fn after(
        &mut self,
        observed: &Result<Observation, BridgeError>,
        now: i64,
    ) -> Option<Duration> {
        let rendering = match observed {
            Ok(seen) if seen.is_rendering() => Some(true),
            Ok(seen) => match &seen.renders {
                Some(_) => Some(false),
                None => seen.project.is_none().then_some(false),
            },
            Err(BridgeError::ResolveClosed) => Some(false),
            Err(_) => None,
        };
        match rendering {
            Some(true) => self.seen = Some(now),
            None if self.seen.is_some_and(|seen| now - seen < UNSEEN) => {}
            _ => return self.end(),
        }
        self.seen.is_some().then_some(BUSY_LIMIT)
    }

    /// Resolve closed.
    pub fn end(&mut self) -> Option<Duration> {
        self.seen.take().map(|_| Duration::ZERO)
    }
}

// ---------------------------------------------------------------- the memory

/// What tells that a file changed. `banc-agent` reads it in
/// [`UNFINISHED`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Mark {
    size: u64,
    modified: Option<SystemTime>,
}

impl Mark {
    fn of(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        metadata.is_file().then(|| Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }

    /// Unix time.
    fn written(&self) -> i64 {
        let since = self
            .modified
            .and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok());
        since.map_or(0, |since| since.as_secs() as i64)
    }
}

/// `.banc/renders/state.json`. Only the session helper writes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// Unix time of the last look at the queue of this project.
    looked: Option<i64>,
    /// By identifier of the job.
    jobs: BTreeMap<String, Entry>,
    /// Why nothing could be brought at the last try, as a code of the
    /// interface.
    error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    timeline: String,
    /// As Resolve gives it.
    path: String,
    #[serde(flatten)]
    stage: Stage,
    /// Of the file, at the last change of `stage`.
    mark: Option<Mark>,
    /// Unix time at which the job was first seen.
    begun: i64,
    #[serde(default)]
    tries: u32,
    #[serde(default)]
    not_before: i64,
    /// The drawings of a review show in it, and the person was told.
    #[serde(default)]
    drawings: bool,
    /// How many clips of its timeline were on their proxies when it rendered.
    #[serde(default)]
    on_proxies: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum Stage {
    /// In the queue, and not finished: waiting, under way, stopped or failed.
    Unfinished,
    /// Not in the queue any more, and Banc did not see it finish. What it
    /// left on the disk may be half of a render.
    Unseen,
    /// Finished, to bring to the team. `reason` says what stopped the last
    /// try.
    Waiting {
        reason: Option<String>,
    },
    Done {
        target: String,
    },
    /// Finished long before Banc saw it.
    Old,
    Skipped {
        reason: String,
    },
}

impl Entry {
    /// Resolve said that it finished.
    fn is_over(&self) -> bool {
        !matches!(self.stage, Stage::Unfinished | Stage::Unseen)
    }
}

/// What `banc-agent` leaves alone.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Held {
    path: String,
    left: Option<Mark>,
}

fn dir_of(folder: &Path) -> PathBuf {
    folder.join(LOCAL_DIR).join(RENDERS)
}

fn state_file(folder: &Path) -> PathBuf {
    dir_of(folder).join("state.json")
}

/// The disk is left alone every minute in which nothing happens: `looked`
/// alone is written now and then. An older one only means that Banc looks
/// further back, at jobs it knows by then.
fn save(folder: &Path, before: &State, state: &State) -> io::Result<()> {
    let recent = |state: &State| state.looked.unwrap_or_default();
    let same = State {
        looked: state.looked,
        ..before.clone()
    } == *state;
    // First what must not be published, then the rest.
    let held = state.held();
    let file = dir_of(folder).join(UNFINISHED);
    if read_json::<Vec<Held>>(&file) != held {
        write_json(&file, &held)?;
    }
    if !same || recent(state) - recent(before) >= LOOKED_EVERY {
        write_json(&state_file(folder), state)?;
    }
    Ok(())
}

// ----------------------------------------------------------------- the rules

/// A job of [`crate::rushes`], which follows its own: the one that renders, and
/// the one that only holds the settings of the person, with their folder.
fn is_ours(job: &RenderJob) -> bool {
    job.timeline.starts_with(TAG)
}

/// A proxy that a person renders where Banc looks for them.
fn is_proxy(path: &str, volume: &Path) -> bool {
    let mut names = path.rsplit(['/', '\\']).skip(1);
    names
        .next()
        .is_some_and(|folder| folder.eq_ignore_ascii_case("Proxy"))
        && is_in_volume(path, volume)
}

/// The other files that this render wrote in its folder: clips one by one,
/// sound apart. Resolve only names one of them. `known` holds the files of
/// the other jobs.
fn beside(path: &Path, since: i64, known: &BTreeSet<PathBuf>) -> Vec<(PathBuf, Mark)> {
    let lower = |path: &Path| {
        let extension = path.extension().unwrap_or_default();
        extension.to_string_lossy().to_lowercase()
    };
    let own = lower(path);
    let entries = path.parent().and_then(|folder| fs::read_dir(folder).ok());
    let files = entries.into_iter().flatten().flatten().map(|e| e.path());
    files
        .filter(|file| {
            let extension = lower(file);
            file != path
                && !known.contains(file)
                && (extension == own || AUDIO.contains(&&*extension))
                && file.file_name().is_some_and(|name| {
                    // Of macOS, beside each file of some disks.
                    !name.to_string_lossy().starts_with('.')
                })
        })
        .filter_map(|file| Mark::of(&file).map(|mark| (file, mark)))
        .filter(|(_, mark)| mark.written() >= since)
        .take(MAX_BESIDE)
        .collect()
}

impl State {
    /// What the queue says now. `now` in Unix time.
    fn take(&mut self, renders: &Renders, volume: &Path, now: i64) {
        // Two jobs that end together are not one render in two files.
        let mut known = self.paths();
        known.extend(
            renders
                .jobs
                .iter()
                .filter_map(|job| job.path.as_ref())
                .map(PathBuf::from),
        );
        for job in &renders.jobs {
            let path = job.path.as_deref().filter(|path| !is_proxy(path, volume));
            let Some(path) = path.filter(|_| !is_ours(job)) else {
                self.jobs.remove(&job.id);
                continue;
            };
            let path = path.to_owned();
            self.take_job(job, path, &known, now);
        }
        let queue: BTreeSet<_> = renders.queue.iter().collect();
        for (id, entry) in &mut self.jobs {
            if entry.stage == Stage::Unfinished && !queue.contains(id) {
                entry.stage = Stage::Unseen;
                entry.mark = Mark::of(Path::new(&entry.path));
            }
        }
        let marks: BTreeMap<_, _> = self
            .jobs
            .values()
            .map(|entry| (entry.path.clone(), Mark::of(Path::new(&entry.path))))
            .collect();
        self.jobs.retain(|id, entry| match entry.stage {
            // Gone, or another file since. One that was there before the job
            // is not its own.
            Stage::Unseen => entry.mark.is_some_and(|mark| {
                marks[&entry.path] == Some(mark) && mark.written() >= entry.begun - SLACK
            }),
            Stage::Waiting { .. } => true,
            _ => queue.contains(id),
        });
        self.looked = Some(now);
    }

    fn take_job(&mut self, job: &RenderJob, path: String, known: &BTreeSet<PathBuf>, now: i64) {
        let mark = Mark::of(Path::new(&path));
        let before = self.jobs.get(&job.id).filter(|entry| entry.path == path);
        let begun = before.map_or(now, |entry| entry.begun);
        // Of this render, not of the one before it in the same job. What was
        // read first counts: a clip may have its original since.
        let is_same = |entry: &&Entry| !entry.is_over() && job.percent.is_some_and(|p| p > 0);
        let first = before.filter(is_same).and_then(|entry| entry.on_proxies);
        let on_proxies = first.or(job.on_proxies);
        let stage = if !job.is_finished() {
            Stage::Unfinished
        } else if before.is_some_and(|entry| {
            // The same end as before. Without its file, nothing is new.
            entry.is_over() && (entry.mark == mark || mark.is_none())
        }) {
            return;
        } else {
            let begun = before.map(|entry| entry.begun);
            self.finished(job, mark, begun, known, now)
        };
        let entry = Entry {
            timeline: job.timeline.clone(),
            path,
            stage,
            mark,
            begun,
            tries: 0,
            not_before: 0,
            drawings: before.is_some_and(|entry| entry.drawings && !entry.is_over()),
            on_proxies,
        };
        self.jobs.insert(job.id.clone(), entry);
    }

    /// Seen at 100% for the first time, or rendered again since. `begun` is
    /// when Banc first saw this job, if it did before.
    fn finished(
        &self,
        job: &RenderJob,
        mark: Option<Mark>,
        begun: Option<i64>,
        known: &BTreeSet<PathBuf>,
        now: i64,
    ) -> Stage {
        let Some(mark) = mark else {
            return if begun.is_some() {
                skipped("missing")
            } else {
                Stage::Old
            };
        };
        let since_last_look = self
            .looked
            .is_some_and(|looked| mark.written() >= looked - SLACK);
        if now - mark.written() > RECENT || !(begun.is_some() || since_last_look) {
            return Stage::Old;
        }
        let path = PathBuf::from(job.path.as_deref().unwrap_or_default());
        let start = job
            .took_ms
            .map(|took| mark.written() - (took / 1000) as i64 - 2)
            .unwrap_or(begun.unwrap_or(now) - SLACK);
        if beside(&path, start, known).is_empty() {
            Stage::Waiting { reason: None }
        } else {
            skipped("several")
        }
    }

    /// Whether a job that started renders this timeline, for the first time
    /// that it is asked.
    fn shows_drawings(&mut self, renders: &Renders, timeline: &str) -> bool {
        let started = |job: &&RenderJob| {
            job.percent
                .is_some_and(|percent| (1..100).contains(&percent))
        };
        let mut found = false;
        for job in renders.jobs.iter().filter(started) {
            let entry = self.jobs.get_mut(&job.id);
            if let Some(entry) = entry.filter(|one| one.timeline == timeline && !one.drawings) {
                entry.drawings = true;
                found = true;
            }
        }
        found
    }

    /// The timelines of the renders that use proxies of a camera, which was
    /// not known before, and how many clips.
    fn new_on_proxies(&self, before: &Self) -> Vec<(String, u32)> {
        let count = |entry: &Entry| entry.on_proxies.filter(|&count| count > 0);
        let news = self.jobs.iter().filter_map(|(id, entry)| {
            // One that ended before Banc saw it, long ago, is of no interest.
            let count = count(entry).filter(|_| entry.stage != Stage::Old)?;
            let known = before.jobs.get(id).filter(|one| one.path == entry.path);
            let is_told = known.is_some_and(|one| one.on_proxies.is_some() && !one.is_over());
            (!is_told).then(|| (entry.timeline.clone(), count))
        });
        news.collect()
    }

    /// The jobs whose timeline was read since they render. One that is
    /// finished is only asked about again if its file changed: it rendered
    /// again.
    fn counted(&self) -> BTreeSet<String> {
        let counted = self.jobs.iter();
        let counted = counted.filter(|(_, entry)| entry.on_proxies.is_some() && !entry.is_over());
        counted.map(|(id, _)| id.clone()).collect()
    }

    fn paths(&self) -> BTreeSet<PathBuf> {
        let jobs = self.jobs.values();
        jobs.map(|entry| PathBuf::from(&entry.path)).collect()
    }

    /// The jobs whose end is known, and whose file is as it was then: Resolve
    /// is not asked about them again.
    fn settled(&self) -> BTreeSet<String> {
        let is_settled = |entry: &Entry| {
            let now = Mark::of(Path::new(&entry.path));
            entry.is_over() && (now.is_none() || now == entry.mark)
        };
        let settled = self.jobs.iter().filter(|(_, entry)| is_settled(entry));
        settled.map(|(id, _)| id.clone()).collect()
    }

    /// The paths that no synchronization may publish by itself.
    fn held(&self) -> Vec<Held> {
        let known = self.paths();
        let mut held = Vec::new();
        for entry in self.jobs.values() {
            let left = match entry.stage {
                Stage::Unfinished | Stage::Waiting { .. } => None,
                Stage::Unseen => entry.mark,
                _ => continue,
            };
            held.push(Held {
                path: entry.path.clone(),
                left,
            });
            if !entry.is_over() {
                let path = Path::new(&entry.path);
                let others = beside(path, entry.begun - SLACK, &known);
                held.extend(others.into_iter().map(|(file, mark)| Held {
                    path: file.to_string_lossy().into_owned(),
                    left: Some(mark),
                }));
            }
        }
        held
    }

    /// The renders to bring in, by path: the last job of the queue gives the
    /// timeline. Not while another job writes to the same file, or left half
    /// of it there.
    fn due(&self, queue: &[String], now: i64, even_early: bool) -> BTreeMap<String, Vec<String>> {
        let place = |id: &str| queue.iter().position(|one| one == id);
        let mut due: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (id, entry) in &self.jobs {
            let blocked = self.jobs.values().any(|other| {
                other.path == entry.path
                    && match other.stage {
                        Stage::Unfinished => true,
                        Stage::Unseen => other.mark == entry.mark,
                        _ => false,
                    }
            });
            if matches!(entry.stage, Stage::Waiting { .. })
                && !blocked
                && (even_early || entry.not_before <= now)
            {
                due.entry(entry.path.clone()).or_default().push(id.clone());
            }
        }
        for ids in due.values_mut() {
            ids.sort_by_key(|id| place(id));
        }
        due
    }
}

// ----------------------------------------------------------------- by itself

/// The project whose queue is followed.
#[derive(Debug, Clone)]
struct Scene {
    volume: PathBuf,
    /// Its folder in the volume.
    folder: PathBuf,
    name: String,
    /// Identifier of the project of Resolve.
    id: String,
    /// Of its jobs, in order, at the last look.
    queue: Vec<String>,
}

/// The files being brought in.
struct Job {
    project: String,
    /// Identifiers of the jobs of each path.
    sent: BTreeMap<String, Vec<String>>,
    answer: mpsc::Receiver<Answered>,
}

/// Kept from one look to the next by the session helper.
pub struct Follower {
    scene: Option<Scene>,
    /// When a render was first seen in a project that nobody could place. Its
    /// jobs were not read: they are not old ones once they can be.
    unplaced: Option<i64>,
    settled: BTreeSet<String>,
    counted: BTreeSet<String>,
    job: Option<Job>,
    failures: u32,
    not_before: i64,
    wait: Duration,
    /// Told of what is published.
    teller: Option<Teller>,
}

impl Default for Follower {
    fn default() -> Self {
        Self {
            scene: None,
            unplaced: None,
            settled: BTreeSet::new(),
            counted: BTreeSet::new(),
            job: None,
            failures: 0,
            not_before: 0,
            wait: JOB_WAIT,
            teller: None,
        }
    }
}

impl Follower {
    pub fn telling(teller: Teller) -> Self {
        Self {
            teller: Some(teller),
            ..Self::default()
        }
    }

    /// For the observation of each minute. Resolve lists its whole queue in
    /// one call, but is only asked about the jobs that are not settled, and
    /// the timeline of each is only read once: the second list has those that
    /// were.
    pub fn known(&mut self) -> (&BTreeSet<String>, &BTreeSet<String>) {
        let state: State = self
            .scene
            .as_ref()
            .map(|scene| read_json(&state_file(&scene.folder)))
            .unwrap_or_default();
        (self.settled, self.counted) = (state.settled(), state.counted());
        (&self.settled, &self.counted)
    }

    /// After an observation of Resolve, on the team's library, or during a
    /// render, which hides the library.
    pub fn look(&mut self, desk: &mut dyn Desk, volume: &Path, seen: &Observation) {
        let open = seen.project.as_ref();
        if open.is_none() && seen.is_rendering() {
            self.unplaced.get_or_insert(desk.now());
            return;
        }
        let unplaced = self.unplaced.take();
        let found = open.and_then(|open| Some((open, folder_of(volume, open)?)));
        let Some((open, folder)) = found else {
            self.scene = None;
            return;
        };
        let name = folder.file_name().and_then(|name| name.to_str());
        // Without a queue, nothing is known: it is not an empty one.
        let (Some(name), Some(renders)) = (name, &seen.renders) else {
            return;
        };
        let scene = Scene {
            volume: volume.to_owned(),
            name: name.to_owned(),
            folder,
            id: open.id.clone(),
            queue: renders.queue.clone(),
        };
        let file = state_file(&scene.folder);
        let mut state: State = read_json(&file);
        let before = state.clone();
        state.looked = state.looked.or(unplaced);
        state.take(renders, volume, desk.now());
        let small = state.new_on_proxies(&before);
        let drawn = seen.review_shown.as_ref();
        let drawn = drawn.filter(|timeline| state.shows_drawings(renders, timeline));
        if save(&scene.folder, &before, &state).is_err() {
            return;
        }
        // Within a minute: soon enough to stop a long render.
        if let (Some(timeline), Some(teller)) = (drawn, &self.teller) {
            teller.tell(Event::ReviewShown {
                project: scene.name.clone(),
                timeline: timeline.clone(),
            });
        }
        if let Some(teller) = &self.teller {
            for (timeline, count) in small {
                teller.tell(Event::RenderOnProxies {
                    project: scene.name.clone(),
                    timeline,
                    count,
                });
            }
        }
        self.scene = Some(scene.clone());
        self.bring(desk, &scene, state, false);
    }

    /// What is finished goes now: it does not need Resolve.
    pub fn resolve_closed(&mut self, desk: &mut dyn Desk) {
        if let Some(scene) = self.scene.take() {
            let state = read_json(&state_file(&scene.folder));
            self.bring(desk, &scene, state, true);
        }
        self.unplaced = None;
        (self.failures, self.not_before) = (0, 0);
    }

    fn bring(&mut self, desk: &mut dyn Desk, scene: &Scene, mut state: State, closing: bool) {
        let before = state.clone();
        let now = desk.now();
        if self.job.is_none() && (closing || now >= self.not_before) {
            let sent = state.due(&scene.queue, now, closing);
            if !sent.is_empty() {
                let item = |(path, ids): (&String, &Vec<String>)| {
                    let entry = ids.last().and_then(|id| state.jobs.get(id));
                    Item {
                        path: path.clone(),
                        timeline: entry
                            .map(|entry| entry.timeline.clone())
                            .filter(|name| !name.is_empty()),
                        on_proxies: entry.and_then(|entry| entry.on_proxies),
                    }
                };
                let items = sent.iter().map(item).collect();
                self.job = Some(Job {
                    project: scene.id.clone(),
                    answer: desk.export(&scene.volume, &scene.name, items),
                    sent,
                });
            }
        }
        let published = self.collect(scene, &mut state, now);
        // Told once it is written: never twice.
        if state == before || save(&scene.folder, &before, &state).is_err() {
            return;
        }
        for timeline in published {
            if let Some(teller) = &self.teller {
                teller.tell(Event::RenderDone {
                    project: scene.name.clone(),
                    timeline,
                });
            }
        }
    }

    /// What `banc-agent` answered, if it did. Gives the timelines of the
    /// renders that the team now has.
    fn collect(&mut self, scene: &Scene, state: &mut State, now: i64) -> Vec<String> {
        let mut published = Vec::new();
        let Some(job) = self.job.take() else {
            return published;
        };
        let answer = match job.answer.recv_timeout(self.wait) {
            Err(RecvTimeoutError::Timeout) => {
                // A long copy: looked at again in a minute.
                self.job = Some(job);
                return published;
            }
            Err(RecvTimeoutError::Disconnected) => Err("internal".to_owned()),
            Ok(answer) => answer,
        };
        if job.project != scene.id {
            // `banc-agent` remembers its copies: asking again costs nothing.
            return published;
        }
        let found = match answer {
            Ok(found) => found,
            // Another program works on the project: it will end.
            Err(code) if matches!(&*code, "project_syncing" | "ingest_running") => {
                return published
            }
            Err(code) => {
                if state.error.is_none() {
                    tracing::warn!(name: "render_waiting", fault = code, "finished renders are not published yet: {code}");
                }
                self.not_before = now + spacing(self.failures);
                self.failures += 1;
                state.error = Some(code);
                return published;
            }
        };
        (self.failures, self.not_before, state.error) = (0, 0, None);
        for one in found {
            let stage = match one.outcome {
                Outcome::Ready { target, .. } => {
                    let last = job.sent.get(&one.path).and_then(|ids| ids.last());
                    let entry = last.and_then(|id| state.jobs.get(id));
                    published.push(entry.map(|e| e.timeline.clone()).unwrap_or_default());
                    Stage::Done { target }
                }
                Outcome::Inside => skipped("inside"),
                Outcome::Absent => skipped("missing"),
                Outcome::Skipped { reason } => skipped(&reason),
                Outcome::Later { reason } => Stage::Waiting {
                    reason: Some(reason),
                },
                Outcome::Ask { .. } => Stage::Waiting { reason: None },
            };
            for id in job.sent.get(&one.path).into_iter().flatten() {
                let Some(entry) = state.jobs.get_mut(id) else {
                    continue;
                };
                // Rendered again since it was sent.
                if !matches!(entry.stage, Stage::Waiting { .. }) {
                    continue;
                }
                if matches!(stage, Stage::Waiting { .. }) {
                    entry.not_before = now + spacing(entry.tries);
                    entry.tries += 1;
                }
                entry.stage = stage.clone();
            }
        }
        let count = published.len();
        if count > 0 {
            tracing::info!(name: "renders_published", number = count, "{count} finished renders are published");
        }
        published
    }
}

fn skipped(reason: &str) -> Stage {
    Stage::Skipped {
        reason: reason.to_owned(),
    }
}

// ---------------------------------------------------------------- on request

/// A render that the team does not have, for the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Shown {
    /// Name of the file.
    pub name: String,
    pub folder: String,
    pub timeline: String,
    #[serde(flatten)]
    pub stage: Stage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listed {
    pub renders: Vec<Shown>,
    pub error: Option<String>,
}

/// Never talks to Resolve. Empty for a project that is not here.
pub fn list(volume: &Path, name: &str) -> Listed {
    let folder = valid_name(name).then(|| volume.join(name));
    let state: State = folder
        .filter(|folder| is_synchronized(folder))
        .map(|folder| read_json(&state_file(&folder)))
        .unwrap_or_default();
    let shown = |entry: Entry| {
        let (folder, name) = match entry.path.rfind(['/', '\\']) {
            Some(at) => (&entry.path[..at], &entry.path[at + 1..]),
            None => ("", &*entry.path),
        };
        Shown {
            name: name.to_owned(),
            folder: folder.to_owned(),
            timeline: entry.timeline.clone(),
            stage: entry.stage,
        }
    };
    let renders = state.jobs.into_values();
    Listed {
        renders: renders
            .filter(|entry| !matches!(entry.stage, Stage::Done { .. }))
            .map(shown)
            .collect(),
        error: state.error,
    }
}

// ---------------------------------------------------------------- for real

impl Desk for versions::Workstation {
    fn export(&mut self, volume: &Path, name: &str, items: Vec<Item>) -> mpsc::Receiver<Answered> {
        let (tell, answer) = mpsc::channel();
        let (socket, agent) = (self.socket.clone(), self.agent.clone());
        let (volume, name) = (volume.to_owned(), name.to_owned());
        // If it does not start, nobody tells anything.
        let _ = std::thread::Builder::new()
            .name("renders".into())
            .spawn(move || {
                let input = serde_json::json!(items);
                let files = run_listed(&agent, &socket, "export", &volume, &name, &input, "files");
                let read = |files| serde_json::from_value(files).ok();
                let _ = tell.send(
                    files.and_then(|files| read(files).ok_or_else(|| "bad_request".to_owned())),
                );
            });
        answer
    }

    fn now(&self) -> i64 {
        versions::Desk::now(self)
    }
}

#[cfg(test)]
#[path = "renders_tests.rs"]
mod tests;
