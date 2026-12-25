use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::reload::{self, Launchd, Reloaded};
use super::{LAUNCHD_LABEL, RELOAD_LABEL, SESSION_LABEL, UPDATER_LABEL};

/// How long a stopping job is given to leave launchd. launchd kills it well
/// before that.
const STOP_TIMEOUT: Duration = Duration::from_secs(30);
/// How many times a refused start is tried again, one second apart.
const START_RETRIES: u32 = 10;

fn plist_path() -> PathBuf {
    Path::new("/Library/LaunchDaemons").join(format!("{LAUNCHD_LABEL}.plist"))
}

fn updater_plist_path() -> PathBuf {
    Path::new("/Library/LaunchDaemons").join(format!("{UPDATER_LABEL}.plist"))
}

fn reload_plist_path() -> PathBuf {
    Path::new("/Library/LaunchDaemons").join(format!("{RELOAD_LABEL}.plist"))
}

/// In `/Library/LaunchAgents`: for every user who logs in.
fn session_plist_path() -> PathBuf {
    Path::new("/Library/LaunchAgents").join(format!("{SESSION_LABEL}.plist"))
}

pub(super) fn install(program: &Path) -> std::io::Result<()> {
    // It would work on the same job at the same time.
    finish_reload();
    // Replace a previous registration.
    stop()?;
    std::fs::write(plist_path(), super::launchd_plist(program))?;
    start()
}

pub(super) fn is_installed() -> bool {
    plist_path().exists()
}

