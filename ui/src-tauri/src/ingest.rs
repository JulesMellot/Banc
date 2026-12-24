//! Copying a camera card into a project, through the agent program run as the
//! user (`banc-agent ingest`). The copy goes on when the window closes, and
//! the reports it leaves tell the next window where it stands.

use serde_json::{json, Value};
use tauri::Emitter;
use tauri_plugin_dialog::DialogExt;

use crate::error::{CommandError, CommandResult};
use crate::project::run;

/// Progress of the copy, for the page.
const PROGRESS: &str = "banc-ingest";

/// The system's own window to choose a folder. `None`: the person gave up.
#[tauri::command]
pub async fn ingest_choose(app: tauri::AppHandle) -> CommandResult<Option<String>> {
    let (answer, chosen) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |folder| {
        let _ = answer.send(folder);
    });
    let Some(folder) = chosen
        .await
        .map_err(|error| CommandError::new("internal", error))?
    else {
        return Ok(None);
    };
    let path = folder
        .into_path()
        .map_err(|error| CommandError::new("ingest_source", error))?;
    // The rest of the way is text.
    match path.into_os_string().into_string() {
        Ok(path) => Ok(Some(path)),
        Err(_) => Err(CommandError::new("ingest_source", "unreadable name")),
    }
}

fn order(project: &str, source: String, day: u16, camera: &str) -> Vec<String> {
    vec![
        "--day".to_owned(),
        day.to_string(),
        // In one piece: the camera is what someone typed.
        format!("--camera={camera}"),
        "--".to_owned(),
        project.to_owned(),
        source,
    ]
}

/// The folder that the card would go to. Changes nothing.
#[tauri::command]
pub async fn ingest_plan(
    project: String,
    source: String,
    day: u16,
    camera: String,
) -> CommandResult<Value> {
    let mut args = order(&project, source, day, &camera);
    args.insert(0, "--plan".to_owned());
    run("ingest", args, "destination", |_| {}).await
}

#[tauri::command]
pub async fn ingest_copy(
    app: tauri::AppHandle,
    project: String,
    source: String,
    day: u16,
    camera: String,
) -> CommandResult<Value> {
    let args = order(&project, source, day, &camera);
    let answer = run("ingest", args, "ingest", move |line| {
        let progress = json!({
            "project": project,
            "step": line["step"],
            "progress": line["progress"],
        });
        let _ = app.emit(PROGRESS, progress);
    })
    .await?;
    if answer["stopped"] == false {
        tracing::info!(name: "rushes_copied", "a card was copied");
    } else {
        tracing::warn!(name: "rushes_not_copied", "a card was not copied whole");
    }
    Ok(answer)
}

/// Where the last cards of a project stand. Asks the depot. `seen`: someone
/// has the answer in front of them, and needs no notification.
#[tauri::command]
pub async fn ingest_check(project: String, seen: bool) -> CommandResult<Value> {
    let mut args = vec!["--check".to_owned()];
    if seen {
        args.push("--seen".to_owned());
    }
    args.extend(["--".to_owned(), project]);
    run("ingest", args, "ingests", |_| {}).await
}
