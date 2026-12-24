//! Talking to the agent over its local endpoint.

use std::path::PathBuf;

use banc_proto::control;
use banc_proto::local::{AgentStatus, InviteInput, Request, Response};

use crate::error::{CommandError, CommandResult};

/// The agent's endpoint: `BANC_AGENT_SOCKET` for development, the system
/// one otherwise.
pub fn endpoint() -> PathBuf {
    std::env::var_os("BANC_AGENT_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(banc_platform::paths::agent_socket)
}

pub async fn ask(request: &Request) -> CommandResult<Response> {
    let mut stream = banc_platform::local::connect(&endpoint())
        .await
        .map_err(|e| CommandError::new("agent_unreachable", e))?;
    control::write_frame(&mut stream, request)
        .await
        .map_err(|e| CommandError::new("agent_unreachable", e))?;
    control::read_frame::<_, Response>(&mut stream)
        .await
        .map_err(|e| CommandError::new("agent_unreachable", e))?
        .ok_or_else(|| CommandError::new("agent_unreachable", "the agent closed the connection"))
}

fn status_of(response: Response) -> CommandResult<AgentStatus> {
    match response {
        Response::Status(status) => Ok(status),
        Response::Error { code, message } => Err(CommandError { code, message }),
        _ => Err(CommandError::new("internal", "unexpected answer")),
    }
}

/// The agent's state. `agent_unreachable` when the service is not installed
/// or not running.
#[tauri::command]
pub async fn agent_status() -> CommandResult<AgentStatus> {
    status_of(ask(&Request::Status).await?)
}

/// Joins a team. `link` or `server` and `key`.
#[tauri::command]
pub async fn enroll(
    link: Option<String>,
    server: Option<String>,
    key: Option<String>,
    name: Option<String>,
) -> CommandResult<AgentStatus> {
    let invite = match (link, server, key) {
        (Some(link), _, _) => InviteInput::Link { link },
        (None, Some(server), Some(key)) => InviteInput::Key { server, key },
        _ => {
            return Err(CommandError::new(
                "invalid_invite",
                "a link or a server and a key",
            ))
        }
    };
    let name = name.filter(|name| !name.trim().is_empty());
    status_of(ask(&Request::Enroll { invite, name }).await?)
}

/// A person followed the instructions of a manual package.
#[tauri::command]
pub async fn confirm_manual(id: String) -> CommandResult<AgentStatus> {
    status_of(ask(&Request::ConfirmManual { id }).await?)
}

/// Looks for a new version now.
#[tauri::command]
pub async fn check_update() -> CommandResult<AgentStatus> {
    status_of(ask(&Request::CheckUpdate).await?)
}

/// Installs the new version: a person clicked.
#[tauri::command]
pub async fn install_update() -> CommandResult<AgentStatus> {
    status_of(ask(&Request::InstallUpdate).await?)
}

/// Installs the version of Resolve that the team requires: a person clicked.
#[tauri::command]
pub async fn install_resolve() -> CommandResult<AgentStatus> {
    status_of(ask(&Request::InstallResolve).await?)
}

/// Opens the installer of Resolve, which the service has just checked again.
#[tauri::command]
pub async fn open_resolve_installer() -> CommandResult<()> {
    let path = match ask(&Request::ResolveInstaller).await? {
        Response::ResolveInstaller { path } => path,
        Response::Error { code, message } => return Err(CommandError { code, message }),
        _ => return Err(CommandError::new("internal", "unexpected answer")),
    };
    tokio::task::spawn_blocking(move || banc_platform::machine::open_installer(&path))
        .await
        .map_err(|e| CommandError::new("internal", e))?
        .map_err(|e| CommandError::new("installer_not_opened", e))
}

/// Whether the service is registered on this machine, even if it does not
/// answer right now.
#[tauri::command]
pub async fn agent_installed() -> bool {
    tokio::task::spawn_blocking(banc_platform::service::is_installed)
        .await
        .unwrap_or(true)
}

/// Opens the window again, on the version an update has just installed.
#[tauri::command]
pub fn reopen(app: tauri::AppHandle) {
    app.restart();
}

/// The version of the installed application.
#[tauri::command]
pub fn app_version(app: tauri::AppHandle) -> String {
    app.package_info().version.to_string()
}

/// Installs and starts the agent service, after the OS has asked for the
/// administrator password. The agent binary sits next to the application's.
#[tauri::command]
pub async fn install_agent() -> CommandResult<()> {
    let program = agent_binary()?;
    let result = tokio::task::spawn_blocking(move || {
        banc_platform::elevate::run(
            &program,
            &[
                std::ffi::OsStr::new("service"),
                std::ffi::OsStr::new("install"),
            ],
        )
    })
    .await
    .map_err(|e| CommandError::new("internal", e))?;
    result.map_err(|e| match e {
        banc_platform::elevate::ElevateError::Declined => CommandError::new("declined", e),
        other => CommandError::new("install_failed", other),
    })
}

/// `BANC_AGENT_BIN` for development, otherwise next to this executable.
pub fn agent_binary() -> CommandResult<PathBuf> {
    if let Some(path) = std::env::var_os("BANC_AGENT_BIN") {
        return Ok(PathBuf::from(path));
    }
    let exe = banc_platform::process::program().map_err(|e| CommandError::new("internal", e))?;
    let name = format!("banc-agent{}", std::env::consts::EXE_SUFFIX);
    let path = exe
        .parent()
        .map(|dir| dir.join(&name))
        .ok_or_else(|| CommandError::new("agent_missing", "no folder for the application"))?;
    if path.exists() {
        Ok(path)
    } else {
        Err(CommandError::new("agent_missing", path.display()))
    }
}

/// `BANC_SESSION_BIN` for development, otherwise next to this executable.
pub fn session_binary() -> CommandResult<PathBuf> {
    if let Some(path) = std::env::var_os("BANC_SESSION_BIN") {
        return Ok(PathBuf::from(path));
    }
    let exe = banc_platform::process::program().map_err(|e| CommandError::new("internal", e))?;
    Ok(exe.with_file_name(format!("banc-session{}", std::env::consts::EXE_SUFFIX)))
}

/// Starts the tray icon right after an installation, without waiting for
/// the next login. It exits by itself if one is already running.
pub fn start_session() {
    if cfg!(debug_assertions) {
        return;
    }
    let Ok(session) = session_binary() else {
        return;
    };
    if let Err(error) = std::process::Command::new(&session).spawn() {
        tracing::warn!(name: "tray_start_failed", session = %session.display(), "cannot start the tray icon: {error}");
    }
}

/// The computer name, proposed as the machine name.
#[tauri::command]
pub fn hostname() -> String {
    banc_platform::machine::hostname()
}

/// What a link contains, shown before joining: the server and the admin key
/// fingerprint.
#[derive(serde::Serialize)]
pub struct LinkSummary {
    server: String,
    fingerprint: String,
}

#[tauri::command]
pub fn read_link(link: String) -> CommandResult<LinkSummary> {
    let invite = banc_proto::invite::Invite::parse_link(&link)
        .map_err(|e| CommandError::new("invalid_invite", e))?;
    Ok(LinkSummary {
        server: invite.server,
        fingerprint: invite.fingerprint.to_string(),
    })
}