pub(super) fn uninstall() -> std::io::Result<()> {
    if let Some(user) = console_user() {
        let _ = launchctl(&["bootout", &format!("gui/{user}/{SESSION_LABEL}")]);
    }
    let _ = std::fs::remove_file(session_plist_path());
    // Or it could bring the service back.
    finish_reload();
    let _ = launchctl(&["bootout", &format!("system/{LAUNCHD_LABEL}")]);
    match std::fs::remove_file(plist_path()) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Only a Linux package needs these two: the installers of this system do the
/// work themselves.
pub(super) fn restart_if_enabled() -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

pub(super) fn stop_updater() {}

/// `bootout` may return while the agent is still closing its connections,
/// and launchd refuses to start a job that has not left yet: waits until it
/// is gone. Already stopped is fine.
pub(super) fn stop() -> std::io::Result<()> {
    let _ = launchctl(&["bootout", &format!("system/{LAUNCHD_LABEL}")]);
    let deadline = Instant::now() + STOP_TIMEOUT;
    while is_loaded() {
        if Instant::now() >= deadline {
            return Err(std::io::Error::other("the service did not stop"));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

/// Starts the job, or does nothing if launchd already has it. A refusal is
/// tried again: a machine must not stay without its service.
pub(super) fn start() -> std::io::Result<()> {
    let path = plist_path();
    let mut retries = START_RETRIES;
    loop {
        if is_loaded() {
            return Ok(());
        }
        match launchctl(&["bootstrap", "system", &path.to_string_lossy()]) {
            Err(error) if retries > 0 => {
                tracing::debug!("starting the service: {error}, trying again");
                retries -= 1;
                std::thread::sleep(Duration::from_secs(1));
            }
            result => return result,
        }
    }
}

/// Whether launchd knows the job, running or not.
fn is_loaded() -> bool {
    matches!(System.print(), Ok(Some(_)))
}

/// `KeepAlive` already restarts the service. Installs the tray icon for the
/// next logins, and starts it now for the user at the screen.
pub(super) fn keep_running(session: &Path) -> std::io::Result<()> {
    if let Err(error) = leave_background() {
        tracing::warn!(name: "service_type_failed", "changing the type of the service: {error}");
    }
    let path = session_plist_path();
    let text = super::session_plist(session);
    if std::fs::read_to_string(&path).is_ok_and(|current| current == text) {
        return Ok(());
    }
    std::fs::create_dir_all("/Library/LaunchAgents")?;
    std::fs::write(&path, text)?;
    if let Some(user) = console_user() {
        let domain = format!("gui/{user}");
        let _ = launchctl(&["bootout", &format!("{domain}/{SESSION_LABEL}")]);
        launchctl(&["bootstrap", &domain, &path.to_string_lossy()])?;
    }
    Ok(())
}

/// launchd reads the file only when the job is loaded: [`reload`] does it, at
/// a quiet moment, unless this Mac restarts before.
fn leave_background() -> std::io::Result<()> {
    let path = plist_path();
    let current = std::fs::read_to_string(&path)?;
    let Some(text) = super::without_background(&current) else {
        return Ok(());
    };
    write_plist(&text)?;
    tracing::info!("the property list of the service asks for full speed");
    Ok(())
}

/// Written aside first, a cut must not leave the machine without its service.
fn write_plist(text: &str) -> std::io::Result<()> {
    let path = plist_path();
    let aside = path.with_extension("new");
    std::fs::write(&aside, text)?;
    std::fs::rename(&aside, &path)
}

/// The launchd of this Mac, for the job of the agent.
struct System;

impl Launchd for System {
    fn print(&self) -> std::io::Result<Option<String>> {
        let output = Command::new("/bin/launchctl")
            .args(["print", &format!("system/{LAUNCHD_LABEL}")])
            .stderr(Stdio::null())
            .output()?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        Ok(output.status.success().then_some(text))
    }

    fn bootout(&self) -> std::io::Result<()> {
        launchctl(&["bootout", &format!("system/{LAUNCHD_LABEL}")])
    }

    fn bootstrap(&self) -> std::io::Result<()> {
        launchctl(&["bootstrap", "system", &plist_path().to_string_lossy()])
    }

    fn is_disabled(&self) -> bool {
        // `"com.banc.agent" => disabled`, or `=> true` before macOS 13. No
        // answer counts as disabled: the service is not touched.
        let output = Command::new("/bin/launchctl")
            .args(["print-disabled", "system"])
            .output();
        let Ok(output) = output else {
            return true;
        };
        let name = format!("\"{LAUNCHD_LABEL}\"");
        !output.status.success()
            || String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter(|line| line.trim().starts_with(&name))
                .any(|line| line.ends_with("disabled") || line.ends_with("true"))
    }

    fn list(&self) -> std::io::Result<Option<String>> {
        match std::fs::read_to_string(plist_path()) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn write_list(&self, text: &str) -> std::io::Result<()> {
        write_plist(text)
    }

    fn wait(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

pub(super) fn needs_reload() -> bool {
    reload::is_needed(&System)
}

pub(super) fn reload() -> std::io::Result<Reloaded> {
    reload::reload(&System)
}

pub(super) fn launch_reload(program: &Path, args: &[OsString]) -> std::io::Result<()> {
    let _ = launchctl(&["bootout", &format!("system/{RELOAD_LABEL}")]);
    let path = reload_plist_path();
    std::fs::write(&path, super::reload_plist(program, args))?;
    launchctl(&["bootstrap", "system", &path.to_string_lossy()])
}

/// Removes the job. launchd ends this process with it, if it is the job.
pub(super) fn finish_reload() {
    let _ = std::fs::remove_file(reload_plist_path());
    let _ = launchctl(&["bootout", &format!("system/{RELOAD_LABEL}")]);
}

/// The user logged in at the screen, `None` at the login window.
fn console_user() -> Option<u32> {
    let output = Command::new("/usr/bin/stat")
        .args(["-f", "%u", "/dev/console"])
        .output()
        .ok()?;
    let user: u32 = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .ok()?;
    (user != 0).then_some(user)
}

pub(super) fn launch_updater(program: &Path, args: &[OsString]) -> std::io::Result<()> {
    let _ = launchctl(&["bootout", &format!("system/{UPDATER_LABEL}")]);
    let path = updater_plist_path();
    std::fs::write(&path, super::updater_plist(program, args))?;
    launchctl(&["bootstrap", "system", &path.to_string_lossy()])
}

/// Removes the job. launchd ends this process with it.
pub(super) fn finish_updater() {
    let _ = std::fs::remove_file(updater_plist_path());
    let _ = launchctl(&["bootout", &format!("system/{UPDATER_LABEL}")]);
}

pub(super) fn run(main: impl FnOnce() -> u32 + Send + 'static) -> std::io::Result<u32> {
    Ok(main())
}

fn launchctl(args: &[&str]) -> std::io::Result<()> {
    let status = Command::new("/bin/launchctl").args(args).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "launchctl {} failed: {status}",
            args.join(" ")
        )))
    }
}
