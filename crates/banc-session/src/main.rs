//! Banc session helper: system tray icon and Resolve bridge.
//!
//! The tray icon, with the agent's state and a way to open the window, and
//! what runs behind it during the whole session. `bridge-check` tries the
//! bridge to Resolve by hand.

// Without it, Windows opens a black console at every login. Debug builds
// have it too, so that the tests run the program that is shipped.
#![windows_subsystem = "windows"]

mod args;
mod bridge_check;
mod library;
mod open;
mod preferences;
mod text;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use anyhow::Context;
use banc_platform::logging::{capture, LogConfig};
use banc_platform::notify::Shown;
use banc_platform::paths::{self, Scope};
use banc_platform::tray::{self, Tray, TrayError};
use banc_proto::control;
use banc_proto::diagnostics::Component;
use banc_proto::local::{AgentStatus, Request, Response};
use banc_proto::news::{self, Event};

use banc_resolve::script::ScriptBridge;
use banc_session::ask;
use banc_session::consolidation;
use banc_session::jobs;
use banc_session::notify;
use banc_session::originals;
use banc_session::presence;
use banc_session::renders;
use banc_session::review;
use banc_session::rushes;
use banc_session::sync::{self, Conflicts};
use banc_session::versions::{self, Workstation};

use crate::text::Text;

const NAME: &str = env!("CARGO_PKG_NAME");
const VERSION: &str = banc_proto::VERSION;
/// How often the icon asks the agent for its state.
const REFRESH: Duration = Duration::from_secs(60);
/// How long a new helper waits for the previous one to end.
const LOCK_WAIT: Duration = Duration::from_secs(5);
/// Time given to the agent to take the events before this program ends.
const REPORT_TIME: Duration = Duration::from_secs(2);
/// The tray icon, 32×32 RGBA.
static ICON: &[u8] = include_bytes!("../icons/tray-32.rgba");
/// Its bare shape, for the menu bar of macOS.
static ICON_MASK: &[u8] = include_bytes!("../icons/tray-mask-32.rgba");

