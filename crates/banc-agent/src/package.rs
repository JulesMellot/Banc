//! What the Linux package runs after it wrote its files, and before they
//! leave.
//!
//! The package manager and the automatic update never write the same file
//! (see `banc_platform::package`). This is where they meet: the programs of
//! the package are put in place unless newer ones are there already, brought
//! by an update. An old program therefore never comes back over a new one,
//! whatever the package manager is asked to do.

use std::path::Path;

use anyhow::Context;
use banc_platform::package::Layout;
use banc_proto::update::{ReleaseFile, Version};

use crate::update::apply::{self, Pending, Work};

/// The arguments of the agent in the scripts of the package.
pub const SETUP_COMMAND: &str = "package-setup";
pub const REMOVE_COMMAND: &str = "package-remove";

/// What is known when the package has written its files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    pub packaged: Version,
    /// The programs in place. `None`: there are none, or they do not even
    /// say their version.
    pub installed: Option<Version>,
    /// Someone works in Resolve, and an agent is there to install later.
    pub busy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Puts the packaged programs in place, and restarts the service.
    Install,
    /// The programs in place are newer, or the same and in use.
    Keep,
    /// The agent installs them once Resolve is closed.
    Wait,
}

pub fn decide(found: Found) -> Step {
    let Some(installed) = found.installed else {
        return Step::Install;
    };
    match found.packaged.cmp(&installed) {
        std::cmp::Ordering::Less => Step::Keep,
        // Installing again repairs, but not under someone who works.
        std::cmp::Ordering::Equal if found.busy => Step::Keep,
        std::cmp::Ordering::Greater if found.busy => Step::Wait,
        _ => Step::Install,
    }
}

/// The machine, as the package sees it. Replaced in tests.
pub trait Machine {
    /// The version that this program says it is.
    fn version_of(&self, program: &Path) -> Option<Version>;
    fn resolve_open(&self) -> bool;
    /// Whether the agent runs and answers.
    fn agent_answers(&self) -> bool;
    /// Ends an update being applied: it would work on the same files.
    fn stop_update(&self);
    /// Registers and starts the service.
    fn install_service(&self, program: &Path) -> std::io::Result<()>;
    fn restart_service(&self) -> std::io::Result<()>;
    fn remove_service(&self) -> std::io::Result<()>;
    /// Ends the tray icons and the windows.
    fn stop_programs(&self, dir: &Path);
    /// Asks the running agent to look for the version that waits.
    fn tell_agent(&self);
}

/// Runs after the package manager wrote the files of `packaged`.
pub fn set_up(layout: &Layout, packaged: Version, machine: &impl Machine) -> anyhow::Result<Step> {
    let programs = layout.programs();
    let agent = programs.join("banc-agent");
    machine.stop_update();
    let restored = undo_unfinished(&programs)?;
    let first = !agent.exists();
    let step = decide(Found {
        packaged,
        installed: machine.version_of(&agent),
        busy: machine.resolve_open() && machine.agent_answers(),
    });
    if step == Step::Wait {
        let version = packaged.to_string();
        banc_platform::fs::write_private(&layout.waiting(), version.as_bytes())
            .context("remembering the version that waits")?;
    } else {
        remove(&layout.waiting())?;
    }
    if step == Step::Install {
        put_in_place(&layout.packaged(), &programs)?;
    }
    if first {
        machine.install_service(&agent)
    } else if step == Step::Install || restored {
        machine.restart_service()
    } else {
        Ok(())
    }
    .context("starting the service")?;
    if step == Step::Wait {
        machine.tell_agent();
    }
    Ok(step)
}

/// Runs before the package leaves. Ends everything and removes the programs.
/// The state, the machine key, the logs and the projects stay.
pub fn tear_down(layout: &Layout, machine: &impl Machine) -> anyhow::Result<()> {
    machine.stop_update();
    let service = machine.remove_service();
    let programs = layout.programs();
    let work = Work::for_root(&programs);
    for dir in [programs.as_path(), work.dir()] {
        machine.stop_programs(dir);
        remove_dir(dir)?;
    }
    remove(&layout.waiting())?;
    service.context("removing the service")
}

