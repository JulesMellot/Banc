//! The running service, through the endpoint that the window uses too.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use banc_platform::paths;
use banc_proto::control;
use banc_proto::local::{AgentStatus, InviteInput, Request, Response};

use crate::args::Options;
use crate::out::{self, Exit};
use crate::text;

/// For what the service knows by itself.
const QUICK: Duration = Duration::from_secs(5);
/// For what it asks to the server.
const SLOW: Duration = Duration::from_secs(60);

pub fn socket(options: &Options) -> PathBuf {
    options.socket.clone().unwrap_or_else(paths::agent_socket)
}

pub fn ask(options: &Options, request: &Request) -> anyhow::Result<Response> {
    ask_within(options, request, SLOW)
}

fn ask_within(options: &Options, request: &Request, limit: Duration) -> anyhow::Result<Response> {
    let socket = socket(options);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the runtime")?;
    let answer = async {
        let mut stream = banc_platform::local::connect(&socket)
            .await
            .with_context(|| format!("no service on {}", socket.display()))?;
        control::write_frame(&mut stream, request).await?;
        control::read_frame(&mut stream)
            .await?
            .context("the service closed the connection")
    };
    runtime
        .block_on(async { tokio::time::timeout(limit, answer).await })
        .context("the service takes too long to answer")?
}

/// `None` when it does not answer: the caller says what to do.
pub fn status(options: &Options) -> Option<AgentStatus> {
    match ask_within(options, &Request::Status, QUICK) {
        Ok(Response::Status(status)) => Some(status),
        _ => None,
    }
}

/// Why nothing answers, and what to do.
pub fn silence(options: &Options) -> String {
    if options.socket.is_none() && !banc_platform::service::is_installed() {
        return "Banc's service is not installed on this machine. Open the Banc application once."
            .to_owned();
    }
    "Banc's service does not answer. It may be restarting: try again in a minute, then restart \
     the machine. `banc logs` says more."
        .to_owned()
}

pub fn enroll(
    options: &Options,
    invite: InviteInput,
    name: Option<String>,
) -> anyhow::Result<Exit> {
    if status(options).is_none() {
        anyhow::bail!("{}", silence(options));
    }
    let response = ask(options, &Request::Enroll { invite, name })?;
    if options.json {
        out::json(&serde_json::to_value(&response)?)?;
        return Ok(Exit::good_if(matches!(response, Response::Status(_))));
    }
    match response {
        Response::Status(status) => {
            let joined = status.enrollment.context("the service did not join")?;
            out::line(&format!(
                "This machine joined the team as \"{}\" ({}), on {}.",
                joined.name, joined.machine_role, joined.server
            ))?;
            Ok(Exit::Good)
        }
        Response::Error { code, message } => {
            out::complain(&text::error(&code, &message));
            Ok(Exit::Failed)
        }
        _ => anyhow::bail!("the service gave another answer than expected"),
    }
}
