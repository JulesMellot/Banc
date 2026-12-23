//! Opens a file of the volume for the service.
//!
//! The service runs as the system, and every local user can write to the
//! volume: a link placed there must not make the service read, and share
//! with the team, a file its author could not read. The path is walked from
//! the volume one folder at a time, each opened from the previous one and
//! never through a link, and every check looks at the open file rather than
//! at its name. Swapping a folder for a link in the middle changes nothing.

use std::fs::File;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;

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
    let valid = path
        .split_once('/')
        .is_some_and(|(project, inside)| valid_name(project) && valid_path(inside));
    if !valid {
        return Err(refused("not the path of a project file"));
    }
    os::open(volume, path)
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
