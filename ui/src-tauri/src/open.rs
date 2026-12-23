//! "Ouvrir dans Resolve", done by the session helper's program. It goes on
//! if the window closes.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

use serde::Deserialize;
use serde_json::Value;
use tauri::Emitter;

use crate::agent::{endpoint, session_binary};
use crate::error::{CommandError, CommandResult};

/// Where the opening is, for the page.
const PROGRESS: &str = "banc-open";

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FreedChoice {
    Fetch,
    Leave,
}

/// Returns the last state, `opened` or `blocked`. `close_project`: the
/// person agreed to save and close the project open in Resolve. `freed`: what
/// they chose about the files deleted here to free some space.
#[tauri::command]
pub async fn project_open(
    app: tauri::AppHandle,
    name: String,
    close_project: bool,
    freed: Option<FreedChoice>,
) -> CommandResult<Value> {
    let program = session_binary()?;
    let work = move || {
        let mut command = Command::new(program);
        command.arg("open").arg("--socket").arg(endpoint());
        if close_project {
            command.arg("--close-project");
        }
        match freed {
            Some(FreedChoice::Fetch) => {
                command.arg("--fetch-freed");
            }
            Some(FreedChoice::Leave) => {
                command.arg("--leave-freed");
            }
            None => {}
        }
        command
            .args(["--", &name])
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
        let answer = read(BufReader::new(output), |state| {
            let _ = app.emit(PROGRESS, state);
        });
        // Leaves no ended process behind while the window is open.
        std::thread::spawn(move || child.wait());
        answer
    };
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| CommandError::new("internal", e))?
}

fn read(output: impl BufRead, progress: impl Fn(Value)) -> CommandResult<Value> {
    for line in output.lines() {
        let line = line.map_err(|e| CommandError::new("internal", e))?;
        let state: Value =
            serde_json::from_str(&line).map_err(|e| CommandError::new("internal", e))?;
        if state["state"] == "opened" || state["state"] == "blocked" {
            return Ok(state);
        }
        progress(state);
    }
    Err(CommandError::new("internal", "the opening gave no answer"))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn states_then_the_last_one() {
        let output = concat!(
            r#"{"state":"opening"}"#,
            "\n",
            r#"{"state":"blocked","reason":"project_open","detail":[]}"#,
            "\nlater\n"
        );
        let seen = RefCell::new(Vec::new());
        let last = read(output.as_bytes(), |state| seen.borrow_mut().push(state)).unwrap();
        assert_eq!(last["reason"], "project_open");
        assert_eq!(seen.borrow().len(), 1);

        let cut = read(&br#"{"state":"opening"}"#[..], |_| {}).unwrap_err();
        assert_eq!(cut.code, "internal");
    }
}
