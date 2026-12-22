//! The password of the shared library, asked by the window when a person
//! declares the library in Resolve.
//!
//! The agent passes it on and keeps nothing. The local endpoint is open to
//! every user of this machine, and so is the password: it is the team's, and
//! it opens nothing without the tunnel of an enrolled machine. See
//! `docs/workstation.md`.

use std::sync::Arc;

use banc_proto::local::Response;
use banc_proto::services::{Reply, Request};

use crate::files::Files;

pub async fn password(files: Option<Arc<Files>>) -> Response {
    let error = |code: &str, message: &str| Response::Error {
        code: code.to_owned(),
        message: message.to_owned(),
    };
    let Some(files) = files else {
        return error("not_enrolled", "this machine has not joined a team");
    };
    match files.ask_server(Request::LibraryPassword).await {
        Ok(Reply::LibraryPassword { password }) => Response::LibraryPassword { password },
        // Without the reply: an unexpected one is not to be quoted.
        Ok(_) => error(
            "library_unavailable",
            "the server did not give the password",
        ),
        Err(_) => error("server_unreachable", "the server did not answer"),
    }
}
