//! The files imported from elsewhere into a project, followed by the session
//! helper (`banc-session consolidation`). The window shows them, and gives
//! the answers of the person.

use serde_json::Value;

use crate::error::CommandResult;
use crate::preferences::session_with;

#[tauri::command]
pub async fn consolidation(name: String) -> CommandResult<Value> {
    session_with(arguments(Vec::new(), name)).await
}

/// Whether to copy a file that is too large to be copied without asking.
#[tauri::command]
pub async fn consolidation_answer(
    name: String,
    source: String,
    agreed: bool,
) -> CommandResult<Value> {
    session_with(arguments(answering(&source, agreed), name)).await
}

/// Whether the clips may point at the copies, on this workstation.
#[tauri::command]
pub async fn consolidation_replace(name: String, replace: bool) -> CommandResult<Value> {
    let replace = if replace { "on" } else { "off" };
    session_with(arguments(vec![format!("--replace={replace}")], name)).await
}

#[tauri::command]
pub async fn consolidation_resume(name: String) -> CommandResult<Value> {
    session_with(arguments(vec!["--resume".to_owned()], name)).await
}

/// In one piece, so that a path never passes for an option.
fn answering(source: &str, agreed: bool) -> Vec<String> {
    let answer = if agreed { "yes" } else { "no" };
    vec![format!("--answer={answer}"), format!("--source={source}")]
}

fn arguments(options: Vec<String>, name: String) -> Vec<String> {
    let mut args = vec!["consolidation".to_owned()];
    args.extend(options);
    args.extend(["--".to_owned(), name]);
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_page_gives_is_never_an_option() {
        let args = arguments(answering("--resume", false), "--help".to_owned());
        let expected = [
            "consolidation",
            "--answer=no",
            "--source=--resume",
            "--",
            "--help",
        ];
        assert_eq!(args, expected);
    }
}
