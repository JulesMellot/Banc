//! Joining the team's shared library. The session helper's program talks to
//! Resolve; the four values to declare come straight from the agent, and the
//! password exists only in the page, while it shows them.

use banc_proto::library::{Password, ADDRESS, NAME, USER};
use banc_proto::local::{Request, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::ask;
use crate::error::{CommandError, CommandResult};
use crate::preferences::session;

/// What the page asks. It cannot give `banc-session` arguments of its own.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Look,
    WhenIdle,
    /// The person agreed to save and close the open project.
    CloseProject,
    /// The person joined by hand.
    Confirm,
}

#[tauri::command]
pub async fn library_step(step: Step) -> CommandResult<Value> {
    session(match step {
        Step::Look => &["library", "--look"],
        Step::WhenIdle => &["library"],
        Step::CloseProject => &["library", "--close-project"],
        Step::Confirm => &["library", "--confirm"],
    })
    .await
}

/// What a person copies into Resolve.
#[derive(Debug, Serialize)]
pub struct Values {
    name: &'static str,
    address: &'static str,
    user: &'static str,
    password: Password,
}

#[tauri::command]
pub async fn library_values() -> CommandResult<Values> {
    values(ask(&Request::LibraryPassword).await?)
}

fn values(response: Response) -> CommandResult<Values> {
    match response {
        Response::LibraryPassword { password } => Ok(Values {
            name: NAME,
            address: ADDRESS,
            user: USER,
            password,
        }),
        Response::Error { code, message } => Err(CommandError::new(&code, message)),
        _ => Err(CommandError::new("internal", "unexpected answer")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_values_for_the_page_and_none_for_the_logs() {
        let password = Password::new("0123456789").unwrap();
        let values = values(Response::LibraryPassword { password }).unwrap();
        assert!(!format!("{values:?}").contains("0123"));
        assert_eq!(
            serde_json::to_value(&values).unwrap(),
            serde_json::json!({
                "name": "banc",
                "address": "127.0.0.2",
                "user": "banc",
                "password": "0123456789",
            })
        );
    }

    #[test]
    fn a_refusal_keeps_its_code() {
        let refused = Response::Error {
            code: "library_unavailable".to_owned(),
            message: "x".to_owned(),
        };
        assert_eq!(values(refused).unwrap_err().code, "library_unavailable");
    }
}
