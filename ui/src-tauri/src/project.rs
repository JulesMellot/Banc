//! The team's projects, through the agent program run as the user: the
//! service never opens the user's files, and the window holds no logic of
//! its own. A synchronization goes on when the window closes.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::SystemTime;

use banc_proto::collaborators::OlderResolve;
use banc_proto::local::{Request, Response};
use banc_proto::project::{
    valid_name, Choice, Keep, Presence, Reply, KEEP, LAST_SYNC, LOCAL_DIR, OPENED,
};
use serde::Serialize;
use serde_json::{Map, Value};
use tauri::Emitter;

use crate::agent::{agent_binary, ask, endpoint};
use crate::error::{CommandError, CommandResult};
use crate::preferences::session_with;

/// Progress of the synchronization, for the page.
const PROGRESS: &str = "banc-sync";
/// Instead of one field of the answer: all of it.
const WHOLE: &str = "";

#[tauri::command]
pub async fn project_list() -> CommandResult<Value> {
    run("project", vec!["list".to_owned()], WHOLE, |_| {}).await
}

/// Puts the exports of a folder like `Export` where the exports go.
#[tauri::command]
pub async fn project_refile(name: String) -> CommandResult<Value> {
    let args = ["refile-exports", "--", &name].map(str::to_owned);
    run("project", args.to_vec(), "moved", |_| {}).await
}

#[derive(Default, Serialize)]
pub struct People {
    present: Vec<Presence>,
    older: Vec<OlderResolve>,
}

/// Who has a project open in Resolve. Empty with an older server.
#[tauri::command]
pub async fn project_presence() -> CommandResult<People> {
    let request = Request::Project {
        request: banc_proto::project::Request::Presence,
    };
    Ok(match ask(&request).await? {
        Response::Project {
            reply: Reply::Presence { present, older },
        } => People { present, older },
        _ => People::default(),
    })
}

#[tauri::command]
pub async fn project_templates() -> CommandResult<Value> {
    let args = vec!["templates".to_owned()];
    run("project", args, "templates", |_| {}).await
}

#[tauri::command]
pub async fn project_create(name: String, template: Option<i64>) -> CommandResult<Value> {
    let mut args = vec!["create".to_owned()];
    if let Some(template) = template {
        args.extend(["--template".to_owned(), template.to_string()]);
    }
    args.extend(["--".to_owned(), name]);
    run("project", args, "project", |_| {}).await
}

#[tauri::command]
pub async fn project_sync(app: tauri::AppHandle, name: String) -> CommandResult<Value> {
    // The person is in front of it: a conflict is shown there at once.
    let args = ["sync", "--by-hand", "--", &name].map(str::to_owned);
    run("project", args.to_vec(), "report", move |mut line| {
        let _ = app.emit(PROGRESS, line["progress"].take());
    })
    .await
}

/// Publishes every project of this workstation, and sends what the others
/// need to the cache of the server. Only says whether the computer can be
/// turned off.
#[tauri::command]
pub async fn project_hand_over(app: tauri::AppHandle) -> CommandResult<Value> {
    let args = vec!["hand-over".to_owned()];
    run("project", args, "report", move |mut line| {
        let _ = app.emit(PROGRESS, line["progress"].take());
    })
    .await
}

/// What the project holds and what is here, by folder. Only looks.
#[tauri::command]
pub async fn project_media(name: String) -> CommandResult<Value> {
    let args = ["media", "--", &name].map(str::to_owned);
    run("project", args.to_vec(), "media", |_| {}).await
}

/// The files that the timeline shown in Resolve uses, and what fetching them
/// takes. Only looks.
#[tauri::command]
pub async fn project_originals(name: String) -> CommandResult<Value> {
    session_with(vec!["originals".to_owned(), "--".to_owned(), name]).await
}

/// The comments of an export, by its number, and where it begins if its file
/// does not say.
fn review(export: Option<i64>, start: Option<String>) -> Vec<String> {
    let mut args = vec!["review".to_owned()];
    if let Some(export) = export {
        args.push(format!("--export={export}"));
    }
    // In one word: what a person typed is never an option.
    if let Some(start) = start {
        args.push(format!("--start={start}"));
    }
    args
}

