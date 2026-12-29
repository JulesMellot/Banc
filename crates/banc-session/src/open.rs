//! `banc-session open`: "Ouvrir dans Resolve". Synchronizes the project,
//! starts Resolve if needed, opens the project in the team's library or
//! creates it there, and gives it its settings. The window runs it and shows
//! each state. Every wait has an end, and every refusal a reason.
//!
//! See `docs/projects.md` for what happens when two people do it at once.

pub mod existing;

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::Context;
use banc_platform::local_media;
use banc_platform::logging::capture;
use banc_platform::machine;
use banc_platform::paths::{self, Scope};
use banc_proto::hash::Hash;
use banc_proto::local::{AgentStatus, Request, Response, TunnelState};
use banc_proto::packages::Block;
use banc_proto::project::{
    self, provisional_name, valid_name, valid_path, Project, Reply, ResolveLink, ResolveProject,
    Version, LOCAL_DIR, RESOLVE_PROJECT,
};
use banc_proto::switchover::Step;
use banc_proto::template::Template;
use banc_resolve::bridge::{
    Bridge, BridgeError, Import, Imported, Join, Joining, Leave, Opening, Order, SettingOutcome,
    Settled, Setup, Target,
};
use banc_resolve::preferences::{Outcome, Preferences};
use banc_resolve::script::ScriptBridge;
use banc_resolve::settings::{self, Key, LocalFolders};
use banc_session::jobs::{Ask, Blocked};
use banc_session::versions;
use serde::{Deserialize, Serialize};

use crate::rushes::import;
use crate::{agent_program, ask_agent, library, preferences};

/// Time given to the agent to take the events before this program ends.
const REPORT_TIME: Duration = Duration::from_secs(2);
/// Between two looks at something that is about to change.
const POLL: Duration = Duration::from_secs(3);
/// For a Resolve that Banc started to appear among the programs.
const APPEARS: Duration = Duration::from_secs(60);
/// Then to be ready. Resolve starts slowly on a cold disk.
const STARTS: Duration = Duration::from_secs(240);
/// For a Resolve that was already open: it may have just been started.
const ANSWERS: Duration = Duration::from_secs(60);
/// While someone else creates the project.
const CREATED: Duration = Duration::from_secs(90);
/// While the session helper synchronizes the same project.
const SYNCING: Duration = Duration::from_secs(120);
/// Paths given to the window.
const MAX_SHOWN: usize = 5;

/// Where the opening is. The last one is `opened` or `blocked`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum State {
    Synchronizing {
        done: u64,
        total: u64,
    },
    StartingResolve,
    Connecting,
    /// Someone else is creating the project in Resolve.
    Waiting {
        by: String,
    },
    Opening,
    Opened {
        /// Its name in Resolve.
        name: String,
        created: bool,
        /// Settings that Resolve refused ([`settings::Key::code`]).
        refused: Vec<&'static str>,
        /// The settings could not be checked.
        unchecked: bool,
        /// Someone created the project at the same time. This one, made
        /// here, stays in the library under this name.
        duplicate: Option<String>,
        /// Folders left on another system's disk ([`Setup::keep`]).
        kept: Vec<&'static str>,
        /// The version it was made from, for a project that was archived.
        restored: Option<u32>,
    },
    /// `reason` is a key of the interface text, `detail` what goes with it:
    /// a code, names or paths.
    Blocked {
        reason: &'static str,
        detail: Vec<String>,
    },
}

fn blocked(reason: &'static str) -> State {
    let detail = Vec::new();
    State::Blocked { reason, detail }
}

fn blocked_by(reason: &'static str, detail: impl Into<String>) -> State {
    let detail = vec![detail.into()];
    State::Blocked { reason, detail }
}

/// What to do about the proxies and media that a person deleted here to free
/// some space: Resolve would show them offline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// Say so, and open nothing.
    Ask,
    Fetch,
    Leave,
}

/// What a synchronization left.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Synced {
    folder: PathBuf,
    /// Automatic files that did not arrive.
    missing: Vec<String>,
    /// How many were freed here, and are absent on purpose.
    freed: usize,
}

