//! The versions of the projects, on the workstation: a `.drp` exported when a
//! project closes in Resolve or when a person asks, published through the
//! agent, and brought back as a new project.
//!
//! `.banc/versions/` holds what is exported and not published yet, so that a
//! cut network or a stopped program loses nothing. See `docs/projects.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use anyhow::Context;
use banc_platform::volume::is_present;
use banc_proto::hash::Hash;
use banc_proto::local::{Request, Response, VolumeState};
use banc_proto::project::{
    self, is_restored, restored_name, valid_comment, valid_name, Reply, ResolveProject, Version,
    INDEX, LOCAL_DIR, OPENED, RESOLVE_PROJECT, VERSIONS, VERSIONS_PAGE,
};
use banc_resolve::bridge::{
    Bridge, BridgeError, Export, Exported, Import, Imported, Project, Watch,
};
use serde::{Deserialize, Serialize};

use crate::presence::team_library;
use crate::sync;

/// An automatic version waits this long after the last one, whoever made it.
/// It is held, not dropped: Resolve may write another content each time, and
/// several people may close the project one after the other.
const BETWEEN: Duration = Duration::from_secs(15 * 60);
/// For `banc-agent` to take or give a file.
const TRANSFER: Duration = Duration::from_secs(120);
/// For another program that works on the same versions.
const LOCK_WAIT: Duration = Duration::from_secs(20);
/// Failed exports before Banc leaves Resolve alone until it opens again.
const TRIES: u8 = 3;
/// Names tried for a version brought back.
const NAMES: u32 = 20;

/// What the versions need from the workstation, replaced in tests. The
/// errors are codes of the interface text.
pub trait Desk {
    fn bridge(&mut self) -> &mut dyn Bridge;
    /// The number of a project.
    fn find(&mut self, name: &str) -> Result<i64, String>;
    /// The same, to publish something in it: refused for an archived one.
    fn find_open(&mut self, name: &str) -> Result<i64, String>;
    fn server(&mut self, request: project::Request) -> Result<Reply, String>;
    /// Shares a file with the team, and gives its hash.
    fn publish(&mut self, file: &Path) -> Result<Hash, String>;
    /// Gets a file from wherever it is, to a place where there is none.
    fn fetch(&mut self, hash: Hash, to: &Path) -> Result<(), String>;
    /// Unix time.
    fn now(&self) -> i64;
}

// ---------------------------------------------------------------- the folder

/// `.banc/versions/state.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// The project of Resolve was seen open, and not exported since.
    due: bool,
    /// Its name in Resolve then.
    name: Option<String>,
    /// Exported, and not published yet.
    pending: Vec<Pending>,
    /// What the last version met holds.
    seen: Option<Seen>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Pending {
    /// Name of the file, beside the state.
    file: String,
    content: Hash,
    comment: String,
    /// A person asked for it.
    asked: bool,
    /// Set before the first attempt: the same request again gives the same
    /// version.
    base: Option<Base>,
    /// Unix time before which an automatic version waits.
    not_before: i64,
    /// Unix time just before the export. 0 for one of an older version of
    /// Banc, which did not write it.
    #[serde(default)]
    at: i64,
}

/// The newest version when this one was sent, if there was one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Base {
    number: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    hash: Hash,
    content: Hash,
}

/// The versions of a project, in its folder.
struct Shelf {
    name: String,
    dir: PathBuf,
}

impl Shelf {
    fn of(project: &Path) -> Option<Self> {
        Some(Self {
            name: project.file_name()?.to_str()?.to_owned(),
            dir: project.join(LOCAL_DIR).join(VERSIONS),
        })
    }

    /// A damaged state starts again from nothing.
    fn load(&self) -> State {
        fs::read(self.dir.join("state.json"))
            .ok()
            .and_then(|json| serde_json::from_slice(&json).ok())
            .unwrap_or_default()
    }

