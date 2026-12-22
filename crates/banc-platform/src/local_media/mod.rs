//! Where Resolve keeps its cache and its stills: on the workstation's own
//! disk, outside the Banc volume, and at the same path on every machine of
//! an OS. Resolve writes this path in the project, which is shared: with a
//! user's name in it, it would not exist for the others.

use std::io;
use std::path::{Path, PathBuf};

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

/// The folder on this system, whether it exists or not.
pub fn path() -> &'static Path {
    Path::new(os::PATH)
}

/// The part that needs the rights of the service. Nothing on macOS and
/// Windows, where any account may create the folder.
pub fn prepare() -> io::Result<()> {
    os::prepare()
}

/// Creates a folder in it, as the user, for every user of the workstation.
pub fn create(name: &str) -> io::Result<PathBuf> {
    let folder = path().join(name);
    os::create(&folder)?;
    Ok(folder)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix {
    use std::fs::{create_dir, set_permissions, Permissions};
    use std::io::{Error, ErrorKind, Result};
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    /// Open to everyone if it is new. One made beforehand is used as is.
    pub(super) fn open_dir(path: &Path) -> Result<()> {
        match create_dir(path) {
            Ok(()) => set_permissions(path, Permissions::from_mode(0o777)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists && path.is_dir() => Ok(()),
            Err(error) => Err(Error::new(
                error.kind(),
                format!("{}: {error}", path.display()),
            )),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn open_to_everyone_and_made_once() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("Banc");
            open_dir(&path).unwrap();
            let mode = || path.metadata().unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(), 0o777);
            // Someone's own choice stays.
            set_permissions(&path, Permissions::from_mode(0o750)).unwrap();
            open_dir(&path).unwrap();
            assert_eq!(mode(), 0o750);
        }

        #[test]
        fn a_file_in_its_place_is_left_alone() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("Banc");
            std::fs::write(&path, b"x").unwrap();
            assert!(open_dir(&path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), b"x");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_for_every_user_and_outside_the_volume() {
        assert!(path().is_absolute());
        assert!(!path().starts_with(crate::volume::path()));
        for name in ["HOME", "USERPROFILE"] {
            if let Some(home) = std::env::var_os(name) {
                assert!(!path().starts_with(home));
            }
        }
    }
}
