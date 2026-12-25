//! Files that only the owner of the process may read.

use std::fs::File;
use std::io::{Error, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use unix as os;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as os;

/// Writes a file readable by its owner only, in a single step: the content
/// goes to a temporary file in the same folder, which is then renamed. A
/// crash never leaves a half-written file.
///
/// For the server's own key, on the VPS, which has no OS keychain. The
/// workstations keep their secrets in the keychain.
pub fn write_private(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    std::fs::create_dir_all(dir)?;
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let temporary = dir.join(name);
    let mut file = os::create_private(&temporary)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, path)
}

/// Replaces a file that belongs to someone else's program, in a single step
/// and with the permissions it had. On failure, the file is as it was.
pub fn replace(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let permissions = std::fs::metadata(path)?.permissions();
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".banc-tmp");
    let temporary = path.with_file_name(name);
    let written = os::create_private(&temporary).and_then(|mut file| {
        file.write_all(content)?;
        file.set_permissions(permissions)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

/// Permissions of a file of an installed application.
pub fn set_installed_mode(path: &Path, executable: bool) -> std::io::Result<()> {
    os::set_installed_mode(path, executable)
}

/// Makes `path` an empty folder that only the system and administrators can
/// enter. Whatever was there is removed first, including a folder prepared
/// by someone else: what is about to run from it must not be replaceable by
/// a local user.
pub fn create_private_dir(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    os::create_private_dir(path)
}

/// Makes `path` an empty folder that only the system and administrators can
/// change, and that everyone can read: a person has to be able to open the
/// installer it holds.
pub fn create_protected_dir(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(found) if found.is_dir() => std::fs::remove_dir_all(path)?,
        Ok(_) => std::fs::remove_file(path)?,
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    os::create_protected_dir(path)
}

/// Whether `path` is a folder made by [`create_protected_dir`], and not one
/// that a local user prepared under the same name.
pub fn is_protected_dir(path: &Path) -> std::io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(found) if found.is_dir() => os::is_protected_dir(path),
        Ok(_) => Ok(false),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Opens a file that is about to be checked, then run. On Windows, nobody
/// can write to it, replace it or rename a folder above it until the handle
/// is dropped. Elsewhere, only the rights of the folder protect it.
pub fn open_held(path: &Path) -> std::io::Result<File> {
    os::open_held(path)
}

/// Creates a folder for the files of the user who runs this program. An error
/// if it exists.
pub fn create_user_dir(path: &Path) -> std::io::Result<()> {
    os::create_user_dir(path)
}

/// Create a persistent private folder once. Existing contents are never removed.
pub fn ensure_private_dir(path: &Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match os::create_private_dir(path) {
        Err(e)
            if e.kind() == std::io::ErrorKind::AlreadyExists
                && std::fs::symlink_metadata(path)?.is_dir() =>
        {
            Ok(())
        }
        result => result,
    }
}

/// Creates a symbolic link, as found inside macOS bundles. Windows refuses:
/// a package made for it does not contain any.
pub fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    os::symlink(target, link)
}

/// Bytes that this user can still write on the disk that holds `path`.
pub fn available_space(path: &Path) -> std::io::Result<u64> {
    Ok(disk_space(path)?.available)
}

/// The disk that holds a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    /// What this user can still write.
    pub available: u64,
    pub total: u64,
}

pub fn disk_space(path: &Path) -> std::io::Result<Space> {
    os::disk_space(path)
}

/// Whether a folder is the top of a disk, of a card or of a share.
pub fn is_mount_root(path: &Path) -> bool {
    os::is_mount_root(path)
}

/// Gives a file its final name in a single step, on the same disk. Unlike
/// [`std::fs::rename`], never replaces what is there: the error is then of
/// kind `AlreadyExists`.
pub fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    os::rename_new(from, to)
}

/// A path from [`std::fs::canonicalize`], as a person writes it: Windows
/// answers `\\?\E:\DCIM` for `E:\DCIM`. Left alone if the short form is not
/// the same place.
pub fn plain_path(path: PathBuf) -> PathBuf {
    os::plain_path(path)
}

/// Read at once by [`read_back`].
const PIECE: usize = 1024 * 1024;
/// No disk has larger sectors.
const ALIGNMENT: usize = 4096;

/// Reads a file that was just written and synced, from the disk rather than
/// from the memory of the system, as far as the system lets a program ask
/// for that. The disk may still answer from a memory of its own.
pub fn read_back(path: &Path, mut each: impl FnMut(&[u8])) -> std::io::Result<()> {
    let mut file = os::open_uncached(path)?;
    let size = file.metadata()?.len();
    // Windows wants whole sectors, in memory as on the disk.
    let mut memory = vec![0; PIECE + ALIGNMENT];
    let start = memory.as_ptr().align_offset(ALIGNMENT);
    let buffer = memory
        .get_mut(start..start + PIECE)
        .ok_or_else(|| Error::other("no aligned memory"))?;
    let mut done = 0;
    while done < size {
        let read = file.read(buffer)?;
        if read == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        each(&buffer[..read]);
        done += read as u64;
    }
    Ok(())
}

