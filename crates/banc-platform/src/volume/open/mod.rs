//! Opens a file of the volume for the service.
//!
//! The service runs as the system, and every local user can write to the
//! volume: a link placed there must not make the service read, and share
//! with the team, a file its author could not read. The path is walked from
//! the volume one folder at a time, each opened from the previous one and
//! never through a link, and every check looks at the open file rather than
//! at its name. Swapping a folder for a link in the middle changes nothing.

use std::fs::{self, File, Metadata};
use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use std::time::SystemTime;

use banc_proto::project::{valid_name, valid_path};

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use unix as os;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as os;

/// What is there will never be opened, whoever asks: [`ErrorKind::InvalidInput`],
/// unlike a file that is missing or cannot be read for now.
fn refused(reason: &str) -> Error {
    Error::new(ErrorKind::InvalidInput, reason)
}

/// Opens `<project>/<path in the project>` under `volume`, for reading.
///
/// Refuses anything but a regular file with a single name: symbolic links
/// and junctions at any level below the volume, files with another hard
/// link, folders, devices, pipes. The volume itself may be a link, set up by
/// the administrator.
pub fn open_file(volume: &Path, path: &str) -> Result<File> {
    check(path)?;
    os::open(volume, path)
}

fn check(path: &str) -> Result<()> {
    let valid = path
        .split_once('/')
        .is_some_and(|(project, inside)| valid_name(project) && valid_path(inside));
    if valid {
        Ok(())
    } else {
        Err(refused("not the path of a project file"))
    }
}

/// Size and date of a file when it was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl Seen {
    pub fn of(metadata: &Metadata) -> Self {
        Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
        }
    }

    /// Without a date, nothing tells that a file is still the same.
    fn matches(self, metadata: &Metadata) -> bool {
        self.modified.is_some() && self == Self::of(metadata)
    }
}

/// Deletes `<project>/<path in the project>`, with the care of
/// [`open_file`], and only if it is still `file`, opened by it and read as
/// `seen`. A file that took its place or changed since stays. For the
/// programs of the user, never the service.
pub fn remove_file(volume: &Path, path: &str, file: &File, seen: Seen) -> Result<()> {
    check(path)?;
    os::remove(volume, path, file, seen)
}

/// What the Finder and the Explorer leave in the folders they show. It is
/// worth nothing without the files next to it.
const LEFT_BEHIND: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];

/// Deletes the folder `<project>/<path in the project>` if nothing is left
/// in it, apart from the files that the systems put there by themselves.
/// `false`: something else is there, and nothing was touched. Refuses a link
/// at any level. For the programs of the user, never the service.
pub fn remove_empty_folder(volume: &Path, path: &str) -> Result<bool> {
    check(path)?;
    os::find(volume, path)?;
    let folder = volume.join(path);
    let mut left = Vec::new();
    for entry in fs::read_dir(&folder)? {
        let entry = entry?;
        let known = entry.file_name().to_str().is_some_and(|name| {
            LEFT_BEHIND
                .iter()
                .any(|known| name.eq_ignore_ascii_case(known))
        });
        if !known || !entry.file_type()?.is_file() {
            return Ok(false);
        }
        left.push(entry.path());
    }
    for file in left {
        fs::remove_file(file)?;
    }
    // Refused by the system if something came meanwhile.
    fs::remove_dir(&folder)?;
    Ok(true)
}

/// Opens a regular file below `root`, a folder of the system, with the same
/// care. `path` is already checked: names separated by `/`, never `..`.
pub(crate) fn open_below(root: &Path, path: &str) -> Result<File> {
    os::open(root, path)
}

/// Succeeds if `path` is a file or a folder below `root`. Reads nothing, and
/// refuses a link at any level, like [`open_below`].
pub(crate) fn find_below(root: &Path, path: &str) -> Result<()> {
    os::find(root, path)
}

