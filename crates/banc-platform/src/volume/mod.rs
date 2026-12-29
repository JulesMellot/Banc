//! The Banc volume: the same path on every workstation, because Resolve
//! stores absolute paths (section 4 of the plan). A real local volume, with
//! no driver, on a disk that a person chose.
//!
//! Created by the service, which already has the rights: the user has
//! nothing to type. A caller never gives a path, only the identifier of a
//! disk that this module lists again before using it.
//!
//! A disk can be unplugged, and leave behind an empty folder at the same
//! path, or another disk. So the volume carries a file, [`MARKER`]: without
//! it, nothing at this path is the Banc volume.

use std::fs::OpenOptions;
use std::io::{Error, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use banc_proto::local::Disk;

#[cfg(any(target_os = "macos", test))]
mod apfs;
mod disks;
pub(crate) mod open;
pub use disks::preferred;
pub use open::{open_file, remove_empty_folder, remove_file, Seen};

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
#[cfg(target_os = "windows")]
pub(crate) use windows::is_local_drive;

/// The volume on macOS and Linux.
pub const UNIX_PATH: &str = "/Volumes/Banc";
/// The volume on Windows.
pub const WINDOWS_PATH: &str = r"B:\";

/// At the root of the volume, hidden, and so never the name of a project.
/// Holds the volume's identifier and nothing else.
pub const MARKER: &str = ".banc-volume";
/// Hexadecimal characters of the identifier.
const ID_LEN: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum VolumeError {
    /// Something else is at the volume's place. Banc does not touch it.
    #[error("{0} is already used by something else")]
    Occupied(PathBuf),
    #[error("this disk is not there any more, or cannot hold the volume")]
    UnknownDisk,
    #[error("the Banc volume: {0}")]
    Io(#[from] Error),
}

/// What is at the volume's place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// Nothing: the volume can be created.
    Free,
    /// Something Banc did not make, and that cannot be the volume.
    Taken,
    /// A volume was set up, and its disk is not there.
    Away,
    /// A folder or a disk, with the identifier it carries.
    Volume { id: Option<String> },
}

/// Where the volume is on this system, whether it exists or not.
pub fn path() -> &'static Path {
    Path::new(os::PATH)
}

/// Whether the Banc volume is there, for a program of the user. A folder
/// chosen with `--volume`, for development, only has to exist.
pub fn is_present(volume: &Path) -> bool {
    is_there(volume, volume == path())
}

fn is_there(volume: &Path, marked: bool) -> bool {
    volume.is_dir() && (!marked || read_id(volume).is_some())
}

/// Looks at the volume's place. `thorough` also runs system commands: not at
/// each status request.
pub fn look(thorough: bool) -> std::io::Result<Place> {
    os::look(thorough)
}

/// The disks that can hold the volume, fixed ones with a suitable file
/// system. Runs system commands: not for an async thread.
pub fn disks() -> std::io::Result<Vec<Disk>> {
    let found = os::candidates()?;
    Ok(disks::usable(found).into_iter().map(|c| c.disk).collect())
}

/// The tops of the disks and cards that are plugged in, as a person sees
/// them: neither the disk of the system nor the Banc volume. Only looks at
/// names, and asks no driver.
pub fn plugged() -> Vec<PathBuf> {
    let mut found = os::plugged();
    found.retain(|top| top != path());
    found.sort();
    found
}

/// The tops of disks right in one of these folders, or one folder below: a
/// system that keeps one for each user. Links are not followed.
#[cfg(unix)]
fn mounted_in(folders: &[&Path]) -> Vec<PathBuf> {
    let inside = |folder: &Path| -> Vec<PathBuf> {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        entries
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path())
            .collect()
    };
    let is_top = |path: &PathBuf| crate::fs::is_mount_root(path);
    let mut found = Vec::new();
    for one in folders.iter().flat_map(|folder| inside(folder)) {
        if is_top(&one) {
            found.push(one);
        } else {
            found.extend(inside(&one).into_iter().filter(is_top));
        }
    }
    found
}

/// Creates the volume on the disk with this identifier, if the place is
/// free. Formats, resizes and erases nothing.
pub fn create(disk: &str) -> Result<Disk, VolumeError> {
    if look(true)? != Place::Free {
        return Err(VolumeError::Occupied(path().to_owned()));
    }
    let chosen = disks::usable(os::candidates()?)
        .into_iter()
        .find(|candidate| candidate.disk.id == disk)
        .ok_or(VolumeError::UnknownDisk)?;
    os::create(&chosen)?;
    Ok(chosen.disk)
}

