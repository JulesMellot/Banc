//! Files dropped on a project, or chosen for it, through the agent program
//! run as the user (`banc-agent drop`): it sorts them, shows its plan, and
//! copies them once the person agrees. The copy goes on when the window
//! closes.

use serde_json::{json, Value};
use tauri::Emitter;
use tauri_plugin_dialog::{DialogExt, FilePath};

use crate::error::{CommandError, CommandResult};
use crate::project::run_with;

/// Progress of the copy, for the page.
const PROGRESS: &str = "banc-drop";

/// The system's own window, which takes files or folders, never both. Empty:
/// the person gave up.
#[tauri::command]
pub async fn drop_choose(app: tauri::AppHandle, folders: bool) -> CommandResult<Vec<String>> {
    let (answer, chosen) = tokio::sync::oneshot::channel();
    let give = move |paths: Option<Vec<FilePath>>| {
        let _ = answer.send(paths);
    };
    let dialog = app.dialog().file();
    if folders {
        dialog.pick_folders(give);
    } else {
        dialog.pick_files(give);
    }
    let chosen = chosen
        .await
        .map_err(|error| CommandError::new("internal", error))?;
    let text = |path: FilePath| {
        let path = path
            .into_path()
            .map_err(|error| CommandError::new("ingest_source", error))?;
        // The rest of the way is text.
        path.into_os_string()
            .into_string()
            .map_err(|_| CommandError::new("ingest_source", "unreadable name"))
    };
    chosen.unwrap_or_default().into_iter().map(text).collect()
}

fn arguments(action: &str, project: &str) -> Vec<String> {
    [action, "--", project].map(str::to_owned).to_vec()
}

/// Where each file would go. Copies nothing.
#[tauri::command]
pub async fn drop_plan(project: String, wish: Value) -> CommandResult<Value> {
    let args = arguments("plan", &project);
    run_with("drop", args, Some(wish.to_string()), "plan", |_| {}).await
}

/// Copies what the person agreed to. Without a wish, goes on with the copy
/// that was cut.
#[tauri::command]
pub async fn drop_copy(
    app: tauri::AppHandle,
    project: String,
    wish: Option<Value>,
) -> CommandResult<Value> {
    let action = if wish.is_some() { "copy" } else { "resume" };
    let args = arguments(action, &project);
    let wish = wish.map(|wish| wish.to_string());
    let answer = run_with("drop", args, wish, "brought", move |line| {
        let progress = json!({
            "project": project,
            "step": line["step"],
            "progress": line["progress"],
        });
        let _ = app.emit(PROGRESS, progress);
    })
    .await?;
    if answer["complete"] == true {
        tracing::info!(name: "files_added", "the files added to a project were copied");
    } else {
        tracing::warn!(name: "files_not_added", "some files added to a project were not copied");
    }
    Ok(answer)
}

/// The copy that did not end, or that runs. `null` without one.
#[tauri::command]
pub async fn drop_look(project: String) -> CommandResult<Value> {
    run_with(
        "drop",
        arguments("look", &project),
        None,
        "unfinished",
        |_| {},
    )
    .await
}

#[tauri::command]
pub async fn drop_forget(project: String) -> CommandResult<Value> {
    run_with(
        "drop",
        arguments("forget", &project),
        None,
        "unfinished",
        |_| {},
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_project_is_never_an_option() {
        assert_eq!(arguments("plan", "--volume"), ["plan", "--", "--volume"]);
    }
}
