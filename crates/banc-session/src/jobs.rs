//! Renders asked in the team's queue, done on this workstation while nobody
//! uses it (`docs/render-queue.md`).
//!
//! The helper offers the machine when the server says that renders wait. It
//! renders a published version, restored as a temporary project of the
//! library, and removes that project afterwards. It only closes, changes or
//! deletes what it made itself, and only closes a Resolve that it started.
//!
//! [`State`] is written before each action, so that the next start of the
//! helper knows what a crash left.

use std::fs;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use banc_platform::machine;
use banc_proto::hash::Hash;
use banc_proto::local::{Position, Request, Response, WAIT_LIMIT};
use banc_proto::project::valid_name;
use banc_proto::render::{
    self, missing_names, Failure, Job, Lease, Offer, Outcome, Reply, LEASE, RENEW_EVERY,
};
use banc_resolve::bridge::{Bridge, BridgeError, Import, Imported, Leave, Opening, Order, Target};
use banc_resolve::renders::{
    Contents, Look, Looked, NotRendered, Quitting, RemoveProject, Removing, RenderStart,
    StartRender, TAG,
};
use banc_resolve::rushes::{FollowProxy, Following, Place};
use banc_resolve::script::ScriptBridge;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::consolidation::{self, read_json, write_json, Found};
use crate::presence::team_library;
use crate::sync;
use crate::versions::{Desk, Workstation};

/// Without a touch of the keyboard or the mouse for this long, nobody is
/// there.
pub const UNATTENDED: Duration = Duration::from_secs(300);
/// Between two looks at a render.
const POLL: Duration = Duration::from_secs(5);
/// Looks without an answer before a render is given up.
const SILENT_LOOKS: u32 = 30;
/// A render that does not advance for this long is stopped.
const STUCK: Duration = Duration::from_secs(2 * 3600);
/// While another program works on the same project, or the server is away.
const PATIENCE: Duration = Duration::from_secs(600);
const RETRY: Duration = Duration::from_secs(15);
/// After a render given back, this machine takes none for this long: the
/// queue would give it the same one again.
const REST: Duration = Duration::from_secs(900);
/// For Resolve to close, before the next render.
const CLOSES: Duration = Duration::from_secs(60);
/// Between two tries to remove what a crash left.
const SWEEP: Duration = Duration::from_secs(300);
/// After a refused or cut wait. An older agent refuses them all.
const WAIT_RETRY: Duration = Duration::from_secs(60);
/// Temporary projects remembered until they are removed.
const LEFTOVERS: usize = 50;
/// Of the local folders ([`banc_platform::local_media`]).
const OUTPUT: &str = "renders";

/// Why this machine cannot reach the team's library, with the codes of
/// `banc-session open`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    pub reason: String,
    pub detail: Vec<String>,
}

/// What a render needs, among the files of its timeline.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Originals {
    pub files: Vec<String>,
    pub unpublished: Vec<String>,
    /// Not published yet: on this workstation only.
    pub only_here: Vec<String>,
    pub retired: Vec<String>,
    pub outside: Vec<String>,
    /// Proxies of a camera that the timeline uses instead of their originals.
    pub on_proxies: Vec<String>,
    pub fits: bool,
}

impl Originals {
    /// What no transfer brings here.
    pub fn missing(&self) -> Vec<String> {
        let elsewhere = self.outside.iter().filter(|path| !is_here(path));
        let lost = self.unpublished.iter().chain(&self.retired);
        lost.chain(elsewhere).cloned().collect()
    }
}

/// Whether a path of Resolve is a file of this workstation. A sequence of
/// images is there if its first one is.
fn is_here(path: &str) -> bool {
    let first = || {
        let (start, rest) = path.rsplit_once('[')?;
        let (range, end) = rest.split_once(']')?;
        let (first, _) = range.split_once('-')?;
        Some(format!("{start}{first}{end}"))
    };
    Path::new(path).is_file() || first().is_some_and(|first| Path::new(&first).is_file())
}

/// Why the work on a render must stop now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Halt {
    /// The render is no longer this machine's.
    Lost,
    /// Someone came back, or the OS no longer tells.
    Attended,
}