/// What the opening needs from the workstation, replaced in tests. The
/// errors are codes of the interface text.
trait Station {
    fn status(&mut self) -> Option<AgentStatus>;
    fn find(&mut self, name: &str) -> Result<Project, String>;
    fn server(&mut self, request: project::Request) -> Result<Reply, String>;
    /// `freed`: also fetches the proxies and media that were freed here.
    fn sync(
        &mut self,
        name: &str,
        freed: bool,
        say: &mut dyn FnMut(State),
    ) -> Result<Synced, String>;
    /// Whether a person chose to keep nothing of this project here.
    fn is_offloaded(&self, name: &str) -> bool;
    /// `None` when the OS cannot tell.
    fn resolve_running(&mut self) -> Option<bool>;
    fn start_resolve(&mut self) -> io::Result<()>;
    /// Whether the preferences wait for Resolve to close.
    fn settings_pending(&mut self) -> bool;
    fn library_answers(&mut self) -> bool;
    /// Folders on this workstation's own disk, created. The same path on
    /// every machine of an OS.
    fn local_folders(&mut self) -> io::Result<LocalFolders>;
    fn bridge(&mut self) -> &mut dyn Bridge;
    /// Gets a file of the team, to a place where there is none.
    fn fetch(&mut self, hash: Hash, to: &Path) -> Result<(), String>;
    fn pause(&mut self, time: Duration);
    /// Time since the program started.
    fn now(&mut self) -> Duration;
}

/// What must be right before this workstation renders for the team.
pub fn ready(ask: Ask<'_>) -> Result<(), Blocked> {
    gate_alone(&mut Here::new(ask)?).map_err(why)
}

/// Starts Resolve and selects the team's library, for a render that someone
/// asked. It is closed, and never started twice.
pub fn start(ask: Ask<'_>) -> Result<(), Blocked> {
    let busy = || why(blocked("already_opening"));
    let lock = lock().map_err(|_| busy())?;
    lock.try_lock().map_err(|_| busy())?;
    let mut here = Here::new(ask)?;
    // The files of the render may have taken hours to come.
    gate_alone(&mut here).map_err(why)?;
    if here.resolve_running() != Some(false) {
        return Err(why(blocked("project_open")));
    }
    reach_library(&mut here, false, &mut |_| {}).map_err(why)
}

fn why(state: State) -> Blocked {
    match state {
        State::Blocked { reason, detail } => Blocked {
            reason: reason.to_owned(),
            detail,
        },
        _ => Blocked {
            reason: "error".to_owned(),
            detail: vec!["internal".to_owned()],
        },
    }
}

/// One at a time: a second one could start Resolve twice.
fn lock() -> anyhow::Result<fs::File> {
    let dir = paths::state_dir(Scope::User)?;
    fs::create_dir_all(&dir).context("creating the data folder")?;
    fs::File::create(dir.join("open.lock")).context("creating the lock")
}

/// `banc-session open`: one state per line of JSON.
pub fn run(
    name: &str,
    agreed: bool,
    freed: Missing,
    events: capture::Receiver,
    socket: PathBuf,
    volume: Option<PathBuf>,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the runtime")?;
    let lock = lock()?;
    // The window may be gone: that is no reason to stop half way.
    let mut say = |state: State| {
        if let Ok(line) = serde_json::to_string(&state) {
            let mut stdout = io::stdout();
            let _ = writeln!(stdout, "{line}").and_then(|()| stdout.flush());
        }
    };
    let state = if lock.try_lock().is_ok() {
        let request = |request: &Request| runtime.block_on(ask_agent(&socket, request));
        let mut here = Here {
            ask: &request,
            socket: &socket,
            volume: volume.clone(),
            bridge: ScriptBridge::new()?,
            started: Instant::now(),
        };
        open(&mut here, name, agreed, freed, &mut say)
    } else {
        blocked("already_opening")
    };
    let is_open = matches!(state, State::Opened { .. });
    say(state);
    if is_open {
        let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
        import::start_for_opening(&socket, &volume, name);
    }

    // `forward` only returns when the program ends.
    if !events.is_empty() {
        let _ = runtime.block_on(async {
            tokio::time::timeout(REPORT_TIME, capture::forward(events, socket)).await
        });
    }
    Ok(())
}

fn open(
    here: &mut impl Station,
    name: &str,
    agreed: bool,
    freed: Missing,
    say: &mut dyn FnMut(State),
) -> State {
    let state = steps(here, name, agreed, freed, say).unwrap_or_else(|blocked| blocked);
    if let State::Blocked { reason, .. } = &state {
        tracing::info!(name: "resolve_project_blocked", fault = reason, "project not opened in Resolve: {reason}");
    }
    state
}