    fn save(&self, state: &State) -> io::Result<()> {
        let file = self.dir.join("state.json");
        let temporary = file.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec(state)?)?;
        fs::rename(temporary, file)
    }

    /// One program at a time: the window's and the session helper.
    fn lock(&self, wait: Duration) -> Option<fs::File> {
        fs::create_dir_all(&self.dir).ok()?;
        let file = fs::File::create(self.dir.join("lock")).ok()?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Some(file),
                Err(fs::TryLockError::WouldBlock) if start.elapsed() < wait => {
                    std::thread::sleep(Duration::from_millis(200));
                }
                Err(_) => return None,
            }
        }
    }

    /// A place where there is no file.
    fn empty(&self, name: &str) -> io::Result<PathBuf> {
        let path = self.dir.join(name);
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(path),
        }
    }

    /// Keeps an exported file until it is published. It takes the place of an
    /// automatic one, which is older.
    fn keep(
        &self,
        state: &mut State,
        file: &Path,
        comment: &str,
        asked: bool,
        at: i64,
    ) -> io::Result<()> {
        let content = content(file)?;
        let free = (1u32..)
            .map(|number| format!("{number}.drp"))
            .find(|name| !self.dir.join(name).exists());
        let name = free.ok_or(io::ErrorKind::AlreadyExists)?;
        fs::rename(file, self.dir.join(&name))?;
        let pending = std::mem::take(&mut state.pending);
        let (asked_before, replaced): (Vec<_>, Vec<_>) =
            pending.into_iter().partition(|one| one.asked);
        state.pending = asked_before;
        state.pending.push(Pending {
            file: name,
            content,
            comment: comment.to_owned(),
            asked,
            base: None,
            not_before: 0,
            at,
        });
        self.save(state)?;
        for old in replaced {
            let _ = fs::remove_file(self.dir.join(old.file));
        }
        Ok(())
    }
}

/// The project of Resolve that the team uses for this one.
pub(crate) fn linked(project: &Path) -> Option<ResolveProject> {
    #[derive(Deserialize)]
    struct Record {
        #[serde(flatten)]
        project: ResolveProject,
        shared: bool,
    }
    let file = project.join(LOCAL_DIR).join(RESOLVE_PROJECT);
    let record: Record = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    (record.shared && record.project.is_valid()).then_some(record.project)
}

/// What tells two exports apart: the files in the `.drp`, by name, size and
/// checksum, without their dates. A `.drp` is a zip as far as anyone knows.
/// If it is not, the whole file counts. In doubt the answer is "different",
/// which costs a version and loses nothing.
fn content(file: &Path) -> io::Result<Hash> {
    let entries = || -> zip::result::ZipResult<Vec<String>> {
        let mut archive = zip::ZipArchive::new(fs::File::open(file)?)?;
        let mut entries = Vec::new();
        for index in 0..archive.len() {
            let entry = archive.by_index_raw(index)?;
            let (name, size, sum) = (entry.name(), entry.size(), entry.crc32());
            entries.push(format!("{name:?} {size} {sum}\n"));
        }
        entries.sort_unstable();
        Ok(entries)
    };
    match entries() {
        Ok(entries) if !entries.is_empty() => Ok(Hash::of(entries.concat().as_bytes())),
        _ => Ok(Hash::of(&fs::read(file)?)),
    }
}

// ---------------------------------------------------------------- publishing

#[derive(Debug, PartialEq, Eq)]
enum Sent {
    Published(u32),
    /// The newest version holds the same thing.
    Unchanged(u32),
    /// Too soon after the last one.
    Held,
}

fn page(desk: &mut dyn Desk, project: i64, before: Option<u32>) -> Result<Vec<Version>, String> {
    match desk.server(project::Request::Versions { project, before })? {
        Reply::Versions { versions } => Ok(versions),
        _ => Err("bad_request".to_owned()),
    }
}

/// What a published version holds. `None` if it cannot be had now.
fn content_of(desk: &mut dyn Desk, shelf: &Shelf, state: &mut State, hash: Hash) -> Option<Hash> {
    if let Some(seen) = state.seen.filter(|seen| seen.hash == hash) {
        return Some(seen.content);
    }
    let file = shelf.empty("latest.drp").ok()?;
    desk.fetch(hash, &file).ok()?;
    let content = content(&file).ok();
    let _ = fs::remove_file(&file);
    let content = content?;
    state.seen = Some(Seen { hash, content });
    let _ = shelf.save(state);
    Some(content)
}