/// What this needs from the workstation, replaced in tests. The errors are
/// codes of the interface text.
pub trait Station {
    fn bridge(&mut self) -> &mut dyn Bridge;
    /// `None` when the server does not answer.
    fn queue(&mut self, request: render::Request) -> Option<Reply>;
    /// Says from now on, every [`RENEW_EVERY`], that this render goes on.
    /// `None` ends it.
    fn hold(&mut self, lease: Option<Lease>);
    /// Whether nobody may be there: true until the render itself starts.
    fn needs_nobody(&mut self, needed: bool);
    /// Asked between two steps. The long ones look by themselves, and end
    /// early.
    fn halt(&mut self) -> Option<Halt>;
    fn unattended(&mut self) -> bool;
    /// `None` when the OS cannot tell.
    fn resolve_running(&mut self) -> Option<bool>;
    /// Name of a project. `Ok(None)` if the team has none with this number.
    fn name(&mut self, project: i64) -> Result<Option<String>, String>;
    /// Synchronizes a project, with these originals.
    fn sync(&mut self, name: &str, files: &[String]) -> Result<(), String>;
    fn fetch(&mut self, hash: Hash, to: &Path) -> Result<(), String>;
    fn originals(&mut self, name: &str, paths: &[String]) -> Result<Originals, String>;
    /// Publishes a file in the exports of a project.
    fn export(
        &mut self,
        name: &str,
        file: &Path,
        timeline: &str,
    ) -> Result<consolidation::Outcome, String>;
    /// What must be right before anything starts.
    fn ready(&mut self) -> Result<(), Blocked>;
    /// Starts Resolve, which is closed, and selects the team's library.
    fn start_resolve(&mut self) -> Result<(), Blocked>;
    /// A folder of this workstation's own disk, created.
    fn output(&mut self) -> io::Result<PathBuf>;
    fn pause(&mut self, time: Duration);
    /// Time since the program started.
    fn now(&mut self) -> Duration;
}

// ---------------------------------------------------------------- the memory

/// `render-job.json`, for this user of this workstation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// The render being done.
    current: Option<Current>,
    /// The projects that could not be removed yet.
    leftovers: Vec<Temporary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Current {
    lease: Lease,
    project: Temporary,
    /// Banc is about to start Resolve, or did.
    started: bool,
    /// The file is in the exports of the project.
    published: bool,
}

/// A project that Banc makes for one render.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Temporary {
    /// No other project ever had it.
    name: String,
    /// Resolve's identifier, once known.
    id: Option<String>,
}

impl Temporary {
    fn new(lease: Lease) -> Self {
        let random = RandomState::new().build_hasher().finish();
        Self {
            name: format!("{TAG}{}-{}-{random:016x}", lease.job, lease.attempt),
            id: None,
        }
    }
}

struct Memory {
    file: PathBuf,
    state: State,
}

impl Memory {
    fn load(dir: &Path) -> Self {
        let file = dir.join("render-job.json");
        Self {
            state: read_json(&file),
            file,
        }
    }

    fn save(&self) -> io::Result<()> {
        write_json(&self.file, &self.state)
    }

    /// Where the version of the render is put. It goes with the render.
    fn version(&self) -> PathBuf {
        self.file.with_extension("drp")
    }

    /// Changes the render being done. The next action waits for the disk.
    fn note(&mut self, change: impl FnOnce(&mut Current)) -> Result<(), Stop> {
        if let Some(current) = &mut self.state.current {
            change(current);
        }
        self.save().map_err(|_| Stop::GiveBack)
    }
}

// ------------------------------------------------------------------- the work

/// How a render ends before its end.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Stop {
    /// It is not this machine's any more: nothing to say.
    Lost,
    /// Not now, or not here.
    GiveBack,
    Failed {
        reason: Failure,
        missing: Vec<String>,
    },
}

impl Stop {
    fn failed(reason: Failure) -> Self {
        let missing = Vec::new();
        Self::Failed { reason, missing }
    }

    fn missing<S: AsRef<str>>(reason: Failure, names: impl IntoIterator<Item = S>) -> Self {
        let missing = missing_names(names);
        Self::Failed { reason, missing }
    }
}

impl From<Halt> for Stop {
    fn from(halt: Halt) -> Self {
        match halt {
            Halt::Lost => Self::Lost,
            Halt::Attended => Self::GiveBack,
        }
    }
}

impl From<Blocked> for Stop {
    fn from(blocked: Blocked) -> Self {
        match &*blocked.reason {
            "packages" => Self::missing(Failure::PluginMissing, blocked.detail),
            "resolve_not_started" | "scripting_disabled" | "python_missing" | "bridge_failed" => {
                Self::failed(Failure::ResolveFailed)
            }
            // The network, the library, or someone at work.
            _ => Self::GiveBack,
        }
    }
}

/// An answer that Resolve did not give may come on another machine, or
/// later. The server counts the tries.
impl From<BridgeError> for Stop {
    fn from(error: BridgeError) -> Self {
        tracing::debug!("Resolve during a render: {error}");
        match error {
            BridgeError::PythonMissing(_) | BridgeError::Failed(_) => {
                Self::failed(Failure::ResolveFailed)
            }
            _ => Self::GiveBack,
        }
    }
}