/// What the program does instead of staying in the session.
enum Task {
    AskRender {
        name: String,
        wish: Option<ask::Wish>,
    },
    BridgeCheck,
    Consolidation {
        name: String,
        step: consolidation::Step,
    },
    Existing {
        name: String,
        agreed: bool,
        step: open::existing::Step,
    },
    Library(library::Step),
    Open {
        name: String,
        agreed: bool,
        freed: open::Missing,
    },
    Originals {
        name: String,
    },
    Preferences {
        confirm: bool,
    },
    Renders {
        name: String,
    },
    Review {
        name: String,
        step: review::Step,
    },
    Rushes {
        name: String,
        step: rushes::Step,
    },
    Versions {
        name: String,
        step: versions::Step,
    },
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            // The logs are not necessarily open: the error also goes to
            // standard error, which the service manager reads.
            tracing::error!(name: "stopped_on_error", "stopped on error: {error:#}");
            let _ = writeln!(std::io::stderr(), "{NAME}: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<ExitCode> {
    // Before an update can move this program.
    let _ = banc_platform::process::program();
    // Started at login, it has no argument: it must not die with a terminal.
    if std::env::args_os().len() > 1 {
        banc_platform::process::use_parent_terminal();
    }
    // `lexopt` repeats the message in the error's cause: keep only the
    // text.
    let command = args::parse(lexopt::Parser::from_env()).map_err(|e| anyhow::anyhow!("{e}"))?;
    let (options, task) = match command {
        args::Command::Run(options) => (options, None),
        args::Command::AskRender {
            options,
            name,
            wish,
        } => (options, Some(Task::AskRender { name, wish })),
        args::Command::BridgeCheck(options) => (options, Some(Task::BridgeCheck)),
        args::Command::Consolidation {
            options,
            name,
            step,
        } => (options, Some(Task::Consolidation { name, step })),
        args::Command::Existing {
            options,
            name,
            agreed,
            step,
        } => (options, Some(Task::Existing { name, agreed, step })),
        args::Command::Library { options, step } => (options, Some(Task::Library(step))),
        args::Command::Open {
            options,
            name,
            agreed,
            freed,
        } => {
            let task = Task::Open {
                name,
                agreed,
                freed,
            };
            (options, Some(task))
        }
        args::Command::Originals { options, name } => (options, Some(Task::Originals { name })),
        args::Command::Preferences { options, confirm } => {
            (options, Some(Task::Preferences { confirm }))
        }
        args::Command::Renders { options, name } => (options, Some(Task::Renders { name })),
        args::Command::Review {
            options,
            name,
            step,
        } => (options, Some(Task::Review { name, step })),
        args::Command::Rushes {
            options,
            name,
            step,
        } => (options, Some(Task::Rushes { name, step })),
        args::Command::Versions {
            options,
            name,
            step,
        } => (options, Some(Task::Versions { name, step })),
        args::Command::Help => return print(args::HELP),
        args::Command::Version => return print(&format!("{NAME} {VERSION}\n")),
    };

    let log_dir = match options.log_dir {
        Some(dir) => dir,
        None => paths::log_dir(Scope::User)?,
    };
    let mut log = LogConfig::new(log_dir, NAME);
    log.stderr = options.stderr;
    let (tx, rx) = capture::channel();
    let _log_guard = capture::init(&log, Component::Session, tx)?;
    let socket = options.socket.unwrap_or_else(paths::agent_socket);
    // Next to the running session helper, not instead of it.
    match task {
        Some(Task::AskRender { name, wish }) => {
            ask_render(name, wish, rx, socket, options.volume)?;
            return Ok(ExitCode::SUCCESS);
        }
        Some(Task::BridgeCheck) => {
            let succeeded = bridge_check::run(rx, socket)?;
            return Ok(ExitCode::from(u8::from(!succeeded)));
        }
        Some(Task::Consolidation { name, step }) => {
            let answer = consolidation(&name, step, &socket, options.volume)?;
            return print(&format!("{}\n", serde_json::to_string(&answer)?));
        }
        Some(Task::Existing { name, agreed, step }) => {
            let settings = consolidation_settings()?;
            open::existing::run(&name, step, agreed, settings, rx, socket, options.volume)?;
            return Ok(ExitCode::SUCCESS);
        }
        Some(Task::Library(step)) => {
            library::run(step, rx, socket)?;
            return Ok(ExitCode::SUCCESS);
        }
        Some(Task::Open {
            name,
            agreed,
            freed,
        }) => {
            open::run(&name, agreed, freed, rx, socket, options.volume)?;
            return Ok(ExitCode::SUCCESS);
        }
        Some(Task::Originals { name }) => {
            let answer = timeline_originals(&name, socket, options.volume)?;
            return print(&format!("{}\n", serde_json::to_string(&answer)?));
        }
        Some(Task::Preferences { confirm }) => {
            preferences::run(confirm, rx, socket)?;
            return Ok(ExitCode::SUCCESS);
        }
        Some(Task::Renders { name }) => {
            let volume = options.volume;
            let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
            let renders = renders::list(&volume, &name);
            return print(&format!("{}\n", serde_json::to_string(&renders)?));
        }
        Some(Task::Review { name, step }) => {
            comments(name, step, rx, socket, options.volume)?;
            return Ok(ExitCode::SUCCESS);
        }
        Some(Task::Rushes { name, step }) => {
            rushes(name, step, rx, socket, options.volume)?;
            return Ok(ExitCode::SUCCESS);
        }
        Some(Task::Versions { name, step }) => {
            versions(name, step, rx, socket, options.volume)?;
            return Ok(ExitCode::SUCCESS);
        }
        None => {}
    }
    let Some(_instance) = single_instance()? else {
        tracing::debug!(name: "session_running", "the session helper is already running");
        return Ok(ExitCode::SUCCESS);
    };
    tracing::info!(name: "started", version = VERSION, "session helper started");

    let conflicts = Conflicts::default();
    let synchronization = sync::Settings::new(
        socket.clone(),
        options.volume,
        agent_program(),
        conflicts.clone(),
    );
    let target = socket.clone();
    let (agent, open) = (socket.clone(), synchronization.open.subscribe());
    let volume = synchronization.volume.clone();
    let settings = consolidation_settings()?;
    let renders = jobs::Settings {
        socket: socket.clone(),
        volume: volume.clone(),
        other_volume: synchronization.other_volume,
        agent: agent_program(),
        dir: paths::state_dir(Scope::User)?,
        ready: Arc::new(open::ready),
        start: Arc::new(open::start),
    };
    let kept: Arc<Mutex<Vec<Event>>> = Arc::default();
    let (teller, told) = notify::channel();
    let notifications = notify::Settings {
        socket: socket.clone(),
        volume: volume.clone(),
        agent: agent_program(),
        dir: paths::state_dir(Scope::User)?,
        conflicts: conflicts.clone(),
        say: say(Arc::clone(&kept)),
        times: notify::Times::default(),
    };
    std::thread::Builder::new()
        .name("background".into())
        .spawn(move || {
            if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                // They wait nearly all the time: one thread for all.
                runtime.block_on(async {
                    tokio::join!(
                        capture::forward(rx, target),
                        banc_platform::language::listen(),
                        sync::run(synchronization),
                        presence::run(agent, volume, agent_program(), settings, open, teller),
                        notify::run(notifications, told),
                        jobs::run(renders),
                    )
                });
            }
        })?;
    let text = Text::load();
    let icon = Tray {
        icon_rgba: ICON.to_vec(),
        mask_rgba: ICON_MASK.to_vec(),
        icon_size: 32,
        open_label: text.get("tray.open"),
        quit_label: text.get("tray.quit"),
    };
    let started_from = program_date();
    let preference_checks = Arc::new(Mutex::new(preferences::Checks::default()));
    let (seen, read) = (conflicts.clone(), Arc::clone(&kept));
    let mut command_told = false;
    let status = move || {
        restart_if_updated(started_from);
        command_told = command_told || announce_command();
        let socket = socket.clone();
        let text = Text::load();
        let checks = Arc::clone(&preference_checks);
        let conflict = text.conflict(&conflicts.waiting());
        let told = kept
            .lock()
            .ok()
            .and_then(|events| news::sum_up(&events, text.0));
        async move {
            // Asked in any case: the agent counts on it to notice that its
            // program was replaced.
            let status = agent_status(&socket).await;
            // As soon as the machine is known to be in a team.
            let member = status.as_ref().filter(|status| preferences::wanted(status));
            if let (Some(status), Ok(mut checks)) = (member, checks.lock()) {
                if checks.is_due(status) {
                    preferences::start();
                }
            }
            let state = conflict.unwrap_or_else(|| text.status(status.as_ref()));
            match told {
                Some(notice) if state.notice.is_none() => text.told(&notice),
                _ => state,
            }
        }
    };
    let open = move || {
        // The window shows them.
        seen.clear();
        if let Ok(mut kept) = read.lock() {
            kept.clear();
        }
        open_window();
    };
    match tray::run(icon, REFRESH, status, open) {
        Ok(()) => {}
        Err(TrayError::Unsupported) => {
            tracing::info!(name: "tray_unavailable", "no tray icon on this system, waiting for the end of the session");
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .context("starting the runtime")?;
            runtime
                .block_on(banc_platform::signal::shutdown())
                .context("waiting for the shutdown signal")?;
        }
        Err(error) => return Err(error.into()),
    }
    tracing::info!(name: "stopped", "session helper stopped");
    Ok(ExitCode::SUCCESS)
}

