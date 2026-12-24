//! The team's queue of renders. The session helper's program looks at the
//! project open in Resolve and asks for a render (`banc-session ask-render`).
//! The rest goes through the service, which holds the permission of this
//! machine.

use banc_proto::local::{Request, Response};
use banc_proto::render::{self, Job, Refusal, Reply};
use serde_json::Value;

use crate::agent::ask;
use crate::error::{CommandError, CommandResult};
use crate::preferences::session_with;

/// The timelines and the presets of the project open in Resolve.
#[tauri::command]
pub async fn render_choice(name: String) -> CommandResult<Value> {
    session_with(arguments(Vec::new(), name)).await
}

/// `not_before` in Unix seconds.
#[tauri::command]
pub async fn render_ask(
    name: String,
    timeline: String,
    preset: String,
    not_before: Option<i64>,
    own_only: bool,
) -> CommandResult<Value> {
    let options = asking(&timeline, &preset, not_before, own_only);
    session_with(arguments(options, name)).await
}

/// The latest first, before this number.
#[tauri::command]
pub async fn render_jobs(before: Option<i64>) -> CommandResult<Vec<Job>> {
    match queue(render::Request::List { before }).await? {
        Reply::Jobs { jobs } => Ok(jobs),
        _ => Err(unexpected()),
    }
}

/// Which machine would take this render, and what stops the others.
#[tauri::command]
pub async fn render_machines(job: i64) -> CommandResult<Reply> {
    match queue(render::Request::Machines { job }).await? {
        machines @ Reply::Machines { .. } => Ok(machines),
        _ => Err(unexpected()),
    }
}

#[tauri::command]
pub async fn render_cancel(job: i64) -> CommandResult<()> {
    queue(render::Request::Cancel { job }).await.map(|_| ())
}

/// Whether this machine renders for the others. With `allow`, a person just
/// decided it here.
#[tauri::command]
pub async fn render_consent(allow: Option<bool>) -> CommandResult<bool> {
    match ask(&Request::RenderConsent { allow }).await? {
        Response::RenderConsent { allowed } => Ok(allowed),
        Response::Error { code, message } => Err(CommandError { code, message }),
        _ => Err(unexpected()),
    }
}

async fn queue(request: render::Request) -> CommandResult<Reply> {
    match ask(&Request::Render { request }).await? {
        Response::Render {
            reply: Reply::Refused { reason },
        } => Err(CommandError::new(refusal(reason), "refused by the server")),
        Response::Render { reply } => Ok(reply),
        Response::Error { code, message } => Err(CommandError { code, message }),
        _ => Err(unexpected()),
    }
}

fn refusal(reason: Refusal) -> &'static str {
    match reason {
        Refusal::NotAllowed => "render_not_allowed",
        Refusal::Over | Refusal::UnknownJob => "render_over",
        Refusal::ProjectArchived => "project_archived",
        _ => "bad_request",
    }
}

fn unexpected() -> CommandError {
    CommandError::new("internal", "unexpected answer")
}

/// In one piece, so that a name never passes for an option.
fn asking(timeline: &str, preset: &str, not_before: Option<i64>, own_only: bool) -> Vec<String> {
    let mut options = vec![
        format!("--timeline={timeline}"),
        format!("--preset={preset}"),
    ];
    options.extend(not_before.map(|time| format!("--at={time}")));
    options.extend(own_only.then(|| "--own".to_owned()));
    options
}

fn arguments(options: Vec<String>, name: String) -> Vec<String> {
    let mut args = vec!["ask-render".to_owned()];
    args.extend(options);
    args.extend(["--".to_owned(), name]);
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_page_gives_is_never_an_option() {
        let options = asking("--own", "--at=1", Some(5), false);
        let args = arguments(options, "--help".to_owned());
        let expected = [
            "ask-render",
            "--timeline=--own",
            "--preset=--at=1",
            "--at=5",
            "--",
            "--help",
        ];
        assert_eq!(args, expected);
    }
}