/// What became of the offer of this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    /// Wait for the next notice.
    Wait,
    /// Ask once more after this time.
    Again(Duration),
    /// A render is over: another may wait.
    Next,
    /// A render was given back.
    Rest,
}

/// Whether this machine may take a render: Resolve is surely closed, and
/// nobody is there. In doubt, it may not.
fn is_idle(here: &mut dyn Station) -> bool {
    here.resolve_running() == Some(false) && here.unattended()
}

/// Offers this machine, and does the render it gets.
fn offer(here: &mut dyn Station, dir: &Path, idle: bool) -> After {
    let offer = Offer {
        idle: idle && is_idle(here),
        // The service of this machine knows, and corrects it.
        for_others: true,
    };
    match here.queue(render::Request::Next { offer }) {
        Some(Reply::Job { job }) => render_job(here, dir, &job),
        Some(Reply::Nothing {
            again_secs: Some(seconds),
        }) if offer.idle => After::Again(Duration::from_secs(seconds.into())),
        _ => After::Wait,
    }
}

fn render_job(here: &mut dyn Station, dir: &Path, job: &Job) -> After {
    let lease = job.lease();
    let mut memory = Memory::load(dir);
    memory.state.current = Some(Current {
        lease,
        project: Temporary::new(lease),
        started: false,
        published: false,
    });
    here.needs_nobody(true);
    here.hold(Some(lease));
    let done = match memory.save() {
        Ok(()) => steps(here, &mut memory, job),
        Err(_) => Err(Stop::GiveBack),
    };
    here.hold(None);
    let after = if done == Err(Stop::GiveBack) {
        After::Rest
    } else {
        After::Next
    };
    let outcome = match done {
        Ok(()) => Some(Outcome::Done),
        Err(Stop::Lost) => {
            tracing::info!(name: "render_given_up", fault = "lease_lost", number = lease.job, "render {} is no longer for this machine", lease.job);
            None
        }
        Err(Stop::GiveBack) => {
            tracing::info!(name: "render_given_up", fault = "given_back", number = lease.job, "render {} given back", lease.job);
            Some(Outcome::GivenBack)
        }
        Err(Stop::Failed { reason, missing }) => {
            tracing::warn!(name: "render_given_up", fault = reason.as_str(), number = lease.job, "render {} not done: {reason}", lease.job);
            Some(Outcome::Failed { reason, missing })
        }
    };
    if let Some(outcome) = outcome {
        say(here, lease, &outcome);
    }
    clean(here, &mut memory, true);
    after
}

/// Says how a render ended, until the server knows it. If it never does, the
/// render goes back to the queue by itself.
fn say(here: &mut dyn Station, lease: Lease, outcome: &Outcome) {
    let start = here.now();
    loop {
        let outcome = outcome.clone();
        let reply = here.queue(render::Request::Report { lease, outcome });
        if reply.is_some() || here.now() - start > LEASE {
            return;
        }
        here.pause(RETRY);
    }
}

fn check(here: &mut dyn Station) -> Result<(), Stop> {
    here.halt().map_or(Ok(()), |halt| Err(halt.into()))
}

/// Tries something that another program, or the network, may hold back.
fn patiently<T>(
    here: &mut dyn Station,
    mut action: impl FnMut(&mut dyn Station) -> Result<T, String>,
) -> Result<T, Stop> {
    let start = here.now();
    loop {
        let done = action(here);
        check(here)?;
        match done {
            Ok(done) => return Ok(done),
            Err(code) if here.now() - start > PATIENCE => {
                tracing::warn!(name: "render_waiting", fault = code, "a render cannot go on: {code}");
                return Err(Stop::GiveBack);
            }
            Err(_) => here.pause(RETRY),
        }
    }
}