/// Shows events as one notification of the system. What the system may have
/// dropped stays on the tray icon until someone opens the window.
fn say(kept: Arc<Mutex<Vec<Event>>>) -> notify::Say {
    Arc::new(move |events| {
        let text = Text::load();
        let Some(notice) = news::sum_up(events, text.0) else {
            return;
        };
        match banc_platform::notify::show(&notice.title, &notice.text) {
            Ok(Shown::Yes) => return,
            Ok(Shown::Unknown) => {}
            Err(error) => {
                tracing::warn!(name: "notification_failed", "showing a notification: {error}");
            }
        }
        if let Ok(mut kept) = kept.lock() {
            *kept = events.to_vec();
        }
    })
}

/// Those of this workstation, for every project.
fn consolidation_settings() -> anyhow::Result<PathBuf> {
    Ok(paths::state_dir(Scope::User)?.join("consolidation.json"))
}

/// The files imported from elsewhere into a project.
fn consolidation(
    name: &str,
    step: consolidation::Step,
    socket: &std::path::Path,
    volume: Option<PathBuf>,
) -> anyhow::Result<consolidation::Answer> {
    if volume.is_none() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context("starting the runtime")?;
        let status = runtime.block_on(agent_status(socket));
        if let Some(answer) = status.and_then(|s| consolidation::unplugged(s.volume.state)) {
            return Ok(answer);
        }
    }
    let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
    let settings = consolidation_settings()?;
    Ok(consolidation::answer(&settings, &volume, name, step))
}

