use std::path::Path;
use std::process::Command;

use std::ffi::OsString;

use super::{SYSTEMD_UNIT, UPDATER_LABEL};

const UNIT_DIR: &str = "/etc/systemd/system";
/// Where a package puts its unit. `/lib` on a Debian that did not merge it
/// with `/usr/lib`.
const PACKAGE_UNIT_DIRS: &[&str] = &["/usr/lib/systemd/system", "/lib/systemd/system"];

/// The unit of the package, if there is one. It is never written twice: a
/// unit in `/etc` hides the one of the package, and would go on naming an old
/// program after an update of the package.
fn is_packaged() -> bool {
    PACKAGE_UNIT_DIRS
        .iter()
        .any(|dir| Path::new(dir).join(SYSTEMD_UNIT).exists())
}

pub(super) fn install(program: &Path) -> std::io::Result<()> {
    if is_packaged() {
        if crate::package::of_program(program).is_none() {
            return Err(std::io::Error::other(
                "the Banc package has its own service: remove it first",
            ));
        }
        drop_own_unit()?;
    } else {
        let path = Path::new(UNIT_DIR).join(SYSTEMD_UNIT);
        std::fs::write(&path, super::systemd_unit(program))?;
    }
    if !is_running_systemd() {
        // An image being prepared: the service starts with the machine.
        return systemctl(&["enable", SYSTEMD_UNIT]);
    }
    systemctl(&["daemon-reload"])?;
    // Not `enable`: the link may still lead to a unit that was removed.
    systemctl(&["reenable", SYSTEMD_UNIT])?;
    // A unit that was already running keeps the old binary otherwise.
    systemctl(&["restart", SYSTEMD_UNIT])
}

/// Removes the unit written before there was a package, unless someone
/// changed it.
fn drop_own_unit() -> std::io::Result<()> {
    let path = Path::new(UNIT_DIR).join(SYSTEMD_UNIT);
    match std::fs::read_to_string(&path) {
        Ok(text) if super::is_own_unit(&text) => std::fs::remove_file(&path),
        _ => Ok(()),
    }
}

fn is_running_systemd() -> bool {
    Path::new("/run/systemd/system").exists()
}

pub(super) fn restart_if_enabled() -> std::io::Result<()> {
    if !is_running_systemd() {
        return Ok(());
    }
    systemctl(&["daemon-reload"])?;
    if systemctl(&["is-enabled", "--quiet", SYSTEMD_UNIT]).is_ok() {
        systemctl(&["restart", SYSTEMD_UNIT])
    } else {
        Ok(())
    }
}

pub(super) fn is_installed() -> bool {
    is_packaged() || Path::new(UNIT_DIR).join(SYSTEMD_UNIT).exists()
}

pub(super) fn uninstall() -> std::io::Result<()> {
    // Not installed: nothing to stop.
    let _ = systemctl(&["disable", "--now", SYSTEMD_UNIT]);
    match std::fs::remove_file(Path::new(UNIT_DIR).join(SYSTEMD_UNIT)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    if is_running_systemd() {
        systemctl(&["daemon-reload"])
    } else {
        Ok(())
    }
}

pub(super) fn stop() -> std::io::Result<()> {
    systemctl(&["stop", SYSTEMD_UNIT])
}

pub(super) fn start() -> std::io::Result<()> {
    crate::package::relabel(Path::new(crate::package::ROOT));
    systemctl(&["start", SYSTEMD_UNIT])
}

/// `Restart=always` is in the unit, and the package starts the tray icon
/// (`/etc/xdg/autostart`).
pub(super) fn keep_running(_session: &Path) -> std::io::Result<()> {
    Ok(())
}

/// A transient unit: stopping the service does not end it.
pub(super) fn launch_updater(program: &Path, args: &[OsString]) -> std::io::Result<()> {
    let status = Command::new("systemd-run")
        .arg(format!("--unit={UPDATER_LABEL}"))
        .args(["--collect", "--quiet"])
        .arg(program)
        .args(args)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "systemd-run failed: {status}"
        )))
    }
}

pub(super) fn finish_updater() {}

pub(super) fn stop_updater() {
    let unit = format!("{UPDATER_LABEL}.service");
    if is_running_systemd() && systemctl(&["is-active", "--quiet", &unit]).is_ok() {
        if let Err(error) = systemctl(&["stop", &unit]) {
            tracing::warn!(name: "update_stop_failed", "stopping an update: {error}");
        }
    }
}

/// Only launchd keeps an old registration: what is written here counts from
/// the next start of the service.
pub(super) fn needs_reload() -> bool {
    false
}

pub(super) fn launch_reload(_program: &Path, _args: &[OsString]) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

pub(super) fn reload() -> std::io::Result<super::Reloaded> {
    Ok(super::Reloaded::NotNeeded)
}

pub(super) fn finish_reload() {}

pub(super) fn run(main: impl FnOnce() -> u32 + Send + 'static) -> std::io::Result<u32> {
    Ok(main())
}

fn systemctl(args: &[&str]) -> std::io::Result<()> {
    let status = Command::new("systemctl").args(args).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "systemctl {} failed: {status}",
            args.join(" ")
        )))
    }
}
