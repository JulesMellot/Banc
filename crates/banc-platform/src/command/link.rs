//! A symbolic link to the program: it goes on working when an update replaces
//! the program, or the whole application around it.

use std::io::ErrorKind;
use std::path::Path;

use super::Placed;

/// Makes `link` lead to `program`. `is_ours` recognizes the program of another
/// installation of Banc, such as an application that was moved.
pub(super) fn install(
    link: &Path,
    program: &Path,
    is_ours: fn(&Path) -> bool,
) -> std::io::Result<Placed> {
    // The programs may be in this very folder.
    if link == program {
        return Ok(Placed::Already);
    }
    match std::fs::symlink_metadata(link) {
        Ok(found) if found.is_symlink() => {
            let target = std::fs::read_link(link)?;
            if target == program {
                return Ok(Placed::Already);
            }
            if !is_ours(&target) {
                return Ok(Placed::Taken(link.to_owned()));
            }
            std::fs::remove_file(link)?;
        }
        Ok(_) => return Ok(Placed::Taken(link.to_owned())),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            if let Some(folder) = link.parent() {
                // Missing on a new Mac with Apple silicon.
                std::fs::create_dir_all(folder)?;
            }
        }
        Err(error) => return Err(error),
    }
    // Never over a file that would have arrived meanwhile.
    match crate::fs::symlink(program, link) {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            Ok(Placed::Taken(link.to_owned()))
        }
        result => result.map(|()| Placed::Now),
    }
}

pub(super) fn remove(
    link: &Path,
    program: &Path,
    is_ours: fn(&Path) -> bool,
) -> std::io::Result<()> {
    match std::fs::read_link(link) {
        Ok(target) if target == program || is_ours(&target) => std::fs::remove_file(link),
        // Not a link, not ours, or nothing.
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn ours(target: &Path) -> bool {
        target.ends_with("Banc.app/Contents/MacOS/banc")
    }

    struct Setup {
        tmp: tempfile::TempDir,
        link: PathBuf,
    }

    impl Setup {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let link = tmp.path().join("usr/local/bin/banc");
            Self { tmp, link }
        }

        fn program(&self, dir: &str) -> PathBuf {
            let program = self.tmp.path().join(dir).join("banc");
            std::fs::create_dir_all(program.parent().unwrap()).unwrap();
            std::fs::write(&program, dir).unwrap();
            program
        }

        fn install(&self, program: &Path) -> Placed {
            install(&self.link, program, ours).unwrap()
        }
    }

    #[test]
    fn made_once_with_its_folder_and_removed() {
        let setup = Setup::new();
        let program = setup.program("Banc.app/Contents/MacOS");
        assert_eq!(setup.install(&program), Placed::Now);
        assert_eq!(setup.install(&program), Placed::Already);
        assert_eq!(std::fs::read_link(&setup.link).unwrap(), program);

        // An update replaces the application whole.
        std::fs::remove_dir_all(setup.tmp.path().join("Banc.app")).unwrap();
        setup.program("Banc.app/Contents/MacOS");
        assert!(std::fs::read(&setup.link).is_ok());

        remove(&setup.link, &program, ours).unwrap();
        assert!(std::fs::symlink_metadata(&setup.link).is_err());
        remove(&setup.link, &program, ours).unwrap();
        assert!(program.exists());
    }

    #[test]
    fn follows_an_application_that_was_moved() {
        let setup = Setup::new();
        let old = setup.program("Applications/Banc.app/Contents/MacOS");
        setup.install(&old);
        std::fs::remove_file(&old).unwrap();
        let new = setup.program("Users/lea/Banc.app/Contents/MacOS");
        assert_eq!(setup.install(&new), Placed::Now);
        assert_eq!(std::fs::read_link(&setup.link).unwrap(), new);
    }

    #[test]
    fn what_banc_did_not_make_stays() {
        let setup = Setup::new();
        let program = setup.program("Banc.app/Contents/MacOS");
        let other = setup.program("elsewhere");
        let taken = Placed::Taken(setup.link.clone());
        std::fs::create_dir_all(setup.link.parent().unwrap()).unwrap();

        std::fs::write(&setup.link, "someone's").unwrap();
        assert_eq!(setup.install(&program), taken);
        remove(&setup.link, &program, ours).unwrap();
        assert_eq!(std::fs::read(&setup.link).unwrap(), b"someone's");

        std::fs::remove_file(&setup.link).unwrap();
        crate::fs::symlink(&other, &setup.link).unwrap();
        assert_eq!(setup.install(&program), taken);
        remove(&setup.link, &program, ours).unwrap();
        // Even one that leads nowhere for now.
        std::fs::remove_file(&other).unwrap();
        assert_eq!(setup.install(&program), taken);
        assert_eq!(std::fs::read_link(&setup.link).unwrap(), other);
    }

    #[test]
    fn a_program_installed_in_that_folder_is_not_a_link() {
        let setup = Setup::new();
        let program = setup.program("usr/local/bin");
        assert_eq!(program, setup.link);
        assert_eq!(setup.install(&program), Placed::Already);
        remove(&setup.link, &program, ours).unwrap();
        assert!(program.is_file());
    }
}
