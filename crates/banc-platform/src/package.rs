//! The Linux package: where it puts the programs, and what only it needs
//! from the system. Other systems have an installer that does the same work,
//! and answer that there is no package.
//!
//! Two folders on purpose. The package manager owns [`Layout::packaged`] and
//! nobody else writes there. Banc owns [`Layout::programs`], where the
//! programs run from and where an update replaces them. Neither ever finds a
//! file changed by the other.

use std::path::{Path, PathBuf};

/// The folder of the package.
pub const ROOT: &str = "/opt/banc";
/// `bin`: the policy of SELinux labels the content of `/opt/*/bin` as
/// programs, and only as programs there.
const PROGRAMS: &str = "bin";
const PACKAGED: &str = "package";
/// Names the packaged version that waits for Resolve to be closed.
const WAITING: &str = "waiting";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    /// The programs as the package manager wrote them.
    pub fn packaged(&self) -> PathBuf {
        self.root.join(PACKAGED)
    }

    /// The programs that run.
    pub fn programs(&self) -> PathBuf {
        self.root.join(PROGRAMS)
    }

    pub fn waiting(&self) -> PathBuf {
        self.root.join(WAITING)
    }
}

/// The package installed on this machine, if `program` comes from it.
pub fn of_program(program: &Path) -> Option<Layout> {
    let layout = Layout { root: ROOT.into() };
    let inside = program.starts_with(&layout.root);
    (cfg!(target_os = "linux") && inside).then_some(layout)
}

/// Ends every program that runs from `dir`, whoever started it, and waits a
/// little for them.
#[cfg(target_os = "linux")]
pub fn stop_programs(dir: &Path) {
    use rustix::process::{kill_process, Pid, Signal};

    for signal in [Signal::TERM, Signal::KILL] {
        for _ in 0..30 {
            let running = running_from(dir);
            if running.is_empty() {
                return;
            }
            for pid in running.into_iter().filter_map(Pid::from_raw) {
                let _ = kill_process(pid, signal);
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

#[cfg(target_os = "linux")]
fn running_from(dir: &Path) -> Vec<i32> {
    let own = std::process::id().cast_signed();
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let pid: i32 = entry.file_name().to_str()?.parse().ok()?;
            // A program replaced since its start is `... (deleted)`: still
            // in the folder. A finished one has no link any more.
            let program = std::fs::read_link(entry.path().join("exe")).ok()?;
            (pid != own && program.starts_with(dir)).then_some(pid)
        })
        .collect()
}

#[cfg(not(target_os = "linux"))]
pub fn stop_programs(_dir: &Path) {}

/// Gives the files under `dir` the labels that SELinux expects there. A file
/// moved from elsewhere keeps the label of that place. Nothing to do, and
/// nothing said, on a system without SELinux.
#[cfg(target_os = "linux")]
pub fn relabel(dir: &Path) {
    use std::process::{Command, Stdio};

    if !Path::new("/sys/fs/selinux/enforce").exists() {
        return;
    }
    let done = Command::new("restorecon")
        .arg("-RF")
        .arg(dir)
        .stdout(Stdio::null())
        .status();
    if !done.as_ref().is_ok_and(std::process::ExitStatus::success) {
        tracing::warn!(name: "relabel_failed", "restoring the SELinux labels: {done:?}");
    }
}

#[cfg(not(target_os = "linux"))]
pub fn relabel(_dir: &Path) {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn only_programs_of_the_package() {
        let layout = of_program(Path::new("/opt/banc/bin/banc-agent")).unwrap();
        assert_eq!(layout.programs(), Path::new("/opt/banc/bin"));
        assert_eq!(layout.packaged(), Path::new("/opt/banc/package"));
        assert_eq!(of_program(Path::new("/opt/banc-e2e/banc-agent")), None);
        assert_eq!(of_program(Path::new("/usr/local/bin/banc-agent")), None);
    }

    #[test]
    fn programs_of_a_folder_are_stopped_even_once_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().canonicalize().unwrap();
        let program = dir.join("sleeper");
        std::fs::copy("/bin/sleep", &program).unwrap();
        // Another test may hold the file while it starts a program.
        let start = || std::process::Command::new(&program).arg("60").spawn();
        let mut child = start().or_else(|_| {
            std::thread::sleep(std::time::Duration::from_millis(200));
            start()
        });
        let child = child.as_mut().unwrap();
        std::fs::remove_file(&program).unwrap();
        let waited = std::thread::scope(|scope| {
            let waited = scope.spawn(|| child.wait().unwrap());
            stop_programs(&dir);
            waited.join().unwrap()
        });
        assert!(!waited.success());
        assert!(running_from(&dir).is_empty());
    }
}
