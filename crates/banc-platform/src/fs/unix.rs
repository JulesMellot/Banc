use std::fs::{File, OpenOptions};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Mode 0600, set at creation: the file is never readable by others, even
/// for an instant.
pub(super) fn create_private(path: &Path) -> std::io::Result<File> {
    // A leftover temporary file may have other permissions.
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

pub(super) fn set_installed_mode(path: &Path, executable: bool) -> std::io::Result<()> {
    let mode = if executable { 0o755 } else { 0o644 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

pub(super) fn create_private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().mode(0o700).create(path)
}

/// Whatever the process's umask is.
pub(super) fn create_protected_dir(path: &Path) -> std::io::Result<()> {
    create_private_dir(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

pub(super) fn is_protected_dir(path: &Path) -> std::io::Result<bool> {
    let found = std::fs::symlink_metadata(path)?;
    Ok(found.uid() == rustix::process::geteuid().as_raw() && found.mode() & 0o022 == 0)
}

pub(super) fn open_held(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

pub(super) fn create_user_dir(path: &Path) -> std::io::Result<()> {
    create_private_dir(path)
}

pub(super) fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

pub(super) fn plain_path(path: PathBuf) -> PathBuf {
    path
}

pub(super) fn disk_space(path: &Path) -> std::io::Result<super::Space> {
    let disk = rustix::fs::statvfs(path)?;
    Ok(super::Space {
        available: disk.f_bavail.saturating_mul(disk.f_frsize),
        total: disk.f_blocks.saturating_mul(disk.f_frsize),
    })
}

pub(super) fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // This kind of disk does not know how: two steps, but nothing is
        // replaced either.
        Err(rustix::io::Errno::INVAL | rustix::io::Errno::NOTSUP) => {
            std::fs::hard_link(from, to)?;
            std::fs::remove_file(from)?;
        }
        renamed => renamed?,
    }
    // The new name survives a power cut too.
    match to.parent() {
        Some(folder) => File::open(folder)?.sync_all(),
        None => Ok(()),
    }
}

pub(super) fn open_uncached(path: &Path) -> std::io::Result<File> {
    let file = File::open(path)?;
    avoid_cache(&file);
    Ok(file)
}

/// Forgets the pages already written to the disk.
#[cfg(target_os = "linux")]
pub(super) fn avoid_cache(file: &File) {
    let _ = rustix::fs::fadvise(file, 0, None, rustix::fs::Advice::DontNeed);
}

/// Goes around the memory of the system from now on.
#[cfg(target_os = "macos")]
pub(super) fn avoid_cache(file: &File) {
    let _ = rustix::fs::fcntl_nocache(file, true);
}

pub(super) fn is_mount_root(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return true;
    };
    let device = |path: &Path| std::fs::metadata(path).map(|metadata| metadata.dev()).ok();
    device(path).is_some_and(|ours| device(parent).is_some_and(|above| ours != above))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn owner_only() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("secret");
        super::super::write_private(&path, b"x").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_replaced_file_keeps_its_mode() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.dat");
        std::fs::write(&path, b"old").unwrap();
        for expected in [0o644, 0o600, 0o664] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(expected)).unwrap();
            super::super::replace(&path, b"new").unwrap();
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, expected);
        }
    }

    #[test]
    fn a_private_folder_is_closed_to_others() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("private");
        super::super::create_private_dir(&dir).unwrap();
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn installed_modes() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("program");
        std::fs::write(&path, b"x").unwrap();
        for (executable, expected) in [(true, 0o755), (false, 0o644)] {
            super::super::set_installed_mode(&path, executable).unwrap();
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, expected);
        }
    }
}
