use std::io;
use std::process::Command;

use super::Shown;

/// `notify-send` comes with nearly every desktop. Without it there is no
/// notification, and no tray icon either.
pub(super) fn show(title: &str, text: &str) -> io::Result<Shown> {
    let mut command = Command::new("notify-send");
    command.args(super::notify_send(title, text));
    super::run(command)?;
    Ok(Shown::Yes)
}
