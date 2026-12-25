//! Files imported from elsewhere, followed by the session helper: a clip that
//! uses one gets a copy in the project's folder, published, then points at
//! it. `banc-agent project consolidate` copies and publishes; this decides
//! when, and has Resolve replace the files.
//!
//! The timeline is never at stake: the bridge compares it before and after
//! each replacement and goes back. After one difference, or a replacement
//! whose end nobody saw, no clip is replaced any more on this workstation
//! until a person says so or Resolve changes version. The copies go on. See
//! `docs/projects.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use banc_platform::volume::{UNIX_PATH, WINDOWS_PATH};
use banc_proto::local::VolumeState;
use banc_proto::project::{is_restored, valid_name, CONSOLIDATION, LOCAL_DIR};
use banc_resolve::bridge::{
    Bridge, BridgeError, Clip, ClipIndex, Observation, Project, Replace, Replacement, Replacing,
    Swap,
};
use banc_resolve::rushes::TAG;
use serde::{Deserialize, Serialize};

use crate::existing::{self, Claim};
use crate::originals::run_listed;
use crate::presence::team_library;
use crate::rushes::is_busy;
use crate::versions::{self, folders, is_synchronized, linked};

/// A small file is brought in and replaced in the same look.
const JOB_WAIT: Duration = Duration::from_secs(20);
/// Clips given to Resolve in one look. The others follow a minute later.
const CLIPS_PER_LOOK: usize = 50;
/// Longest time between two tries, in minutes.
const LONGEST_WAIT: i64 = 60;
/// What is remembered of the clips that are done, for the window.
const DONE_KEPT: usize = 50;
/// Names kept for what is only counted.
const NAMES_KEPT: usize = 20;

/// The answer of `banc-agent project consolidate`: `Found` there.
pub type Answered = Result<Vec<Found>, String>;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Found {
    /// The path that was sent.
    pub path: String,
    #[serde(flatten)]
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Outcome {
    Ready { target: String, file: String },
    Inside,
    Absent,
    Ask { bytes: u64 },
    Skipped { reason: String },
    Later { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    pub path: String,
    pub agreed: bool,
}

/// What this needs from the workstation, replaced in tests.
pub trait Desk {
    fn bridge(&mut self) -> &mut dyn Bridge;
    /// Starts to bring these files into the project. The copy may last: the
    /// answer comes when it comes.
    fn bring(&mut self, volume: &Path, name: &str, items: Vec<Item>) -> mpsc::Receiver<Answered>;
    /// Unix time.
    fn now(&self) -> i64;
}

// ---------------------------------------------------------------- the memory

/// `.banc/consolidation/state.json`. Only the session helper writes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// By identifier of the clip.
    clips: BTreeMap<String, Entry>,
    /// Given to Resolve, without an answer yet.
    trying: BTreeSet<String>,
    /// Timelines, compound and Fusion clips, generators.
    no_file: Listing,
    /// Their file is not on this workstation: a colleague imported them, or
    /// they are offline.
    absent: Listing,
    /// Why nothing could be copied at the last try, as a code of the interface.
    error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    name: String,
    /// The path that Resolve gave.
    source: String,
    #[serde(flatten)]
    stage: Stage,
    #[serde(default)]
    tries: u32,
    /// Unix time.
    #[serde(default)]
    not_before: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum Stage {
    /// To bring in, and to replace. `reason` says what stopped the last try.
    Waiting {
        reason: Option<String>,
    },
    /// Too large to be copied without asking.
    Ask {
        bytes: u64,
    },
    /// A person said no.
    Refused {
        bytes: u64,
    },
    /// In the project, and the clip still uses its first file: replacement is
    /// off or stopped.
    Copied {
        target: String,
    },
    Done {
        target: String,
        at: i64,
    },
    Skipped {
        reason: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    pub count: usize,
    /// The first ones.
    pub names: Vec<String>,
}

impl Listing {
    fn add(&mut self, name: &str) {
        self.count += 1;
        if self.names.len() < NAMES_KEPT {
            self.names.push(name.to_owned());
        }
    }
}

impl Entry {
    fn new(clip: &Clip, source: &str) -> Self {
        Self {
            name: clip.name.clone(),
            source: source.to_owned(),
            stage: Stage::Waiting { reason: None },
            tries: 0,
            not_before: 0,
        }
    }

    fn try_later(&mut self, reason: &str, now: i64) {
        self.stage = Stage::Waiting {
            reason: Some(reason.to_owned()),
        };
        self.not_before = now + spacing(self.tries);
        self.tries += 1;
    }
}

/// 1, 2, 4... minutes, an hour at most. In seconds.
pub(crate) fn spacing(tries: u32) -> i64 {
    60 * (1_i64 << tries.min(6)).min(LONGEST_WAIT)
}

pub(crate) fn read_json<T: Default + serde::de::DeserializeOwned>(file: &Path) -> T {
    fs::read(file)
        .ok()
        .and_then(|json| serde_json::from_slice(&json).ok())
        .unwrap_or_default()
}

pub(crate) fn write_json(file: &Path, value: &impl Serialize) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let temporary = file.with_extension("tmp");
    fs::write(&temporary, serde_json::to_vec(value)?)?;
    fs::rename(temporary, file)
}

fn state_file(folder: &Path) -> PathBuf {
    folder
        .join(LOCAL_DIR)
        .join(CONSOLIDATION)
        .join("state.json")
}

/// What people answered about large files, by path. Only the window's command
/// writes it.
fn answers_file(folder: &Path) -> PathBuf {
    state_file(folder).with_file_name("answers.json")
}

/// What holds for every project of this workstation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Settings {
    replace: bool,
    #[serde(default)]
    stopped: Option<Stopped>,
}

/// Why no clip is replaced any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stopped {
    /// Of Resolve. Another one is given its chance.
    version: String,
    why: Swap,
    project: String,
    clip: String,
}