/// From the job to the published file.
fn steps(here: &mut dyn Station, memory: &mut Memory, job: &Job) -> Result<(), Stop> {
    let order = &job.order;
    here.ready()?;
    let hash = job.hash.ok_or(Stop::failed(Failure::VersionUnavailable))?;
    let name = patiently(here, |here| here.name(order.project))?
        // The name comes from the server, and is a folder here.
        .filter(|name| valid_name(name))
        .ok_or(Stop::failed(Failure::VersionUnavailable))?;
    // What everyone receives: music, graphics, proxies.
    patiently(here, |here| here.sync(&name, &[]))?;
    let version = memory.version();
    fetch(here, &version, hash)?;
    let place = restore(here, memory, &version)?;

    let contents = look(here, &place, &order.timeline)?;
    if !contents.presets.contains(&order.preset) {
        return Err(Stop::missing(Failure::PresetMissing, [&order.preset]));
    }
    let Some(sources) = contents.sources else {
        return Err(Stop::missing(Failure::TimelineMissing, [&order.timeline]));
    };
    let fetched = bring(here, &name, &sources)?;

    let temporary = place_name(memory)?;
    let folder = here.output().map(|dir| dir.join(&temporary));
    let made = folder.and_then(|folder| fs::create_dir(&folder).map(|()| folder));
    let folder = made.map_err(|_| Stop::GiveBack)?;
    check(here)?;
    // From here on, someone who comes back sees a render, and may stop it.
    here.needs_nobody(false);
    let started = here.bridge().start_render(&StartRender {
        place: place.clone(),
        timeline: order.timeline.clone(),
        preset: order.preset.clone(),
        folder: folder.clone(),
        file: format!("{name} v{} ({})", order.version, job.id),
        reload: fetched,
    })?;
    let started = match started {
        RenderStart::Started { job } => job,
        RenderStart::NotStarted { reason } => {
            return Err(match reason {
                NotRendered::Timeline => Stop::missing(Failure::TimelineMissing, [&order.timeline]),
                NotRendered::Preset => Stop::missing(Failure::PresetMissing, [&order.preset]),
                NotRendered::Rendering => Stop::GiveBack,
                NotRendered::NotReloaded | NotRendered::Review | NotRendered::Refused => {
                    Stop::failed(Failure::ResolveFailed)
                }
            })
        }
        RenderStart::OtherLibrary | RenderStart::OtherProject => return Err(Stop::GiveBack),
    };
    tracing::info!(name: "render_started", number = job.id, "render {} started", job.id);
    follow(here, place, started)?;
    let file = rendered(here, &folder)?;
    publish(here, memory, &name, &file, &order.timeline)
}

fn place_name(memory: &Memory) -> Result<String, Stop> {
    let current = memory.state.current.as_ref();
    let name = current.map(|current| current.project.name.clone());
    name.ok_or(Stop::GiveBack)
}

/// The `.drp` of the version, exactly the one that was asked.
fn fetch(here: &mut dyn Station, file: &Path, hash: Hash) -> Result<(), Stop> {
    patiently(here, |here| {
        match fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err("project_disk".to_owned())
            }
            _ => {}
        }
        here.fetch(hash, file)
    })?;
    let content = fs::read(file).map_err(|_| Stop::GiveBack)?;
    if Hash::of(&content) == hash {
        return Ok(());
    }
    Err(Stop::failed(Failure::VersionUnavailable))
}

/// Starts Resolve, and opens the version there as a project of its own.
fn restore(here: &mut dyn Station, memory: &mut Memory, version: &Path) -> Result<Place, Stop> {
    // Opened meanwhile: someone needs it.
    if here.resolve_running() != Some(false) {
        return Err(Stop::GiveBack);
    }
    check(here)?;
    memory.note(|current| current.started = true)?;
    here.start_resolve()?;
    sweep(here, memory, true);
    check(here)?;
    let name = place_name(memory)?;
    let library = team_library();
    let imported = here.bridge().import(&Import {
        library: library.clone(),
        file: version.to_owned(),
        names: vec![name.clone()],
    })?;
    match imported {
        Imported::Imported { name: given } if given == name => {}
        Imported::OtherLibrary => return Err(Stop::GiveBack),
        // With another name, nothing proves that the project is Banc's: it
        // is left alone.
        _ => return Err(Stop::failed(Failure::ResolveFailed)),
    }
    tracing::info!(name: "render_project_made", "a version is restored for a render");
    check(here)?;
    let opening = here.bridge().open(&Order {
        library: library.clone(),
        target: Target::New { name },
        leave: Leave::Never,
    })?;
    let project = match opening {
        Opening::Opened { project, created } => {
            memory.note(|current| current.project.id = Some(project.id.clone()))?;
            if created {
                // The version was not there: this one is empty.
                return Err(Stop::failed(Failure::ResolveFailed));
            }
            project.id
        }
        Opening::NotFound | Opening::NotLoaded => return Err(Stop::failed(Failure::ResolveFailed)),
        Opening::OtherLibrary | Opening::ProjectOpen | Opening::ProjectNotSaved => {
            return Err(Stop::GiveBack)
        }
    };
    Ok(Place { library, project })
}

fn look(here: &mut dyn Station, place: &Place, timeline: &str) -> Result<Contents, Stop> {
    let found = here.bridge().look_at_renders(&Look {
        place: place.clone(),
        timeline: Some(timeline.to_owned()),
    })?;
    match found {
        Looked::Found(contents) => Ok(contents),
        Looked::OtherLibrary | Looked::OtherProject => Err(Stop::GiveBack),
    }
}