/// Which automatic versions go. Those that a person asked for always do, and
/// so does an attempt that may have reached the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Automatic {
    /// None: the project is open, and closing it makes a newer one.
    Wait,
    /// Those that waited long enough after the last version.
    Due,
    /// All of them: Resolve closed.
    Now,
}

impl Automatic {
    fn takes(self, one: &Pending, now: i64) -> bool {
        let due = self == Self::Due && one.not_before <= now;
        one.asked || one.base.is_some() || due || self == Self::Now
    }
}

/// Publishes one version of `state`, if there is something new in it.
fn send_one(
    desk: &mut dyn Desk,
    shelf: &Shelf,
    state: &mut State,
    project: i64,
    index: usize,
    automatic: Automatic,
) -> Result<Sent, String> {
    let disk = |_: io::Error| "project_disk".to_owned();
    let mut pending = state.pending[index].clone();
    let latest = page(desk, project, None)?.into_iter().next();
    if let Some(latest) = &latest {
        // Also the end of an attempt whose answer was lost.
        let said = pending.comment.is_empty() || pending.comment == latest.comment;
        if said && content_of(desk, shelf, state, latest.hash) == Some(pending.content) {
            return Ok(Sent::Unchanged(latest.number));
        }
        // A date in the future comes from another clock: no reason to wait.
        let age = desk.now() - latest.published_at;
        let between = BETWEEN.as_secs() as i64;
        let waits = automatic != Automatic::Now && !pending.asked && pending.base.is_none();
        if waits && (0..between).contains(&age) {
            state.pending[index].not_before = latest.published_at + between;
            shelf.save(state).map_err(disk)?;
            return Ok(Sent::Held);
        }
    }
    let base = *pending.base.get_or_insert(Base {
        number: latest.map(|version| version.number),
    });
    state.pending[index] = pending.clone();
    shelf.save(state).map_err(disk)?;
    let hash = desk.publish(&shelf.dir.join(&pending.file))?;
    let request = project::Request::PublishVersion {
        project,
        hash,
        base: base.number,
        comment: pending.comment,
    };
    let Reply::Published { version } = desk.server(request)? else {
        return Err("bad_request".to_owned());
    };
    state.seen = Some(Seen {
        hash,
        content: pending.content,
    });
    tracing::info!(name: "version_published", number = project, "version {} of project {project} published", version.number);
    Ok(Sent::Published(version.number))
}

/// Lets the server know that this version was the state of the project at that
/// time: an admin who archives the project then needs no other. An older
/// server does not understand it, and another version tells it again.
fn tell_match(desk: &mut dyn Desk, project: i64, version: u32, at: i64) {
    let Some(ago) = (at > 0).then(|| desk.now().saturating_sub(at).max(0)) else {
        return;
    };
    let ago = u32::try_from(ago).unwrap_or(u32::MAX);
    let _ = desk.server(project::Request::VersionMatches {
        project,
        version,
        ago,
    });
}

/// Publishes what waits. Gives what became of the last one that a person
/// asked for, or of the last one.
fn send(
    desk: &mut dyn Desk,
    shelf: &Shelf,
    state: &mut State,
    automatic: Automatic,
) -> Result<Sent, String> {
    let now = desk.now();
    let ready = |one: &Pending| automatic.takes(one, now);
    let mut sent = Sent::Held;
    if !state.pending.iter().any(ready) {
        return Ok(sent);
    }
    let project = desk.find_open(&shelf.name)?;
    let mut index = 0;
    while index < state.pending.len() {
        if !ready(&state.pending[index]) {
            index += 1;
            continue;
        }
        sent = send_one(desk, shelf, state, project, index, automatic)?;
        if sent == Sent::Held {
            index += 1;
            continue;
        }
        let done = state.pending.remove(index);
        shelf.save(state).map_err(|_| "project_disk".to_owned())?;
        if let Sent::Published(version) | Sent::Unchanged(version) = sent {
            tell_match(desk, project, version, done.at);
        }
        let _ = fs::remove_file(shelf.dir.join(done.file));
    }
    Ok(sent)
}

