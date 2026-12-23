//! The renders of this workstation that the team does not have, followed by
//! the session helper (`banc-session renders`).

use serde_json::Value;

use crate::error::CommandResult;
use crate::preferences::session_with;

#[tauri::command]
pub async fn project_renders(name: String) -> CommandResult<Value> {
    session_with(vec!["renders".to_owned(), "--".to_owned(), name]).await
}
