use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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

/// The common file managers answer to this name and select the file. The
/// others open its folder.
pub(super) fn show_file(path: &Path) -> std::io::Result<()> {
    let quiet = |command: &mut Command| {
        let command = command.stdin(Stdio::null()).stdout(Stdio::null());
        let status = command.stderr(Stdio::null()).status()?;
        if status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other(status.to_string()))
        }
    };
    let shown = quiet(
        Command::new("dbus-send")
            .args(["--session", "--print-reply", "--reply-timeout=5000"])
            .args(["--dest=org.freedesktop.FileManager1", "--type=method_call"])
            .arg("/org/freedesktop/FileManager1")
            .arg("org.freedesktop.FileManager1.ShowItems")
            .arg(format!("array:string:{}", address(path)))
            .arg("string:"),
    );
    shown.or_else(|_| {
        let folder = path.parent().unwrap_or(path);
        quiet(Command::new("xdg-open").arg(folder))
    })
}

/// `file:///a%20b`. A comma would begin another file for `dbus-send`.
fn address(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;

    let mut text = "file://".to_owned();
    for byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(byte) {
            text.push(char::from(*byte));
        } else {
            text.push_str(&format!("%{byte:02X}"));
        }
    }
    text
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
    fn an_address_holds_one_file() {
        let path = Path::new("/media/Banc/Été, d'abord/A 1.mov");
        let expected = "file:///media/Banc/%C3%89t%C3%A9%2C%20d%27abord/A%201.mov";
        assert_eq!(address(path), expected);
    }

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
