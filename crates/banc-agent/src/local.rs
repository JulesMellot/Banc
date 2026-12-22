//! The agent's local endpoint: requests from the interface.

use std::sync::Arc;
use std::time::Duration;

use banc_platform::local::{LocalListener, ServerStream};
use banc_platform::volume::VolumeError;
use banc_proto::control;
use banc_proto::diagnostics::{Component, BATCH};
use banc_proto::invite::Invite;
use banc_proto::local::{InviteInput, Request, Response, WAIT_LIMIT};
use tokio::sync::oneshot;
use tokio::task::JoinSet;

use crate::enroll::{self, EnrollError};
use crate::Shared;

/// How long the requests in progress have to finish when the agent stops.
/// Short enough for the service managers, which kill a slow service.
const DRAIN: Duration = Duration::from_secs(2);

/// Answers requests until `stop`, then finishes the ones already received.
pub async fn serve(
    mut listener: LocalListener,
    shared: Arc<Shared>,
    mut stop: oneshot::Receiver<()>,
) {
    let mut requests = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(stream) => {
                    requests.spawn(answer_one(stream, shared.clone()));
                }
                Err(error) => {
                    tracing::error!(name: "local_listener_failed", "local endpoint: {error}");
                    break;
                }
            },
            // Forgets the finished requests.
            Some(_) = requests.join_next() => {}
            _ = &mut stop => break,
        }
    }
    // Nothing more to wait for.
    shared.changes.stop();
    for stream in listener.close().await {
        requests.spawn(answer_one(stream, shared.clone()));
    }
    let drained = async { while requests.join_next().await.is_some() {} };
    if tokio::time::timeout(DRAIN, drained).await.is_err() {
        tracing::warn!(name: "local_requests_cut", "stopping before the end of a local request");
        requests.shutdown().await;
    }
}

async fn answer_one(stream: ServerStream, shared: Arc<Shared>) {
    if let Err(error) = handle(stream, &shared).await {
        tracing::debug!(name: "local_request_failed", "local request: {error:#}");
    }
}

async fn handle(mut stream: ServerStream, shared: &Arc<Shared>) -> anyhow::Result<()> {
    let Some(request) = control::read_frame::<_, Request>(&mut stream).await? else {
        return Ok(());
    };
    match request {
        Request::Diagnostics { events } => {
            let valid = !events.is_empty()
                && events.len() <= BATCH
                && events.iter().all(|e| {
                    matches!(
                        e.component,
                        Component::Window | Component::Session | Component::Updater
                    )
                });
            let accepted = valid
                && shared
                    .diagnostics
                    .try_reserve_many(events.len())
                    .is_ok_and(|slots| {
                        for (slot, event) in slots.zip(events) {
                            slot.send(banc_platform::logging::capture::Record {
                                machine: None,
                                event,
                            });
                        }
                        true
                    });
            control::write_frame(&mut stream, &accepted).await?;
            return Ok(());
        }
        Request::Publish { .. } | Request::Fetch { .. } => {
            let files = crate::lock(&shared.files).clone();
            return crate::files::local_request(files, request, stream).await;
        }
        Request::NextChange { after } if shared.enrolled().is_some() => {
            let next = shared.changes.next(after, WAIT_LIMIT, &mut stream).await;
            if let Some(response) = next {
                control::write_frame(&mut stream, &response).await?;
            }
            return Ok(());
        }
        _ => {}
    }
    let response = answer(request, shared).await;
    control::write_frame(&mut stream, &response).await?;
    // The tray icon asks every minute: no timer of its own for this.
    shared.restart_if_replaced();
    Ok(())
}

fn error(code: &str, message: impl Into<String>) -> Response {
    Response::Error {
        code: code.to_owned(),
        message: message.into(),
    }
}

