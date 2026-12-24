use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::ResolveFact;

pub(super) fn os_version() -> Option<String> {
    let text = std::fs::read_to_string("/etc/os-release").ok()?;
    super::key_value(&text, "PRETTY_NAME").map(str::to_owned)
}

/// The Linux installer puts Resolve in `/opt/resolve`. To be checked on a
/// real machine (section 11 of the plan): the desktop entries give the
/// edition, the read-me the version.
const FILES: &[&str] = &[
    "/usr/share/applications/com.blackmagicdesign.resolve.desktop",
    "/usr/share/applications/DaVinciResolve.desktop",
    "/opt/resolve/docs/ReadMe.html",
    "/opt/resolve/docs/DaVinci Resolve Studio ReadMe.html",
    "/opt/resolve/docs/DaVinci Resolve ReadMe.html",
];

const PROGRAM: &str = "/opt/resolve/bin/resolve";

pub(super) fn resolve_facts() -> Vec<ResolveFact> {
    if !Path::new(PROGRAM).exists() {
        return Vec::new();
    }
    FILES
        .iter()
        .filter_map(|path| {
            let text = std::fs::read_to_string(path).ok()?;
            Some(ResolveFact::InstallFile {
                name: (*path).to_owned(),
                text,
            })
        })
        .collect()
}

/// Looks for a process with this exact name. `pgrep` does the same at the
/// price of a new process, too much for the regular check of the tunnel.
pub(super) fn resolve_running() -> Option<bool> {
    named("resolve")
}

fn named(name: &str) -> Option<bool> {
    let processes = std::fs::read_dir("/proc").ok()?;
    let mut seen = false;
    for process in processes.flatten() {
        // Other entries have no `comm`, nor a process that just ended.
        let Ok(comm) = std::fs::read_to_string(process.path().join("comm")) else {
            continue;
        };
        seen = true;
        if comm.trim_end() == name {
            return Some(true);
        }
    }
    // Not even this process: the list cannot be read.
    seen.then_some(false)
}

pub(super) fn start_resolve() -> std::io::Result<()> {
    super::start_detached(Path::new(PROGRAM))
}

/// What the desktop tells `systemd-logind`. Without a desktop that says when
/// it is idle or locked, nobody knows.
pub(super) fn unused_for() -> Option<Duration> {
    let session = std::env::var("XDG_SESSION_ID").unwrap_or_else(|_| "auto".to_owned());
    let output = Command::new("loginctl")
        .args(["show-session", "-p", "Active", "-p", "LockedHint"])
        .args(["-p", "IdleHint", "-p", "IdleSinceHint", "--", &session])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    unused(
        &String::from_utf8_lossy(&output.stdout),
        SystemTime::now().duration_since(UNIX_EPOCH).ok()?,
    )
}

fn unused(session: &str, now: Duration) -> Option<Duration> {
    let says = |key| super::key_value(session, key);
    if says("Active")? != "yes" {
        return None;
    }
    if says("LockedHint") == Some("yes") {
        return Some(Duration::MAX);
    }
    if says("IdleHint")? != "yes" {
        return Some(Duration::ZERO);
    }
    let since = says("IdleSinceHint")?.parse().ok().filter(|at| *at > 0)?;
    Some(now.saturating_sub(Duration::from_micros(since)))
}

pub(super) fn open_installer(path: &Path) -> std::io::Result<()> {
    super::start_detached(path)
}

pub(super) fn resolve_pids() -> std::io::Result<Vec<u32>> {
    Err(std::io::ErrorKind::Unsupported.into())
}

pub(super) fn wait_for_exit(_pid: u32) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// The user's `PATH`, then the usual folders, which a program started with
/// the session may not have in its own.
pub(super) fn python_interpreters() -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .chain(["/usr/bin", "/usr/local/bin"].map(PathBuf::from))
        .map(|dir| dir.join("python3"))
        .filter(|python| Path::is_file(python))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_unused_only_when_it_says_so() {
        let now = Duration::from_secs(1_000);
        let session = |active: &str, locked: &str, idle: &str, since: u64| {
            let text = format!(
                "IdleHint={idle}\nIdleSinceHint={since}\nActive={active}\nLockedHint={locked}\n"
            );
            unused(&text, now)
        };
        let at = 900 * 1_000_000;
        assert_eq!(session("yes", "no", "no", at), Some(Duration::ZERO));
        assert_eq!(
            session("yes", "no", "yes", at),
            Some(Duration::from_secs(100))
        );
        assert_eq!(session("yes", "no", "yes", 0), None);
        assert_eq!(session("yes", "yes", "no", at), Some(Duration::MAX));
        // Someone else is at the screen.
        assert_eq!(session("no", "yes", "yes", at), None);
        assert_eq!(unused("", now), None);
    }

    #[test]
    fn a_process_is_found_by_its_exact_name() {
        let own = std::fs::read_to_string("/proc/self/comm").unwrap();
        let own = own.trim_end();
        assert_eq!(named(own), Some(true));
        assert_eq!(named(&own[..own.len() - 1]), Some(false));
    }
}