/// The originals of the timeline open in Resolve.
fn timeline_originals(
    name: &str,
    socket: PathBuf,
    volume: Option<PathBuf>,
) -> anyhow::Result<originals::Answer> {
    if volume.is_none() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context("starting the runtime")?;
        let status = runtime.block_on(agent_status(&socket));
        if let Some(answer) = status.and_then(|s| originals::unplugged(s.volume.state)) {
            return Ok(answer);
        }
    }
    let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
    let mut desk = originals::Workstation {
        socket,
        agent: agent_program(),
        bridge: ScriptBridge::new()?,
    };
    Ok(originals::answer(&mut desk, &volume, name))
}

/// `banc-session ask-render`: prints how it ended, as one line of JSON.
fn ask_render(
    name: String,
    wish: Option<ask::Wish>,
    events: capture::Receiver,
    socket: PathBuf,
    volume: Option<PathBuf>,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the runtime")?;
    let own = volume.is_none();
    let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
    let bridge = Box::new(ScriptBridge::new()?);
    let answer = runtime.block_on(async {
        if own {
            let status = agent_status(&socket).await;
            if let Some(answer) = status.and_then(|s| ask::unplugged(s.volume.state)) {
                return Ok(answer);
            }
        }
        let mut station = Workstation::new(socket.clone(), agent_program(), bridge);
        tokio::task::spawn_blocking(move || ask::answer(&mut station, &volume, &name, wish)).await
    })?;
    let answer = serde_json::to_string(&answer)?;
    writeln!(std::io::stdout(), "{answer}")?;
    report(&runtime, events, socket);
    Ok(())
}

/// `banc-session versions`: prints how it ended, as one line of JSON.
fn versions(
    name: String,
    step: versions::Step,
    events: capture::Receiver,
    socket: PathBuf,
    volume: Option<PathBuf>,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the runtime")?;
    let own = volume.is_none();
    let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
    let bridge = Box::new(ScriptBridge::new()?);
    let answer = runtime.block_on(async {
        // The list comes from the server, and does not need the disk.
        if own && !matches!(step, versions::Step::List { .. }) {
            let status = agent_status(&socket).await;
            if let Some(answer) = status.and_then(|s| versions::unplugged(s.volume.state)) {
                return Ok(answer);
            }
        }
        let mut station = Workstation::new(socket.clone(), agent_program(), bridge);
        tokio::task::spawn_blocking(move || versions::answer(&mut station, &volume, &name, step))
            .await
    })?;
    let answer = serde_json::to_string(&answer)?;
    writeln!(std::io::stdout(), "{answer}")?;
    report(&runtime, events, socket);
    Ok(())
}

/// `banc-session review`: prints how it ended, as one line of JSON.
fn comments(
    name: String,
    step: review::Step,
    events: capture::Receiver,
    socket: PathBuf,
    volume: Option<PathBuf>,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the runtime")?;
    let own = volume.is_none();
    let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
    let bridge = Box::new(ScriptBridge::new()?);
    let answer = runtime.block_on(async {
        if own {
            let status = agent_status(&socket).await;
            if let Some(answer) = status.and_then(|s| review::unplugged(s.volume.state)) {
                return Ok(answer);
            }
        }
        let mut station = Workstation::new(socket.clone(), agent_program(), bridge);
        tokio::task::spawn_blocking(move || review::answer(&mut station, &volume, &name, step))
            .await
    })?;
    let answer = serde_json::to_string(&answer)?;
    writeln!(std::io::stdout(), "{answer}")?;
    report(&runtime, events, socket);
    Ok(())
}

/// `banc-session rushes`: prints one line of JSON, before the renders when
/// there are some. They go on without the window.
fn rushes(
    name: String,
    step: rushes::Step,
    events: capture::Receiver,
    socket: PathBuf,
    volume: Option<PathBuf>,
) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the runtime")?;
    let own = volume.is_none();
    let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
    let settings = paths::state_dir(Scope::User)?.join("proxies.json");
    let bridge = Box::new(ScriptBridge::new()?);
    let mut say = |answer: rushes::Answer| {
        if let Ok(answer) = serde_json::to_string(&answer) {
            let mut output = std::io::stdout();
            // Nobody may be there to read it.
            let _ = writeln!(output, "{answer}").and_then(|()| output.flush());
        }
    };
    runtime.block_on(async {
        if own {
            let status = agent_status(&socket).await;
            if let Some(answer) = status.and_then(|s| rushes::unplugged(s.volume.state)) {
                say(answer);
                return Ok(());
            }
        }
        let mut station = Workstation::new(socket.clone(), agent_program(), bridge);
        tokio::task::spawn_blocking(move || {
            rushes::answer(&mut station, &settings, &volume, &name, step, &mut say);
        })
        .await
    })?;
    report(&runtime, events, socket);
    Ok(())
}