/// The error is what blocks.
fn steps(
    here: &mut impl Station,
    name: &str,
    agreed: bool,
    freed: Missing,
    say: &mut dyn FnMut(State),
) -> Result<State, State> {
    gate(here)?;
    let project = here.find(name).map_err(|code| blocked_by("error", code))?;
    // Nothing is fetched until the person comes back to it.
    if here.is_offloaded(&project.name) {
        return Err(blocked("project_offloaded"));
    }
    let synced = synchronize(here, &project.name, freed == Missing::Fetch, say)?;
    if here.is_offloaded(&project.name) {
        return Err(blocked("project_offloaded"));
    }
    if !synced.missing.is_empty() {
        return Err(State::Blocked {
            reason: "files_missing",
            detail: synced.missing,
        });
    }
    if synced.freed > 0 && freed != Missing::Leave {
        return Err(blocked_by("files_freed", synced.freed.to_string()));
    }
    // The synchronization may have taken hours.
    gate(here)?;
    reach_library(here, agreed, say)?;
    enter(here, &project, &synced.folder, None, agreed, say)
}

/// The same as [`gate`] for a Resolve that nobody asked for here. During a
/// change of version it stays closed: the one that upgrades the library needs
/// a person in front of it.
fn gate_alone(here: &mut impl Station) -> Result<(), State> {
    let status = gate(here)?;
    let step = status.packages.and_then(|report| report.switchover);
    match step.map(|change| change.step) {
        Some(Step::Open | Step::Upgrading) => Err(blocked("switchover_closing")),
        _ => Ok(()),
    }
}

/// What must be right on the workstation before anything is started.
fn gate(here: &mut impl Station) -> Result<AgentStatus, State> {
    let status = here
        .status()
        .ok_or_else(|| blocked_by("error", "agent_unreachable"))?;
    if !preferences::wanted(&status) {
        return Err(blocked_by("error", "not_enrolled"));
    }
    if status.inventory.resolve.is_none() {
        return Err(blocked("resolve_missing"));
    }
    match status.packages.as_ref().and_then(|report| report.block()) {
        Some(Block::ResolveVersion(required)) => {
            return Err(blocked_by("resolve_version", required.unwrap_or_default()))
        }
        Some(Block::Switchover(_, Some(machine))) => {
            return Err(blocked_by("switchover_turn", machine))
        }
        Some(Block::Switchover(Step::BackingUp, None)) => return Err(blocked("switchover_saving")),
        Some(Block::Switchover(..)) => return Err(blocked("switchover_closing")),
        Some(Block::Packages(detail)) => {
            let reason = "packages";
            return Err(State::Blocked { reason, detail });
        }
        None => {}
    }
    tunnel(status.tunnel)?;
    Ok(status)
}

/// The states of the tunnel that no wait can change.
fn tunnel(state: TunnelState) -> Result<(), State> {
    match state {
        TunnelState::Off | TunnelState::Unknown => Err(blocked("no_library")),
        TunnelState::PortTaken | TunnelState::PortFailed => Err(no_way(state)),
        _ => Ok(()),
    }
}

/// The library cannot be reached.
fn no_way(state: TunnelState) -> State {
    blocked_by(
        "library",
        match state {
            TunnelState::PortTaken => "port_taken",
            TunnelState::PortFailed => "port_failed",
            TunnelState::ServerUnreachable => "server_unreachable",
            TunnelState::Held => "held",
            _ => "database_unreachable",
        },
    )
}

fn synchronize(
    here: &mut impl Station,
    name: &str,
    freed: bool,
    say: &mut dyn FnMut(State),
) -> Result<Synced, State> {
    let start = here.now();
    say(State::Synchronizing { done: 0, total: 0 });
    loop {
        match here.sync(name, freed, say) {
            Ok(synced) => return Ok(synced),
            // The session helper is doing it.
            Err(code) if code == "project_syncing" && here.now() - start < SYNCING => {
                here.pause(POLL);
            }
            Err(code) => return Err(blocked_by("error", code)),
        }
    }
}

