//! What the machine is: name, OS version, installed DaVinci Resolve,
//! Python interpreters.

use std::path::PathBuf;
use std::time::Duration;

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

/// `macos`, `windows` or `linux`.
pub const OS: &str = std::env::consts::OS;
/// `x86_64` or `aarch64`.
pub const ARCH: &str = std::env::consts::ARCH;

/// Computer name, without the `.local` that macOS adds.
pub fn hostname() -> String {
    let name = gethostname::gethostname().to_string_lossy().into_owned();
    name.strip_suffix(".local").unwrap_or(&name).to_owned()
}

/// Human-readable OS version, `macOS 26.1`, `Windows 11 Pro 25H2`,
/// `Debian GNU/Linux 13 (trixie)`. Empty when unknown.
pub fn os_version() -> String {
    os::os_version().unwrap_or_default()
}

/// Raw facts about the installed DaVinci Resolve, read where each OS keeps
/// them. `banc-resolve` turns them into an edition and a version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveFact {
    /// macOS: the application bundle's `Info.plist`, as XML.
    InfoPlist(String),
    /// Windows: an entry of the installed programs list.
    InstalledProgram { name: String, version: String },
    /// Linux: a text file of the installation (desktop entry, read-me).
    InstallFile { name: String, text: String },
}

/// Everything found. Empty when Resolve is not installed.
pub fn resolve_facts() -> Vec<ResolveFact> {
    os::resolve_facts()
}

/// Whether DaVinci Resolve is running. When the OS cannot tell, the answer
/// is yes: the caller is about to do something that must wait for Resolve.
pub fn resolve_running() -> bool {
    resolve_state().unwrap_or(true)
}

/// Whether DaVinci Resolve is running, `None` when the OS cannot tell. Goes
/// through the process list: not for an async thread.
pub fn resolve_state() -> Option<bool> {
    os::resolve_running()
}

/// Whether nobody has used this session for `after`, or it is locked. `false`
/// when the OS cannot tell, and when the screen shows the session of someone
/// else. May start a program: not for an async thread.
pub fn is_unattended(after: Duration) -> bool {
    os::unused_for().is_some_and(|unused| unused >= after)
}

/// Returns once the Resolve that is running now has closed, at once if there
/// is none. The OS wakes this thread up: nothing runs meanwhile. Not
/// available on Linux, where nothing needs it yet.
pub fn wait_for_resolve_exit() -> std::io::Result<()> {
    for pid in os::resolve_pids()? {
        os::wait_for_exit(pid)?;
    }
    Ok(())
}

/// Starts DaVinci Resolve as the user, without waiting for it. The caller
/// first looks whether it is running. Resolve outlives this program.
pub fn start_resolve() -> std::io::Result<()> {
    os::start_resolve()
}

/// Starts a program that owes nothing to this one.
#[cfg(not(target_os = "macos"))]
fn start_detached(program: &std::path::Path) -> std::io::Result<()> {
    let mut command = std::process::Command::new(program);
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::process::detach(&mut command);
    command.spawn().map(|_| ())
}

/// Opens an installer in front of the person, who answers the system's
/// request for administrator rights and follows its windows.
pub fn open_installer(path: &std::path::Path) -> std::io::Result<()> {
    os::open_installer(path)
}

/// Shows a file in the Finder, the Explorer or the file manager of the
/// desktop, selected when it knows how to. The path is absolute.
pub fn show_file(path: &std::path::Path) -> std::io::Result<()> {
    os::show_file(path)
}

/// The Python 3 interpreters found on this machine, the preferred one first.
/// None was run: one of them may be broken.
pub fn python_interpreters() -> Vec<PathBuf> {
    let mut found = os::python_interpreters();
    let mut seen = std::collections::HashSet::new();
    found.retain(|path| seen.insert(path.clone()));
    found
}

/// Newest version first, for names such as `3.12` or `3.9-arm64`. Anything
/// but a Python 3 is left out.
pub fn newest_python_first(names: Vec<String>) -> Vec<String> {
    let minor = |name: &str| -> Option<u32> {
        let digits = name.strip_prefix("3.")?;
        let end = digits
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(digits.len());
        digits[..end].parse().ok()
    };
    let mut versions: Vec<_> = names
        .into_iter()
        .filter_map(|name| Some((minor(&name)?, name)))
        .collect();
    versions.sort_by_key(|(minor, _)| std::cmp::Reverse(*minor));
    versions.into_iter().map(|(_, name)| name).collect()
}

/// Value of `KEY=value` or `KEY="value"` in an `os-release` style file.
pub fn key_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let value = line.strip_prefix(key)?.strip_prefix('=')?;
        Some(value.trim().trim_matches('"'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_versions() {
        let names = ["3.9", "2.7", "3.14", "Current", "3.12-32", "3.x"].map(str::to_owned);
        assert_eq!(
            newest_python_first(names.to_vec()),
            ["3.14", "3.12-32", "3.9"]
        );
    }

    #[test]
    fn os_release() {
        let text =
            "NAME=\"Debian GNU/Linux\"\nPRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\nID=debian\n";
        assert_eq!(
            key_value(text, "PRETTY_NAME"),
            Some("Debian GNU/Linux 13 (trixie)")
        );
        assert_eq!(key_value(text, "ID"), Some("debian"));
        assert_eq!(key_value(text, "NAM"), None);
        assert_eq!(key_value(text, "VERSION"), None);
    }

    #[test]
    fn this_machine() {
        assert!(!hostname().is_empty());
        assert!(["macos", "windows", "linux"].contains(&OS));
        // Reading must not fail on a machine without Resolve.
        let _ = resolve_facts();
        let _ = resolve_running();
        let _ = os_version();
    }
}
