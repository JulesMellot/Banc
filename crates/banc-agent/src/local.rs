//! The agent's local endpoint: requests from the interface.

use std::sync::Arc;
use std::time::Duration;

use banc_platform::local::{LocalListener, ServerStream};
use banc_platform::volume::preferred;
use banc_proto::control;
use banc_proto::diagnostics::{Component, BATCH};
use banc_proto::invite::Invite;
use banc_proto::local::{Creation, InviteInput, Request, Response, WAIT_LIMIT};
use banc_proto::services;
use tokio::sync::oneshot;
use tokio::task::JoinSet;

use crate::enroll::{self, EnrollError};
use crate::volume::VolumeFault;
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
    shared.render_notices.stop();
    shared.news_notices.stop();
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
    let _in_use = shared.usage.start(&request);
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
        Request::NextChange { after }
        | Request::NextRender { after }
        | Request::NextNews { after }
            if shared.enrolled().is_some() =>
        {
            let notices = match request {
                Request::NextRender { .. } => &shared.render_notices,
                Request::NextNews { .. } => &shared.news_notices,
                _ => &shared.changes,
            };
            let next = notices.next(after, WAIT_LIMIT, &mut stream).await;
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
        Request::NextChange { .. } | Request::NextRender { .. } | Request::NextNews { .. } => {
            error("not_enrolled", "this machine has not joined a team")
        }
        Request::Status => status(shared).await,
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
        Request::PrepareVolume { disk, create } => prepare_volume(shared, disk, create).await,
        Request::Disks => disks(shared).await,
        Request::Register { .. }
        | Request::Held { .. }
        | Request::KeepRevision { .. }
        | Request::AtDepot { .. }
        | Request::CanRelease { .. }
        | Request::Release { .. } => {
            let files = crate::lock(&shared.files).clone();
            match files {
                Some(files) => files.answer_in_place(request).await,
                None => error("not_enrolled", "this machine has not joined a team"),
            }
        }
        Request::FillCache { .. } | Request::HandOver => {
            let files = crate::lock(&shared.files).clone();
            match files {
                Some(files) => files.answer_cache(request).await,
                None => error("not_enrolled", "this machine has not joined a team"),
            }
        }
        Request::Busy { seconds } => {
            if let Some(files) = crate::lock(&shared.files).clone() {
                files.set_busy(Duration::from_secs(seconds.into()));
            }
            Response::BusyNoted
        }
        Request::Render { .. } | Request::RenderConsent { .. } => {
            let Some(files) = crate::lock(&shared.files).clone() else {
                return error("not_enrolled", "this machine has not joined a team");
            };
            match request {
                Request::Render { request } => crate::renders::answer(files, request).await,
                Request::RenderConsent { allow } => crate::renders::consent(&files, allow),
                _ => error("bad_request", "not a render request"),
            }
        }
        Request::News { after } => {
            let Some(files) = crate::lock(&shared.files).clone() else {
                return error("not_enrolled", "this machine has not joined a team");
            };
            match files.ask_server(services::Request::News { after }).await {
                Ok(services::Reply::News { latest, news }) => Response::News { latest, news },
                Ok(_) => error("server_unreachable", "the server refused this machine"),
                Err(e) => error("server_unreachable", e.to_string()),
            }
        }
        Request::LibraryPassword => {
            let files = crate::lock(&shared.files).clone();
            crate::library::password(files).await
        }
        Request::Enroll { invite, name } => enroll_request(invite, name, shared).await,
        Request::ConfirmManual { id } => {
            shared.confirm_manual(id);
            status(shared).await
        }
        Request::InstallResolve => {
            shared.install_resolve();
            status(shared).await
        }
        Request::ResolveInstaller => match shared.resolve_installer().await {
            Ok(path) => Response::ResolveInstaller { path },
            Err(e) => {
                tracing::error!(name: "resolve_install_failed", "opening the installer of Resolve: {e}");
                error(e.code(), e.to_string())
            }
        },
        Request::CheckUpdate | Request::InstallUpdate => {
            let asked = if request == Request::InstallUpdate {
                shared.install_update()
            } else {
                shared.check_update()
            };
            if asked {
                status(shared).await
            } else {
                error("updates_unavailable", "this build does not update itself")
            }
        }
    }
}

/// The agent's state, with that of the volume. A disk may be slow to answer.
async fn status(shared: &Shared) -> Response {
    let mut status = shared.status();
    let volume = shared.volume.clone();
    if let Ok(volume) = tokio::task::spawn_blocking(move || volume.status()).await {
        status.volume = volume;
    }
    Response::Status(status)
}

async fn disks(shared: &Shared) -> Response {
    let volume = shared.volume.clone();
    match tokio::task::spawn_blocking(move || volume.disks()).await {
        Ok(Ok((volume, disks))) => Response::Disks {
            volume,
            preferred: preferred(&disks).map(|disk| disk.id.clone()),
            disks,
        },
        Ok(Err(fault)) => volume_error(&fault),
        Err(e) => error("volume_failed", e.to_string()),
    }
}

async fn prepare_volume(shared: &Shared, disk: Option<String>, create: Creation) -> Response {
    let volume = shared.volume.clone();
    let made = tokio::task::spawn_blocking(move || {
        // The project opens without it: Resolve keeps its own folders.
        if let Err(error) = banc_platform::local_media::prepare() {
            tracing::warn!(name: "storage_failed", fault = "io", "creating Resolve's local folder: {error}");
        }
        volume.prepare(disk.as_deref(), create)
    });
    match made.await {
        Ok(Ok(_)) => Response::Volume {
            path: shared.volume.path().into(),
        },
        Ok(Err(fault)) => volume_error(&fault),
        Err(e) => error("volume_failed", e.to_string()),
    }
}

fn volume_error(fault: &VolumeFault) -> Response {
    match fault {
        VolumeFault::Occupied(_) | VolumeFault::NoDisk | VolumeFault::Io(_) => {
            tracing::error!(name: "volume_failed", "{fault}");
        }
        // Asked again every few minutes, and said in the window.
        VolumeFault::Missing | VolumeFault::Choice | VolumeFault::UnknownDisk => {
            tracing::debug!(name: "volume_not_there", "{fault}");
        }
    }
    error(fault.code(), fault.to_string())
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
            Ok(()) => status(shared).await,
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