impl Settings {
    /// If the file cannot be read, nobody knows whether replacing is allowed:
    /// it is not.
    fn load(file: &Path) -> Self {
        let read = |replace| Self {
            replace,
            stopped: None,
        };
        match fs::read(file) {
            Ok(json) => serde_json::from_slice(&json).unwrap_or(read(false)),
            Err(error) => read(error.kind() == io::ErrorKind::NotFound),
        }
    }
}

/// Whether Banc points clips at their copy, on this workstation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    #[default]
    On,
    /// A person turned it off.
    Off,
    /// After a difference, on this version of Resolve.
    Stopped,
}

/// The stop of another version of Resolve ends here.
pub(crate) fn permission(file: &Path, version: &str) -> Permission {
    let mut settings = Settings::load(file);
    let stopped = settings.stopped.as_ref();
    if stopped.is_some_and(|one| one.version != version) {
        settings.stopped = None;
        let _ = write_json(file, &settings);
    }
    match settings {
        Settings { replace: false, .. } => Permission::Off,
        Settings {
            stopped: Some(_), ..
        } => Permission::Stopped,
        _ => Permission::On,
    }
}

/// No clip is replaced any more, until a person says so or Resolve changes
/// version.
pub(crate) fn stop(
    file: &Path,
    version: &str,
    why: Swap,
    project: &str,
    clip: &str,
) -> io::Result<()> {
    tracing::error!(name: "replacement_stopped", "a clip was not as before after its file was replaced ({why:?}): no other clip is replaced on this version of Resolve");
    let settings = Settings {
        stopped: Some(Stopped {
            version: version.to_owned(),
            why,
            project: project.to_owned(),
            clip: clip.to_owned(),
        }),
        ..Settings::load(file)
    };
    write_json(file, &settings)
}

// ----------------------------------------------------------------- by itself

/// The project that is open, and what was just seen in it.
struct Scene<'a> {
    volume: &'a Path,
    /// Its folder in the volume.
    name: &'a str,
    /// Of its state.
    file: PathBuf,
    open: &'a Project,
    seen: &'a Observation,
    /// Files that another part of Banc copied.
    claim: Claim,
}

impl Scene<'_> {
    fn claims(&self, path: &str) -> bool {
        matches!(&self.claim, Claim::Files(files) if files.contains(path))
    }
}

