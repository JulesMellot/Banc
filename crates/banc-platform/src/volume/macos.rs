use std::io::{Error, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use super::VolumeError;

pub(super) const PATH: &str = super::UNIX_PATH;
const NAME: &str = "Banc";
const DISKUTIL: &str = "/usr/sbin/diskutil";
/// The volume that holds the users' files: its container has the space.
const DATA: &str = "/System/Volumes/Data";

/// The commands of prototype P1. An APFS volume shares the space of its
/// container and mounts again by itself at startup.
pub(super) fn ensure() -> Result<(), VolumeError> {
    let path = Path::new(PATH);
    if mounted(path) {
        return Ok(());
    }
    // macOS would mount the volume next to it, under another name.
    if path.symlink_metadata().is_ok() {
        return Err(VolumeError::Occupied(path.to_owned()));
    }
    // It exists but someone unmounted it: never create a second one.
    if Command::new(DISKUTIL)
        .args(["info", NAME])
        .output()?
        .status
        .success()
    {
        run(&["mount", NAME])?;
    } else {
        let container = container()?;
        run(&["apfs", "addVolume", &container, "APFS", NAME])?;
        // Created as root: without this, an editor who is not an
        // administrator cannot write to it.
        run(&["disableOwnership", PATH])?;
    }
    if mounted(path) {
        Ok(())
    } else {
        Err(Error::other("the volume was created but is not mounted").into())
    }
}

/// A mount point is on another device than its parent folder.
fn mounted(path: &Path) -> bool {
    match (path.metadata(), Path::new("/Volumes").metadata()) {
        (Ok(volume), Ok(parent)) => volume.dev() != parent.dev(),
        _ => false,
    }
}

fn run(args: &[&str]) -> Result<Output, Error> {
    let output = Command::new(DISKUTIL).args(args).output()?;
    if output.status.success() {
        Ok(output)
    } else {
        let reason = String::from_utf8_lossy(&output.stderr);
        Err(Error::other(format!(
            "diskutil {}: {}",
            args.join(" "),
            reason.trim()
        )))
    }
}

/// The APFS container of the internal disk, `disk3` for example.
fn container() -> Result<String, Error> {
    let info = run(&["info", "-plist", DATA])?;
    let mut plutil = Command::new("/usr/bin/plutil")
        .args(["-extract", "APFSContainerReference", "raw", "-o", "-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = plutil.stdin.take() {
        stdin.write_all(&info.stdout)?;
    }
    let output = plutil.wait_with_output()?;
    let name = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if output.status.success() && name.starts_with("disk") {
        Ok(name)
    } else {
        Err(Error::other("the disk of this Mac has no APFS container"))
    }
}