// ---------------------------------------------------------------- by itself

/// The automatic versions, followed by the session helper.
#[derive(Debug, Default)]
pub struct Keeper {
    /// Failed exports since Resolve opened.
    tries: BTreeMap<String, u8>,
    /// Projects whose failure was said.
    failing: BTreeSet<String>,
}

impl Keeper {
    /// After an observation of Resolve, on the team's library. `open` is the
    /// project that is open. One that no longer is gets exported.
    pub fn look(&mut self, desk: &mut dyn Desk, volume: &Path, open: Option<&Project>) {
        for folder in folders(volume) {
            let (Some(shelf), Some(linked)) = (Shelf::of(&folder), linked(&folder)) else {
                continue;
            };
            let open = open.filter(|open| open.id == linked.id);
            // A version brought back that would have kept the identifier.
            if open.is_some_and(|open| is_restored(&shelf.name, &open.name)) {
                continue;
            }
            if open.is_some() {
                seen_open(&folder);
            }
            let state = shelf.load();
            let settled = match open {
                Some(open) => state.due && state.name.as_ref() == Some(&open.name),
                None => !state.due,
            };
            if settled && state.pending.is_empty() {
                continue;
            }
            // The window is making a version: at the next look.
            let Some(_lock) = shelf.lock(Duration::ZERO) else {
                continue;
            };
            let mut state = shelf.load();
            if let Some(open) = open {
                if !settled {
                    state.due = true;
                    state.name = Some(open.name.clone());
                    self.disk(&shelf, shelf.save(&state));
                }
                self.send(desk, &shelf, &mut state, Automatic::Wait);
                continue;
            }
            let closed = ResolveProject {
                name: state.name.clone().unwrap_or(linked.name),
                id: linked.id,
            };
            if state.due {
                self.export(desk, &shelf, &mut state, &closed);
            } else {
                self.refresh(desk, &shelf, &mut state, &closed);
            }
            self.send(desk, &shelf, &mut state, Automatic::Due);
        }
    }

    /// Resolve closed: publishes what is exported. A project that closed
    /// with it is exported at the next opening of Resolve.
    pub fn resolve_closed(&mut self, desk: &mut dyn Desk, volume: &Path) {
        for folder in folders(volume) {
            let Some(shelf) = Shelf::of(&folder) else {
                continue;
            };
            if shelf.load().pending.is_empty() {
                continue;
            }
            if let Some(_lock) = shelf.lock(LOCK_WAIT) {
                let mut state = shelf.load();
                self.send(desk, &shelf, &mut state, Automatic::Now);
            }
        }
        *self = Self::default();
    }

    /// A version that waited is made again: what the others did meanwhile is
    /// in the library, and an old state must not become the newest version.
    fn refresh(
        &mut self,
        desk: &mut dyn Desk,
        shelf: &Shelf,
        state: &mut State,
        closed: &ResolveProject,
    ) {
        let now = desk.now();
        let old = |one: &Pending| !one.asked && one.base.is_none() && one.not_before <= now;
        // Resolve is not disturbed while the server does not answer.
        if !state.pending.iter().any(old) || desk.find_open(&shelf.name).is_err() {
            return;
        }
        if let Ok((Exported::Exported { .. }, file)) = export(desk, shelf, closed, false) {
            let kept = shelf.keep(state, &file, "", false, now);
            self.disk(shelf, kept);
        }
    }

    fn export(
        &mut self,
        desk: &mut dyn Desk,
        shelf: &Shelf,
        state: &mut State,
        closed: &ResolveProject,
    ) {
        let tries = self.tries.entry(shelf.name.clone()).or_default();
        if *tries >= TRIES {
            return;
        }
        let now = desk.now();
        let exported = export(desk, shelf, closed, false);
        match exported {
            Ok((Exported::Exported { .. }, file)) => {
                *tries = 0;
                state.due = false;
                let kept = shelf.keep(state, &file, "", false, now);
                self.disk(shelf, kept);
            }
            // Renamed or deleted since. The next opening starts again.
            Ok((Exported::NotFound, _)) => {
                state.due = false;
                self.disk(shelf, shelf.save(state));
                tracing::warn!(name: "version_not_made", fault = "not_found", "a project closed in Resolve was not found again: no version");
            }
            // Later, for as long as it takes: Resolve did not refuse.
            Ok((Exported::OtherLibrary, _))
            | Err(BridgeError::Rendering | BridgeError::DialogOpen) => {}
            Ok(_) | Err(_) => {
                *tries += 1;
                if *tries == TRIES {
                    tracing::warn!(name: "version_not_made", fault = "refused", "Resolve did not export a project: tried again when Resolve opens");
                }
            }
        }
    }

