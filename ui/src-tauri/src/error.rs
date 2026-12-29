//! Errors sent to the window: a stable code, which the interface turns into
//! localized text (`error.<code>`), and an English message for the logs.

use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct CommandError {
    pub code: String,
    pub message: String,
}

impl CommandError {
    pub fn new(code: &str, message: impl std::fmt::Display) -> Self {
        tracing::warn!(name: "command_failed", fault = code, "window command failed: {code}");
        Self {
            code: code.to_owned(),
            message: message.to_string(),
        }
    }
}

pub type CommandResult<T> = Result<T, CommandError>;

#[tauri::command]
pub fn interface_error(issue: banc_proto::diagnostics::InterfaceError) {
    banc_platform::logging::capture::interface_error(issue);
}