/// Fetches the originals that are not here. `true` if some came.
fn bring(here: &mut dyn Station, name: &str, sources: &[String]) -> Result<bool, Stop> {
    let plan = patiently(here, |here| here.originals(name, sources))?;
    if !plan.on_proxies.is_empty() {
        return Err(Stop::missing(Failure::OnProxies, plan.on_proxies));
    }
    let missing = plan.missing();
    if !missing.is_empty() {
        return Err(Stop::missing(Failure::OriginalsMissing, missing));
    }
    if plan.files.is_empty() {
        return Ok(false);
    }
    if !plan.fits {
        return Err(Stop::failed(Failure::DiskFull));
    }
    patiently(here, |here| {
        here.sync(name, &plan.files)?;
        // Nothing starts with a file missing.
        let left = here.originals(name, sources)?;
        if left.files.is_empty() && left.missing().is_empty() {
            Ok(true)
        } else {
            Err("originals_missing".to_owned())
        }
    })
}

/// Looks at the render until its end. Someone who stops it, or who opens
/// something else, gets the machine back.
fn follow(here: &mut dyn Station, place: Place, job: String) -> Result<(), Stop> {
    let order = FollowProxy { place, job };
    let (mut silent, mut stopped) = (0, false);
    let (mut percent, mut moved) = (0, here.now());
    loop {
        here.pause(POLL);
        check(here)?;
        let progress = match here.bridge().follow_proxy(&order) {
            Ok(Following::Job(progress)) => progress,
            Ok(_) | Err(BridgeError::ResolveClosed) => return Err(Stop::GiveBack),
            Err(error) => {
                silent += 1;
                if silent > SILENT_LOOKS {
                    return Err(match error {
                        // A person has to answer here. Another machine may do it.
                        BridgeError::DialogOpen => Stop::GiveBack,
                        _ => Stop::failed(Failure::ResolveFailed),
                    });
                }
                continue;
            }
        };
        silent = 0;
        if progress.failed {
            return Err(Stop::failed(Failure::ResolveFailed));
        }
        if !progress.running {
            if progress.percent == 100 {
                return Ok(());
            }
            // Twice: it may end between the two questions of one look.
            if stopped {
                return Err(Stop::GiveBack);
            }
            stopped = true;
            continue;
        }
        stopped = false;
        if progress.percent != percent {
            (percent, moved) = (progress.percent, here.now());
        } else if here.now() - moved > STUCK {
            return Err(Stop::failed(Failure::ResolveFailed));
        }
    }
}

/// The one file of the render, once it no longer changes.
fn rendered(here: &mut dyn Station, folder: &Path) -> Result<PathBuf, Stop> {
    let look = || -> io::Result<Vec<(PathBuf, u64)>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let metadata = entry.metadata()?;
            let size = if metadata.is_file() {
                metadata.len()
            } else {
                0
            };
            found.push((entry.path(), size));
        }
        Ok(found)
    };
    let failed = || Stop::failed(Failure::ResolveFailed);
    let mut before = look().map_err(|_| failed())?;
    for _ in 0..SILENT_LOOKS {
        here.pause(POLL);
        check(here)?;
        let now = look().map_err(|_| failed())?;
        if now == before {
            return match now.as_slice() {
                [(file, size)] if *size > 0 => Ok(file.clone()),
                // Nothing, or one file per clip in spite of the settings.
                _ => Err(failed()),
            };
        }
        before = now;
    }
    Err(failed())
}

fn publish(
    here: &mut dyn Station,
    memory: &mut Memory,
    name: &str,
    file: &Path,
    timeline: &str,
) -> Result<(), Stop> {
    let lease = match &memory.state.current {
        Some(current) => current.lease,
        None => return Err(Stop::GiveBack),
    };
    // The team does not receive a render that went elsewhere meanwhile.
    patiently(here, |here| {
        let outcome = Outcome::Running;
        match here.queue(render::Request::Report { lease, outcome }) {
            Some(Reply::Noted) => Ok(Ok(())),
            Some(_) => Ok(Err(Stop::Lost)),
            None => Err("server_unreachable".to_owned()),
        }
    })??;
    let published = patiently(here, |here| match here.export(name, file, timeline)? {
        consolidation::Outcome::Ready { .. } => Ok(true),
        consolidation::Outcome::Later { reason } => Err(reason),
        _ => Ok(false),
    });
    match published {
        Ok(true) => memory.note(|current| current.published = true).or(Ok(())),
        Ok(false) => Err(Stop::failed(Failure::NotPublished)),
        // It is rendered: another machine would not do better.
        Err(Stop::GiveBack) => Err(Stop::failed(Failure::NotPublished)),
        Err(stop) => Err(stop),
    }
}

// ----------------------------------------------------------------- afterwards