/// Where the volume really is, in a form that a restart or another port does
/// not change. `None` when the system cannot tell. Runs system commands.
pub fn home() -> Option<String> {
    os::home()
}

/// Puts the volume back at its place if its disk is there: another drive
/// letter or mount point, or a disk nobody mounted. `id` and `home` are what
/// the agent kept. `asked`: a person waits for it. Without that, a disk
/// someone ejected is not mounted again.
pub fn attach(id: Option<&str>, home: Option<&str>, asked: bool) -> std::io::Result<()> {
    os::attach(id, home, asked)
}

/// The identifier that this folder carries.
pub fn read_id(volume: &Path) -> Option<String> {
    let mut text = String::new();
    open::open_marker(volume)
        .ok()?
        .take(ID_LEN as u64 + 1)
        .read_to_string(&mut text)
        .ok()?;
    let valid = text.len() == ID_LEN && text.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then_some(text)
}

/// Gives this folder an identifier. What is in the way is not one: a marker
/// cut by a crash, or a link someone put there, which is not followed.
pub fn write_id(volume: &Path, id: &str) -> std::io::Result<()> {
    let path = volume.join(MARKER);
    match std::fs::remove_file(&path) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(id.as_bytes())?;
    file.sync_all()
}

pub fn new_id() -> std::io::Result<String> {
    let mut bytes = [0u8; ID_LEN / 2];
    getrandom::fill(&mut bytes).map_err(|error| Error::other(error.to_string()))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Whether a folder found where the volume should be created can be used: a
/// volume of before, or nothing in it.
#[cfg(any(target_os = "linux", target_os = "windows", test))]
fn is_reusable(folder: &Path) -> std::io::Result<bool> {
    Ok(read_id(folder).is_some() || std::fs::read_dir(folder)?.next().is_none())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// The most dangerous case: the disk is gone, its folder stays.
    #[test]
    fn an_empty_mount_point_is_not_the_volume() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_there(dir.path(), true));
        let id = new_id().unwrap();
        write_id(dir.path(), &id).unwrap();
        assert!(is_there(dir.path(), true));
        assert_eq!(read_id(dir.path()), Some(id));
        assert!(!is_there(&dir.path().join("unplugged"), true));
        // The volume of this system, as opposed to a folder of development.
        assert!(is_present(dir.path()));
        assert!(!is_present(&dir.path().join("unplugged")));
    }

    #[test]
    fn only_a_whole_identifier_counts() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join(MARKER);
        for wrong in [
            "",
            "abc",
            "not hexadecimal, but 32 letters.",
            &"a".repeat(33),
        ] {
            fs::write(&marker, wrong).unwrap();
            assert_eq!(read_id(dir.path()), None, "{wrong}");
        }
        // Cut by a crash: written again.
        let id = new_id().unwrap();
        write_id(dir.path(), &id).unwrap();
        assert_eq!(read_id(dir.path()), Some(id));
        assert_ne!(new_id().unwrap(), new_id().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_the_marker_is_neither_read_nor_followed() {
        let dir = tempfile::tempdir().unwrap();
        let (volume, secret) = (dir.path().join("volume"), dir.path().join("secret"));
        fs::create_dir(&volume).unwrap();
        fs::write(&secret, "a".repeat(ID_LEN)).unwrap();
        std::os::unix::fs::symlink(&secret, volume.join(MARKER)).unwrap();
        assert_eq!(read_id(&volume), None);
        write_id(&volume, &"b".repeat(ID_LEN)).unwrap();
        assert_eq!(read_id(&volume), Some("b".repeat(ID_LEN)));
        assert_eq!(fs::read_to_string(&secret).unwrap(), "a".repeat(ID_LEN));
    }

    #[test]
    fn someone_elses_folder_is_not_reused() {
        let dir = tempfile::tempdir().unwrap();
        assert!(is_reusable(dir.path()).unwrap());
        fs::write(dir.path().join("holidays.jpg"), b"x").unwrap();
        assert!(!is_reusable(dir.path()).unwrap());
        write_id(dir.path(), &new_id().unwrap()).unwrap();
        assert!(is_reusable(dir.path()).unwrap());
    }
}
