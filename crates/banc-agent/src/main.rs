//! Banc system service: installs, transfers, tunnel.
//!
//! Without a command, runs the agent. The other commands talk to the
//! running agent through its local endpoint, or register the service.

mod args;

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::Context;
use banc_agent::package;
use banc_agent::project::shoot::Decision;
use banc_agent::project::{
    self, bring, consolidate, existing, find, free, hand_over, ingest, media, originals,
};
use banc_agent::update::{self, apply};
use banc_platform::command::{self, Placed};
use banc_platform::logging::{capture, LogConfig};
use banc_platform::package::Layout;
use banc_platform::paths::{self, Scope};
use banc_platform::secrets::SecretStore;
use banc_platform::service::Reloaded;
use banc_proto::control;
use banc_proto::diagnostics::Component;
use banc_proto::local::{Creation, InviteInput, Request, Response};
use banc_proto::project::Keep;
use banc_proto::update::Version;

const NAME: &str = env!("CARGO_PKG_NAME");
const VERSION: &str = banc_proto::VERSION;

fn main() -> ExitCode {
    match start() {
        Ok(0) => ExitCode::SUCCESS,
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(error) => {
            // The logs are not necessarily open: the error also goes to
            // standard error, which the service manager reads.
            tracing::error!(name: "stopped_on_error", "stopped on error: {error:#}");
            let _ = writeln!(std::io::stderr(), "{NAME}: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn start() -> anyhow::Result<u32> {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("depot-supervise")) {
        return client_runtime()?.block_on(update::depot::supervise(Path::new("/var/lib/banc")));
    }
    // `lexopt` repeats the message in the error's cause: keep only the
    // text.
    let command = args::parse(lexopt::Parser::from_env()).map_err(|e| anyhow::anyhow!("{e}"))?;
    match command {
        args::Command::Run(options) if options.service => {
            let code = banc_platform::service::run(move || match run(options) {
                Ok(()) => 0,
                Err(error) => {
                    tracing::error!(name: "stopped_on_error", "stopped on error: {error:#}");
                    1
                }
            })?;
            Ok(code)
        }
        args::Command::Run(options) => run(options).map(|()| 0),
        args::Command::Enroll {
            invite,
            name,
            socket,
        } => {
            let invite = match invite {
                args::Invite::Link(link) => InviteInput::Link { link },
                args::Invite::Key { server, key } => InviteInput::Key { server, key },
            };
            ask(socket, Request::Enroll { invite, name })
        }
        args::Command::Status { socket } => ask(socket, Request::Status),
        args::Command::Update { socket } => ask(socket, Request::InstallUpdate),
        args::Command::Publish { file, socket } => {
            let hash = client_runtime()?.block_on(banc_agent::files::publish(
                &socket.unwrap_or_else(paths::agent_socket),
                &file,
            ))?;
            print(&format!("{hash}\n"))?;
            Ok(0)
        }
        args::Command::Fetch {
            hash,
            destination,
            socket,
        } => {
            client_runtime()?.block_on(banc_agent::files::fetch(
                &socket.unwrap_or_else(paths::agent_socket),
                hash,
                &destination,
            ))?;
            Ok(0)
        }
        args::Command::Project { action, socket } => {
            let socket = socket.unwrap_or_else(paths::agent_socket);
            client_runtime()?.block_on(run_project(&socket, action))
        }
        args::Command::Ingest {
            project,
            volume,
            action,
            socket,
        } => {
            let socket = socket.unwrap_or_else(paths::agent_socket);
            client_runtime()?.block_on(run_ingest(&socket, &project, volume, action))
        }
        args::Command::ListCard { folder } => {
            let listing = project::cameras::listing(&folder)
                .with_context(|| format!("reading {}", folder.display()))?;
            print(&listing)?;
            Ok(0)
        }
        args::Command::Drop {
            project,
            volume,
            action,
            socket,
        } => {
            let socket = socket.unwrap_or_else(paths::agent_socket);
            client_runtime()?.block_on(run_drop(&socket, &project, volume, action))
        }
        args::Command::OpenBackup { file, folder } => open_backup(&file, &folder),
        args::Command::InstallService => {
            let program = banc_platform::process::program().context("locating the agent binary")?;
            // Before the service, which does the same at each start. This
            // program was started from the session of a person: its other
            // programs hear the announcement, not that of the service.
            offer_command();
            command::announce();
            banc_platform::service::install(&program).context("installing the service")?;
            print("service installed and started\n")?;
            Ok(0)
        }
        args::Command::UninstallService => {
            let programs = programs().context("locating the agent binary")?;
            // First, or a last start would put the command back.
            banc_platform::service::uninstall().context("removing the service")?;
            withdraw_command(&programs);
            command::announce();
            print("service removed\n")?;
            Ok(0)
        }
        args::Command::ApplyUpdate(pending) => apply_update(&pending),
        args::Command::ReloadService => reload_service(),
        args::Command::SetUpPackage => set_up_package(),
        args::Command::RemovePackage => {
            package::tear_down(&package_layout()?, &ThisMachine)?;
            print("Banc: the service and the programs are removed. This machine keeps its place in the team (/var/lib/banc) and its projects.\n")
                .map(|()| 0)
        }
        args::Command::Help => print(args::HELP).map(|()| 0),
        args::Command::Version => print(&format!("{NAME} {VERSION}\n")).map(|()| 0),
    }
}

fn run(options: args::Options) -> anyhow::Result<()> {
    let log_dir = match options.log_dir {
        Some(dir) => dir,
        None => paths::log_dir(Scope::System)?,
    };
    let mut log = LogConfig::new(log_dir, NAME);
    log.stderr = options.stderr;
    let (tx, rx) = capture::channel();
    let _log_guard = capture::init(&log, Component::Agent, tx.clone())?;

    // A folder given on the command line holds the secrets too: for
    // development, without touching the system keychain.
    let (state_dir, secrets) = match options.state_dir {
        Some(dir) => (dir.clone(), SecretStore::in_dir(dir.join("secrets"))),
        None => (
            paths::state_dir(Scope::System)?,
            SecretStore::os(Scope::System)?,
        ),
    };
    let monitor = options
        .service
        .then(|| std::sync::Arc::new(update::Monitor::default()));
    let program = options
        .service
        .then(banc_platform::process::program)
        .transpose()?;
    let mut config = banc_agent::Config {
        state_dir,
        secrets,
        socket: options.socket.unwrap_or_else(paths::agent_socket),
        inventory: banc_agent::system_inventory(),
        places: banc_agent::system_places()?,
        volume: std::sync::Arc::new(banc_agent::volume::System),
        resolve_open: std::sync::Arc::new(banc_platform::machine::resolve_running),
        launcher: std::sync::Arc::new(banc_agent::install::launch_resolve),
        package_retry: banc_agent::PACKAGE_RETRY,
        update: None,
        program,
        tunnel: banc_agent::tunnel::Settings::default(),
    };

    banc_platform::process::use_small_pages();
    // A single thread for the whole agent: this is what keeps the memory target.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the runtime")?;

    tracing::info!(name: "started", version = VERSION, "agent started");
    let updates = if options.service {
        keep_running();
        offer_command();
        update::Settings::for_this_machine(config.state_dir.clone())?
    } else {
        None
    };
    if updates.is_some() {
        config.update.clone_from(&monitor);
    }
    runtime.block_on(async {
        if let (Some(settings), Some(monitor)) = (updates, monitor) {
            tokio::spawn(update::watch(settings, monitor));
        }
        banc_agent::run_with_diagnostics(config, (tx, rx), async {
            if let Err(error) = banc_platform::signal::shutdown().await {
                tracing::error!(name: "signal_failed", "waiting for the shutdown signal: {error}");
            }
        })
        .await
    })?;
    tracing::info!(name: "stopped", "agent stopped");
    Ok(())
}

/// Restart after a failure, tray icon at login. A machine works without
/// them: a problem here is only logged.
fn keep_running() {
    let session = banc_platform::process::program().map(|program| {
        program.with_file_name(format!("banc-session{}", std::env::consts::EXE_SUFFIX))
    });
    match session {
        Ok(session) if session.exists() => {
            if let Err(error) = banc_platform::service::keep_running(&session) {
                tracing::warn!(name: "autostart_failed", "setting up the automatic start: {error}");
            }
        }
        Ok(session) => {
            tracing::debug!(name: "session_missing", session = %session.display(), "no session helper")
        }
        Err(error) => {
            tracing::warn!(name: "session_lookup_failed", "locating the session helper: {error}")
        }
    }
}

/// The folder of this installation.
fn programs() -> std::io::Result<PathBuf> {
    let program = banc_platform::process::program()?;
    let folder = program.parent().ok_or(std::io::ErrorKind::NotFound)?;
    Ok(folder.to_owned())
}

/// `banc` in every terminal. At each start of the service, so that a machine
/// updated from a version without it gets it too. The machine works without:
/// a problem here is only logged.
fn offer_command() {
    match programs().and_then(|programs| command::install(&programs)) {
        Ok(Placed::Now) => {
            tracing::info!(name: "terminal_command_ready", "`banc` is available in the terminals");
        }
        Ok(Placed::Already | Placed::Absent) => {}
        Ok(Placed::Taken(place)) => {
            tracing::warn!(name: "terminal_command_taken", place = %place.display(), "`banc` is not available: another program is at its place");
        }
        Err(error) => {
            tracing::warn!(name: "terminal_command_failed", "making `banc` available: {error}");
        }
    }
}

/// An uninstallation goes on without it.
fn withdraw_command(programs: &Path) {
    if let Err(error) = command::remove(programs) {
        let _ = writeln!(
            std::io::stderr(),
            "{NAME}: removing the `banc` command: {error}"
        );
    }
}

/// The service as an update sees it.
struct SystemService {
    socket: PathBuf,
    runtime: tokio::runtime::Runtime,
}

impl apply::Supervisor for SystemService {
    fn stop(&self) -> std::io::Result<()> {
        banc_platform::service::stop()
    }

    fn start(&self) -> std::io::Result<()> {
        banc_platform::service::start()
    }

    fn running_version(&self) -> Option<String> {
        match self
            .runtime
            .block_on(ask_agent(&self.socket, &Request::Status))?
        {
            Response::Status(status) => Some(status.version),
            _ => None,
        }
    }

    fn wait(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// The answer of the running agent, `None` if it does not answer at once.
async fn ask_agent(socket: &Path, request: &Request) -> Option<Response> {
    let ask = async {
        let mut stream = banc_platform::local::connect(socket).await.ok()?;
        control::write_frame(&mut stream, request).await.ok()?;
        control::read_frame(&mut stream).await.ok()?
    };
    tokio::time::timeout(Duration::from_secs(5), ask)
        .await
        .ok()
        .flatten()
}

fn package_layout() -> anyhow::Result<Layout> {
    let program = banc_platform::process::program()?;
    banc_platform::package::of_program(&program)
        .context("only the scripts of the Linux package run this command")
}

/// Run by the package manager once the files of the package are there.
fn set_up_package() -> anyhow::Result<u32> {
    let version: Version = VERSION.parse()?;
    let text = match package::set_up(&package_layout()?, version, &ThisMachine)? {
        package::Step::Install => format!("Banc {VERSION} is installed.\n"),
        package::Step::Keep => {
            format!("Banc: the version in place is kept, it is not older than {VERSION}.\n")
        }
        package::Step::Wait => {
            format!("Banc {VERSION} will be installed once DaVinci Resolve is closed.\n")
        }
    };
    print(&text).map(|()| 0)
}

/// The machine, for the scripts of the package.
struct ThisMachine;

impl ThisMachine {
    fn ask(request: &Request) -> Option<Response> {
        client_runtime()
            .ok()?
            .block_on(ask_agent(&paths::agent_socket(), request))
    }
}

impl package::Machine for ThisMachine {
    fn version_of(&self, program: &Path) -> Option<Version> {
        let output = std::process::Command::new(program)
            .arg("--version")
            .output()
            .ok()?;
        let text = String::from_utf8(output.stdout).ok()?;
        text.trim().strip_prefix(NAME)?.trim().parse().ok()
    }

    fn resolve_open(&self) -> bool {
        banc_platform::machine::resolve_running()
    }

    fn agent_answers(&self) -> bool {
        Self::ask(&Request::Status).is_some()
    }

    fn stop_update(&self) {
        banc_platform::service::stop_updater();
    }

    fn install_service(&self, program: &Path) -> std::io::Result<()> {
        if let Some(dir) = program.parent() {
            banc_platform::package::relabel(dir);
        }
        banc_platform::service::install(program)
    }

    fn restart_service(&self) -> std::io::Result<()> {
        banc_platform::package::relabel(Path::new(banc_platform::package::ROOT));
        banc_platform::service::restart_if_enabled()
    }

    fn remove_service(&self) -> std::io::Result<()> {
        let removed = banc_platform::service::uninstall();
        // This program runs from the folder of the package manager.
        if let Ok(layout) = package_layout() {
            withdraw_command(&layout.programs());
        }
        removed
    }

    fn stop_programs(&self, dir: &Path) {
        banc_platform::package::stop_programs(dir);
    }

    fn tell_agent(&self) {
        let _ = Self::ask(&Request::CheckUpdate);
    }
}

/// Runs from a copy of the old agent, started by the service.
fn apply_update(pending: &std::path::Path) -> anyhow::Result<u32> {
    let log = LogConfig::new(paths::log_dir(Scope::System)?, "banc-agent-update");
    let (tx, mut rx) = capture::channel();
    let _log_guard = capture::init(&log, Component::Updater, tx)?;
    let text = std::fs::read(pending).context("reading the update")?;
    let pending: apply::Pending = serde_json::from_slice(&text).context("reading the update")?;
    tracing::info!(name: "update_applying", version = %pending.version, from = VERSION, "applying an update");
    let service = SystemService {
        socket: paths::agent_socket(),
        runtime: tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context("starting the runtime")?,
    };
    let outcome = apply::apply(
        &pending,
        &apply::Work::for_root(&pending.root),
        &service,
        apply::Timing::REAL,
        &update::failed_file(&paths::state_dir(Scope::System)?),
    );
    tracing::info!(name: "update_finished", ?outcome, "update finished");
    rx.close();
    service
        .runtime
        .block_on(capture::forward(rx, service.socket.clone()));
    banc_platform::service::finish_updater();
    Ok(0)
}

/// Runs in a job of its own, outside the service. A failure makes launchd
/// start it again: the service must not stay out.
fn reload_service() -> anyhow::Result<u32> {
    let log = LogConfig::new(paths::log_dir(Scope::System)?, "banc-agent-update");
    let (tx, mut rx) = capture::channel();
    let _log_guard = capture::init(&log, Component::Updater, tx)?;
    match banc_platform::service::reload().context("loading the service again")? {
        Reloaded::NotNeeded => {}
        Reloaded::Done => {
            tracing::info!(name: "service_reloaded", "the service runs at full speed");
        }
        failed @ (Reloaded::Kept | Reloaded::WentBack) => {
            tracing::warn!(name: "service_reload_failed", outcome = ?failed, "the service runs as before, slowly, until this Mac restarts");
        }
    }
    rx.close();
    client_runtime()?.block_on(capture::forward(rx, paths::agent_socket()));
    banc_platform::service::finish_reload();
    Ok(0)
}

/// On the admin's workstation: the code stays there.
fn open_backup(file: &Path, folder: &Path) -> anyhow::Result<u32> {
    write!(
        std::io::stderr(),
        "Recovery code of the admin key (11 groups of 5 characters): "
    )?;
    let mut code = String::new();
    std::io::stdin().read_line(&mut code)?;
    let opened = banc_agent::backup::open(file, folder, &code)?;
    print(&opened.to_string())?;
    Ok(0)
}

fn client_runtime() -> anyhow::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the runtime")
}

/// Runs as the user. One JSON object per line: the window reads them.
async fn run_project(socket: &Path, action: args::ProjectAction) -> anyhow::Result<u32> {
    let result = match action {
        args::ProjectAction::List => project::list_all(socket).await.map(|(projects, behind)| {
            serde_json::json!({ "type": "projects", "projects": projects, "behind": behind })
        }),
        args::ProjectAction::Templates => project::templates(socket)
            .await
            .map(|templates| serde_json::json!({ "type": "templates", "templates": templates })),
        args::ProjectAction::Create { name, template } => project::create(socket, &name, template)
            .await
            .map(|project| serde_json::json!({ "type": "created", "project": project })),
        args::ProjectAction::Sync {
            name,
            volume,
            originals,
            automatic,
            listed,
            freed,
            by_hand,
        } => {
            let options = project::Options {
                originals,
                freed,
                by_hand,
                ..if automatic {
                    project::Options::automatic()
                } else {
                    project::Options::default()
                }
            };
            sync_project(socket, &name, volume, options, automatic, listed)
                .await
                .map(|report| serde_json::json!({ "type": "done", "report": report }))
        }
        args::ProjectAction::HandOver { volume } => leave(socket, volume)
            .await
            .map(|report| serde_json::json!({ "type": "handed_over", "report": report })),
        args::ProjectAction::Keep { name, volume, keep } => {
            keep_project(socket, &name, volume, keep)
                .await
                .map(|report| serde_json::json!({ "type": "done", "report": report }))
        }
        args::ProjectAction::Free { name, volume, look } => {
            // Nothing to free where there is no volume: never creates it.
            let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
            free_project(socket, &name, &volume, look).await
        }
        args::ProjectAction::Media { name, volume } => {
            // Only looks: does not create the volume.
            let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
            look_at_media(socket, &name, &volume)
                .await
                .map(|media| serde_json::json!({ "type": "media", "media": media }))
        }
        args::ProjectAction::Clips {
            name,
            words,
            volume,
        } => {
            // Only looks: does not create the volume.
            let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
            look_for_clips(socket, &name, &volume, &words)
                .await
                .map(|clips| serde_json::json!({ "type": "clips", "clips": clips }))
        }
        args::ProjectAction::Note { name, volume } => {
            // Does not create the volume: a note goes without it too.
            let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
            note_clip(socket, &name, &volume)
                .await
                .map(|sent| serde_json::json!({ "type": "noted", "noted": { "sent": sent } }))
        }
        args::ProjectAction::Originals { name, volume } => {
            // Only looks: does not create the volume.
            let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
            plan_originals(socket, &name, &volume)
                .await
                .map(|plan| serde_json::json!({ "type": "originals", "plan": plan }))
        }
        args::ProjectAction::Consolidate {
            name,
            volume,
            exports,
        } => consolidate_project(socket, &name, volume, exports)
            .await
            .map(|files| serde_json::json!({ "type": "consolidated", "files": files })),
        args::ProjectAction::Existing { name, volume, look } => {
            existing_project(socket, &name, volume, look).await
        }
        args::ProjectAction::Rushes { name, volume } => {
            // Only looks: does not create the volume.
            let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
            project::importable::away(&volume, &name)
                .map(|away| serde_json::json!({ "type": "rushes", "rushes": { "away": away } }))
        }
        args::ProjectAction::RefileExports { name, volume } => {
            let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
            refile_exports(socket, &name, &volume)
                .await
                .map(|moved| serde_json::json!({ "type": "refiled", "moved": moved }))
        }
        args::ProjectAction::Importable { name, volume } => {
            let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
            importable(socket, &name, &volume)
                .await
                .map(|found| serde_json::json!({ "type": "importable", "importable": found }))
        }
        args::ProjectAction::Restore {
            name,
            path,
            revision,
            base,
        } => restore_file(socket, &name, &path, revision, base).await,
    };
    let (line, code) = match result {
        Ok(line) => (line, 0),
        Err(error) => (
            serde_json::json!({ "type": "error", "code": error.code, "message": error.message }),
            1,
        ),
    };
    print(&format!("{line}\n"))?;
    Ok(code)
}

async fn importable(
    socket: &Path,
    name: &str,
    volume: &Path,
) -> Result<project::importable::Importable, project::ProjectError> {
    let found = project::find(socket, name).await?;
    project::importable::look(socket, volume, &found).await
}

async fn restore_file(
    socket: &Path,
    name: &str,
    path: &str,
    revision: u32,
    base: u32,
) -> Result<serde_json::Value, project::ProjectError> {
    let found = project::find(socket, name).await?;
    let (path, revision) = project::restore(socket, &found, path, revision, base).await?;
    let restored = serde_json::json!({ "path": path, "revision": revision });
    Ok(serde_json::json!({ "type": "restored", "restored": restored }))
}

/// JSON on standard input, a list of paths most often: a timeline uses more clips than a
/// Windows command line can hold.
fn read_input<T: serde::de::DeserializeOwned>() -> Result<T, project::ProjectError> {
    let mut json = Vec::new();
    std::io::stdin()
        .take(MAX_LIST)
        .read_to_end(&mut json)
        .map_err(anyhow::Error::from)
        .and_then(|_| Ok(serde_json::from_slice(&json)?))
        .map_err(|error| project::ProjectError {
            code: "bad_request".to_owned(),
            message: format!("reading the list of files: {error:#}"),
        })
}

async fn refile_exports(
    socket: &Path,
    name: &str,
    volume: &Path,
) -> Result<Vec<project::refile::Moved>, project::ProjectError> {
    let found = project::find(socket, name).await?;
    project::refile::refile(socket, volume, &found).await
}

/// The choice counts from the start: if this program is stopped, the next
/// synchronization follows it.
async fn keep_project(
    socket: &Path,
    name: &str,
    volume: Option<PathBuf>,
    keep: Keep,
) -> Result<project::Report, project::ProjectError> {
    let found = project::find(socket, name).await?;
    let volume = match volume {
        Some(volume) => volume,
        None if keep == Keep::Nothing => project::volume(socket, Creation::Never).await?,
        None => project::volume(socket, Creation::Preferred).await?,
    };
    project::keep::choose(&volume, &found, keep)?;
    let options = project::Options {
        by_hand: true,
        ..project::Options::default()
    };
    loop {
        let say = |progress: project::Progress| {
            let line = serde_json::json!({ "type": "progress", "progress": progress });
            let _ = print(&format!("{line}\n"));
        };
        match project::sync(socket, &volume, &found, &options, say).await {
            // The one that runs stops for the new choice, and may even follow
            // it to the end.
            Err(error) if error.code == "project_syncing" => {
                tokio::time::sleep(KEEP_RETRY).await;
            }
            result => return result,
        }
    }
}

async fn free_project(
    socket: &Path,
    name: &str,
    volume: &Path,
    look: bool,
) -> Result<serde_json::Value, project::ProjectError> {
    let say = |progress: project::Progress| {
        let line = serde_json::json!({ "type": "progress", "progress": progress });
        let _ = print(&format!("{line}\n"));
    };
    let options = free::Options::default();
    if look {
        let found = project::find(socket, name).await?;
        let plan = free::plan(socket, volume, &found, &options, say).await?;
        return Ok(serde_json::json!({ "type": "plan", "plan": plan }));
    }
    let files: Vec<free::Shown> = read_input()?;
    let found = project::find(socket, name).await?;
    let freed = free::free(socket, volume, &found, &files, &options, say).await?;
    Ok(serde_json::json!({ "type": "freed", "freed": freed }))
}

async fn look_at_media(
    socket: &Path,
    name: &str,
    volume: &Path,
) -> Result<media::Media, project::ProjectError> {
    let found = project::find(socket, name).await?;
    media::look(socket, volume, &found).await
}

async fn look_for_clips(
    socket: &Path,
    name: &str,
    volume: &Path,
    words: &str,
) -> Result<Vec<find::Clip>, project::ProjectError> {
    let found = project::find_or_here(socket, volume, name).await?;
    find::look(socket, volume, &found, words).await
}

async fn note_clip(
    socket: &Path,
    name: &str,
    volume: &Path,
) -> Result<bool, project::ProjectError> {
    #[derive(serde::Deserialize)]
    struct Said {
        path: String,
        #[serde(flatten)]
        note: banc_proto::note::ClipNote,
    }
    let said: Said = read_input()?;
    let found = project::find_or_here(socket, volume, name).await?;
    project::notes::write(socket, volume, &found, said.path, said.note).await
}

async fn plan_originals(
    socket: &Path,
    name: &str,
    volume: &Path,
) -> Result<originals::Plan, project::ProjectError> {
    let paths: Vec<String> = read_input()?;
    let found = project::find(socket, name).await?;
    originals::plan(socket, volume, &found, &paths).await
}

async fn consolidate_project(
    socket: &Path,
    name: &str,
    volume: Option<PathBuf>,
    exports: bool,
) -> Result<Vec<consolidate::Found>, project::ProjectError> {
    let items: Vec<consolidate::Item> = read_input()?;
    let found = project::find(socket, name).await?;
    let volume = match volume {
        Some(volume) => volume,
        // Nobody is there to choose a disk.
        None => project::volume(socket, Creation::Never).await?,
    };
    let options = if exports {
        consolidate::Options::exports()
    } else {
        consolidate::Options::of_the_team(socket).await?
    };
    consolidate::consolidate(socket, &volume, &found, &items, &options).await
}

async fn existing_project(
    socket: &Path,
    name: &str,
    volume: Option<PathBuf>,
    look: bool,
) -> Result<serde_json::Value, project::ProjectError> {
    let request: banc_proto::existing::Request = read_input()?;
    let found = project::find(socket, name).await?;
    // Asked before, by the synchronization that made the folder.
    let volume = match volume {
        Some(volume) => volume,
        None => project::volume(socket, Creation::Never).await?,
    };
    if look {
        let plan = existing::plan(&volume, &found, &request)?;
        return Ok(serde_json::json!({ "type": "plan", "plan": plan }));
    }
    let options = existing::Options::default();
    let files = existing::copy(socket, &volume, &found, &request, &options, |progress| {
        let line = serde_json::json!({ "type": "progress", "progress": progress });
        let _ = print(&format!("{line}\n"));
    })
    .await?;
    Ok(serde_json::json!({ "type": "copied", "files": files }))
}

async fn leave(
    socket: &Path,
    volume: Option<PathBuf>,
) -> Result<hand_over::Report, project::ProjectError> {
    let volume = match volume {
        Some(volume) => volume,
        None => project::volume(socket, Creation::Never).await?,
    };
    let options = project::Options::default();
    hand_over::hand_over(socket, &volume, &options, |progress| {
        let line = serde_json::json!({ "type": "progress", "progress": progress });
        let _ = print(&format!("{line}\n"));
    })
    .await
}

async fn sync_project(
    socket: &Path,
    name: &str,
    volume: Option<PathBuf>,
    options: project::Options,
    automatic: bool,
    listed: bool,
) -> Result<project::Report, project::ProjectError> {
    let listed: BTreeSet<_> = if listed {
        read_input::<Vec<_>>()?.into_iter().collect()
    } else {
        BTreeSet::new()
    };
    let found = project::find(socket, name).await?;
    let volume = match volume {
        Some(volume) => volume,
        // Nobody is there to choose a disk.
        None if automatic => project::volume(socket, Creation::Never).await?,
        None => project::volume(socket, Creation::Preferred).await?,
    };
    let options = project::Options { listed, ..options };
    let start = Instant::now();
    loop {
        let result = project::sync(socket, &volume, &found, &options, |progress| {
            // Nobody reading any more is no reason to stop half way.
            let line = serde_json::json!({ "type": "progress", "progress": progress });
            let _ = print(&format!("{line}\n"));
        })
        .await;
        match result {
            // The session helper does it every few minutes, without the list.
            Err(error)
                if error.code == "project_syncing"
                    && !options.listed.is_empty()
                    && start.elapsed() < LISTED_WAIT =>
            {
                tokio::time::sleep(SYNC_RETRY).await;
            }
            result => return result,
        }
    }
}

/// The same when the other one is about to stop.
const KEEP_RETRY: Duration = Duration::from_secs(1);
/// Someone else is synchronizing: they may have looked before the copy ended.
const SYNC_RETRY: Duration = Duration::from_secs(5);
/// How long the files of a list wait for that other synchronization.
const LISTED_WAIT: Duration = Duration::from_secs(120);
/// Longest list on standard input, in bytes.
const MAX_LIST: u64 = 64 << 20;

/// A line for the window. Nobody reading any more is no reason to stop half
/// way.
fn say(step: &str, progress: &impl serde::Serialize) {
    let line = serde_json::json!({ "type": "progress", "step": step, "progress": progress });
    let _ = print(&format!("{line}\n"));
}

/// Gives the team what was just copied.
async fn publish_copies(
    socket: &Path,
    volume: &Path,
    found: &banc_proto::project::Project,
) -> Result<project::Report, project::ProjectError> {
    let options = project::Options {
        by_hand: true,
        ..project::Options::default()
    };
    loop {
        let say = |progress| say("publish", &progress);
        match project::sync(socket, volume, found, &options, say).await {
            Err(error) if error.code == "project_syncing" => tokio::time::sleep(SYNC_RETRY).await,
            result => return result,
        }
    }
}

/// Sorts and copies what a person dropped, as the user.
async fn run_drop(
    socket: &Path,
    name: &str,
    volume: Option<PathBuf>,
    action: args::DropAction,
) -> anyhow::Result<u32> {
    let result = drop_files(socket, name, volume, action).await;
    let (line, code) = match result {
        Ok(line) => (line, 0),
        Err(error) => (
            serde_json::json!({ "type": "error", "code": error.code, "message": error.message }),
            1,
        ),
    };
    print(&format!("{line}\n"))?;
    Ok(code)
}

async fn drop_files(
    socket: &Path,
    name: &str,
    volume: Option<PathBuf>,
    action: args::DropAction,
) -> Result<serde_json::Value, project::ProjectError> {
    use args::DropAction;

    let usual = || PathBuf::from(banc_platform::volume::path());
    let look = |volume: &Path| {
        let unfinished = bring::look(volume, name)?;
        Ok(serde_json::json!({ "type": "unfinished", "unfinished": unfinished }))
    };
    match action {
        // Only look: do not create the volume.
        DropAction::Look => return look(&volume.unwrap_or_else(usual)),
        DropAction::Forget => {
            let volume = volume.unwrap_or_else(usual);
            bring::give_up(&volume, name)?;
            return look(&volume);
        }
        DropAction::Plan | DropAction::Copy | DropAction::Resume => {}
    }
    let wish: Option<bring::Wish> = match action {
        DropAction::Resume => None,
        _ => Some(read_input()?),
    };
    let found = project::find(socket, name).await?;
    // The plan needs it too, for the numbers of the cards and the space. The
    // person is about to put files there.
    let volume = match volume {
        Some(volume) => volume,
        None => project::volume(socket, Creation::Preferred).await?,
    };
    let team = ingest::Team::fetch(socket, &volume, &found).await?;
    let copied = |progress| say("copy", &progress);
    let publish = async || publish_copies(socket, &volume, &found).await;
    let brought = match wish {
        None => bring::resume(&volume, &found, &team, copied, publish).await?,
        Some(wish) if action == DropAction::Plan => {
            let plan = bring::plan(&volume, &found, &wish, &team)?;
            return Ok(serde_json::json!({ "type": "plan", "plan": plan }));
        }
        Some(wish) => bring::copy(&volume, &found, wish, &team, copied, publish).await?,
    };
    Ok(serde_json::json!({ "type": "done", "brought": brought }))
}

/// Copies a card or looks at the past ones, as the user. The window reads
/// the lines, but the copy goes on without it.
async fn run_ingest(
    socket: &Path,
    name: &str,
    volume: Option<PathBuf>,
    action: args::IngestAction,
) -> anyhow::Result<u32> {
    let result = match action {
        args::IngestAction::Check { telling } => {
            // Only looks: does not create the volume.
            let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
            ingest::check(socket, &volume, name, telling)
                .await
                .map(|ingests| serde_json::json!({ "type": "ingests", "ingests": ingests }))
        }
        args::IngestAction::Copy {
            source,
            day,
            camera,
            plan,
            rushes_later,
        } => {
            let order = ingest::Order {
                rushes_later,
                ..ingest::Order::card(source, day, camera)
            };
            if plan {
                plan_card(socket, name, volume, &order).await
            } else {
                ingest_card(socket, name, volume, &order).await
            }
        }
        args::IngestAction::Auto {
            source,
            rushes_later,
        } => shoot_card(socket, name, volume, &source, rushes_later).await,
        args::IngestAction::Move {
            folder,
            day,
            camera,
        } => move_card(socket, name, volume, (&folder, day, &camera)).await,
        args::IngestAction::SendRushes => send_rushes(socket, name, volume).await,
        args::IngestAction::Cards => plugged_cards(socket, name, volume).await,
    };
    let (line, code) = match result {
        Ok(line) => (line, 0),
        Err(error) => (
            serde_json::json!({ "type": "error", "code": error.code, "message": error.message }),
            1,
        ),
    };
    print(&format!("{line}\n"))?;
    Ok(code)
}

async fn plan_card(
    socket: &Path,
    name: &str,
    volume: Option<PathBuf>,
    order: &ingest::Order,
) -> Result<serde_json::Value, project::ProjectError> {
    // Only looks: does not create the volume.
    let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
    let found = project::find(socket, name).await?;
    let team = ingest::Team::fetch(socket, &volume, &found).await?;
    let destination = ingest::destination(&volume, &found, order, &team)?;
    Ok(serde_json::json!({
        "type": "destination",
        "destination": destination,
    }))
}

async fn plugged_cards(
    socket: &Path,
    name: &str,
    volume: Option<PathBuf>,
) -> Result<serde_json::Value, project::ProjectError> {
    let (found, volume, team) = place_for_cards(socket, name, volume).await?;
    let tops = banc_platform::volume::plugged();
    let cards = project::plugged::cards(&volume, &found, &team, &tops)?;
    Ok(serde_json::json!({ "type": "cards", "cards": cards }))
}

async fn send_rushes(
    socket: &Path,
    name: &str,
    volume: Option<PathBuf>,
) -> Result<serde_json::Value, project::ProjectError> {
    let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
    let found = project::find(socket, name).await?;
    let cards = ingest::send_rushes(&volume, &found.name)?;
    // From here on they leave with any synchronization, this one or a later
    // one.
    let synced = publish_copies(socket, &volume, &found).await;
    Ok(serde_json::json!({
        "type": "done",
        "ingest": {
            "refused": [],
            "stopped": false,
            "cards": cards,
            "publish_error": synced.err().map(|error| error.code),
        },
    }))
}

/// The copy in one click. Nothing is copied when a person has to say
/// something first: the answer comes back with a day and a camera.
async fn shoot_card(
    socket: &Path,
    name: &str,
    volume: Option<PathBuf>,
    source: &Path,
    rushes_later: bool,
) -> Result<serde_json::Value, project::ProjectError> {
    let (found, volume, team) = place_for_cards(socket, name, volume).await?;
    let (source, decision) = bring::card(&volume, &found, source, &team)?;
    let (day, camera) = match decision {
        Decision::Copy { day, camera, .. } => (day, camera),
        Decision::Ask { question, .. } => {
            return Ok(
                serde_json::json!({ "type": "question", "ingest": { "question": question } }),
            );
        }
        Decision::Choose => {
            return Ok(serde_json::json!({ "type": "choose", "ingest": { "choose": true } }))
        }
    };
    let order = ingest::Order {
        rushes_later,
        ..ingest::Order::card(source, day, camera)
    };
    copy_card(socket, (&found, &volume, &team), &order).await
}

async fn move_card(
    socket: &Path,
    name: &str,
    volume: Option<PathBuf>,
    to: (&str, u16, &str),
) -> Result<serde_json::Value, project::ProjectError> {
    let volume = volume.unwrap_or_else(|| banc_platform::volume::path().into());
    let found = project::find(socket, name).await?;
    let team = ingest::Team::fetch(socket, &volume, &found).await?;
    let folder = ingest::move_to(&volume, &found, to, &team)?;
    let synced = publish_copies(socket, &volume, &found).await;
    Ok(serde_json::json!({
        "type": "done",
        "ingest": {
            "refused": [],
            "stopped": false,
            "folder": folder,
            "publish_error": synced.err().map(|error| error.code),
        },
    }))
}

async fn place_for_cards(
    socket: &Path,
    name: &str,
    volume: Option<PathBuf>,
) -> Result<(banc_proto::project::Project, PathBuf, ingest::Team), project::ProjectError> {
    let found = project::find(socket, name).await?;
    let volume = match volume {
        Some(volume) => volume,
        None => project::volume(socket, Creation::Preferred).await?,
    };
    let team = ingest::Team::fetch(socket, &volume, &found).await?;
    Ok((found, volume, team))
}

async fn ingest_card(
    socket: &Path,
    name: &str,
    volume: Option<PathBuf>,
    order: &ingest::Order,
) -> Result<serde_json::Value, project::ProjectError> {
    let (found, volume, team) = place_for_cards(socket, name, volume).await?;
    copy_card(socket, (&found, &volume, &team), order).await
}

async fn copy_card(
    socket: &Path,
    (found, volume, team): (&banc_proto::project::Project, &Path, &ingest::Team),
    order: &ingest::Order,
) -> Result<serde_json::Value, project::ProjectError> {
    let destination = ingest::destination(volume, found, order, team)?;
    say("destination", &destination);
    let outcome = ingest::copy_live(volume, found, order, team, |progress| {
        say("copy", &progress);
    })
    .await?;
    if let ingest::Outcome::Refused(problems) = outcome {
        let ingest = serde_json::json!({ "refused": problems });
        return Ok(serde_json::json!({ "type": "done", "ingest": ingest }));
    }
    // What was copied before a stop goes to the team too.
    let synced = publish_copies(socket, volume, found).await;
    // The copy is done, whatever happened to the publication.
    Ok(serde_json::json!({
        "type": "done",
        "ingest": {
            "refused": [],
            "stopped": outcome == ingest::Outcome::Stopped,
            "folder": destination.folder,
            "publish_error": synced.err().map(|error| error.code),
        },
    }))
}

/// Sends one request to the running agent and prints the answer.
fn ask(socket: Option<PathBuf>, request: Request) -> anyhow::Result<u32> {
    let socket = socket.unwrap_or_else(paths::agent_socket);
    let response = client_runtime()?.block_on(async {
        let mut stream = banc_platform::local::connect(&socket)
            .await
            .with_context(|| format!("the agent does not answer on {}", socket.display()))?;
        control::write_frame(&mut stream, &request).await?;
        control::read_frame::<_, Response>(&mut stream)
            .await?
            .context("the agent closed the connection")
    })?;
    let failed = matches!(response, Response::Error { .. });
    print(&format!("{}\n", serde_json::to_string_pretty(&response)?))?;
    Ok(u32::from(failed))
}

fn print(text: &str) -> anyhow::Result<()> {
    std::io::stdout().write_all(text.as_bytes())?;
    Ok(())
}