/// A clip whose file is in the project.
struct Ready {
    order: Replacement,
    target: String,
}

/// The files being brought in.
struct Job {
    project: String,
    /// Identifiers of the clips.
    sent: Vec<String>,
    answer: mpsc::Receiver<Answered>,
}

/// Kept from one look to the next by the session helper.
pub struct Consolidator {
    settings: PathBuf,
    /// The project whose clips are followed.
    watched: Option<String>,
    index: ClipIndex,
    /// The first clips of the project were counted, and all were seen.
    started: bool,
    complete: bool,
    job: Option<Job>,
    failures: u32,
    not_before: i64,
    /// Holds even if the settings cannot be written.
    stopped: bool,
    wait: Duration,
}

impl Consolidator {
    /// `settings` is the file of [`Settings`].
    pub fn new(settings: PathBuf) -> Self {
        Self {
            settings,
            watched: None,
            index: ClipIndex::default(),
            started: false,
            complete: false,
            job: None,
            failures: 0,
            not_before: 0,
            stopped: false,
            wait: JOB_WAIT,
        }
    }

    /// Files are being copied, to replace clips by them.
    pub fn is_working(&self) -> bool {
        self.job.is_some()
    }

    /// For the observation of each minute: the clips are only read in a
    /// project of Banc, and only the new ones.
    pub fn watched(&self) -> Option<&ClipIndex> {
        self.watched.is_some().then_some(&self.index)
    }

    /// The next opening looks at every clip again: a replacement that was not
    /// saved with the project is seen there.
    pub fn resolve_closed(&mut self) {
        self.forget();
        self.watched = None;
        (self.failures, self.not_before) = (0, 0);
    }

    fn forget(&mut self) {
        self.index = ClipIndex::default();
        (self.started, self.complete) = (false, false);
    }

    /// After an observation of Resolve, on the team's library.
    pub fn look(&mut self, desk: &mut dyn Desk, volume: &Path, seen: &Observation) {
        let open = seen.project.as_ref();
        let found = open.and_then(|open| Some((open, folder_of(volume, open)?)));
        let Some((open, folder)) = found else {
            self.watched = None;
            return;
        };
        if self.watched.as_deref() != Some(&open.id) {
            // Its clips come with the next observation.
            self.forget();
            self.watched = Some(open.id.clone());
            return;
        }
        let Some(name) = folder.file_name().and_then(|name| name.to_str()) else {
            return;
        };
        if is_busy(&folder) {
            // Its own calls change the Media Pool. The clips of this look
            // come again a minute later.
            return;
        }
        let claim = existing::claim(&folder);
        if claim == Claim::All {
            return;
        }
        let scene = Scene {
            volume,
            name,
            file: state_file(&folder),
            open,
            seen,
            claim,
        };
        let mut state: State = read_json(&scene.file);
        let before = state.clone();
        // Before the state forgets what it comes from.
        if let Some(clip) = self.take_clips(&mut state, &scene) {
            self.stop(&scene, &clip, Swap::Unchecked);
        }
        if state != before && write_json(&scene.file, &state).is_err() {
            // The clips are given again a minute later.
            return;
        }
        for clip in &seen.clips {
            self.index.record(open, clip);
        }
        self.started = true;
        self.complete |= !seen.more_clips;

        let may_replace = self.may_replace(&seen.resolve.version);
        if self.job.is_none() {
            let answers = read_json(&answers_file(&folder));
            self.start(desk, &scene, &mut state, &answers, may_replace);
        }
        let ready = self.collect(&scene, &mut state, desk.now());
        if may_replace {
            self.replace(desk, &scene, &mut state, ready);
        } else {
            for one in ready {
                if let Some(entry) = state.clips.get_mut(&one.order.id) {
                    entry.stage = Stage::Copied { target: one.target };
                }
            }
        }
        forget_old(&mut state);
        // Compared with the disk: a replacement also writes there.
        if state != read_json(&scene.file) {
            let _ = write_json(&scene.file, &state);
        }
    }