    fn send(
        &mut self,
        desk: &mut dyn Desk,
        shelf: &Shelf,
        state: &mut State,
        automatic: Automatic,
    ) {
        match send(desk, shelf, state, automatic) {
            Ok(_) => {
                self.failing.remove(&shelf.name);
            }
            Err(code) => self.failed(shelf, &code),
        }
    }

    fn disk(&mut self, shelf: &Shelf, done: io::Result<()>) {
        if done.is_err() {
            self.failed(shelf, "project_disk");
        }
    }

    /// Said once: it is tried again every minute.
    fn failed(&mut self, shelf: &Shelf, code: &str) {
        if self.failing.insert(shelf.name.clone()) {
            tracing::warn!(name: "version_waiting", fault = code, "a version of a project is not published yet: {code}");
        }
    }
}

/// The date of a file is enough to know, to the day, when the project was last
/// open here: the window then offers to free the space of an old one.
fn seen_open(folder: &Path) {
    const DAY: Duration = Duration::from_secs(24 * 3600);
    let file = folder.join(LOCAL_DIR).join(OPENED);
    let date = fs::metadata(&file).and_then(|metadata| metadata.modified());
    // A date in the future is wrong too.
    let recent = date.is_ok_and(|date| {
        SystemTime::now()
            .duration_since(date)
            .is_ok_and(|age| age < DAY)
    });
    if !recent {
        let _ = fs::write(file, b"1");
    }
}

/// Banc has just opened the project in Resolve: a version is due, even if it
/// closes before the next observation.
pub fn opened(folder: &Path, name: &str) {
    seen_open(folder);
    let Some(shelf) = Shelf::of(folder) else {
        return;
    };
    // Otherwise the next observation does it.
    if let Some(_lock) = shelf.lock(Duration::ZERO) {
        let mut state = shelf.load();
        state.due = true;
        state.name = Some(name.to_owned());
        let _ = shelf.save(&state);
    }
}

/// The projects synchronized on this workstation.
pub(crate) fn folders(volume: &Path) -> Vec<PathBuf> {
    // Another disk at the same place is not this workstation's.
    if !is_present(volume) {
        return Vec::new();
    }
    let entries = fs::read_dir(volume).into_iter().flatten().flatten();
    entries
        .map(|entry| entry.path())
        .filter(|folder| is_synchronized(folder))
        .collect()
}

pub(crate) fn is_synchronized(folder: &Path) -> bool {
    folder.join(LOCAL_DIR).join(INDEX).is_file()
}

/// Exports to a file that is not among those to publish yet.
fn export(
    desk: &mut dyn Desk,
    shelf: &Shelf,
    project: &ResolveProject,
    save: bool,
) -> Result<(Exported, PathBuf), BridgeError> {
    let file = shelf
        .empty("export.drp")
        .map_err(|error| BridgeError::Failed(error.to_string()))?;
    let exported = desk.bridge().export(&Export {
        library: team_library(),
        project: project.id.clone(),
        name: project.name.clone(),
        save,
        file: file.clone(),
    })?;
    Ok((exported, file))
}

// ---------------------------------------------------------------- on request

