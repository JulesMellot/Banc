//! What the web admin asks: where a project stands, then archive or reopen
//! it. Deleting its content is not here: it takes the admin key.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use banc_proto::keys::PublicKey;

use super::rules::{Agreed, Refused, Standing};
use super::{archive, reopen, standing, Context, Failed};
use crate::api::{AdminSession, ApiError, AppResult, Body};
use crate::news;
use crate::state::AppState;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/api/v1/admin/projects/{id}/archive",
            get(look).post(put_away),
        )
        .route("/api/v1/admin/projects/{id}/reopen", post(bring_back))
}

async fn look(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
    Path(id): Path<i64>,
) -> AppResult<Json<Standing>> {
    let connected = |key: &PublicKey| state.connections.is_connected(key);
    let context = Context {
        present: &state.present,
        connected: &connected,
    };
    standing(&state.db(), &context, id, state.now())?
        .map(Json)
        .ok_or_else(ApiError::not_found)
}

async fn put_away(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Path(id): Path<i64>,
    Body(agreed): Body<Agreed>,
) -> AppResult<StatusCode> {
    let connected = |key: &PublicKey| state.connections.is_connected(key);
    let context = Context {
        present: &state.present,
        connected: &connected,
    };
    let now = state.now();
    let mut db = state.db();
    let done = archive(&mut db, &context, admin.id, id, agreed, now)?;
    // Whoever waited for a render of this project.
    news::announce(&state, &db)?;
    drop(db);
    answer(&state, id, done)
}

async fn bring_back(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    let now = state.now();
    let done = reopen(&mut state.db(), admin.id, id, now)?;
    answer(&state, id, done)
}

fn answer(state: &AppState, project: i64, done: Result<(), Failed>) -> AppResult<StatusCode> {
    let conflict = |code, message| Err(ApiError::new(StatusCode::CONFLICT, code, message));
    match done {
        Ok(()) => {
            state.connections.project_changed(project);
            Ok(StatusCode::NO_CONTENT)
        }
        Err(Failed::Unknown) => Err(ApiError::not_found()),
        Err(Failed::Moved) => conflict("project_moved", "the project is not in that state"),
        Err(Failed::Refused(Refused::Blocked)) => conflict(
            "archive_blocked",
            "something must end before the project can be archived",
        ),
        Err(Failed::Refused(Refused::NotAgreed)) => conflict(
            "archive_changed",
            "the project changed: read again what is missing",
        ),
    }
}