    /// Adds the new clips. Gives the name of one that was being replaced when
    /// Banc lost sight of it, and that has its new file.
    fn take_clips(&self, state: &mut State, scene: &Scene) -> Option<String> {
        let seen = scene.seen;
        if !self.started {
            state.no_file = Listing::default();
            state.absent = Listing::default();
        }
        // The same question is not asked twice.
        let asked: BTreeMap<String, Stage> = state
            .clips
            .values()
            .filter(|entry| matches!(entry.stage, Stage::Ask { .. } | Stage::Refused { .. }))
            .map(|entry| (entry.source.clone(), entry.stage.clone()))
            .collect();
        let mut unseen = None;
        for clip in &seen.clips {
            match &clip.path {
                // Made by Banc for the time of a render.
                None if clip.name.starts_with(TAG) => {}
                None => {
                    state.clips.remove(&clip.id);
                    state.no_file.add(&clip.name);
                }
                Some(path) if inside(path, scene.volume, scene.name).is_some() => {
                    let done = state.clips.get(&clip.id);
                    if !done.is_some_and(|entry| matches!(entry.stage, Stage::Done { .. })) {
                        state.clips.remove(&clip.id);
                    }
                    if state.trying.remove(&clip.id) {
                        unseen = Some(clip.name.clone());
                    }
                }
                Some(path) if scene.claims(path) => {
                    state.clips.remove(&clip.id);
                }
                Some(path) => {
                    let mut entry = Entry::new(clip, path);
                    if let Some(stage) = asked.get(path) {
                        entry.stage = stage.clone();
                    }
                    state.clips.insert(clip.id.clone(), entry);
                    // It still has its first file: nothing was done.
                    state.trying.remove(&clip.id);
                }
            }
        }
        if !self.complete && !seen.more_clips {
            // The others are not in the project any more.
            let new: BTreeSet<_> = seen.clips.iter().map(|clip| &clip.id).collect();
            let is_there = |id: &String| new.contains(id) || self.index.holds(&scene.open.id, id);
            state.clips.retain(|id, _| is_there(id));
            state.trying.retain(is_there);
        }
        unseen
    }

    fn may_replace(&self, version: &str) -> bool {
        permission(&self.settings, version) == Permission::On && !self.stopped
    }

    fn stop(&mut self, scene: &Scene, clip: &str, why: Swap) {
        let version = &scene.seen.resolve.version;
        self.stopped = stop(&self.settings, version, why, scene.name, clip).is_err();
    }

    /// Sends what is due to `banc-agent`, all at once: the limit above which
    /// a person is asked is that of what arrives together.
    fn start(
        &mut self,
        desk: &mut dyn Desk,
        scene: &Scene,
        state: &mut State,
        answers: &BTreeMap<String, bool>,
        may_replace: bool,
    ) {
        let now = desk.now();
        if now < self.not_before {
            return;
        }
        let mut sent = Vec::new();
        let mut items = BTreeMap::new();
        for (id, entry) in &mut state.clips {
            let answer = answers.get(&entry.source).copied();
            let due = match entry.stage {
                Stage::Ask { bytes } if answer == Some(false) => {
                    entry.stage = Stage::Refused { bytes };
                    false
                }
                Stage::Ask { .. } | Stage::Refused { .. } => answer == Some(true),
                Stage::Waiting { .. } => entry.not_before <= now,
                Stage::Copied { .. } => may_replace,
                Stage::Done { .. } | Stage::Skipped { .. } => false,
            };
            if due {
                sent.push(id.clone());
                items.insert(entry.source.clone(), answer == Some(true));
            }
        }
        if sent.is_empty() {
            return;
        }
        let items = items.into_iter();
        let items = items.map(|(path, agreed)| Item { path, agreed }).collect();
        self.job = Some(Job {
            project: scene.open.id.clone(),
            sent,
            answer: desk.bring(scene.volume, scene.name, items),
        });
    }