/// Resolve open, on the team's library. Starts it once at most.
fn reach_library(
    here: &mut impl Station,
    agreed: bool,
    say: &mut dyn FnMut(State),
) -> Result<(), State> {
    // In doubt, it is running: Banc never starts a second one.
    let started = here.resolve_running() == Some(false);
    if started {
        say(State::StartingResolve);
        if let Err(error) = here.start_resolve() {
            tracing::warn!(name: "resolve_start_failed", fault = "io", "starting Resolve: {error}");
            return Err(blocked("resolve_not_started"));
        }
        tracing::info!(name: "resolve_started", "Resolve started to open a project");
    }
    let limit = if started { STARTS } else { ANSWERS };
    let start = here.now();
    let mut seen = false;
    loop {
        let Some(waiting) = look(here, agreed, started)? else {
            return Ok(());
        };
        let spent = here.now() - start;
        if waiting == blocked("resolve_closed") {
            if !started || seen {
                return Err(waiting);
            }
            if spent >= APPEARS {
                return Err(blocked("resolve_not_started"));
            }
        } else {
            if !seen {
                say(State::Connecting);
            }
            seen = true;
        }
        if spent >= limit {
            return Err(waiting);
        }
        here.pause(POLL);
    }
}

/// `None` once Resolve is on the library. Otherwise what is still missing,
/// which a wait may bring. The error is what a wait cannot change.
fn look(here: &mut impl Station, agreed: bool, started: bool) -> Result<Option<State>, State> {
    if here.resolve_running() == Some(false) {
        return Ok(Some(blocked("resolve_closed")));
    }
    let Some(status) = here.status() else {
        return Ok(Some(blocked_by("error", "agent_unreachable")));
    };
    tunnel(status.tunnel)?;
    // Resolve would freeze on a library that does not answer. The agent
    // opens the tunnel a few seconds after Resolve starts.
    if status.tunnel == TunnelState::WaitingForResolve || !here.library_answers() {
        let state = here.status().map_or(status.tunnel, |status| status.tunnel);
        return Ok(Some(no_way(state)));
    }
    let how = if agreed {
        Join::CloseProject
    } else {
        Join::WhenIdle
    };
    Err(match here.bridge().join(&library::wanted(), how) {
        Ok(Joining::Joined) => return Ok(None),
        Ok(Joining::NotDeclared) => blocked("library_not_declared"),
        Ok(Joining::Unrecognized) => blocked("library_unrecognized"),
        Ok(Joining::NotSelected) => blocked("library_not_selected"),
        Ok(Joining::ProjectOpen) => blocked("project_open"),
        Ok(Joining::ProjectNotSaved) => blocked("project_not_saved"),
        Err(BridgeError::ResolveClosed) => return Ok(Some(blocked("resolve_closed"))),
        // The same silence while Resolve starts.
        Err(BridgeError::ScriptingDisabled) => {
            let pending = here.settings_pending();
            return Ok(Some(blocked(if pending {
                "settings_pending"
            } else {
                "scripting_disabled"
            })));
        }
        Err(BridgeError::Refused(_)) => return Ok(Some(blocked("resolve_busy"))),
        Err(BridgeError::DialogOpen) => return Ok(Some(blocked("resolve_dialog"))),
        Err(BridgeError::TimedOut(_)) if started => return Ok(Some(blocked("resolve_busy"))),
        Err(error) => failed(&error),
    })
}

fn failed(error: &BridgeError) -> State {
    blocked(match error {
        BridgeError::ResolveClosed => "resolve_closed",
        BridgeError::ScriptingDisabled => "scripting_disabled",
        BridgeError::PythonMissing(_) => "python_missing",
        BridgeError::Rendering => "resolve_rendering",
        BridgeError::DialogOpen => "resolve_dialog",
        BridgeError::Refused(_) | BridgeError::TimedOut(_) => "resolve_busy",
        BridgeError::Failed(_) => "bridge_failed",
    })
}

/// The project of Resolve as this workstation knows it, in `.banc/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    #[serde(flatten)]
    project: ResolveProject,
    /// The team knows it. Otherwise it was created here, and the server did
    /// not hear of it: the next opening must not create a second one.
    shared: bool,
}

impl Record {
    fn load(file: &Path) -> Option<Self> {
        let record: Self = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
        record.project.is_valid().then_some(record)
    }

    fn save(&self, file: &Path) -> io::Result<()> {
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        let temporary = file.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec(self)?)?;
        fs::rename(temporary, file)
    }
}

