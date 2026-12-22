//! The team's projects, through the agent program run as the user: the
//! service never opens the user's files, and the window holds no logic of
//! its own. A synchronization goes on when the window closes.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

use serde_json::Value;
use tauri::Emitter;

use crate::agent::{agent_binary, endpoint};
use crate::error::{CommandError, CommandResult};

/// Progress of the synchronization, for the page.
const PROGRESS: &str = "banc-sync";

#[tauri::command]
pub async fn project_list() -> CommandResult<Value> {
    run(vec!["list".to_owned()], "projects", |_| {}).await
}

#[tauri::command]
pub async fn project_create(name: String) -> CommandResult<Value> {
    run(
        vec!["create".to_owned(), "--".to_owned(), name],
        "project",
        |_| {},
    )
    .await
}

#[tauri::command]
pub async fn project_sync(
    app: tauri::AppHandle,
    name: String,
    originals: bool,
) -> CommandResult<Value> {
    let mut args = vec!["sync".to_owned()];
    if originals {
        args.push("--originals".to_owned());
    }
    args.extend(["--".to_owned(), name]);
    run(args, "report", move |progress| {
        let _ = app.emit(PROGRESS, progress);
    })
    .await
}

/// Runs `banc-agent project ...` and returns the `wanted` field of its last
/// line.
async fn run(
    args: Vec<String>,
    wanted: &'static str,
    progress: impl Fn(Value) + Send + 'static,
) -> CommandResult<Value> {
    let program = agent_binary()?;
    let work = move || {
        let mut command = Command::new(program);
        command
            .arg("--socket")
            .arg(endpoint())
            .arg("project")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        banc_platform::process::without_console(&mut command);
        let mut child = command
            .spawn()
            .map_err(|e| CommandError::new("agent_missing", e))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| CommandError::new("internal", "no output"))?;
        let answer = read(BufReader::new(output), wanted, progress);
        let _ = child.wait();
        answer
    };
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| CommandError::new("internal", e))?
}

fn read(output: impl BufRead, wanted: &str, progress: impl Fn(Value)) -> CommandResult<Value> {
    for line in output.lines() {
        let line = line.map_err(|e| CommandError::new("internal", e))?;
        let Ok(mut line) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if line["type"] == "error" {
            let text = |key: &str| line[key].as_str().unwrap_or("unknown").to_owned();
            return Err(CommandError::new(&text("code"), text("message")));
        }
        if line["type"] == "progress" {
            progress(line["progress"].take());
        } else if let Some(answer) = line.get_mut(wanted) {
            return Ok(answer.take());
        }
    }
    Err(CommandError::new("internal", "the agent gave no answer"))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn progress_then_the_report() {
        let output = concat!(
            r#"{"type":"progress","progress":{"done":1,"total":2,"path":"a"}}"#,
            "\n",
            r#"{"type":"done","report":{"published":2}}"#,
            "\n"
        );
        let seen = RefCell::new(Vec::new());
        let report = read(output.as_bytes(), "report", |p| seen.borrow_mut().push(p)).unwrap();
        assert_eq!(report["published"], 2);
        assert_eq!(seen.borrow().len(), 1);
        assert_eq!(seen.borrow()[0]["total"], 2);
    }

    #[test]
    fn failures_keep_their_code() {
        let output = r#"{"type":"error","code":"project_unknown","message":"x"}"#;
        let error = read(output.as_bytes(), "report", |_| {}).unwrap_err();
        assert_eq!(error.code, "project_unknown");
        let error = read(&b""[..], "report", |_| {}).unwrap_err();
        assert_eq!(error.code, "internal");
    }
}