/// Opens the marker of `volume`, with the same care.
pub(super) fn open_marker(volume: &Path) -> Result<File> {
    os::open(volume, super::MARKER)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Read;

    use super::*;

    /// A volume with one project file, and a secret next to the volume.
    fn volume() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let volume = dir.path().join("volume");
        fs::create_dir_all(volume.join("Film/Audio")).unwrap();
        fs::write(volume.join("Film/Audio/a.wav"), b"music").unwrap();
        fs::create_dir(dir.path().join("private")).unwrap();
        fs::write(dir.path().join("private/a.wav"), b"secret").unwrap();
        (dir, volume)
    }

    pub(super) fn assert_refused(volume: &Path, path: &str) {
        let error = open_file(volume, path).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{path}: {error}");
    }

    #[test]
    fn a_project_file_opens() {
        let (_dir, volume) = volume();
        let mut content = String::new();
        open_file(&volume, "Film/Audio/a.wav")
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "music");
    }

    #[test]
    fn paths_that_are_not_those_of_a_project_file_are_refused() {
        let (dir, volume) = volume();
        let absolute = dir.path().join("private/a.wav");
        for path in [
            absolute.to_str().unwrap(),
            "/etc/passwd",
            r"C:\Windows\win.ini",
            r"\\server\share\a.wav",
            r"\\?\C:\a.wav",
            "C:/a.wav",
            "",
            "Film",
            "Film/",
            "../private/a.wav",
            "Film/../../private/a.wav",
            "Film/./Audio/a.wav",
            "Film//a.wav",
            r"Film\Audio\a.wav",
            "Film/Audio/a.wav:stream",
            "Film/.banc/index.json",
            ".hidden/Audio/a.wav",
        ] {
            assert_refused(&volume, path);
        }
    }

    #[test]
    fn only_the_file_that_was_read_is_deleted() {
        let (_dir, volume) = volume();
        let path = "Film/Audio/a.wav";
        let full = volume.join(path);
        let read = || {
            let file = open_file(&volume, path).unwrap();
            let seen = Seen::of(&file.metadata().unwrap());
            (file, seen)
        };
        let (file, seen) = read();
        fs::write(&full, b"longer than before").unwrap();
        remove_file(&volume, path, &file, seen).unwrap_err();

        // Another file with the same size and date.
        let (file, seen) = read();
        fs::rename(&full, volume.join("Film/Audio/old.wav")).unwrap();
        fs::write(&full, b"LONGER THAN BEFORE").unwrap();
        let other = File::options().write(true).open(&full).unwrap();
        other.set_modified(seen.modified.unwrap()).unwrap();
        drop(other);
        remove_file(&volume, path, &file, seen).unwrap_err();
        assert_eq!(fs::read(&full).unwrap(), b"LONGER THAN BEFORE");

        let (file, seen) = read();
        let undated = Seen {
            modified: None,
            ..seen
        };
        remove_file(&volume, path, &file, undated).unwrap_err();
        for wrong in ["Film/../Film/Audio/a.wav", "Film/.banc/index.json", "Film"] {
            let error = remove_file(&volume, wrong, &file, seen).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidInput, "{wrong}");
        }
        assert!(full.exists());
        remove_file(&volume, path, &file, seen).unwrap();
        assert!(!full.exists() && volume.join("Film/Audio/old.wav").exists());
    }

    #[test]
    fn a_file_made_read_only_can_be_deleted() {
        let (_dir, volume) = volume();
        let path = "Film/Audio/a.wav";
        let full = volume.join(path);
        let mut rights = fs::metadata(&full).unwrap().permissions();
        rights.set_readonly(true);
        fs::set_permissions(&full, rights).unwrap();
        let file = open_file(&volume, path).unwrap();
        let seen = Seen::of(&file.metadata().unwrap());
        remove_file(&volume, path, &file, seen).unwrap();
        assert!(!full.exists());
    }

    #[test]
    fn only_an_empty_folder_goes() {
        let (_dir, volume) = volume();
        let audio = volume.join("Film/Audio");
        fs::write(audio.join(".DS_Store"), b"x").unwrap();
        assert!(!remove_empty_folder(&volume, "Film/Audio").unwrap());
        assert!(audio.join(".DS_Store").exists(), "nothing was touched");

        fs::remove_file(audio.join("a.wav")).unwrap();
        for hidden in [".mine", "._a.wav"] {
            fs::write(audio.join(hidden), b"x").unwrap();
            assert!(!remove_empty_folder(&volume, "Film/Audio").unwrap());
            fs::remove_file(audio.join(hidden)).unwrap();
        }
        // A folder with such a name is someone's.
        fs::create_dir(audio.join("Thumbs.db")).unwrap();
        assert!(!remove_empty_folder(&volume, "Film/Audio").unwrap());
        fs::remove_dir(audio.join("Thumbs.db")).unwrap();

        fs::write(audio.join("thumbs.db"), b"x").unwrap();
        assert!(remove_empty_folder(&volume, "Film/Audio").unwrap());
        assert!(!audio.exists() && volume.join("Film").exists());

        for wrong in ["Film", "Film/.banc", "Film/../Film/Audio", "/tmp"] {
            let error = remove_empty_folder(&volume, wrong).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidInput, "{wrong}");
        }
        let missing = remove_empty_folder(&volume, "Film/Audio").unwrap_err();
        assert_eq!(missing.kind(), ErrorKind::NotFound);
    }

    #[test]
    fn a_missing_file_is_not_a_refusal() {
        let (dir, volume) = volume();
        for path in ["Film/Audio/b.wav", "Film/Media/a.wav", "Other/a.wav"] {
            let error = open_file(&volume, path).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::NotFound, "{path}: {error}");
        }
        let unplugged = open_file(&dir.path().join("unplugged"), "Film/Audio/a.wav");
        assert_eq!(unplugged.unwrap_err().kind(), ErrorKind::NotFound);
    }

    #[test]
    fn a_hard_link_is_refused_under_both_names() {
        let (dir, volume) = volume();
        let link = volume.join("Film/Audio/link.wav");
        fs::hard_link(dir.path().join("private/a.wav"), &link).unwrap();
        assert_refused(&volume, "Film/Audio/link.wav");
        fs::hard_link(
            volume.join("Film/Audio/a.wav"),
            volume.join("Film/Audio/b.wav"),
        )
        .unwrap();
        assert_refused(&volume, "Film/Audio/a.wav");
        // Back to a single name, it is an ordinary file again.
        fs::remove_file(volume.join("Film/Audio/b.wav")).unwrap();
        assert!(open_file(&volume, "Film/Audio/a.wav").is_ok());
    }

    #[test]
    fn a_folder_is_not_a_file_nor_a_file_a_folder() {
        let (_dir, volume) = volume();
        assert_refused(&volume, "Film/Audio");
        assert_refused(&volume, "Film/Audio/a.wav/b.wav");
    }
}