/// Tells the system not to keep in memory what goes through this file, when
/// it knows how to. Only a hint.
pub fn avoid_cache(file: &File) {
    os::avoid_cache(file);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_not_the_top_of_a_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("DCIM");
        std::fs::create_dir(&folder).unwrap();
        assert!(!is_mount_root(&folder));
        assert!(!is_mount_root(&tmp.path().join("missing")));
        let top = tmp.path().canonicalize().unwrap();
        let top = top.ancestors().last().unwrap();
        assert!(is_mount_root(top), "{}", top.display());
    }

    #[test]
    fn a_new_name_never_replaces_a_file() {
        let tmp = tempfile::tempdir().unwrap();
        let (from, to) = (tmp.path().join("from"), tmp.path().join("to"));
        std::fs::write(&from, b"new").unwrap();
        std::fs::write(&to, b"old").unwrap();
        let error = rename_new(&from, &to).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&to).unwrap(), b"old");
        assert_eq!(std::fs::read(&from).unwrap(), b"new");
        std::fs::remove_file(&to).unwrap();
        rename_new(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"new");
        assert!(!from.exists());
    }

    /// Above the 260 characters of Windows, with names that every system
    /// takes.
    #[test]
    fn a_long_path_is_like_any_other() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join(vec!["d".repeat(60); 6].join("/"));
        std::fs::create_dir_all(&folder).unwrap();
        let (from, to) = (tmp.path().join("from"), folder.join("a.mov"));
        std::fs::write(&from, b"new").unwrap();
        rename_new(&from, &to).unwrap();
        let mut read = Vec::new();
        read_back(&to, |piece| read.extend_from_slice(piece)).unwrap();
        assert_eq!(read, b"new");
        assert!(available_space(&folder).unwrap() > 0);
        std::fs::write(&from, b"other").unwrap();
        let error = rename_new(&from, &to).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&to).unwrap(), b"new");
    }

    #[test]
    fn a_plain_path_is_the_same_place() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().canonicalize().unwrap();
        let plain = plain_path(real.clone());
        assert!(!plain.to_string_lossy().contains('?'), "{plain:?}");
        assert_eq!(plain.canonicalize().unwrap(), real);
    }

    #[test]
    fn a_file_is_read_back_whole() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.mov");
        for size in [0, 1, 4096, PIECE, 2 * PIECE + 5] {
            let content: Vec<u8> = (0..size).map(|i| (i * 31 + i / 997) as u8).collect();
            let mut file = File::create(&path).unwrap();
            avoid_cache(&file);
            file.write_all(&content).unwrap();
            file.sync_all().unwrap();
            let mut read = Vec::new();
            read_back(&path, |piece| read.extend_from_slice(piece)).unwrap();
            assert!(read == content, "{size}");
        }
    }

    #[test]
    fn a_disk_has_some_space_left() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(available_space(tmp.path()).unwrap() > 0);
        assert!(available_space(&tmp.path().join("missing")).is_err());
    }

    #[test]
    fn a_private_folder_starts_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("work/downloads");
        create_private_dir(&dir).unwrap();
        std::fs::write(dir.join("left-over"), b"x").unwrap();
        create_private_dir(&dir).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::write(dir.join("usable"), b"x").unwrap();
    }

    #[test]
    fn a_protected_folder_is_told_from_another() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("state").join("resolve");
        assert!(!is_protected_dir(&dir).unwrap(), "missing");
        create_protected_dir(&dir).unwrap();
        assert!(is_protected_dir(&dir).unwrap());
        std::fs::write(dir.join("installer"), b"x").unwrap();
        let mut held = open_held(&dir.join("installer")).unwrap();
        let mut read = Vec::new();
        held.read_to_end(&mut read).unwrap();
        assert_eq!(read, b"x");
        drop(held);

        create_protected_dir(&dir).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let file = tmp.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(!is_protected_dir(&file).unwrap());
        create_protected_dir(&file).unwrap();
        assert!(is_protected_dir(&file).unwrap(), "takes its place");
    }

    #[test]
    fn replaced_or_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.dat");
        assert!(replace(&path, b"new").is_err());
        assert!(!path.exists());
        std::fs::write(&path, b"old").unwrap();
        replace(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        // A folder cannot be replaced by a file.
        let folder = tmp.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        assert!(replace(&folder, b"new").is_err());
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 2);
    }

    #[test]
    fn written_then_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("keys/server.key");
        write_private(&path, b"first").unwrap();
        write_private(&path, b"second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        assert!(!tmp.path().join("keys/server.key.tmp").exists());
    }
}
