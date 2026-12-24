//! The `banc` command: what makes it available in a terminal.
//!
//! The service puts it in place at every start, so that a machine updated
//! from a version without it gets it too. A link in `/usr/local/bin` on macOS
//! and Linux, a folder in the `Path` of the machine on Windows. A `banc` that
//! Banc did not put there is never replaced nor removed.

use std::path::{Path, PathBuf};

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod link;
#[cfg(any(target_os = "windows", test))]
mod search_path;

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

/// What a person types.
pub const NAME: &str = "banc";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placed {
    /// Put in place just now.
    Now,
    Already,
    /// These programs come without the command: an older version.
    Absent,
    /// Something Banc did not make is at this place, and stays there.
    Taken(PathBuf),
}

/// Where the program of the command is, among the installed programs.
pub fn program_in(programs: &Path) -> PathBuf {
    programs.join(os::PROGRAM)
}

/// Makes `banc` available in every new terminal of this machine. Needs
/// administrator rights. Does nothing if it is already there.
pub fn install(programs: &Path) -> std::io::Result<Placed> {
    if !program_in(programs).is_file() {
        return Ok(Placed::Absent);
    }
    os::install(programs)
}

/// Undoes [`install`], and touches nothing else.
pub fn remove(programs: &Path) -> std::io::Result<()> {
    os::remove(programs)
}

/// Tells the programs of this session that the `Path` changed: without it,
/// Windows opens terminals with the old one until the next login. A service
/// is alone in its session: only a program of the user is heard. Nothing to
/// do on the other systems. May wait for programs that do not answer: not for
/// an async thread.
pub fn announce() {
    os::announce();
}

/// Whether the machine has the command and this session was not told, see
/// [`announce`].
pub fn is_news(programs: &Path) -> bool {
    os::is_news(programs)
}

/// The program `name` of the same installation as `command`: beside it, or in
/// the folder above on Windows.
pub fn companion(command: &Path, name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let folders = command.ancestors().skip(1).take(2);
    folders
        .map(|dir| dir.join(&file))
        .find(|path| path.is_file())
}

/// The `banc` that a terminal with this `PATH` would start.
pub fn found_in(path: &std::ffi::OsStr) -> Option<PathBuf> {
    let file = format!("{NAME}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(path)
        .map(|dir| dir.join(&file))
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }

    #[test]
    fn programs_without_the_command_change_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(install(tmp.path()).unwrap(), Placed::Absent);
    }

    #[test]
    fn the_other_programs_are_beside_or_above() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = |name: &str| format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let agent = tmp.path().join(exe("banc-agent"));
        write(&agent);
        for command in [
            tmp.path().join(exe(NAME)),
            tmp.path().join("bin").join(exe(NAME)),
        ] {
            assert_eq!(companion(&command, "banc-agent"), Some(agent.clone()));
            assert_eq!(companion(&command, "banc-session"), None);
        }
        let far = tmp.path().join("a/b").join(exe(NAME));
        assert_eq!(companion(&far, "banc-agent"), None);
    }

    #[test]
    fn the_first_folder_of_the_path_wins() {
        let tmp = tempfile::tempdir().unwrap();
        let file = format!("{NAME}{}", std::env::consts::EXE_SUFFIX);
        let dirs = ["none", "first", "second"].map(|name| tmp.path().join(name));
        write(&dirs[1].join(&file));
        write(&dirs[2].join(&file));
        let path = std::env::join_paths(&dirs).unwrap();
        assert_eq!(found_in(&path), Some(dirs[1].join(&file)));
        assert_eq!(found_in(std::ffi::OsStr::new("")), None);
    }
}
