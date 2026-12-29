//! The rushes of a project in Resolve: their import into bins, then their
//! proxies (`banc-session rushes`). The renders go on without the window.

use serde::Deserialize;
use serde_json::Value;

use crate::error::CommandResult;
use crate::preferences::session_with;

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Import,
    Link,
    Plan,
    Render,
    Stop,
    Resume,
}

/// Without a step, only says where things are.
#[tauri::command]
pub async fn project_rushes(name: String, step: Option<Step>) -> CommandResult<Value> {
    session_with(arguments(name, step)).await
}

fn arguments(name: String, step: Option<Step>) -> Vec<String> {
    let option = step.map(|step| match step {
        Step::Import => "--import",
        Step::Link => "--link",
        Step::Plan => "--plan",
        Step::Render => "--render",
        Step::Stop => "--stop",
        Step::Resume => "--resume",
    });
    let mut args = vec!["rushes".to_owned()];
    args.extend(option.map(str::to_owned));
    args.extend(["--".to_owned(), name]);
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_project_is_never_an_option() {
        let args = arguments("--render".to_owned(), None);
        assert_eq!(args, ["rushes", "--", "--render"]);
        let args = arguments("Film".to_owned(), Some(Step::Plan));
        assert_eq!(args, ["rushes", "--plan", "--", "Film"]);
    }
}
