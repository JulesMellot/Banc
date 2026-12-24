//! The current process.

use std::path::PathBuf;
use std::sync::OnceLock;

/// Exit code of a program that started its replacement. Not a success, so
/// that launchd starts the program again if the replacement did not survive
/// the end of the job.
const RESTARTING: i32 = 75;

/// Where this program is installed. Asked once, early: after an update moved
/// or deleted its file, Linux answers with the old file, not with the new one
/// that took its place.
pub fn program() -> std::io::Result<PathBuf> {
    static PROGRAM: OnceLock<PathBuf> = OnceLock::new();
    if let Some(known) = PROGRAM.get() {
        return Ok(known.clone());
    }
    let found = std::env::current_exe()?;
    Ok(PROGRAM.get_or_init(|| found).clone())
}

/// Starts the program on disk again with the same arguments, then ends this
/// process. Returns only if the new process could not be started.
pub fn restart() -> std::io::Result<()> {
    let program = program()?;
    let mut command = std::process::Command::new(program);
    command.args(std::env::args_os().skip(1));
    detach(&mut command);
    command.spawn()?;
    std::process::exit(RESTARTING);
}

/// Asks Linux for ordinary memory pages, for a program that sleeps most of
/// the time. Otherwise a huge page of 2 MiB backs some allocation, or not,
/// depending on the address it gets at each start. Nothing to do on the other
/// systems. The programs started from here inherit it: never call it in one
/// that starts Resolve.
pub fn use_small_pages() {
    #[cfg(target_os = "linux")]
    if let Err(error) = rustix::thread::disable_transparent_huge_pages(true) {
        // An old kernel: it only costs memory.
        tracing::debug!(name: "huge_pages_kept", "keeping huge pages: {error}");
    }
}

/// Keeps Windows from opening a console for a program that talks to the
/// window through its output.
pub fn without_console(command: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// launchd ends what remains of a job's process group when the job ends.
#[cfg(unix)]
pub(crate) fn detach(command: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(not(unix))]
pub(crate) fn detach(_command: &mut std::process::Command) {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn huge_pages_are_turned_off() {
        super::use_small_pages();
        assert!(rustix::thread::transparent_huge_pages_are_disabled().unwrap());
    }
}
