//! Questions asked to a person in a terminal.

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use unix as os;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as os;

#[derive(Debug, thiserror::Error)]
pub enum HiddenError {
    #[error("this needs a terminal, to type a password without showing it")]
    NoTerminal,
    #[error("cancelled")]
    Cancelled,
    #[error("only text can be typed here, not special keys")]
    NotText,
    #[error("reading the terminal")]
    Io(#[from] std::io::Error),
}

/// Asks for one line on standard error and reads it on standard input, which
/// must be a terminal, without showing what is typed. Ctrl+C and Ctrl+D
/// cancel, and the terminal is always left as it was. Not available on
/// Windows.
pub fn read_hidden(prompt: &str) -> Result<String, HiddenError> {
    os::read_hidden(prompt)
}
