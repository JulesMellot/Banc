//! The current process.

/// Exit code of a program that started its replacement. Not a success, so
/// that launchd starts the program again if the replacement did not survive
/// the end of the job.
const RESTARTING: i32 = 75;

/// Starts the program on disk again with the same arguments, then ends this
/// process. Returns only if the new process could not be started.
pub fn restart() -> std::io::Result<()> {
    let program = std::env::current_exe()?;
    let mut command = std::process::Command::new(program);
    command.args(std::env::args_os().skip(1));
    detach(&mut command);
    command.spawn()?;
    std::process::exit(RESTARTING);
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