/// What `banc-session versions` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The versions before this number, newest first.
    List {
        before: Option<u32>,
    },
    Publish {
        comment: String,
    },
    Restore {
        number: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Answer {
    Listed {
        versions: Vec<Version>,
        /// There may be older ones.
        more: bool,
        /// Exported here, not published yet.
        waiting: usize,
        /// Opened here since its last version.
        due: bool,
    },
    Published {
        number: u32,
    },
    /// This version already holds the same thing.
    Unchanged {
        number: u32,
    },
    /// Exported, and published later. `reason` is a code of the interface.
    Waiting {
        reason: String,
    },
    /// A new project of the library, under this name.
    Restored {
        name: String,
    },
    /// Like those of `banc-session open`.
    Blocked {
        reason: &'static str,
        detail: Vec<String>,
    },
}

fn blocked(reason: &'static str) -> Answer {
    let detail = Vec::new();
    Answer::Blocked { reason, detail }
}

fn blocked_by(reason: &'static str, detail: impl Into<String>) -> Answer {
    let detail = vec![detail.into()];
    Answer::Blocked { reason, detail }
}

/// With its disk unplugged, no project of the volume is known to be here or
/// not.
pub fn unplugged(volume: VolumeState) -> Option<Answer> {
    (volume == VolumeState::Missing).then(|| blocked_by("error", "volume_missing"))
}

pub fn answer(desk: &mut dyn Desk, volume: &Path, name: &str, step: Step) -> Answer {
    let done = match step {
        Step::List { before } => list(desk, volume, name, before),
        Step::Publish { comment } => publish(desk, volume, name, comment.trim()),
        Step::Restore { number } => restore(desk, volume, name, number),
    };
    // The error is what blocks.
    let answer = done.unwrap_or_else(|blocked| blocked);
    if let Answer::Blocked { reason, .. } = &answer {
        tracing::info!(name: "version_blocked", fault = reason, "version not made or restored: {reason}");
    }
    answer
}

fn list(
    desk: &mut dyn Desk,
    volume: &Path,
    name: &str,
    before: Option<u32>,
) -> Result<Answer, Answer> {
    let error = |code| blocked_by("error", code);
    let project = desk.find(name).map_err(error)?;
    let versions = page(desk, project, before).map_err(error)?;
    let state = valid_name(name)
        .then(|| Shelf::of(&volume.join(name)))
        .flatten()
        .map(|shelf| shelf.load())
        .unwrap_or_default();
    Ok(Answer::Listed {
        more: versions.len() == VERSIONS_PAGE,
        versions,
        waiting: state.pending.len(),
        due: state.due,
    })
}

/// The project's versions here, for a project that this workstation has.
fn shelf(volume: &Path, name: &str) -> Result<(PathBuf, Shelf), Answer> {
    // The name is a folder here.
    let folder = valid_name(name).then(|| volume.join(name));
    let folder = folder.filter(|folder| is_synchronized(folder));
    let folder = folder.ok_or_else(|| blocked("not_synchronized"))?;
    let shelf = Shelf::of(&folder).ok_or_else(|| blocked("not_synchronized"))?;
    Ok((folder, shelf))
}

/// The project open in Resolve, which must be on the team's library.
fn observe(desk: &mut dyn Desk) -> Result<Option<Project>, Answer> {
    let seen = desk.bridge().observe(&Watch::default()).map_err(failed)?;
    if seen.is_rendering() {
        // Nothing can be saved nor exported before the end.
        return Err(failed(BridgeError::Rendering));
    }
    if !seen.is_on(&team_library()) {
        return Err(blocked("library_not_selected"));
    }
    Ok(seen.project)
}

fn failed(error: BridgeError) -> Answer {
    blocked(reason(&error))
}

/// What a person can do about it, as a key of the interface text.
pub(crate) fn reason(error: &BridgeError) -> &'static str {
    match error {
        BridgeError::ResolveClosed => "resolve_needed",
        BridgeError::ScriptingDisabled => "scripting_disabled",
        BridgeError::PythonMissing(_) => "python_missing",
        BridgeError::Rendering => "resolve_rendering",
        BridgeError::DialogOpen => "resolve_dialog",
        BridgeError::Refused(_) | BridgeError::TimedOut(_) => "resolve_busy",
        BridgeError::Failed(_) => "bridge_failed",
    }
}

