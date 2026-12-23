//! Resolve's preferences, checked and set by the session helper's program,
//! as the user. The window only shows what remains for a person to do.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::agent::{endpoint, session_binary};
use crate::error::{CommandError, CommandResult};

#[tauri::command]
pub async fn resolve_settings() -> CommandResult<Value> {
    session(&["preferences"]).await
}

/// The person made the settings in Resolve.
#[tauri::command]
pub async fn resolve_settings_confirm() -> CommandResult<Value> {
    session(&["preferences", "--confirm"]).await
}

/// Runs a command of `banc-session` and returns its first line. The program
/// may go on after it: `preferences` waits for Resolve to close, even without
/// the window.
pub async fn session(args: &'static [&'static str]) -> CommandResult<Value> {
    session_with(args.iter().map(|&arg| arg.to_owned()).collect()).await
}

/// The same, with arguments made here. What comes from the page goes after
/// `--`, or as the value of an option.
pub async fn session_with(args: Vec<String>) -> CommandResult<Value> {
    let program = session_binary()?;
    let work = move || {
        let mut command = Command::new(program);
        command
            .arg("--socket")
            .arg(endpoint())
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        banc_platform::process::without_console(&mut command);
        let mut child = command
            .spawn()
            .map_err(|e| CommandError::new("internal", e))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| CommandError::new("internal", "no output"))?;
        let answer = read(BufReader::new(output));
        // Leaves no ended process behind while the window is open.
        std::thread::spawn(move || child.wait());
        answer
    };
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| CommandError::new("internal", e))?
}

fn read(mut output: impl BufRead) -> CommandResult<Value> {
    let mut line = String::new();
    output
        .read_line(&mut line)
        .map_err(|e| CommandError::new("internal", e))?;
    serde_json::from_str(&line).map_err(|e| CommandError::new("internal", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_line_is_the_state() {
        let state = read(&b"{\"state\":\"resolve_open\"}\nlater\n"[..]).unwrap();
        assert_eq!(state["state"], "resolve_open");
        assert_eq!(read(&b""[..]).unwrap_err().code, "internal");
    }
}