    /// What `banc-agent` answered, if it did. Gives the clips to replace.
    fn collect(&mut self, scene: &Scene, state: &mut State, now: i64) -> Vec<Ready> {
        let Some(job) = self.job.take() else {
            return Vec::new();
        };
        let answer = match job.answer.recv_timeout(self.wait) {
            Err(RecvTimeoutError::Timeout) => {
                // A long copy: looked at again in a minute.
                self.job = Some(job);
                return Vec::new();
            }
            Err(RecvTimeoutError::Disconnected) => Err("internal".to_owned()),
            Ok(answer) => answer,
        };
        if job.project != scene.open.id {
            // `banc-agent` remembers its copies: asking again costs nothing.
            return Vec::new();
        }
        let found = match answer {
            Ok(found) => found,
            // Another program works on the project: it will end.
            Err(code) if matches!(&*code, "project_syncing" | "ingest_running") => {
                return Vec::new()
            }
            Err(code) => {
                if state.error.is_none() {
                    tracing::warn!(name: "consolidation_waiting", fault = code, "files imported in Resolve are not brought in yet: {code}");
                }
                self.not_before = now + spacing(self.failures);
                self.failures += 1;
                state.error = Some(code);
                return Vec::new();
            }
        };
        (self.failures, self.not_before, state.error) = (0, 0, None);
        let found: BTreeMap<_, _> = found
            .into_iter()
            .map(|one| (one.path, one.outcome))
            .collect();
        let mut ready = Vec::new();
        let mut new = 0_i64;
        for id in job.sent {
            let Some(entry) = state.clips.get_mut(&id) else {
                continue;
            };
            // No answer: the clip has another file since.
            match found.get(&entry.source) {
                None => {}
                Some(Outcome::Ready { target, file }) => {
                    new += i64::from(entry.is_new());
                    ready.push(Ready {
                        order: Replacement {
                            id,
                            from: entry.source.clone(),
                            to: file.clone(),
                            ..Replacement::default()
                        },
                        target: target.clone(),
                    })
                }
                Some(Outcome::Inside) => {
                    state.clips.remove(&id);
                }
                Some(Outcome::Absent) => {
                    state.absent.add(&entry.name);
                    state.clips.remove(&id);
                }
                Some(Outcome::Ask { bytes }) => entry.stage = Stage::Ask { bytes: *bytes },
                Some(Outcome::Skipped { reason }) => entry.skip(reason),
                Some(Outcome::Later { reason }) => entry.try_later(reason, now),
            }
        }
        if new > 0 {
            tracing::info!(name: "files_consolidated", number = new, "{new} clips had their file copied into the project and published");
        }
        ready
    }

    fn replace(
        &mut self,
        desk: &mut dyn Desk,
        scene: &Scene,
        state: &mut State,
        mut ready: Vec<Ready>,
    ) {
        // The others are still due at the next look.
        ready.truncate(CLIPS_PER_LOOK);
        if ready.is_empty() {
            return;
        }
        // Written first: if this program ends during the call, a clip that has
        // its new file at the next one was never compared.
        let before = state.trying.clone();
        let ids = ready.iter().map(|one| one.order.id.clone());
        state.trying.extend(ids);
        if write_json(&scene.file, state).is_err() {
            state.trying = before;
            return;
        }
        let order = Replace {
            library: team_library(),
            project: scene.open.id.clone(),
            clips: ready.iter().map(|one| one.order.clone()).collect(),
        };
        let now = desk.now();
        let outcomes = match desk.bridge().replace(&order) {
            Ok(Replacing::Tried { outcomes }) => outcomes,
            // Nothing was tried. A render ends, a person answers a dialog, and
            // the next look tries.
            Ok(Replacing::OtherLibrary | Replacing::OtherProject)
            | Err(BridgeError::Rendering | BridgeError::DialogOpen) => {
                state.trying = before;
                return;
            }
            // Perhaps done, perhaps not: they stay in `trying`.
            Err(_) => {
                for one in &ready {
                    if let Some(entry) = state.clips.get_mut(&one.order.id) {
                        entry.try_later("resolve_busy", now);
                    }
                }
                return;
            }
        };
        state.trying.clone_from(&before);
        let mut replaced = 0_i64;
        for (one, outcome) in ready.into_iter().zip(outcomes) {
            let id = &one.order.id;
            state.trying.remove(id);
            let Some(entry) = state.clips.get_mut(id) else {
                continue;
            };
            let (target, name) = (one.target, entry.name.clone());
            match outcome {
                Swap::Replaced | Swap::Already => {
                    replaced += i64::from(outcome == Swap::Replaced);
                    entry.stage = Stage::Done { target, at: now };
                    if outcome == Swap::Already && before.contains(id) {
                        self.stop(scene, &name, Swap::Unchecked);
                    }
                }
                Swap::Changed => {
                    state.clips.remove(id);
                }
                Swap::Attached => entry.skip("attached"),
                Swap::FileMissing => entry.try_later("file_missing", now),
                Swap::Refused => entry.try_later("refused", now),
                Swap::Undone | Swap::NotUndone | Swap::Unchecked => {
                    entry.stage = Stage::Copied { target };
                    self.stop(scene, &name, outcome);
                }
            }
        }
        if replaced > 0 {
            tracing::info!(name: "clips_replaced", number = replaced, "{replaced} clips now use the files of the project");
        }
    }
}

