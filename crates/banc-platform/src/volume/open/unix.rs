use std::fs::File;
use std::io::Result;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rustix::fd::OwnedFd;
use rustix::fs::{openat, statat, unlinkat, AtFlags, FileType, Mode, OFlags, CWD};
use rustix::io::Errno;

use super::{refused, Seen};

/// The open folder that holds the last name of `path`, and that name.
/// `path` is already checked: names separated by `/`, none of them `..`.
fn walk<'a>(volume: &Path, path: &'a str) -> Result<(OwnedFd, &'a str)> {
    let folder = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let mut at = openat(CWD, volume, folder, Mode::empty())?;
    let (folders, last) = path.rsplit_once('/').unwrap_or(("", path));
    for name in folders.split('/').filter(|name| !name.is_empty()) {
        at = match openat(&at, name, folder | OFlags::NOFOLLOW, Mode::empty()) {
            // The two answers to a link, depending on the system.
            Err(Errno::LOOP | Errno::NOTDIR) => {
                return Err(refused("a folder of this path is a link or a file"))
            }
            opened => opened?,
        };
    }
    Ok((at, last))
}

fn open_at(at: &OwnedFd, name: &str) -> Result<File> {
    // Looked at before it is opened: opening a device can act on it.
    let found = statat(at, name, AtFlags::SYMLINK_NOFOLLOW)?;
    if FileType::from_raw_mode(found.st_mode) != FileType::RegularFile {
        return Err(refused("not a regular file"));
    }
    // It may have been swapped since. NONBLOCK: a pipe would wait for a
    // writer forever.
    let flags =
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
    let file = match openat(at, name, flags, Mode::empty()) {
        Err(Errno::LOOP) => return Err(refused("not a regular file")),
        opened => File::from(opened?),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(refused("not a regular file"));
    }
    if metadata.nlink() != 1 {
        return Err(refused("this file has another hard link"));
    }
    Ok(file)
}

pub(super) fn open(volume: &Path, path: &str) -> Result<File> {
    let (at, name) = walk(volume, path)?;
    open_at(&at, name)
}

pub(super) fn find(root: &Path, path: &str) -> Result<()> {
    let (at, name) = walk(root, path)?;
    let found = statat(&at, name, AtFlags::SYMLINK_NOFOLLOW)?;
    match FileType::from_raw_mode(found.st_mode) {
        FileType::RegularFile | FileType::Directory => Ok(()),
        _ => Err(refused("neither a file nor a folder")),
    }
}

pub(super) fn remove(volume: &Path, path: &str, file: &File, seen: Seen) -> Result<()> {
    let (at, name) = walk(volume, path)?;
    let there = open_at(&at, name)?.metadata()?;
    let ours = file.metadata()?;
    if (there.dev(), there.ino()) != (ours.dev(), ours.ino()) || !seen.matches(&there) {
        return Err(refused("not the file that was read"));
    }
    // In the folder that is open, whatever its path leads to now.
    Ok(unlinkat(&at, name, AtFlags::empty())?)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;

    use super::super::tests::assert_refused;

    #[test]
    fn symbolic_links_are_refused_at_every_level() {
        let dir = tempfile::tempdir().unwrap();
        let (volume, private) = (dir.path().join("volume"), dir.path().join("private"));
        fs::create_dir_all(volume.join("Film")).unwrap();
        fs::create_dir_all(private.join("Audio")).unwrap();
        fs::write(private.join("Audio/a.wav"), b"secret").unwrap();
        symlink(&private, volume.join("Linked")).unwrap();
        symlink(private.join("Audio"), volume.join("Film/Audio")).unwrap();
        symlink(private.join("Audio/a.wav"), volume.join("Film/a.wav")).unwrap();
        // Even one that stays inside the project.
        fs::write(volume.join("Film/real.wav"), b"x").unwrap();
        symlink("real.wav", volume.join("Film/inside.wav")).unwrap();
        symlink("nowhere", volume.join("Film/dead.wav")).unwrap();
        for path in [
            "Linked/Audio/a.wav",
            "Film/Audio/a.wav",
            "Film/a.wav",
            "Film/inside.wav",
            "Film/dead.wav",
        ] {
            assert_refused(&volume, path);
        }
    }

    #[test]
    fn nothing_is_deleted_through_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let (volume, private) = (dir.path().join("volume"), dir.path().join("private"));
        fs::create_dir_all(volume.join("Film/Audio")).unwrap();
        fs::create_dir_all(&private).unwrap();
        fs::write(private.join("a.wav"), b"kept").unwrap();
        fs::write(volume.join("Film/Audio/a.wav"), b"x").unwrap();
        let file = super::super::open_file(&volume, "Film/Audio/a.wav").unwrap();
        let seen = super::super::Seen::of(&file.metadata().unwrap());
        // The folder is swapped for a link after the file was read.
        fs::rename(volume.join("Film/Audio"), volume.join("Film/Old")).unwrap();
        symlink(&private, volume.join("Film/Audio")).unwrap();
        super::super::remove_file(&volume, "Film/Audio/a.wav", &file, seen).unwrap_err();
        assert!(private.join("a.wav").exists());
        assert!(volume.join("Film/Old/a.wav").exists());
        // So is the file itself.
        symlink(private.join("a.wav"), volume.join("Film/a.wav")).unwrap();
        super::super::remove_file(&volume, "Film/a.wav", &file, seen).unwrap_err();
        assert!(private.join("a.wav").exists());
        // Nor an empty folder at the other end of one.
        fs::create_dir(private.join("Empty")).unwrap();
        for path in ["Film/Audio/Empty", "Film/Audio"] {
            super::super::remove_empty_folder(&volume, path).unwrap_err();
        }
        assert!(private.join("Empty").exists());
    }

    #[test]
    fn the_volume_itself_may_be_a_link() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("storage/Film")).unwrap();
        fs::write(dir.path().join("storage/Film/a.wav"), b"x").unwrap();
        let volume = dir.path().join("Banc");
        symlink(dir.path().join("storage"), &volume).unwrap();
        assert!(super::super::open_file(&volume, "Film/a.wav").is_ok());
    }

    #[test]
    fn pipes_and_sockets_are_refused_without_waiting() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Film")).unwrap();
        let pipe = dir.path().join("Film/pipe.wav");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        let _socket = UnixListener::bind(dir.path().join("Film/socket.wav")).unwrap();
        for path in ["Film/pipe.wav", "Film/socket.wav"] {
            assert_refused(dir.path(), path);
        }
    }
}