/// Removes what the render made. With `close`, even while it is open.
fn clean(here: &mut dyn Station, memory: &mut Memory, close: bool) {
    let Some(current) = memory.state.current.take() else {
        return;
    };
    let _ = fs::remove_file(memory.version());
    if current.started {
        memory.state.leftovers.push(current.project);
    }
    let extra = memory.state.leftovers.len().saturating_sub(LEFTOVERS);
    memory.state.leftovers.drain(..extra);
    let _ = memory.save();
    sweep(here, memory, close);
    if !current.started || !here.unattended() {
        return;
    }
    // Refused if someone opened a project meanwhile.
    if matches!(here.bridge().quit(), Ok(Quitting::Quitting)) {
        let start = here.now();
        while here.resolve_running() != Some(false) && here.now() - start < CLOSES {
            here.pause(POLL);
        }
    }
}

/// Removes the temporary projects and the files of past renders, and only
/// those written in the state.
fn sweep(here: &mut dyn Station, memory: &mut Memory, close: bool) {
    let output = here.output().ok();
    let open = here.resolve_running() == Some(true);
    let mut kept = Vec::new();
    for project in std::mem::take(&mut memory.state.leftovers) {
        let removing = open.then(|| {
            here.bridge().remove_project(&RemoveProject {
                library: team_library(),
                name: project.name.clone(),
                id: project.id.clone(),
                close,
            })
        });
        let gone = match removing {
            Some(Ok(Removing::Removed { .. })) => {
                tracing::info!(name: "render_project_removed", "the temporary project of a render is removed");
                true
            }
            Some(Ok(Removing::Absent)) => true,
            _ => false,
        };
        // Once Resolve does not write there any more.
        if let Some(folder) = output.as_ref().filter(|_| gone || !open) {
            let _ = fs::remove_dir_all(folder.join(&project.name));
        }
        if !gone {
            kept.push(project);
        }
    }
    if !kept.is_empty() {
        tracing::debug!(name: "render_project_kept", "{} temporary projects are still in the library", kept.len());
    }
    memory.state.leftovers = kept;
    let _ = memory.save();
}

/// At the start of the helper: a render that was cut goes back to the queue,
/// or is done if its file was published. Nothing open is closed if someone
/// is there.
fn recover(here: &mut dyn Station, dir: &Path) {
    let mut memory = Memory::load(dir);
    let Some(current) = memory.state.current.clone() else {
        return;
    };
    let number = current.lease.job;
    tracing::warn!(name: "render_given_up", fault = "interrupted", number, "render {number} was interrupted");
    let outcome = if current.published {
        Outcome::Done
    } else {
        Outcome::GivenBack
    };
    say(here, current.lease, &outcome);
    let alone = here.unattended();
    clean(here, &mut memory, alone);
}

/// Tries again to remove what is left. `true` while there is something.
fn sweep_again(here: &mut dyn Station, dir: &Path) -> bool {
    let mut memory = Memory::load(dir);
    if !memory.state.leftovers.is_empty() && here.resolve_running() == Some(true) {
        let alone = here.unattended();
        sweep(here, &mut memory, alone);
    }
    !memory.state.leftovers.is_empty()
}

// ------------------------------------------------------------------- for real

/// Asks the service of this machine. `None` without an answer.
pub type Ask<'a> = &'a dyn Fn(&Request) -> Option<Response>;
/// Given by the program, with what `banc-session open` does.
pub type Reach = Arc<dyn Fn(Ask<'_>) -> Result<(), Blocked> + Send + Sync>;

pub struct Settings {
    pub socket: PathBuf,
    pub volume: PathBuf,
    /// Whether `volume` is another folder than the Banc volume.
    pub other_volume: bool,
    /// `banc-agent`.
    pub agent: PathBuf,
    /// Where this user's state is.
    pub dir: PathBuf,
    /// See [`Station::ready`].
    pub ready: Reach,
    /// See [`Station::start_resolve`].
    pub start: Reach,
}

/// Never ends. One answer of the service every five minutes, as long as no
/// render waits for this machine.
pub async fn run(settings: Settings) {
    let settings = Arc::new(settings);
    let mut left = work(&settings, |here, dir| {
        recover(here, dir);
        sweep_again(here, dir)
    })
    .await
    .unwrap_or(false);
    let mut position = None;
    let mut rest: Option<Instant> = None;
    loop {
        let waited = tokio::select! {
            waited = next_notice(&settings.socket, position) => waited,
            () = tokio::time::sleep(SWEEP), if left => None,
        };
        if left {
            left = work(&settings, sweep_again).await.unwrap_or(true);
        }
        let Some((seen, notice)) = waited else {
            continue;
        };
        position = Some(seen);
        if !notice {
            continue;
        }
        let mut again = true;
        loop {
            let ready = rest.is_none_or(|until| Instant::now() >= until);
            let after = work(&settings, move |here, dir| offer(here, dir, ready)).await;
            match after {
                Some(After::Again(time)) if again => {
                    again = false;
                    tokio::time::sleep(time).await;
                }
                Some(After::Next) => {
                    again = true;
                    left = work(&settings, sweep_again).await.unwrap_or(true);
                }
                Some(After::Rest) => {
                    rest = Some(Instant::now() + REST);
                    left = work(&settings, sweep_again).await.unwrap_or(true);
                    break;
                }
                _ => break,
            }
        }
    }
}

/// Whether this machine is to offer itself. `None` after a failure, once it
/// is time to ask again.
async fn next_notice(socket: &Path, after: Option<Position>) -> Option<(Position, bool)> {
    let request = Request::NextRender { after };
    let answer = tokio::time::timeout(WAIT_LIMIT * 2, sync::ask(socket, &request)).await;
    if let Ok(Ok(Response::Changes { position, projects })) = answer {
        return Some((position, projects.is_none()));
    }
    tokio::time::sleep(WAIT_RETRY).await;
    None
}

/// Resolve, the disk and the network are slow: on another thread.
async fn work<T: Send + 'static>(
    settings: &Arc<Settings>,
    work: impl FnOnce(&mut dyn Station, &Path) -> T + Send + 'static,
) -> Option<T> {
    let settings = Arc::clone(settings);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let bridge = Box::new(ScriptBridge::new().ok()?);
        let desk = Workstation::new(settings.socket.clone(), settings.agent.clone(), bridge);
        let dir = settings.dir.clone();
        let mut here = Here {
            settings,
            desk,
            runtime,
            started: Instant::now(),
            needs_nobody: true,
            looked: None,
            held: None,
        };
        Some(work(&mut here, &dir))
    })
    .await
    .ok()
    .flatten()
}

