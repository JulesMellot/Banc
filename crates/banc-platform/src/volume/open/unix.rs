use std::fs::File;
use std::io::Result;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rustix::fs::{openat, statat, AtFlags, FileType, Mode, OFlags, CWD};
use rustix::io::Errno;

use super::refused;

/// `path` is already checked: names separated by `/`, none of them `..`.
pub(super) fn open(volume: &Path, path: &str) -> Result<File> {
    let folder = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let mut at = openat(CWD, volume, folder, Mode::empty())?;
    let mut names = path.split('/').peekable();
    while let Some(name) = names.next() {
        if names.peek().is_some() {
            at = match openat(&at, name, folder | OFlags::NOFOLLOW, Mode::empty()) {
                // The two answers to a link, depending on the system.
                Err(Errno::LOOP | Errno::NOTDIR) => {
                    return Err(refused("a folder of this path is a link or a file"))
                }
                opened => opened?,
            };
            continue;
        }
        // Looked at before it is opened: opening a device can act on it.
        let found = statat(&at, name, AtFlags::SYMLINK_NOFOLLOW)?;
        if FileType::from_raw_mode(found.st_mode) != FileType::RegularFile {
            return Err(refused("not a regular file"));
        }
        // It may have been swapped since. NONBLOCK: a pipe would wait for a
        // writer forever.
        let flags =
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
        let file = match openat(&at, name, flags, Mode::empty()) {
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
        return Ok(file);
    }
    Err(refused("empty path"))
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