impl Entry {
    /// Nothing was said about it yet.
    fn is_new(&self) -> bool {
        self.tries == 0 && !matches!(self.stage, Stage::Copied { .. })
    }

    fn skip(&mut self, reason: &str) {
        self.stage = Stage::Skipped {
            reason: reason.to_owned(),
        };
    }
}

/// Keeps the last clips that are done.
fn forget_old(state: &mut State) {
    let done = |entry: &Entry| match entry.stage {
        Stage::Done { at, .. } => Some(at),
        _ => None,
    };
    let mut dates: Vec<_> = state.clips.values().filter_map(done).collect();
    dates.sort_unstable_by(|a, b| b.cmp(a));
    if let Some(oldest) = dates.get(DONE_KEPT - 1) {
        let is_kept = |entry: &Entry| done(entry).is_none_or(|at| at >= *oldest);
        state.clips.retain(|_, entry| is_kept(entry));
    }
}

/// The folder of the project that is open, known by its identifier. A version
/// brought back that would have kept it is not that project.
pub(crate) fn folder_of(volume: &Path, open: &Project) -> Option<PathBuf> {
    folders(volume).into_iter().find(|folder| {
        let name = folder.file_name().and_then(|name| name.to_str());
        linked(folder).is_some_and(|linked| linked.id == open.id)
            && name.is_some_and(|name| !is_restored(name, &open.name))
    })
}

/// The path in the project's folder of a path of Resolve, in the form of any
/// system. `None` for one that is not plainly there: `banc-agent` looks closer
/// at those.
pub(crate) fn inside(path: &str, volume: &Path, project: &str) -> Option<String> {
    below(path, volume, &format!("/{project}"))
}

/// Whether it is plainly a file of the volume, of any project.
pub(crate) fn is_in_volume(path: &str, volume: &Path) -> bool {
    below(path, volume, "").is_some()
}

/// `folder` is empty, or starts with `/`.
fn below(path: &str, volume: &Path, folder: &str) -> Option<String> {
    let plain = |path: &str| {
        let windows = path.as_bytes().get(1) == Some(&b':') || path.starts_with(r"\\");
        if windows {
            path.replace('\\', "/")
        } else {
            path.to_owned()
        }
    };
    let path = plain(path);
    let names: Vec<_> = path.split('/').collect();
    if names.iter().any(|name| matches!(*name, "." | "..")) {
        return None;
    }
    let volume = volume.to_string_lossy();
    [&*volume, UNIX_PATH, WINDOWS_PATH]
        .iter()
        .find_map(|volume| {
            let root = format!("{}{folder}", plain(volume).trim_end_matches('/'));
            let root: Vec<_> = root.split('/').collect();
            let (start, rest) = names.split_at_checked(root.len())?;
            let same = |(a, b): (&&str, &&str)| a.to_lowercase() == b.to_lowercase();
            (!rest.is_empty() && start.iter().zip(&root).all(same)).then(|| rest.join("/"))
        })
}

// ---------------------------------------------------------------- on request