/// Opens the project of Resolve that the team uses, or creates it: from
/// `adopted` if there is one, the copy of a project begun without Banc.
fn enter(
    here: &mut impl Station,
    project: &Project,
    folder: &Path,
    mut adopted: Option<&mut existing::Adopted>,
    agreed: bool,
    say: &mut dyn FnMut(State),
) -> Result<State, State> {
    let file = folder.join(LOCAL_DIR).join(RESOLVE_PROJECT);
    let provisional = provisional_name(&project.name, &project.uid);
    let mut leave = if agreed { Leave::Agreed } else { Leave::Never };
    let mut duplicate = None;
    let mut restored = None;
    // Once more after a project deleted in Resolve, and after one that
    // someone else recorded first.
    for _ in 0..3 {
        let (link, template) = turn(here, project.id, say)?;
        if let (ResolveLink::Linked { project }, Some(_)) = (&link, &adopted) {
            // Someone else gave this one to the team first.
            if Record::load(&file).is_none_or(|record| record.project.id != project.id) {
                return Err(blocked_by("existing_taken", &project.name));
            }
        }
        let (target, linked) = match link {
            ResolveLink::Linked { project } => (Some(project), true),
            link => {
                let pending = Record::load(&file).filter(|record| !record.shared);
                match (&pending, link, &mut adopted) {
                    (None, ResolveLink::Restore { version }, _) => {
                        say(State::Opening);
                        bring_back(here, folder, &provisional, &version)?;
                        restored = Some(version.number);
                    }
                    (None, ResolveLink::Create, Some(adopted)) => {
                        say(State::Opening);
                        adopted.import(here, &provisional)?;
                    }
                    _ => {}
                }
                (pending.map(|record| record.project), false)
            }
        };
        let order = Order {
            library: library::wanted(),
            target: match target.clone() {
                Some(ResolveProject { id, name }) => Target::Known { id, name },
                None => Target::New {
                    name: provisional.clone(),
                },
            },
            leave: leave.clone(),
        };
        say(State::Opening);
        let opening = here.bridge().open(&order).map_err(|error| match error {
            // What Resolve does with a project open elsewhere, when the
            // collaboration is off: a dialog, and no answer.
            BridgeError::TimedOut(_) | BridgeError::DialogOpen => {
                in_use(here, project.id).unwrap_or_else(|| failed(&error))
            }
            _ => failed(&error),
        })?;
        let (opened, created) = match opening {
            Opening::Opened { project, created } => (project, created),
            Opening::OtherLibrary => return Err(blocked("library_not_selected")),
            Opening::ProjectOpen => return Err(blocked("project_open")),
            Opening::ProjectNotSaved => return Err(blocked("project_not_saved")),
            Opening::NotLoaded => {
                if let Some(who) = in_use(here, project.id) {
                    return Err(who);
                }
                let name = target.map_or(provisional, |project| project.name);
                return Err(blocked_by("not_loaded", name));
            }
            Opening::NotFound if !linked => {
                // Created here, never shared, and deleted since.
                forget(&file);
                continue;
            }
            Opening::NotFound => {
                let name = target.map_or(provisional, |project| project.name);
                return Err(blocked_by("not_found", name));
            }
        };
        let resolve = ResolveProject {
            id: opened.id,
            name: opened.name,
        };
        // Before the server hears of it: this program may be stopped.
        remember(&file, &resolve, linked);
        if !linked {
            let kept = share(here, project.id, &resolve)?;
            if kept.id != resolve.id {
                tracing::warn!(name: "resolve_project_duplicate", number = project.id, "project {} was created twice in Resolve: the first one is kept", project.id);
                forget(&file);
                if created {
                    leave = Leave::Only { id: resolve.id };
                }
                duplicate = Some(resolve.name);
                continue;
            }
            remember(&file, &resolve, true);
        }
        // Said before the settings: of two people opening it at the same
        // time, one at least sees the other.
        let request = project::Request::Present {
            resolve: Some(resolve.id.clone()),
            library: None,
        };
        let alone = others(here, project.id, request).is_some_and(|people| people.is_empty());
        let setup = Setup {
            imported: restored.is_some() || adopted.is_some(),
            first: template
                .as_ref()
                .map(settings::of_template)
                .unwrap_or_default(),
            keep: kept_folders(alone),
            library: library::wanted(),
            project: resolve.id.clone(),
            provisional: provisional.clone(),
            name: project.name.clone(),
            always: Vec::new(),
        };
        let ready = set_up(here, project, folder, setup);
        let unchecked = ready.is_none();
        let Ready {
            name,
            refused,
            kept,
        } = ready.unwrap_or_else(|| Ready {
            name: resolve.name.clone(),
            ..Ready::default()
        });
        let current = ResolveProject {
            id: resolve.id,
            name,
        };
        // Set up just now, or renamed in Resolve. The next opening tells the
        // server again if it does not hear it.
        if linked && target.as_ref() != Some(&current) || current.name != resolve.name {
            let _ = share(here, project.id, &current);
            remember(&file, &current, true);
        }
        versions::opened(folder, &current.name);
        tracing::info!(name: "resolve_project_opened", number = project.id, "project {} opened in Resolve", project.id);
        return Ok(State::Opened {
            name: current.name,
            created,
            unchecked,
            refused,
            duplicate,
            kept,
            restored,
        });
    }
    Err(blocked("resolve_busy"))
}

