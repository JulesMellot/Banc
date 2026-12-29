//! Locations of Banc's files on each OS.

use std::ffi::OsString;
use std::path::PathBuf;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as os;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as os;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as os;

/// Who writes: the system service or a process in the user session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// `banc-agent` and `banc-server`, started by the service manager.
    System,
    /// `banc-session` and the window, started in the user's session.
    User,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PathError {
    #[error("environment variable {0} missing or empty")]
    MissingEnv(&'static str),
}

/// Reads an environment variable, injectable in tests.
type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// Banc's log folder.
pub fn log_dir(scope: Scope) -> Result<PathBuf, PathError> {
    os::log_dir(scope, &|name| std::env::var_os(name))
}

/// Banc's data folder: the agent's enrollment state for `System`, the
/// application's settings for `User`.
pub fn state_dir(scope: Scope) -> Result<PathBuf, PathError> {
    os::state_dir(scope, &|name| std::env::var_os(name))
}

/// Held by the session helper of this user as long as it runs.
pub fn session_lock() -> Result<PathBuf, PathError> {
    Ok(state_dir(Scope::User)?.join("session.lock"))
}

/// Where the agent listens for the interface: a Unix socket, or a named
/// pipe on Windows.
pub fn agent_socket() -> PathBuf {
    PathBuf::from(os::AGENT_SOCKET)
}

/// The folders of DaVinci Resolve that packages are copied to, for every
/// user of the workstation (section 11 of the plan).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveDirs {
    pub ofx: PathBuf,
    pub lut: PathBuf,
    pub fusion_templates: PathBuf,
    pub scripts: PathBuf,
}

/// Resolve's folders on this machine.
pub fn resolve_dirs() -> Result<ResolveDirs, PathError> {
    os::resolve_dirs(&|name| std::env::var_os(name))
}

/// Where Resolve puts what an external script needs, for the variables of
/// the same names in the `README.txt` of its `Developer/Scripting` folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveScripting {
    /// `RESOLVE_SCRIPT_API`: holds `Modules/DaVinciResolveScript.py`.
    pub api: PathBuf,
    /// `RESOLVE_SCRIPT_LIB`: the `fusionscript` library.
    pub library: PathBuf,
}

/// Resolve's scripting files on this machine.
pub fn resolve_scripting() -> Result<ResolveScripting, PathError> {
    os::resolve_scripting(&|name| std::env::var_os(name))
}

/// Resolve's preferences of this user, where the files are known (section 11
/// of the plan). `None` on Linux, where nobody has checked them.
pub fn resolve_preferences() -> Result<Option<PathBuf>, PathError> {
    os::resolve_preferences(&|name| std::env::var_os(name))
}

/// Required environment variable, refused if empty.
fn required(env: Env<'_>, name: &'static str) -> Result<PathBuf, PathError> {
    match env(name) {
        Some(value) if !value.is_empty() => Ok(PathBuf::from(value)),
        _ => Err(PathError::MissingEnv(name)),
    }
}

#[cfg(test)]
fn fake_env(vars: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
    move |name| {
        vars.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| OsString::from(value))
    }
}
