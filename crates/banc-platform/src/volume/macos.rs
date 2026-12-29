//! `/Volumes/Banc` is an APFS volume added to the container of the chosen
//! disk. It shares its space, and mounts again by itself at startup.

use std::io::{Error, ErrorKind, Result, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;

use super::disks::Candidate;
use super::{apfs, read_id, Place, VolumeError};

pub(super) const PATH: &str = super::UNIX_PATH;
const NAME: &str = "Banc";
const DISKUTIL: &str = "/usr/sbin/diskutil";

pub(super) fn look(thorough: bool) -> Result<Place> {
    let path = Path::new(PATH);
    if mounted(path) {
        return Ok(Place::Volume { id: read_id(path) });
    }
    if path.symlink_metadata().is_ok() {
        // macOS would mount the volume next to it, under another name.
        return Ok(Place::Taken);
    }
    // It exists but someone unmounted it: never create a second one.
    let unmounted = thorough
        && Command::new(DISKUTIL)
            .args(["info", NAME])
            .output()?
            .status
            .success();
    Ok(if unmounted { Place::Away } else { Place::Free })
}

/// A mount point is on another device than its parent folder.
fn mounted(path: &Path) -> bool {
    match (path.metadata(), Path::new("/Volumes").metadata()) {
        (Ok(volume), Ok(parent)) => volume.dev() != parent.dev(),
        _ => false,
    }
}

fn run(args: &[&str]) -> Result<Output> {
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

/// The property list `diskutil` answers, as JSON.
fn read(args: &[&str]) -> Result<Value> {
    let list = run(args)?;
    let mut plutil = Command::new("/usr/bin/plutil")
        .args(["-convert", "json", "-o", "-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    // On another thread: with both pipes full, nobody would move.
    let writer = plutil
        .stdin
        .take()
        .map(|mut stdin| std::thread::spawn(move || stdin.write_all(&list.stdout)));
    let output = plutil.wait_with_output()?;
    if let Some(writer) = writer {
        writer
            .join()
            .map_err(|_| Error::other("plutil stopped"))??;
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

pub(super) fn plugged() -> Vec<PathBuf> {
    super::mounted_in(&[Path::new("/Volumes")])
}

pub(super) fn candidates() -> Result<Vec<Candidate>> {
    let list = read(&["apfs", "list", "-plist"])?;
    let containers = apfs::containers(&list);
    Ok(containers
        .into_iter()
        .filter_map(|container| {
            // A disk unplugged since the list was made is left out.
            let store = read(&["info", "-plist", &container.store]).ok()?;
            Some(container.on(&store))
        })
        .collect())
}

/// The commands of prototype P1.
pub(super) fn create(chosen: &Candidate) -> std::result::Result<(), VolumeError> {
    run(&["apfs", "addVolume", &chosen.place, "APFS", NAME])?;
    // Created as root: without this, an editor who is not an administrator
    // cannot write to it.
    run(&["disableOwnership", PATH])?;
    if mounted(Path::new(PATH)) {
        Ok(())
    } else {
        Err(Error::other("the volume was created but is not mounted").into())
    }
}

/// The identifier of the APFS volume.
pub(super) fn home() -> Option<String> {
    let info = read(&["info", "-plist", PATH]).ok()?;
    Some(info["VolumeUUID"].as_str()?.to_owned())
}

pub(super) fn attach(id: Option<&str>, home: Option<&str>, asked: bool) -> Result<()> {
    let path = Path::new(PATH);
    if mounted(path) {
        // Another disk with the same name: only a person can eject it.
        return Ok(());
    }
    // macOS gives this name to the volume when its place is not free.
    let beside = id.and_then(|id| {
        (1..=9)
            .map(|n| PathBuf::from(format!("{PATH} {n}")))
            .find(|place| read_id(place).as_deref() == Some(id))
    });
    if beside.is_none() && !asked {
        return Ok(());
    }
    // What a disk pulled out left behind. Only ever removes an empty folder.
    match std::fs::remove_dir(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    if let Some(place) = beside {
        run(&["unmount", &place.to_string_lossy()])?;
    }
    run(&["mount", home.unwrap_or(NAME)])?;
    Ok(())
}
