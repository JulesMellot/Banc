//! The files of a project, their revisions, and the retired ones. The lists
//! come from the server through the service. Restoring brings a content to
//! this workstation, so the agent program does it.

use banc_proto::local::{Request, Response};
use banc_proto::project::{self, FileRevision, FileSummary, Refusal, Reply};
use serde_json::Value;

use crate::agent::ask;
use crate::error::{CommandError, CommandResult};
use crate::project::run;

#[tauri::command]
pub async fn project_files(
    project: i64,
    search: String,
    retired: bool,
    before: Option<i64>,
) -> CommandResult<Vec<FileSummary>> {
    let request = project::Request::Browse {
        project,
        search,
        retired,
        before,
    };
    match server(request).await? {
        Reply::Browsed { files } => Ok(files),
        _ => Err(unexpected()),
    }
}

#[tauri::command]
pub async fn project_history(
    project: i64,
    path: String,
    before: Option<u32>,
) -> CommandResult<Vec<FileRevision>> {
    let request = project::Request::History {
        project,
        path,
        before,
    };
    match server(request).await? {
        Reply::History { revisions } => Ok(revisions),
        _ => Err(unexpected()),
    }
}

/// Retires a file, or brings it back.
#[tauri::command]
pub async fn project_retire(
    project: i64,
    path: String,
    revision: u32,
    retired: bool,
) -> CommandResult<()> {
    let request = project::Request::Retire {
        project,
        path,
        revision,
        retired,
    };
    server(request).await.map(drop)
}

/// Where the old content went: another path if someone published meanwhile.
#[tauri::command]
pub async fn project_restore(
    name: String,
    path: String,
    revision: u32,
    base: u32,
) -> CommandResult<Value> {
    let args = restoring(name, path, revision, base);
    run("project", args, "restored", |_| {}).await
}

fn restoring(name: String, path: String, revision: u32, base: u32) -> Vec<String> {
    vec![
        "restore".to_owned(),
        format!("--revision={revision}"),
        format!("--base={base}"),
        "--".to_owned(),
        name,
        path,
    ]
}

async fn server(request: project::Request) -> CommandResult<Reply> {
    match ask(&Request::Project { request }).await? {
        Response::Project {
            reply: Reply::Refused { reason },
        } => Err(refused(reason)),
        Response::Project { reply } => Ok(reply),
        Response::Error { code, message } => Err(CommandError { code, message }),
        _ => Err(unexpected()),
    }
}

fn unexpected() -> CommandError {
    CommandError::new("internal", "unexpected answer")
}

fn refused(reason: Refusal) -> CommandError {
    let code = match reason {
        Refusal::UnknownProject => "project_unknown",
        Refusal::UnknownFile => "project_file_unknown",
        Refusal::Changed => "project_file_changed",
        Refusal::NotAllowed => "project_not_allowed",
        Refusal::Archived => "project_archived",
        Refusal::Erased => "project_erased",
        _ => "bad_request",
    };
    CommandError::new(code, format!("refused by the server: {reason:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_page_gives_is_never_an_option() {
        let args = restoring("--help".to_owned(), "-a.png".to_owned(), 1, 3);
        let expected = [
            "restore",
            "--revision=1",
            "--base=3",
            "--",
            "--help",
            "-a.png",
        ];
        assert_eq!(args, expected);
    }

    #[test]
    fn refusals_have_their_own_words() {
        assert_eq!(refused(Refusal::Changed).code, "project_file_changed");
        assert_eq!(refused(Refusal::NotAllowed).code, "project_not_allowed");
        assert_eq!(refused(Refusal::BadName).code, "bad_request");
    }
}
