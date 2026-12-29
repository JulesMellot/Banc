//! The webhook in the web admin. An address goes in and never comes out: the
//! page only shows its host.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::address::Address;
use super::send::{Failure, Sent};
use super::{message, set, settings, Service, Settings};
use crate::api::{AdminSession, ApiError, AppResult, Body};
use crate::state::AppState;
use crate::store::{self, Actor};

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/api/v1/admin/webhook",
            get(status).put(change).delete(turn_off),
        )
        .route("/api/v1/admin/webhook/test", post(try_out))
}

#[derive(Serialize)]
struct Status {
    language: &'static str,
    service: Service,
    /// Without the rest of the address.
    host: String,
    names: bool,
    sent_at: Option<i64>,
    failed_at: Option<i64>,
    failure: Option<String>,
    /// Events that wait, after a failure or for a few seconds.
    waiting: i64,
}

/// `null` without a webhook.
fn read(state: &AppState) -> store::Result<Option<Status>> {
    let db = state.db();
    let Some(Settings {
        address,
        names,
        language,
    }) = settings(&db)?
    else {
        return Ok(None);
    };
    let waiting = db.query_row("SELECT count(*) FROM webhook_events", [], |row| row.get(0))?;
    let status = db.query_row(
        "SELECT sent_at, failed_at, failure FROM webhook",
        [],
        |row| {
            Ok(Status {
                language: language.code,
                service: address.service,
                host: address.host().to_owned(),
                names,
                sent_at: row.get(0)?,
                failed_at: row.get(1)?,
                failure: row.get(2)?,
                waiting,
            })
        },
    );
    Ok(status.optional()?)
}

async fn status(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<Option<Status>>> {
    Ok(Json(read(&state)?))
}

#[derive(Deserialize)]
struct Target {
    #[serde(default)]
    language: Option<String>,
    service: Service,
    /// Without it, the one already kept for this service.
    #[serde(default)]
    url: Option<String>,
}

impl Target {
    fn language(&self, state: &AppState) -> AppResult<banc_proto::language::Language> {
        match &self.language {
            Some(tag) => banc_proto::language::Language::known(tag)
                .ok_or_else(|| ApiError::bad_request("bad_request", "unknown language")),
            None => Ok(settings(&state.db())?
                .map(|settings| settings.language)
                .unwrap_or_default()),
        }
    }

    fn address(&self, state: &AppState) -> AppResult<Address> {
        match self.url.as_deref().filter(|url| !url.trim().is_empty()) {
            Some(url) => Address::new(self.service, url).map_err(|_| {
                ApiError::bad_request("webhook_address", "not an address of this service")
            }),
            None => settings(&state.db())?
                .map(|settings| settings.address)
                .filter(|address| address.service == self.service)
                .ok_or_else(|| ApiError::bad_request("webhook_missing", "no address")),
        }
    }
}

#[derive(Deserialize)]
struct Change {
    #[serde(flatten)]
    target: Target,
    names: bool,
}

async fn change(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(change): Body<Change>,
) -> AppResult<Json<Option<Status>>> {
    let settings = Settings {
        address: change.target.address(&state)?,
        names: change.names,
        language: change.target.language(&state)?,
    };
    store_settings(&state, admin.id, Some(&settings))?;
    Ok(Json(read(&state)?))
}

async fn turn_off(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
) -> AppResult<StatusCode> {
    store_settings(&state, admin.id, None)?;
    Ok(StatusCode::NO_CONTENT)
}

fn store_settings(state: &AppState, admin: i64, settings: Option<&Settings>) -> store::Result<()> {
    let mut db = state.db();
    let tx = db.transaction()?;
    set(&tx, settings)?;
    // Which service, and never the address.
    let detail = json!({
        "service": settings.map(|settings| settings.address.service),
        "names": settings.map(|settings| settings.names),
    });
    let (now, actor) = (state.now(), Actor::Admin(admin));
    store::log_event(&tx, now, actor, "webhook_changed", None, &detail)?;
    tx.commit()?;
    drop(db);
    tracing::info!(name: "webhook_changed", "an admin changed where the notifications go");
    state.webhook.changed.send_replace(());
    Ok(())
}

/// Sends a message without a name to this address, kept or not yet.
async fn try_out(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
    Body(target): Body<Target>,
) -> AppResult<StatusCode> {
    let address = target.address(&state)?;
    let text = message::test(address.service, target.language(&state)?);
    match state.webhook.outside.send(&address, &text).await {
        Sent::Arrived => Ok(StatusCode::NO_CONTENT),
        Sent::Lost(failure) | Sent::Later(failure, _) => Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            code(failure),
            "the message did not arrive",
        )),
    }
}

fn code(failure: Failure) -> &'static str {
    match failure {
        Failure::Unreachable => "webhook_unreachable",
        Failure::PrivateAddress => "webhook_private_address",
        Failure::Refused => "webhook_refused",
        Failure::TooMany => "webhook_too_many",
        Failure::Unavailable => "webhook_unavailable",
        Failure::NoAnswer => "webhook_no_answer",
    }
}