/// An update was stopped in the middle: puts the version before it back.
/// Answers whether there was one.
fn undo_unfinished(programs: &Path) -> anyhow::Result<bool> {
    let work = Work::for_root(programs);
    let pending = std::fs::read(work.pending())
        .ok()
        .and_then(|text| serde_json::from_slice::<Pending>(&text).ok());
    let Some(pending) = pending else {
        // Perhaps the download of an agent that waits for Resolve: its own.
        return Ok(false);
    };
    apply::roll_back(programs, &work, &pending.files)
        .context("putting the previous version back")?;
    remove_dir(work.dir())?;
    Ok(true)
}

/// Every program of the package, replacing one file at a time: at no moment
/// is one missing. Programs that no longer exist are removed.
fn put_in_place(packaged: &Path, programs: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(programs)?;
    banc_platform::fs::set_installed_mode(programs, true)?;
    let names = names(packaged)?;
    for name in &names {
        let new = programs.join(format!(".{name}.new"));
        remove(&new)?;
        link(&packaged.join(name), &new)?;
        // Renaming a link over another one to the same file does nothing.
        std::fs::rename(&new, programs.join(name))?;
        remove(&new)?;
    }
    for name in self::names(programs)? {
        if !names.contains(&name) {
            remove(&programs.join(name))?;
        }
    }
    Ok(())
}

/// The same file under another name, so that it takes no space twice. An
/// update replaces files, it never writes into one.
fn link(from: &Path, to: &Path) -> anyhow::Result<()> {
    std::fs::hard_link(from, to)
        .or_else(|_| std::fs::copy(from, to).map(drop))
        .with_context(|| format!("copying {}", from.display()))
}

fn names(dir: &Path) -> anyhow::Result<Vec<String>> {
    let entries = std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))?;
    entries
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect()
}

fn remove(path: &Path) -> std::io::Result<()> {
    missing_is_fine(std::fs::remove_file(path))
}

fn remove_dir(path: &Path) -> std::io::Result<()> {
    missing_is_fine(std::fs::remove_dir_all(path))
}