/// The lease of a render, renewed beside the work.
struct Held {
    heard: Arc<Mutex<Heard>>,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Debug, Clone, Copy)]
struct Heard {
    /// When the server last agreed.
    at: Instant,
    lost: bool,
}

impl Heard {
    fn take(&mut self, reply: &Option<Reply>, now: Instant) {
        match reply {
            Some(Reply::Noted) => self.at = now,
            // Cancelled, gone elsewhere, or no longer allowed here.
            Some(Reply::Refused { .. }) => self.lost = true,
            _ => {}
        }
    }

    fn is_old(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.at) >= LEASE
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// This workstation.
struct Here {
    settings: Arc<Settings>,
    desk: Workstation,
    runtime: tokio::runtime::Handle,
    started: Instant,
    needs_nobody: bool,
    /// The last look for someone, and what it said: the OS may need a
    /// program for it.
    looked: Option<(Instant, bool)>,
    held: Option<Held>,
}

impl Here {
    fn ask(&self, request: &Request) -> Option<Response> {
        let asked = sync::ask(&self.settings.socket, request);
        self.runtime
            .block_on(async { tokio::time::timeout(RENEW_EVERY, asked).await })
            .ok()?
            .ok()
    }

    /// Runs `banc-agent project <command>` to its end, or until the work must
    /// stop. What it had started is finished or forgotten by the next one.
    fn project(
        &mut self,
        command: &[&str],
        name: &str,
        input: Option<Value>,
    ) -> Result<Vec<u8>, String> {
        let mut program = Command::new(&self.settings.agent);
        program
            .arg("--socket")
            .arg(&self.settings.socket)
            .arg("project")
            .args(command);
        // Without it, `sync` creates the Banc volume if it has to.
        if self.settings.other_volume || command != ["sync"] {
            program.arg("--volume").arg(&self.settings.volume);
        }
        program
            .args(["--", name])
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        banc_platform::process::without_console(&mut program);
        let mut child = program.spawn().map_err(|_| "agent_missing".to_owned())?;
        // It reads all of its input before it writes.
        if let (Some(mut stdin), Some(input)) = (child.stdin.take(), input) {
            let _ = stdin.write_all(input.to_string().as_bytes());
        }
        self.wait(child)
    }