fn publish(
    desk: &mut dyn Desk,
    volume: &Path,
    name: &str,
    comment: &str,
) -> Result<Answer, Answer> {
    if !valid_comment(comment) {
        return Err(blocked("bad_comment"));
    }
    let (folder, shelf) = shelf(volume, name)?;
    let mut project = linked(&folder).ok_or_else(|| blocked("never_opened"))?;
    let _lock = shelf
        .lock(LOCK_WAIT)
        .ok_or_else(|| blocked("versions_busy"))?;
    let mut state = shelf.load();
    let open = observe(desk)?.filter(|open| open.id == project.id);
    if let Some(open) = &open {
        if is_restored(name, &open.name) {
            return Err(blocked("restored_open"));
        }
        project.name.clone_from(&open.name);
    } else if let Some(seen) = &state.name {
        // Perhaps renamed since it was last opened from Banc.
        project.name.clone_from(seen);
    }
    let now = desk.now();
    let (exported, file) = export(desk, &shelf, &project, true).map_err(failed)?;
    match exported {
        Exported::Exported { .. } => {}
        Exported::OtherLibrary => return Err(blocked("library_not_selected")),
        Exported::NotFound => return Err(blocked_by("version_not_found", project.name)),
        Exported::NotSaved => return Err(blocked("project_not_saved")),
        Exported::NotExported => return Err(blocked("not_exported")),
    }
    state.due &= open.is_some();
    shelf
        .keep(&mut state, &file, comment, true, now)
        .map_err(|_| blocked_by("error", "project_disk"))?;
    Ok(match send(desk, &shelf, &mut state, Automatic::Wait) {
        Ok(Sent::Published(number)) => Answer::Published { number },
        Ok(Sent::Unchanged(number)) => Answer::Unchanged { number },
        Ok(Sent::Held) => Answer::Waiting {
            reason: "internal".to_owned(),
        },
        Err(reason) => Answer::Waiting { reason },
    })
}

/// Brings a version back beside the project. Resolve gets a new project, and
/// nothing links it to the one of Banc.
fn restore(desk: &mut dyn Desk, volume: &Path, name: &str, number: u32) -> Result<Answer, Answer> {
    let error = |code: String| blocked_by("error", code);
    let (_, shelf) = shelf(volume, name)?;
    // Before the download: it would be for nothing.
    observe(desk)?;
    let project = desk.find(name).map_err(error)?;
    let wanted = page(desk, project, number.checked_add(1))
        .map_err(error)?
        .into_iter()
        .find(|version| version.number == number)
        .ok_or_else(|| blocked("version_unknown"))?;
    let _lock = shelf
        .lock(LOCK_WAIT)
        .ok_or_else(|| blocked("versions_busy"))?;
    let disk = |_: io::Error| blocked_by("error", "project_disk");
    let file = shelf.empty("restore.drp").map_err(disk)?;
    desk.fetch(wanted.hash, &file)
        .map_err(|_| blocked("version_not_received"))?;
    let imported = if Hash::of(&fs::read(&file).map_err(disk)?) == wanted.hash {
        let first = restored_name(name, number);
        let others = (2..=NAMES).map(|again| format!("{first} {again}"));
        desk.bridge().import(&Import {
            library: team_library(),
            file: file.clone(),
            names: std::iter::once(first.clone()).chain(others).collect(),
        })
    } else {
        let _ = fs::remove_file(&file);
        return Err(blocked("version_damaged"));
    };
    let _ = fs::remove_file(&file);
    match imported {
        Ok(Imported::Imported { name }) => {
            tracing::info!(name: "version_restored", number = project, "version {number} of project {project} restored as a new project");
            Ok(Answer::Restored { name })
        }
        Ok(Imported::OtherLibrary) => Err(blocked("library_not_selected")),
        Ok(Imported::NoName) => Err(blocked("too_many_copies")),
        Ok(Imported::NotImported) => Err(blocked("not_imported")),
        // It may be there, or arrive later.
        Err(BridgeError::TimedOut(_)) => Err(blocked("maybe_imported")),
        Err(error) => Err(failed(error)),
    }
}

// ---------------------------------------------------------------- for real

