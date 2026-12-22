use std::path::Path;
use std::process::Command;

use std::ffi::OsString;

use super::{SYSTEMD_UNIT, UPDATER_LABEL};

const UNIT_DIR: &str = "/etc/systemd/system";

pub(super) fn install(program: &Path) -> std::io::Result<()> {
    let path = Path::new(UNIT_DIR).join(SYSTEMD_UNIT);
    std::fs::write(&path, super::systemd_unit(program))?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", SYSTEMD_UNIT])?;
    // A unit that was already running keeps the old binary otherwise.
    systemctl(&["restart", SYSTEMD_UNIT])
}

pub(super) fn is_installed() -> bool {
    Path::new(UNIT_DIR).join(SYSTEMD_UNIT).exists()
}

pub(super) fn uninstall() -> std::io::Result<()> {
    // Not installed: nothing to stop.
    let _ = systemctl(&["disable", "--now", SYSTEMD_UNIT]);
    match std::fs::remove_file(Path::new(UNIT_DIR).join(SYSTEMD_UNIT)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    systemctl(&["daemon-reload"])
}

pub(super) fn stop() -> std::io::Result<()> {
    systemctl(&["stop", SYSTEMD_UNIT])
}

pub(super) fn start() -> std::io::Result<()> {
    systemctl(&["start", SYSTEMD_UNIT])
}

/// `Restart=always` is in the unit, and there is no tray icon on Linux yet.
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