/// Who has a project that Resolve did not open. `None` if nobody is known to.
fn in_use(here: &mut impl Station, project: i64) -> Option<State> {
    let people = others(here, project, project::Request::Presence);
    let detail = people.filter(|people| !people.is_empty())?;
    let reason = "in_use";
    Some(State::Blocked { reason, detail })
}

/// Puts an archived project back in the library, from its last version and
/// under its provisional name. If a project has that name already, an earlier
/// opening was cut after this: it is the one to open.
fn bring_back(
    here: &mut impl Station,
    folder: &Path,
    provisional: &str,
    version: &Version,
) -> Result<(), State> {
    let error = |code: String| blocked_by("error", code);
    let disk = |_: io::Error| error("project_disk".to_owned());
    let file = folder.join(LOCAL_DIR).join("reopen.drp");
    match fs::remove_file(&file) {
        Err(missing) if missing.kind() == io::ErrorKind::NotFound => {}
        removed => removed.map_err(disk)?,
    }
    here.fetch(version.hash, &file)
        .map_err(|_| blocked("version_not_received"))?;
    let imported = if Hash::of(&fs::read(&file).map_err(disk)?) == version.hash {
        here.bridge().import(&Import {
            library: library::wanted(),
            file: file.clone(),
            names: vec![provisional.to_owned()],
        })
    } else {
        let _ = fs::remove_file(&file);
        return Err(blocked("version_damaged"));
    };
    let _ = fs::remove_file(&file);
    match imported.map_err(|error| failed(&error))? {
        Imported::Imported { name } if name == provisional => Ok(()),
        Imported::NoName => Ok(()),
        Imported::OtherLibrary => Err(blocked("library_not_selected")),
        // Under a name that Banc did not choose, it could not be found again.
        Imported::Imported { .. } | Imported::NotImported => Err(blocked("not_imported")),
    }
}

/// This machine's turn: what to open, or the right to create it.
fn turn(
    here: &mut impl Station,
    project: i64,
    say: &mut dyn FnMut(State),
) -> Result<(ResolveLink, Option<Template>), State> {
    let start = here.now();
    let mut said = false;
    loop {
        let reply = here
            .server(project::Request::OpenInResolve { project })
            .map_err(|code| blocked_by("error", code))?;
        let Reply::Resolve { link, template } = reply else {
            return Err(blocked_by("error", "bad_request"));
        };
        let ResolveLink::Creating { by } = link else {
            if matches!(&link, ResolveLink::Linked { project } if !project.is_valid()) {
                return Err(blocked_by("error", "bad_request"));
            }
            return Ok((link, template));
        };
        if here.now() - start >= CREATED {
            return Err(blocked_by("being_created", by));
        }
        if !said {
            say(State::Waiting { by });
            said = true;
        }
        here.pause(POLL);
    }
}

/// Tells the server, which answers with the project the team keeps.
fn share(
    here: &mut impl Station,
    project: i64,
    resolve: &ResolveProject,
) -> Result<ResolveProject, State> {
    let resolve = resolve.clone();
    match here.server(project::Request::LinkResolve { project, resolve }) {
        Ok(Reply::Resolve {
            link: ResolveLink::Linked { project },
            ..
        }) if project.is_valid() => Ok(project),
        Ok(_) => Err(blocked_by("not_shared", "bad_request")),
        Err(code) => Err(blocked_by("not_shared", code)),
    }
}

fn remember(file: &Path, project: &ResolveProject, shared: bool) {
    let project = project.clone();
    if let Err(error) = (Record { project, shared }).save(file) {
        // The provisional name finds the project again without it.
        tracing::warn!(name: "storage_failed", fault = "io", "remembering the project of Resolve: {error}");
    }
}