fn missing_is_fine(result: std::io::Result<()>) -> std::io::Result<()> {
    match result {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The packaged version that waits for Resolve to be closed.
pub(crate) fn waiting(layout: &Layout) -> Option<Version> {
    std::fs::read_to_string(layout.waiting())
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Prepares the packaged programs the way a download does, for the same
/// installation with the same way back. The package manager has already
/// checked who they come from.
pub(crate) fn stage(layout: &Layout, work: &Work) -> anyhow::Result<Vec<ReleaseFile>> {
    let packaged = layout.packaged();
    std::fs::create_dir_all(work.staged())?;
    let mut files = Vec::new();
    for name in names(&packaged)? {
        let staged = work.staged().join(&name);
        link(&packaged.join(&name), &staged)?;
        files.push(ReleaseFile {
            asset: String::new(),
            size: staged.metadata()?.len(),
            blake3: apply::hash_file(&staged)?,
            executable: true,
            path: name,
        });
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn version(text: &str) -> Version {
        text.parse().unwrap()
    }

    #[test]
    fn an_old_package_never_wins() {
        let decide = |packaged: &str, installed: Option<&str>, busy| {
            super::decide(Found {
                packaged: version(packaged),
                installed: installed.map(version),
                busy,
            })
        };
        // First installation, or programs too damaged to answer.
        assert_eq!(decide("1.1.0", None, false), Step::Install);
        assert_eq!(decide("1.1.0", None, true), Step::Install);
        // An upgrade, then the same package again.
        assert_eq!(decide("1.2.0", Some("1.1.0"), false), Step::Install);
        assert_eq!(decide("1.2.0", Some("1.2.0"), false), Step::Install);
        // Over a version that an update brought.
        assert_eq!(decide("1.2.0", Some("1.10.0"), false), Step::Keep);
        // Someone works in Resolve.
        assert_eq!(decide("1.2.0", Some("1.1.0"), true), Step::Wait);
        assert_eq!(decide("1.2.0", Some("1.2.0"), true), Step::Keep);
        assert_eq!(decide("1.2.0", Some("1.3.0"), true), Step::Keep);
    }

    /// Programs are text files that hold their version.
    #[derive(Default)]
    struct Fake {
        resolve_open: bool,
        agent_dead: bool,
        calls: RefCell<Vec<&'static str>>,
    }

    impl Fake {
        fn called(&self, call: &'static str) {
            self.calls.borrow_mut().push(call);
        }
    }

    impl Machine for Fake {
        fn version_of(&self, program: &Path) -> Option<Version> {
            std::fs::read_to_string(program).ok()?.parse().ok()
        }
        fn resolve_open(&self) -> bool {
            self.resolve_open
        }
        fn agent_answers(&self) -> bool {
            !self.agent_dead
        }
        fn stop_update(&self) {}
        fn install_service(&self, program: &Path) -> std::io::Result<()> {
            assert!(program.exists());
            self.called("install");
            Ok(())
        }
        fn restart_service(&self) -> std::io::Result<()> {
            self.called("restart");
            Ok(())
        }
        fn remove_service(&self) -> std::io::Result<()> {
            self.called("remove");
            Err(std::io::Error::other("no systemd"))
        }
        fn stop_programs(&self, dir: &Path) {
            if dir.ends_with("bin") {
                self.called("stop");
            }
        }
        fn tell_agent(&self) {
            self.called("tell");
        }
    }

    struct Setup {
        _tmp: tempfile::TempDir,
        layout: Layout,
    }

    impl Setup {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().join("banc");
            std::fs::create_dir_all(root.join("package")).unwrap();
            Self {
                _tmp: tmp,
                layout: Layout { root },
            }
        }

        /// The package manager writes its files, then runs the script.
        fn package(&self, of: &str, machine: &Fake) -> Step {
            for name in ["banc-agent", "banc-session"] {
                let path = self.layout.packaged().join(name);
                remove(&path).unwrap();
                std::fs::write(path, of).unwrap();
            }
            set_up(&self.layout, version(of), machine).unwrap()
        }

        fn installed(&self, name: &str) -> String {
            std::fs::read_to_string(self.layout.programs().join(name)).unwrap()
        }

        /// What an update does: another file takes the place.
        fn update(&self, of: &str) {
            for name in ["banc-agent", "banc-session"] {
                let path = self.layout.programs().join(name);
                remove(&path).unwrap();
                std::fs::write(path, of).unwrap();
            }
        }
    }

    #[test]
    fn install_upgrade_and_an_update_in_between() {
        let setup = Setup::new();
        let machine = Fake::default();
        assert_eq!(setup.package("1.0.0", &machine), Step::Install);
        assert_eq!(setup.installed("banc-session"), "1.0.0");
        std::fs::write(setup.layout.programs().join("banc-gone"), "x").unwrap();
        assert_eq!(setup.package("1.1.0", &machine), Step::Install);
        assert_eq!(setup.installed("banc-agent"), "1.1.0");
        assert!(!setup.layout.programs().join("banc-gone").exists());
        assert_eq!(*machine.calls.borrow(), ["install", "restart"]);

        setup.update("1.3.0");
        let packaged = setup.layout.packaged().join("banc-agent");
        assert_eq!(std::fs::read_to_string(packaged).unwrap(), "1.1.0");
        for older in ["1.1.0", "1.2.0"] {
            assert_eq!(setup.package(older, &machine), Step::Keep);
            assert_eq!(setup.installed("banc-agent"), "1.3.0");
        }
        assert_eq!(machine.calls.borrow().len(), 2, "nothing restarted");
        assert_eq!(setup.package("1.4.0", &machine), Step::Install);
        assert_eq!(setup.installed("banc-agent"), "1.4.0");
        // Installing the same one again.
        assert_eq!(setup.package("1.4.0", &machine), Step::Install);
        assert_eq!(names(&setup.layout.programs()).unwrap().len(), 2);
    }

    #[test]
    fn nothing_moves_while_resolve_is_open() {
        let setup = Setup::new();
        setup.package("1.0.0", &Fake::default());
        let working = Fake {
            resolve_open: true,
            ..Fake::default()
        };
        // A download of the agent waits too: it is left alone.
        let work = Work::for_root(&setup.layout.programs());
        std::fs::create_dir_all(work.staged()).unwrap();
        assert_eq!(setup.package("1.1.0", &working), Step::Wait);
        assert!(work.staged().exists());
        assert_eq!(setup.installed("banc-agent"), "1.0.0");
        assert_eq!(*working.calls.borrow(), ["tell"]);
        assert_eq!(waiting(&setup.layout), Some(version("1.1.0")));

        let files = stage(&setup.layout, &work).unwrap();
        assert_eq!(files.len(), 2);
        apply::verify_staged(&work.staged(), &files).unwrap();

        // Without an agent to do it later, it is done now.
        let dead = Fake {
            resolve_open: true,
            agent_dead: true,
            ..Fake::default()
        };
        assert_eq!(setup.package("1.1.0", &dead), Step::Install);
        setup.update("1.0.0");

        // Installed by hand in the meantime: nothing waits any more.
        remove_dir(work.dir()).unwrap();
        assert_eq!(setup.package("1.1.0", &Fake::default()), Step::Install);
        assert_eq!(waiting(&setup.layout), None);
    }

    #[test]
    fn an_update_cut_by_the_package_leaves_no_mix() {
        let setup = Setup::new();
        let machine = Fake::default();
        setup.package("1.0.0", &machine);
        // 1.3.0 replaced one program out of two.
        let programs = setup.layout.programs();
        let work = Work::for_root(&programs);
        let file = |name: &str| ReleaseFile {
            path: name.to_owned(),
            asset: String::new(),
            size: 5,
            blake3: String::new(),
            executable: true,
        };
        let pending = Pending {
            version: version("1.3.0"),
            root: programs.clone(),
            files: vec![file("banc-agent"), file("banc-session")],
        };
        std::fs::create_dir_all(work.previous()).unwrap();
        std::fs::create_dir_all(work.staged()).unwrap();
        std::fs::rename(
            programs.join("banc-agent"),
            work.previous().join("banc-agent"),
        )
        .unwrap();
        std::fs::write(programs.join("banc-agent"), "1.3.0").unwrap();
        std::fs::write(work.staged().join("banc-session"), "1.3.0").unwrap();
        std::fs::write(work.pending(), serde_json::to_vec(&pending).unwrap()).unwrap();

        // The version before the update decides, and the service comes back.
        assert_eq!(setup.package("0.9.0", &machine), Step::Keep);
        assert_eq!(setup.installed("banc-agent"), "1.0.0");
        assert_eq!(setup.installed("banc-session"), "1.0.0");
        assert!(!work.dir().exists());
        assert_eq!(*machine.calls.borrow(), ["install", "restart"]);
    }

    #[test]
    fn removal_leaves_no_program_even_when_the_service_resists() {
        let setup = Setup::new();
        let machine = Fake::default();
        setup.package("1.0.0", &machine);
        setup.update("1.1.0");
        assert!(tear_down(&setup.layout, &machine).is_err());
        assert!(!setup.layout.programs().exists());
        assert_eq!(*machine.calls.borrow(), ["install", "remove", "stop"]);
        // Installed again later: like the first time.
        assert_eq!(setup.package("1.0.0", &machine), Step::Install);
        assert_eq!(machine.calls.borrow().last(), Some(&"install"));
    }
}