    fn wait(&mut self, mut child: Child) -> Result<Vec<u8>, String> {
        let stdout = child.stdout.take();
        let reader = std::thread::spawn(move || {
            let mut output = Vec::new();
            if let Some(mut stdout) = stdout {
                let _ = stdout.read_to_end(&mut output);
            }
            output
        });
        while matches!(child.try_wait(), Ok(None)) {
            if self.halt().is_some() {
                let _ = child.kill();
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let _ = child.wait();
        reader.join().map_err(|_| "internal".to_owned())
    }

    /// The same, for the commands that give one object.
    fn listed<T: serde::de::DeserializeOwned>(
        &mut self,
        command: &str,
        name: &str,
        input: Value,
        wanted: &str,
    ) -> Result<T, String> {
        let output = self.project(&[command], name, Some(input))?;
        let found = crate::originals::read(&output, wanted)?;
        serde_json::from_value(found).map_err(|_| "bad_request".to_owned())
    }
}

impl Station for Here {
    fn bridge(&mut self) -> &mut dyn Bridge {
        self.desk.bridge.as_mut()
    }

    fn queue(&mut self, request: render::Request) -> Option<Reply> {
        let reply = match self.ask(&Request::Render { request }) {
            Some(Response::Render { reply }) => Some(reply),
            _ => None,
        };
        if let Some(held) = &self.held {
            let mut heard = held.heard.lock().unwrap_or_else(PoisonError::into_inner);
            heard.take(&reply, Instant::now());
        }
        reply
    }

    fn hold(&mut self, lease: Option<Lease>) {
        self.held = lease.map(|lease| {
            let heard = Arc::new(Mutex::new(Heard {
                at: Instant::now(),
                lost: false,
            }));
            let (socket, shared) = (self.settings.socket.clone(), Arc::clone(&heard));
            let task = self.runtime.spawn(async move {
                loop {
                    tokio::time::sleep(RENEW_EVERY).await;
                    let outcome = Outcome::Running;
                    let request = render::Request::Report { lease, outcome };
                    let request = Request::Render { request };
                    let asked = sync::ask(&socket, &request);
                    let reply = match tokio::time::timeout(RENEW_EVERY, asked).await {
                        Ok(Ok(Response::Render { reply })) => Some(reply),
                        _ => None,
                    };
                    let mut heard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                    heard.take(&reply, Instant::now());
                }
            });
            Held { heard, task }
        });
    }

    fn needs_nobody(&mut self, needed: bool) {
        self.needs_nobody = needed;
    }

    fn halt(&mut self) -> Option<Halt> {
        let now = Instant::now();
        let lost = self.held.as_ref().is_some_and(|held| {
            let heard = held.heard.lock().unwrap_or_else(PoisonError::into_inner);
            heard.lost || heard.is_old(now)
        });
        if lost {
            return Some(Halt::Lost);
        }
        if !self.needs_nobody {
            return None;
        }
        let recent = self
            .looked
            .filter(|(at, _)| now.saturating_duration_since(*at) < POLL);
        let alone = match recent {
            Some((_, alone)) => alone,
            None => self.unattended(),
        };
        self.looked = Some((recent.map_or(now, |(at, _)| at), alone));
        (!alone).then_some(Halt::Attended)
    }

    fn unattended(&mut self) -> bool {
        machine::is_unattended(UNATTENDED)
    }

    fn resolve_running(&mut self) -> Option<bool> {
        machine::resolve_state()
    }

    fn name(&mut self, project: i64) -> Result<Option<String>, String> {
        let projects = self
            .runtime
            .block_on(sync::projects(&self.settings.socket))
            .map_err(|_| "server_unreachable".to_owned())?;
        let mut projects = projects.into_iter();
        Ok(projects.find(|one| one.id == project).map(|one| one.name))
    }

    fn sync(&mut self, name: &str, files: &[String]) -> Result<(), String> {
        let output = if files.is_empty() {
            self.project(&["sync"], name, None)?
        } else {
            let files = Some(serde_json::json!(files));
            self.project(&["sync", "--listed"], name, files)?
        };
        sync::ended(&output)
    }

    fn fetch(&mut self, hash: Hash, to: &Path) -> Result<(), String> {
        self.desk.fetch(hash, to)
    }

    fn originals(&mut self, name: &str, paths: &[String]) -> Result<Originals, String> {
        self.listed("originals", name, serde_json::json!(paths), "plan")
    }

    fn export(
        &mut self,
        name: &str,
        file: &Path,
        timeline: &str,
    ) -> Result<consolidation::Outcome, String> {
        let item = crate::renders::Item {
            path: file.to_string_lossy().into_owned(),
            timeline: Some(timeline.to_owned()),
            // See `bring`.
            on_proxies: Some(0),
        };
        let found: Vec<Found> = self.listed("export", name, serde_json::json!([item]), "files")?;
        let first = found.into_iter().next();
        first
            .map(|found| found.outcome)
            .ok_or_else(|| "bad_request".to_owned())
    }

    fn ready(&mut self) -> Result<(), Blocked> {
        (self.settings.ready)(&|request| self.ask(request))
    }

    fn start_resolve(&mut self) -> Result<(), Blocked> {
        (self.settings.start)(&|request| self.ask(request))
    }

    fn output(&mut self) -> io::Result<PathBuf> {
        banc_platform::local_media::create(OUTPUT)
    }

    fn pause(&mut self, time: Duration) {
        std::thread::sleep(time);
    }

    fn now(&mut self) -> Duration {
        self.started.elapsed()
    }
}

#[cfg(test)]
#[path = "jobs_tests.rs"]
mod tests;