fn forget(file: &Path) {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            tracing::warn!(name: "storage_failed", fault = "io", "forgetting the project of Resolve: {error}");
        }
        _ => {}
    }
}

/// The other people who have the project open. `None` if nobody can tell: the
/// server is older, or cannot be reached.
fn others(here: &mut impl Station, project: i64, request: project::Request) -> Option<Vec<String>> {
    let me = here.status()?.enrollment?.machine_id;
    let Ok(Reply::Presence { present, .. }) = here.server(request) else {
        return None;
    };
    let mut people: Vec<_> = present
        .into_iter()
        .filter(|one| one.project == project && one.machine_id != me)
        .map(|one| one.user)
        .collect();
    people.sort_unstable();
    people.dedup();
    Some(people)
}

/// The folders that stay where another system put them. Emptying a gallery
/// cannot be undone from here, so the stills always do. The cache is only
/// computed again: it comes to this workstation when nobody else needs it.
fn kept_folders(alone: bool) -> Vec<Key> {
    if alone {
        vec![Key::StillsFolder]
    } else {
        vec![Key::StillsFolder, Key::CacheFolder]
    }
}

#[derive(Default)]
struct Ready {
    /// The project's name now.
    name: String,
    /// The settings that Resolve refused, then those left as they were.
    refused: Vec<&'static str>,
    kept: Vec<&'static str>,
}

/// `None` if they could not be checked: the project is open all the same.
fn set_up(
    here: &mut impl Station,
    project: &Project,
    folder: &Path,
    setup: Setup,
) -> Option<Ready> {
    let local = here
        .local_folders()
        .map_err(|error| {
            tracing::warn!(name: "storage_failed", fault = "io", "creating Resolve's local folders: {error}");
        })
        .ok()?;
    let setup = Setup {
        always: settings::folders(folder, project.layout, &local),
        ..setup
    };
    let settled = here.bridge().set_up(&setup);
    let Ok(Settled::Done { name, settings }) = settled else {
        tracing::warn!(name: "resolve_setting_refused", number = project.id, "settings of project {} not checked: {settled:?}", project.id);
        return None;
    };
    let mut refused = Vec::new();
    let mut kept = Vec::new();
    for setting in settings {
        if setting.outcome == SettingOutcome::Kept {
            kept.push(setting.key.code());
        }
        if setting.outcome != SettingOutcome::Refused {
            continue;
        }
        tracing::warn!(name: "resolve_setting_refused", number = project.id, "Resolve refused {} for project {}", setting.key.name(), project.id);
        if !refused.contains(&setting.key.code()) {
            refused.push(setting.key.code());
        }
    }
    Some(Ready {
        name,
        refused,
        kept,
    })
}

/// This workstation.
struct Here<'a> {
    ask: Ask<'a>,
    socket: &'a Path,
    volume: Option<PathBuf>,
    bridge: ScriptBridge,
    started: Instant,
}

impl<'a> Here<'a> {
    /// For what synchronizes nothing.
    fn new(ask: Ask<'a>) -> Result<Self, Blocked> {
        let bridge = ScriptBridge::new().map_err(|_| why(blocked("bridge_failed")))?;
        Ok(Self {
            ask,
            socket: Path::new(""),
            volume: None,
            bridge,
            started: Instant::now(),
        })
    }
}