pub async fn answer(request: Request, shared: &Arc<Shared>) -> Response {
    match request {
        Request::Diagnostics { .. } | Request::Publish { .. } | Request::Fetch { .. } => {
            error("bad_request", "stream required")
        }
        Request::NextChange { .. } => error("not_enrolled", "this machine has not joined a team"),
        Request::Status => Response::Status(shared.status()),
        Request::Project { request } => {
            let files = crate::lock(&shared.files).clone();
            let Some(files) = files else {
                return error("not_enrolled", "this machine has not joined a team");
            };
            match files.project(request).await {
                Ok(reply) => Response::Project { reply },
                Err(e) => error("server_unreachable", e.to_string()),
            }
        }
        Request::PrepareVolume => prepare_volume().await,
        Request::Register { .. }
        | Request::Held { .. }
        | Request::KeepRevision { .. }
        | Request::AtDepot { .. } => {
            let files = crate::lock(&shared.files).clone();
            match files {
                Some(files) => files.answer_in_place(request).await,
                None => error("not_enrolled", "this machine has not joined a team"),
            }
        }
        Request::LibraryPassword => {
            let files = crate::lock(&shared.files).clone();
            crate::library::password(files).await
        }
        Request::Enroll { invite, name } => enroll_request(invite, name, shared).await,
        Request::ConfirmManual { id } => {
            shared.confirm_manual(id);
            Response::Status(shared.status())
        }
        Request::CheckUpdate | Request::InstallUpdate => {
            let asked = if request == Request::InstallUpdate {
                shared.install_update()
            } else {
                shared.check_update()
            };
            if asked {
                Response::Status(shared.status())
            } else {
                error("updates_unavailable", "this build does not update itself")
            }
        }
    }
}

async fn prepare_volume() -> Response {
    let made = tokio::task::spawn_blocking(|| {
        // The project opens without it: Resolve keeps its own folders.
        if let Err(error) = banc_platform::local_media::prepare() {
            tracing::warn!(name: "storage_failed", fault = "io", "creating Resolve's local folder: {error}");
        }
        let existed = banc_platform::volume::path().is_dir();
        banc_platform::volume::ensure().map(|path| (path, existed))
    });
    match made.await {
        Ok(Ok((path, existed))) => {
            if !existed {
                tracing::info!(name: "volume_ready", "Banc volume ready at {}", path.display());
            }
            Response::Volume { path: path.into() }
        }
        Ok(Err(e)) => {
            tracing::error!(name: "volume_failed", "{e}");
            let code = match e {
                VolumeError::Occupied(_) => "volume_occupied",
                VolumeError::Io(_) => "volume_failed",
            };
            error(code, e.to_string())
        }
        Err(e) => error("volume_failed", e.to_string()),
    }
}

async fn enroll_request(
    input: InviteInput,
    name: Option<String>,
    shared: &Arc<Shared>,
) -> Response {
    let invite = match &input {
        InviteInput::Link { link } => Invite::parse_link(link),
        InviteInput::Key { server, key } => Invite::from_server_and_key(server, key),
    };
    let invite = match invite {
        Ok(invite) => invite,
        Err(e) => return error("invalid_invite", e.to_string()),
    };
    let name = name.unwrap_or_else(banc_platform::machine::hostname);
    let Some(name) = banc_proto::enroll::clean_name(&name).map(str::to_owned) else {
        return error("bad_name", "invalid machine name");
    };
    // One enrollment at a time, and only once.
    let Some(_guard) = shared.begin_enrollment() else {
        return error("busy", "an enrollment is already running");
    };
    if !shared.can_enroll() {
        return error("already_enrolled", "this machine already belongs to a team");
    }
    tracing::info!(name: "enrolling", server = %invite.server, name, "enrolling");
    let result = async {
        let client = enroll::http_client()?;
        enroll::enroll(&client, &invite, &name).await
    }
    .await;
    match result {
        Ok((key, answer)) => match shared.complete_enrollment(&invite.server, &name, key, answer) {
            Ok(()) => Response::Status(shared.status()),
            Err(e) => {
                tracing::error!(name: "enrollment_save_failed", "saving the enrollment: {e:#}");
                error("storage", format!("{e:#}"))
            }
        },
        Err(e) => {
            if matches!(e, EnrollError::AdminKeyMismatch) {
                tracing::error!(name: "admin_key_mismatch", server = %invite.server, "enrollment refused: {e}");
            } else {
                tracing::info!(name: "enrollment_failed", fault = e.code().as_str(), "enrollment failed: {e}");
            }
            error(&e.code(), e.to_string())
        }
    }
}
