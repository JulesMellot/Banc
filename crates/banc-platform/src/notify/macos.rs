use std::io;
use std::process::Command;

use super::Shown;

/// Through `osascript`, which needs no certificate: the framework of the
/// system refuses a program that Apple does not know. The notification then
/// carries the name of the script editor, and macOS drops it without a word
/// if the person turned those off.
pub(super) fn show(title: &str, text: &str) -> io::Result<Shown> {
    let mut command = Command::new("/usr/bin/osascript");
    command.args(super::apple_script(title, text));
    super::run(command)?;
    Ok(Shown::Unknown)
}