/// What `banc-session consolidation` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Look,
    /// About a file that is too large to be copied without asking.
    Answer {
        source: String,
        agreed: bool,
    },
    /// On this workstation, for every project.
    Replace(bool),
    /// After a difference, a person looked at the timeline.
    Resume,
}

/// A file, with the clips that use it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct File {
    pub source: String,
    /// Name of its first clip.
    pub name: String,
    pub clips: usize,
    #[serde(flatten)]
    pub stage: Stage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Answer {
    Listed {
        replace: bool,
        stopped: Option<Stopped>,
        files: Vec<File>,
        no_file: Listing,
        absent: Listing,
        error: Option<String>,
    },
    /// Like those of `banc-session open`.
    Blocked {
        reason: &'static str,
        detail: Vec<String>,
    },
}

fn blocked(reason: &'static str, detail: Vec<String>) -> Answer {
    Answer::Blocked { reason, detail }
}

/// With its disk unplugged, a project is not one that is not here.
pub fn unplugged(volume: VolumeState) -> Option<Answer> {
    (volume == VolumeState::Missing).then(|| blocked("error", vec!["volume_missing".to_owned()]))
}

/// Never talks to Resolve: the session helper acts at its next look.
pub fn answer(settings: &Path, volume: &Path, name: &str, step: Step) -> Answer {
    // The name is a folder here.
    let folder = valid_name(name).then(|| volume.join(name));
    let Some(folder) = folder.filter(|folder| is_synchronized(folder)) else {
        return blocked("not_synchronized", Vec::new());
    };
    let known = Settings::load(settings);
    let written = match step {
        Step::Look => Ok(()),
        Step::Answer { source, agreed } => {
            let file = answers_file(&folder);
            let mut answers: BTreeMap<String, bool> = read_json(&file);
            answers.insert(source, agreed);
            write_json(&file, &answers)
        }
        Step::Replace(replace) => write_json(settings, &Settings { replace, ..known }),
        Step::Resume => {
            let stopped = None;
            write_json(settings, &Settings { stopped, ..known })
        }
    };
    if written.is_err() {
        return blocked("error", vec!["project_disk".to_owned()]);
    }
    let Settings { replace, stopped } = Settings::load(settings);
    let state: State = read_json(&state_file(&folder));
    let answers: BTreeMap<String, bool> = read_json(&answers_file(&folder));
    let mut files: BTreeMap<String, File> = BTreeMap::new();
    for entry in state.clips.into_values() {
        // The session helper takes the answers a minute later.
        let stage = match (entry.stage, answers.get(&entry.source)) {
            (Stage::Ask { bytes }, Some(false)) => Stage::Refused { bytes },
            (Stage::Ask { .. } | Stage::Refused { .. }, Some(true)) => {
                Stage::Waiting { reason: None }
            }
            (stage, _) => stage,
        };
        let file = files.entry(entry.source.clone()).or_insert(File {
            source: entry.source,
            name: entry.name,
            clips: 0,
            stage: stage.clone(),
        });
        file.clips += 1;
        // Two clips of one file can stand differently: what is left to do is
        // what counts.
        if matches!(file.stage, Stage::Done { .. }) {
            file.stage = stage;
        }
    }
    Answer::Listed {
        replace,
        stopped,
        files: files.into_values().collect(),
        no_file: state.no_file,
        absent: state.absent,
        error: state.error,
    }
}

// ---------------------------------------------------------------- for real

impl Desk for versions::Workstation {
    fn bridge(&mut self) -> &mut dyn Bridge {
        self.bridge.as_mut()
    }

    fn bring(&mut self, volume: &Path, name: &str, items: Vec<Item>) -> mpsc::Receiver<Answered> {
        let (tell, answer) = mpsc::channel();
        let (socket, agent) = (self.socket.clone(), self.agent.clone());
        let (volume, name) = (volume.to_owned(), name.to_owned());
        // If it does not start, nobody tells anything.
        let _ = std::thread::Builder::new()
            .name("consolidation".into())
            .spawn(move || {
                let input = serde_json::json!(items);
                let command = "consolidate";
                let files = run_listed(&agent, &socket, command, &volume, &name, &input, "files");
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
#[path = "consolidation_tests.rs"]
mod tests;
