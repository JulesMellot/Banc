use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use rustix::buffer::spare_capacity;
use rustix::event::kqueue::{kevent, kqueue, Event, EventFilter, EventFlags, ProcessEvents};
use rustix::io::Errno;
use rustix::process::Pid;

use super::ResolveFact;

pub(super) fn os_version() -> Option<String> {
    let output = Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()?;
    let version = String::from_utf8(output.stdout).ok()?;
    Some(format!("macOS {}", version.trim()))
}

/// Both editions install into `/Applications/DaVinci Resolve`; the bundle's
/// name tells them apart. To be checked on a real machine (section 11).
const BUNDLES: &[&str] = &[
    "/Applications/DaVinci Resolve/DaVinci Resolve.app",
    "/Applications/DaVinci Resolve Studio/DaVinci Resolve Studio.app",
];

pub(super) fn resolve_facts() -> Vec<ResolveFact> {
    BUNDLES
        .iter()
        .filter_map(|bundle| info_plist(&format!("{bundle}/Contents/Info.plist")))
        .map(ResolveFact::InfoPlist)
        .collect()
}

/// The plist as XML: `plutil` converts a binary plist.
fn info_plist(path: &str) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    if !bytes.starts_with(b"bplist") {
        return String::from_utf8(bytes).ok();
    }
    let output = Command::new("/usr/bin/plutil")
        .args(["-convert", "xml1", "-o", "-", path])
        .output()
        .ok()?;
    String::from_utf8(output.stdout).ok()
}

/// `pgrep` answers 0 when a process has this exact name, 1 when none has.
pub(super) fn resolve_running() -> Option<bool> {
    let status = std::process::Command::new("/usr/bin/pgrep")
        .args(["-x", "Resolve"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok()?;
    match status.code() {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

/// Through Launch Services, like a click in the Dock: a Resolve that is
/// already starting is not started twice.
pub(super) fn start_resolve() -> std::io::Result<()> {
    let bundle = BUNDLES
        .iter()
        .find(|bundle| std::path::Path::new(bundle).is_dir())
        .ok_or(std::io::ErrorKind::NotFound)?;
    open(Command::new("/usr/bin/open").args(["-a", bundle]))
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
}

/// `kCGEventSourceStateHIDSystemState`: the keyboard and the mouse
/// themselves, not the events that programs make.
const HARDWARE: i32 = 1;
/// `kCGAnyInputEventType`.
const ANY_INPUT: u32 = !0;

/// The last input counts for the whole machine: the session on the screen
/// must be this one, since macOS lets several people stay logged in.
pub(super) fn unused_for() -> Option<Duration> {
    use std::os::unix::fs::MetadataExt;
    let screen = std::fs::metadata("/dev/console").ok()?.uid();
    if screen != rustix::process::getuid().as_raw() {
        return None;
    }
    // SAFETY: takes two numbers and gives one back. Needs no permission.
    let seconds = unsafe { CGEventSourceSecondsSinceLastEventType(HARDWARE, ANY_INPUT) };
    Duration::try_from_secs_f64(seconds).ok()
}

/// A `.pkg` opens in the system's installer, a disk image in the Finder.
pub(super) fn open_installer(path: &std::path::Path) -> std::io::Result<()> {
    open(Command::new("/usr/bin/open").arg(path))
}

pub(super) fn show_file(path: &std::path::Path) -> std::io::Result<()> {
    open(Command::new("/usr/bin/open").arg("-R").arg(path))
}

fn open(command: &mut Command) -> std::io::Result<()> {
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("open: {status}")))
    }
}

pub(super) fn resolve_pids() -> std::io::Result<Vec<u32>> {
    let output = Command::new("/usr/bin/pgrep")
        .args(["-x", "Resolve"])
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text
        .lines()
        .filter_map(|pid| pid.trim().parse().ok())
        .collect())
}

/// Sleeps until the kernel says that the process has ended.
pub(super) fn wait_for_exit(pid: u32) -> std::io::Result<()> {
    let pid = i32::try_from(pid)
        .ok()
        .and_then(Pid::from_raw)
        .ok_or(std::io::ErrorKind::InvalidInput)?;
    let queue = kqueue()?;
    let flags = ProcessEvents::EXIT;
    let watch = Event::new(
        EventFilter::Proc { pid, flags },
        EventFlags::ADD | EventFlags::ONESHOT,
        std::ptr::null_mut(),
    );
    let mut events = Vec::with_capacity(1);
    // SAFETY: the event names a process, not a file descriptor that could be
    // closed too early.
    match unsafe { kevent(&queue, &[watch], &mut events[..], None) } {
        Ok(_) => {}
        // It ended before being watched.
        Err(Errno::SRCH) => return Ok(()),
        Err(error) => return Err(error.into()),
    }
    loop {
        // SAFETY: as above.
        match unsafe { kevent(&queue, &[], spare_capacity(&mut events), None) } {
            Ok(0) | Err(Errno::INTR) => {}
            Ok(_) => return Ok(()),
            Err(error) => return Err(error.into()),
        }
    }
}

/// Where the installers of python.org put each version.
const PYTHON_ORG: &str = "/Library/Frameworks/Python.framework/Versions";

/// Homebrew, then Apple's developer tools at their real place. Never
/// `/usr/bin/python3`: without these tools, running it opens a window that
/// offers to install them.
const PYTHONS: &[&str] = &[
    "/opt/homebrew/bin/python3",
    "/usr/local/bin/python3",
    "/Library/Developer/CommandLineTools/usr/bin/python3",
    "/Applications/Xcode.app/Contents/Developer/usr/bin/python3",
];

pub(super) fn python_interpreters() -> Vec<PathBuf> {
    let versions = std::fs::read_dir(PYTHON_ORG)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    super::newest_python_first(versions)
        .into_iter()
        .map(|version| PathBuf::from(PYTHON_ORG).join(version).join("bin/python3"))
        .chain(PYTHONS.iter().map(PathBuf::from))
        .filter(|python| python.is_file())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_the_end_of_a_process() {
        let mut child = Command::new("/bin/sleep").arg("0.5").spawn().unwrap();
        let start = std::time::Instant::now();
        wait_for_exit(child.id()).unwrap();
        assert!(start.elapsed() >= std::time::Duration::from_millis(300));
        child.wait().unwrap();
        // Ended already.
        wait_for_exit(child.id()).unwrap();
    }
}
