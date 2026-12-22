use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::VolumeError;

pub(super) const PATH: &str = super::UNIX_PATH;

pub(super) fn ensure() -> Result<(), VolumeError> {
    ensure_at(Path::new(PATH))
}

/// A folder, a mount point or a link to one, made beforehand, is used as is.
fn ensure_at(path: &Path) -> Result<(), VolumeError> {
    if path.is_dir() {
        return Ok(());
    }
    if path.symlink_metadata().is_ok() {
        return Err(VolumeError::Occupied(path.to_owned()));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::create_dir(path)?;
    // The service creates it, the editors write to it.
    std::fs::set_permissions(path, Permissions::from_mode(0o777))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn created_once_and_writable_by_everyone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Volumes/Banc");
        ensure_at(&path).unwrap();
        let mode = path.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o777);
        std::fs::write(path.join("kept"), b"x").unwrap();
        ensure_at(&path).unwrap();
        assert!(path.join("kept").exists());
    }

    #[test]
    fn a_file_or_a_dead_link_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Banc");
        std::os::unix::fs::symlink(dir.path().join("unplugged"), &path).unwrap();
        assert!(matches!(ensure_at(&path), Err(VolumeError::Occupied(_))));
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, b"x").unwrap();
        assert!(matches!(ensure_at(&path), Err(VolumeError::Occupied(_))));
    }
}