/// What people said of an export, for the timeline open in Resolve. Only
/// looks.
#[tauri::command]
pub async fn timeline_review(
    name: String,
    export: Option<i64>,
    start: Option<String>,
) -> CommandResult<Value> {
    let mut args = review(export, start);
    args.extend(["--".to_owned(), name]);
    session_with(args).await
}

/// Adds it to the timeline that was shown, and to no other.
#[tauri::command]
pub async fn timeline_review_add(
    name: String,
    timeline: String,
    export: Option<i64>,
    start: Option<String>,
) -> CommandResult<Value> {
    let mut args = review(export, start);
    args.extend(["--add".to_owned(), format!("--timeline={timeline}")]);
    args.extend(["--".to_owned(), name]);
    session_with(args).await
}

/// Takes away what Banc added to this timeline.
#[tauri::command]
pub async fn timeline_review_remove(name: String, timeline: String) -> CommandResult<Value> {
    let mut args = review(None, None);
    args.extend(["--remove".to_owned(), format!("--timeline={timeline}")]);
    args.extend(["--".to_owned(), name]);
    session_with(args).await
}

/// Synchronizes, and fetches these files of the project: those that were
/// shown, whatever the timeline became. The agent checks them again.
#[tauri::command]
pub async fn project_fetch(
    app: tauri::AppHandle,
    name: String,
    files: Vec<String>,
) -> CommandResult<Value> {
    let args = ["sync", "--by-hand", "--listed", "--", &name].map(str::to_owned);
    let list = serde_json::json!(files).to_string();
    run_with(
        "project",
        args.to_vec(),
        Some(list),
        "report",
        move |mut line| {
            let _ = app.emit(PROGRESS, line["progress"].take());
        },
    )
    .await
}

/// Chooses what this workstation keeps of a project, then frees and fetches
/// what that takes. The agent asks a depot for each file it deletes.
#[tauri::command]
pub async fn project_keep(app: tauri::AppHandle, name: String, keep: Keep) -> CommandResult<Value> {
    let what = match keep {
        Keep::Everything => "everything",
        Keep::Proxies => "proxies",
        Keep::Nothing => "nothing",
    };
    let args = ["keep", "--", &name, what].map(str::to_owned);
    run("project", args.to_vec(), "report", move |mut line| {
        let _ = app.emit(PROGRESS, line["progress"].take());
    })
    .await
}

/// The files that could be deleted here, each with a proof of a depot. Only
/// looks.
#[tauri::command]
pub async fn project_free_look(name: String) -> CommandResult<Value> {
    let args = ["free", "--look", "--", &name].map(str::to_owned);
    run("project", args.to_vec(), "plan", |_| {}).await
}

/// Deletes here the files of `files`, as [`project_free_look`] gave them. The
/// agent has each of them proven again before it goes.
#[tauri::command]
pub async fn project_free(
    app: tauri::AppHandle,
    name: String,
    files: Vec<Value>,
) -> CommandResult<Value> {
    let input = serde_json::to_string(&files).map_err(|e| CommandError::new("internal", e))?;
    let args = ["free", "--", &name].map(str::to_owned);
    let progress = move |mut line: Value| {
        let _ = app.emit(PROGRESS, line["progress"].take());
    };
    run_with("project", args.to_vec(), Some(input), "freed", progress).await
}

/// The disk of the Banc volume, and when each project was last open here, in
/// Unix seconds. `None` without a volume.
#[derive(Debug, Serialize)]
pub struct Disk {
    available: u64,
    total: u64,
    opened: BTreeMap<String, u64>,
}

#[tauri::command]
pub async fn volume_space(names: Vec<String>) -> CommandResult<Option<Disk>> {
    tokio::task::spawn_blocking(move || space(banc_platform::volume::path(), names))
        .await
        .map_err(|e| CommandError::new("internal", e))
}

fn space(volume: &Path, names: Vec<String>) -> Option<Disk> {
    if !banc_platform::volume::is_present(volume) {
        return None;
    }
    let disk = banc_platform::fs::disk_space(volume).ok()?;
    let opened = names
        .into_iter()
        .filter(|name| valid_name(name))
        .filter_map(|name| {
            let file = volume.join(&name).join(LOCAL_DIR).join(OPENED);
            let date = std::fs::metadata(file).ok()?.modified().ok()?;
            let since = date.duration_since(SystemTime::UNIX_EPOCH).ok()?;
            Some((name, since.as_secs()))
        })
        .collect();
    Some(Disk {
        available: disk.available,
        total: disk.total,
        opened,
    })
}

