//! The versions of a project, listed, made and restored by the session
//! helper's program (`banc-session versions`).

use serde_json::Value;

use crate::error::CommandResult;
use crate::preferences::session_with;

#[tauri::command]
pub async fn project_versions(name: String, before: Option<u32>) -> CommandResult<Value> {
    let options = before.map(|before| format!("--before={before}"));
    session_with(arguments(options.into_iter().collect(), name)).await
}

#[tauri::command]
pub async fn project_version_publish(name: String, comment: String) -> CommandResult<Value> {
    session_with(arguments(publishing(&comment), name)).await
}

#[tauri::command]
pub async fn project_version_restore(name: String, number: u32) -> CommandResult<Value> {
    session_with(arguments(vec![format!("--restore={number}")], name)).await
}

/// In one piece, so that a comment never passes for an option.
fn publishing(comment: &str) -> Vec<String> {
    vec!["--publish".to_owned(), format!("--comment={comment}")]
}

fn arguments(options: Vec<String>, name: String) -> Vec<String> {
    let mut args = vec!["versions".to_owned()];
    args.extend(options);
    args.extend(["--".to_owned(), name]);
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_page_gives_is_never_an_option() {
        let args = arguments(publishing("--restore"), "--help".to_owned());
        let expected = [
            "versions",
            "--publish",
            "--comment=--restore",
            "--",
            "--help",
        ];
        assert_eq!(args, expected);
    }
}