/// The lines of `banc-agent project sync`.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    Progress {
        progress: Progress,
    },
    Done {
        report: Report,
    },
    Error {
        code: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Progress {
    done: u64,
    total: u64,
}

#[derive(Deserialize)]
struct Report {
    folder: PathBuf,
    issues: Vec<Issue>,
    #[serde(default)]
    freed: usize,
}

#[derive(Deserialize)]
struct Issue {
    path: String,
    kind: String,
}

/// A file that could not be published, or whose older version is here, does
/// not keep the project closed: only what Resolve would show offline does.
fn read_sync(output: impl BufRead, say: &mut dyn FnMut(State)) -> Result<Synced, String> {
    for line in output.lines().map_while(Result::ok) {
        match serde_json::from_str(&line) {
            Ok(Line::Progress { progress }) => {
                let Progress { done, total } = progress;
                say(State::Synchronizing { done, total });
            }
            Ok(Line::Done { report }) => {
                let (folder, freed) = (report.folder, report.freed);
                let missing = report
                    .issues
                    .into_iter()
                    .filter(|issue| issue.kind == "failed" && valid_path(&issue.path))
                    .map(|issue| issue.path)
                    .filter(|path| !folder.join(path).exists())
                    .take(MAX_SHOWN)
                    .collect();
                return Ok(Synced {
                    folder,
                    missing,
                    freed,
                });
            }
            Ok(Line::Error { code }) => return Err(code),
            Ok(Line::Other) | Err(_) => {}
        }
    }
    Err("internal".to_owned())
}

/// Reads the choice of [`project::Keep`] made here. The default is not
/// written, and what cannot be read is no choice.
fn keeps_nothing(volume: &Path, name: &str) -> bool {
    let choice = volume.join(name).join(LOCAL_DIR).join(project::KEEP);
    valid_name(name)
        && fs::read(choice)
            .ok()
            .and_then(|json| serde_json::from_slice::<project::Choice>(&json).ok())
            .is_some_and(|choice| choice.keep == project::Keep::Nothing)
}

impl Station for Here<'_> {
    fn status(&mut self) -> Option<AgentStatus> {
        match (self.ask)(&Request::Status) {
            Some(Response::Status(status)) => Some(status),
            _ => None,
        }
    }

    fn find(&mut self, name: &str) -> Result<Project, String> {
        let mut after = 0;
        loop {
            let request = project::Request::List {
                after,
                numbered: true,
            };
            let Reply::Projects { projects, .. } = self.server(request)? else {
                return Err("bad_request".to_owned());
            };
            // Also ends on a server that would repeat itself.
            if projects.first().is_none_or(|project| project.id <= after) {
                return Err("project_unknown".to_owned());
            }
            for project in projects {
                after = after.max(project.id);
                // The name comes from the server, and is a folder here.
                if project.name.to_lowercase() == name.to_lowercase() && valid_name(&project.name) {
                    return Ok(project);
                }
            }
        }
    }

    fn server(&mut self, request: project::Request) -> Result<Reply, String> {
        let request = Request::Project { request };
        match (self.ask)(&request) {
            Some(Response::Project {
                reply: Reply::Refused { reason },
            }) => Err(versions::refused(reason).to_owned()),
            Some(Response::Project { reply }) => Ok(reply),
            Some(Response::Error { code, .. }) => Err(code),
            Some(_) => Err("bad_request".to_owned()),
            None => Err("agent_unreachable".to_owned()),
        }
    }

    fn sync(
        &mut self,
        name: &str,
        freed: bool,
        say: &mut dyn FnMut(State),
    ) -> Result<Synced, String> {
        let mut command = Command::new(agent_program());
        command
            .arg("--socket")
            .arg(self.socket)
            .args(["project", "sync"]);
        if freed {
            command.arg("--freed");
        }
        if let Some(volume) = &self.volume {
            command.arg("--volume").arg(volume);
        }
        command
            .args(["--", name])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        banc_platform::process::without_console(&mut command);
        let mut child = command.spawn().map_err(|_| "agent_missing".to_owned())?;
        let synced = match child.stdout.take() {
            Some(output) => read_sync(BufReader::new(output), say),
            None => Err("internal".to_owned()),
        };
        let _ = child.wait();
        synced
    }

    fn is_offloaded(&self, name: &str) -> bool {
        let volume = self.volume.as_deref();
        keeps_nothing(volume.unwrap_or(banc_platform::volume::path()), name)
    }

    fn resolve_running(&mut self) -> Option<bool> {
        machine::resolve_state()
    }

    fn start_resolve(&mut self) -> io::Result<()> {
        machine::start_resolve()
    }

    fn settings_pending(&mut self) -> bool {
        Preferences::new().is_ok_and(|preferences| preferences.check() == Outcome::ResolveOpen)
    }

    fn library_answers(&mut self) -> bool {
        library::answers()
    }

    fn local_folders(&mut self) -> io::Result<LocalFolders> {
        Ok(LocalFolders {
            cache: local_media::create("cache")?,
            stills: local_media::create("stills")?,
        })
    }

    fn bridge(&mut self) -> &mut dyn Bridge {
        &mut self.bridge
    }

    fn fetch(&mut self, hash: Hash, to: &Path) -> Result<(), String> {
        versions::fetch(&agent_program(), self.socket, hash, to)
    }

    fn pause(&mut self, time: Duration) {
        std::thread::sleep(time);
    }

    fn now(&mut self) -> Duration {
        self.started.elapsed()
    }
}

#[cfg(test)]
#[path = "open_tests.rs"]
mod tests;