/// This workstation. Only on a thread that may block, inside a runtime.
pub struct Workstation {
    pub(crate) socket: PathBuf,
    /// `banc-agent`, run as the user.
    pub(crate) agent: PathBuf,
    pub bridge: Box<dyn Bridge>,
    pub(crate) runtime: tokio::runtime::Handle,
}

impl Workstation {
    /// Inside a runtime, which must run while this is used.
    pub fn new(socket: PathBuf, agent: PathBuf, bridge: Box<dyn Bridge>) -> Self {
        Self {
            socket,
            agent,
            bridge,
            runtime: tokio::runtime::Handle::current(),
        }
    }

    fn project(&self, name: &str) -> Result<project::Project, String> {
        let projects = self.runtime.block_on(sync::projects(&self.socket));
        projects
            .map_err(|_| "server_unreachable".to_owned())?
            .into_iter()
            .find(|one| one.name.to_lowercase() == name.to_lowercase())
            .ok_or_else(|| "project_unknown".to_owned())
    }
}

/// Runs `banc-agent` and gives what it prints, a line at most.
fn run(
    agent: &Path,
    socket: &Path,
    command: &str,
    args: &[&std::ffi::OsStr],
) -> anyhow::Result<String> {
    let mut program = Command::new(agent);
    program
        .arg(command)
        .arg("--socket")
        .arg(socket)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    banc_platform::process::without_console(&mut program);
    let mut child = program.spawn()?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() >= TRANSFER {
            let _ = child.kill();
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    anyhow::ensure!(status.success(), "banc-agent {command} failed");
    let output = child.stdout.take().context("no output")?;
    Ok(io::read_to_string(output)?)
}

/// Gets a file of the team, to a place where there is none.
pub fn fetch(agent: &Path, socket: &Path, hash: Hash, to: &Path) -> Result<(), String> {
    let hash = hash.to_string();
    run(agent, socket, "fetch", &[hash.as_ref(), to.as_os_str()])
        .map(|_| ())
        .map_err(|_| "server_unreachable".to_owned())
}

/// The interface text for a refusal of the server.
pub fn refused(reason: project::Refusal) -> &'static str {
    match reason {
        project::Refusal::UnknownProject => "project_unknown",
        project::Refusal::Archived => "project_archived",
        project::Refusal::Erased => "project_erased",
        project::Refusal::NameTaken => "project_name_taken",
        project::Refusal::BadName => "bad_name",
        _ => "bad_request",
    }
}

impl Desk for Workstation {
    fn bridge(&mut self) -> &mut dyn Bridge {
        self.bridge.as_mut()
    }

    fn find(&mut self, name: &str) -> Result<i64, String> {
        Ok(self.project(name)?.id)
    }

    fn find_open(&mut self, name: &str) -> Result<i64, String> {
        let project = self.project(name)?;
        let refusal = if project.erased {
            project::Refusal::Erased
        } else if project.archived_at.is_some() {
            project::Refusal::Archived
        } else {
            return Ok(project.id);
        };
        Err(refused(refusal).to_owned())
    }

    fn server(&mut self, request: project::Request) -> Result<Reply, String> {
        let request = Request::Project { request };
        match self.runtime.block_on(sync::ask(&self.socket, &request)) {
            Ok(Response::Project {
                reply: Reply::Refused { reason },
            }) => Err(refused(reason).to_owned()),
            Ok(Response::Project { reply }) => Ok(reply),
            Ok(Response::Error { code, .. }) => Err(code),
            Ok(_) => Err("bad_request".to_owned()),
            Err(_) => Err("agent_unreachable".to_owned()),
        }
    }

    fn publish(&mut self, file: &Path) -> Result<Hash, String> {
        let output = run(&self.agent, &self.socket, "publish", &[file.as_os_str()]);
        output
            .ok()
            .and_then(|hash| hash.trim().parse().ok())
            .ok_or_else(|| "server_unreachable".to_owned())
    }

    fn fetch(&mut self, hash: Hash, to: &Path) -> Result<(), String> {
        fetch(&self.agent, &self.socket, hash, to)
    }

    fn now(&self) -> i64 {
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs() as i64)
    }
}

#[cfg(test)]
#[path = "versions_tests.rs"]
mod tests;
