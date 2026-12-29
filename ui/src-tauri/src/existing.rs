//! "Ajouter un projet existant": a project begun without Banc, brought in by
//! the session helper's program (`banc-session existing`). It goes on if the
//! window closes, and remembers where it was.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use serde::Deserialize;
use serde_json::Value;
use tauri::Emitter;
use tauri_plugin_dialog::DialogExt;

use crate::agent::{endpoint, session_binary};
use crate::error::{CommandError, CommandResult};

/// Where it is, for the page.
const PROGRESS: &str = "banc-existing";

#[derive(Debug, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Step {
    Start { file: String },
    Look { search: Option<String> },
    Bring { choice: Value },
    Continue,
    Status,
    Done,
}

impl Step {
    /// Each in one piece, so that a path never passes for an option, and what
    /// goes on the standard input.
    fn arguments(self) -> (Vec<String>, Option<String>) {
        match self {
            Self::Start { file } => (vec![format!("--file={file}")], None),
            Self::Look { search } => {
                let search = search.map(|folder| format!("--search={folder}"));
                (search.into_iter().collect(), None)
            }
            Self::Bring { choice } => (vec!["--bring".to_owned()], Some(choice.to_string())),
            Self::Continue => (vec!["--continue".to_owned()], None),
            Self::Status => (vec!["--status".to_owned()], None),
            Self::Done => (vec!["--done".to_owned()], None),
        }
    }
}

/// The system's own window to choose the exported project. `None`: the
/// person gave up.
#[tauri::command]
pub async fn existing_choose(app: tauri::AppHandle) -> CommandResult<Option<String>> {
    let (answer, chosen) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("DaVinci Resolve", &["drp"])
        .pick_file(move |file| {
            let _ = answer.send(file);
        });
    let Some(file) = chosen
        .await
        .map_err(|error| CommandError::new("internal", error))?
    else {
        return Ok(None);
    };
    let path = file
        .into_path()
        .map_err(|error| CommandError::new("ingest_source", error))?;
    // The rest of the way is text.
    match path.into_os_string().into_string() {
        Ok(path) => Ok(Some(path)),
        Err(_) => Err(CommandError::new("ingest_source", "unreadable name")),
    }
}

/// Returns the last state: `plan`, `finished`, `known` or `blocked`.
/// `close_project`: the person agreed to save and close the project open in
/// Resolve.
#[tauri::command]
pub async fn existing_project(
    app: tauri::AppHandle,
    name: String,
    step: Step,
    close_project: bool,
) -> CommandResult<Value> {
    let program = session_binary()?;
    let work = move || {
        let (options, input) = step.arguments();
        let mut command = Command::new(program);
        command
            .arg("existing")
            .arg("--socket")
            .arg(endpoint())
            .args(options);
        if close_project {
            command.arg("--close-project");
        }
        command
            .args(["--", &name])
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        banc_platform::process::without_console(&mut command);
        let mut child = command
            .spawn()
            .map_err(|e| CommandError::new("internal", e))?;
        if let (Some(mut stdin), Some(input)) = (child.stdin.take(), input) {
            // Read whole before the first line is written. If the program
            // ended early, its answer says why.
            let _ = stdin.write_all(input.as_bytes());
        }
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
        let last = ["plan", "finished", "known", "blocked"];
        if last.iter().any(|last| state["state"] == *last) {
            return Ok(state);
        }
        progress(state);
    }
    Err(CommandError::new("internal", "the program gave no answer"))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use serde_json::json;

    use super::*;

    #[test]
    fn what_the_page_gives_is_never_an_option() {
        let step = |step: Value| {
            let step: Step = serde_json::from_value(step).unwrap();
            step.arguments()
        };
        let file = json!({ "step": "start", "file": "--done" });
        assert_eq!(step(file).0, ["--file=--done"]);
        let look = json!({ "step": "look", "search": "/a b" });
        assert_eq!(step(look).0, ["--search=/a b"]);
        assert!(step(json!({ "step": "look", "search": null })).0.is_empty());
        let (args, input) = step(json!({ "step": "bring", "choice": { "found": {} } }));
        assert_eq!(args, ["--bring"]);
        assert_eq!(input.as_deref(), Some(r#"{"found":{}}"#));
        assert_eq!(step(json!({ "step": "done" })).0, ["--done"]);
    }

    #[test]
    fn states_then_the_last_one() {
        let output = concat!(
            r#"{"state":"opening"}"#,
            "\n",
            r#"{"state":"copying","done":1,"total":2,"path":"a"}"#,
            "\n",
            r#"{"state":"finished","report":{}}"#,
            "\nlater\n"
        );
        let seen = RefCell::new(Vec::new());
        let last = read(output.as_bytes(), |state| seen.borrow_mut().push(state)).unwrap();
        assert_eq!(last["state"], "finished");
        assert_eq!(seen.borrow().len(), 2);

        let cut = read(&br#"{"state":"saving"}"#[..], |_| {}).unwrap_err();
        assert_eq!(cut.code, "internal");
    }
}