/// Gives the events of a command to the agent. `forward` only returns when
/// the program ends.
fn report(runtime: &tokio::runtime::Runtime, events: capture::Receiver, socket: PathBuf) {
    if !events.is_empty() {
        let _ = runtime.block_on(async {
            tokio::time::timeout(REPORT_TIME, capture::forward(events, socket)).await
        });
    }
}

/// One tray icon per session. `None` if another helper holds the lock. The
/// operating system releases it when the process ends, however it ends.
fn single_instance() -> anyhow::Result<Option<std::fs::File>> {
    let lock = paths::session_lock()?;
    if let Some(dir) = lock.parent() {
        std::fs::create_dir_all(dir).context("creating the data folder")?;
    }
    let file = std::fs::File::create(lock).context("creating the lock")?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(std::fs::TryLockError::WouldBlock) if start.elapsed() < LOCK_WAIT => {
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(error)) => {
                return Err(error).context("locking the session helper");
            }
        }
    }
}

/// When the program on disk was written.
fn program_date() -> Option<SystemTime> {
    std::fs::metadata(banc_platform::process::program().ok()?)
        .ok()?
        .modified()
        .ok()
}

/// An update replaced the program on disk: starts the new one.
fn restart_if_updated(started_from: Option<SystemTime>) {
    let Some(now) = program_date() else {
        // Being replaced right now: seen at the next refresh.
        return;
    };
    if started_from.is_some_and(|date| date != now) {
        tracing::info!(name: "restarting", "the session helper was updated, restarting");
        if let Err(error) = banc_platform::process::restart() {
            tracing::error!(name: "restart_failed", "restarting the session helper: {error}");
        }
    }
}

/// The service just made `banc` available, alone in its session: the terminals
/// opened from this one do not know it yet. True once it is said.
fn announce_command() -> bool {
    let Ok(program) = banc_platform::process::program() else {
        return false;
    };
    let is_news = program
        .parent()
        .is_some_and(banc_platform::command::is_news);
    if is_news {
        // It waits for each window that does not answer.
        std::thread::spawn(banc_platform::command::announce);
    }
    is_news
}

/// The agent's state, `None` if it does not answer.
async fn agent_status(socket: &std::path::Path) -> Option<AgentStatus> {
    match ask_agent(socket, &Request::Status).await? {
        Response::Status(status) => Some(status),
        _ => None,
    }
}

/// The program that `variable` names, or `name` next to this one.
fn program(variable: &str, name: &str) -> Option<PathBuf> {
    std::env::var_os(variable).map(PathBuf::from).or_else(|| {
        let exe = banc_platform::process::program().ok()?;
        Some(exe.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
    })
}

fn agent_program() -> PathBuf {
    program("BANC_AGENT_BIN", "banc-agent").unwrap_or_else(|| "banc-agent".into())
}

async fn ask_agent(socket: &std::path::Path, request: &Request) -> Option<Response> {
    let mut stream = banc_platform::local::connect(socket).await.ok()?;
    control::write_frame(&mut stream, request).await.ok()?;
    control::read_frame(&mut stream).await.ok()?
}

/// Opens the window: `BANC_APP_BIN`, or the application next to this
/// program.
fn open_window() {
    let Some(program) = program("BANC_APP_BIN", "banc-app") else {
        return;
    };
    match std::process::Command::new(&program).spawn() {
        // Waited for, or Linux keeps a trace of every closed window.
        Ok(mut window) => drop(std::thread::spawn(move || window.wait())),
        Err(error) => {
            tracing::error!(name: "window_start_failed", program = %program.display(), "cannot open the window: {error}");
        }
    }
}

fn print(text: &str) -> anyhow::Result<ExitCode> {
    std::io::stdout().write_all(text.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}
