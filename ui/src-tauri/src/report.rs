//! The report of a day of shooting, out of the window: on paper or in a PDF
//! through the system, or as a table where the person chooses.

use tauri_plugin_dialog::DialogExt;

use crate::error::{CommandError, CommandResult};

/// Opens the system's own window to print. What the page shows on paper is in
/// its styles (`ui/src/app`).
#[tauri::command]
pub async fn report_print(window: tauri::WebviewWindow) -> CommandResult<()> {
    window
        .print()
        .map_err(|error| CommandError::new("report_not_printed", error))
}

/// Writes the table where the person says, and nowhere else. `false`: they
/// gave up.
#[tauri::command]
pub async fn report_save(app: tauri::AppHandle, name: String, text: String) -> CommandResult<bool> {
    let (answer, chosen) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_file_name(name)
        .add_filter("CSV", &["csv"])
        .save_file(move |file| {
            let _ = answer.send(file);
        });
    let Some(file) = chosen
        .await
        .map_err(|error| CommandError::new("internal", error))?
    else {
        return Ok(false);
    };
    let not_saved = |error: &dyn std::fmt::Display| CommandError::new("report_not_saved", error);
    let path = file.into_path().map_err(|error| not_saved(&error))?;
    tokio::fs::write(path, text)
        .await
        .map_err(|error| not_saved(&error))?;
    Ok(true)
}