/// How the last synchronization of each project went, by hand or not. A
/// project that is not on this workstation is left out.
#[tauri::command]
pub async fn project_states(names: Vec<String>) -> CommandResult<Map<String, Value>> {
    tokio::task::spawn_blocking(move || states(banc_platform::volume::path(), names))
        .await
        .map_err(|e| CommandError::new("internal", e))
}

fn states(volume: &Path, names: Vec<String>) -> Map<String, Value> {
    if !banc_platform::volume::is_present(volume) {
        return Map::new();
    }
    names
        .into_iter()
        .filter(|name| valid_name(name))
        .filter_map(|name| {
            let file = volume.join(&name).join(LOCAL_DIR).join(LAST_SYNC);
            let mut state: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
            if let (Some(state), Some(choice)) = (state.as_object_mut(), choice(volume, &name)) {
                state.insert("keep".to_owned(), serde_json::json!(choice.keep));
            }
            Some((name, state))
        })
        .collect()
}

/// What someone chose to keep here of a project, if they did.
fn choice(volume: &Path, name: &str) -> Option<Choice> {
    let file = volume.join(name).join(LOCAL_DIR).join(KEEP);
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

/// Runs `banc-agent <subcommand> ...` and returns the `wanted` field of its
/// last line. `progress` gets the lines before it.
pub async fn run(
    subcommand: &'static str,
    args: Vec<String>,
    wanted: &'static str,
    progress: impl Fn(Value) + Send + 'static,
) -> CommandResult<Value> {
    run_with(subcommand, args, None, wanted, progress).await
}

/// The same, with something to read on the standard input: a list may be too
/// long for a Windows command line.
pub async fn run_with(
    subcommand: &'static str,
    args: Vec<String>,
    input: Option<String>,
    wanted: &'static str,
    progress: impl Fn(Value) + Send + 'static,
) -> CommandResult<Value> {
    let program = agent_binary()?;
    let work = move || {
        let mut command = Command::new(program);
        command
            .arg("--socket")
            .arg(endpoint())
            .arg(subcommand)
            .args(args)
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
            .map_err(|e| CommandError::new("agent_missing", e))?;
        if let (Some(mut stdin), Some(input)) = (child.stdin.take(), input) {
            // The agent reads all of it before it writes. If it ended early,
            // its answer says why.
            let _ = stdin.write_all(input.as_bytes());
        }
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
            progress(line);
        } else if wanted == WHOLE {
            return Ok(line);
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
        assert_eq!(seen.borrow()[0]["progress"]["total"], 2);
        let list = br#"{"type":"projects","projects":[],"behind":[{"user":"A"}]}"#;
        let whole = read(&list[..], WHOLE, |_| {}).unwrap();
        assert_eq!(whole["behind"][0]["user"], "A");
    }

    #[test]
    fn only_the_projects_of_this_workstation_have_a_state() {
        let volume = std::env::temp_dir().join(format!("banc-states-{}", std::process::id()));
        let private = volume.join("Film").join(LOCAL_DIR);
        std::fs::create_dir_all(&private).unwrap();
        std::fs::write(private.join(LAST_SYNC), br#"{"at":5}"#).unwrap();
        std::fs::write(private.join(OPENED), b"1").unwrap();
        let names = ["Film", "Clip", "../Film"].map(str::to_owned);
        assert_eq!(states(&volume, names.to_vec())["Film"]["keep"], Value::Null);
        std::fs::write(private.join(KEEP), br#"{"keep":"nothing","number":1}"#).unwrap();
        let found = states(&volume, names.to_vec());
        let disk = space(&volume, names.to_vec()).unwrap();
        assert!(disk.total >= disk.available && disk.total > 0);
        assert_eq!(disk.opened.keys().collect::<Vec<_>>(), ["Film"]);
        std::fs::remove_dir_all(&volume).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found["Film"]["at"], 5);
        assert_eq!(found["Film"]["keep"], "nothing");
        assert!(space(&volume, Vec::new()).is_none());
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
