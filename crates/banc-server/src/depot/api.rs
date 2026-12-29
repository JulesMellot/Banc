//! What the web admin asks about the depots. Everything here only reads the
//! database, on the connection apart: no request reaches a depot.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use rusqlite::Connection;

use super::{browse, depots, file, space, Depot, View};
use crate::api::{blocking, AdminSession, ApiError, AppResult};
use crate::state::AppState;
use crate::store::Result;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/v1/admin/depots", get(list))
        .route("/api/v1/admin/depots/{id}/space", get(space_of))
        .route("/api/v1/admin/depots/{id}/files", get(files))
        .route("/api/v1/admin/depots/{id}/file", get(one_file))
}

async fn list(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<Vec<Depot>>> {
    let connected = |key: &_| state.connections.is_connected(key);
    Ok(Json(depots(&state.db(), state.now(), &connected)?))
}

fn unknown(code: &'static str) -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, code, "not found")
}

/// Everything as it is at one moment. Fails when the depot left the team, or
/// with `missing` when `work` finds nothing.
async fn read<T: Send + 'static>(
    state: Arc<AppState>,
    depot: i64,
    missing: &'static str,
    work: impl FnOnce(&View<'_>) -> Result<Option<T>> + Send + 'static,
) -> AppResult<Json<T>> {
    let now = state.now();
    let found = blocking(move || {
        let connected = |key: &_| state.connections.is_connected(key);
        state.read_apart(|db: &Connection| {
            let db = db.unchecked_transaction()?;
            match View::open(&db, depot, now, &connected)? {
                Some(view) => Ok(Some(work(&view)?)),
                None => Ok(None),
            }
        })
    })
    .await??;
    let found = found.ok_or_else(|| unknown("depot_unknown"))?;
    found.map(Json).ok_or_else(|| unknown(missing))
}

async fn space_of(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
    Path(depot): Path<i64>,
) -> AppResult<Json<space::Space>> {
    read(state, depot, "depot_unknown", |view| {
        space::look(view).map(Some)
    })
    .await
}

fn bad_path() -> ApiError {
    ApiError::bad_request("bad_name", "invalid path")
}

async fn files(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
    Path(depot): Path<i64>,
    Query(asked): Query<browse::Asked>,
) -> AppResult<Json<browse::Page>> {
    if !asked.is_valid() {
        return Err(bad_path());
    }
    read(state, depot, "project_unknown", move |view| {
        browse::look(view, &asked)
    })
    .await
}

async fn one_file(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
    Path(depot): Path<i64>,
    Query(asked): Query<file::Asked>,
) -> AppResult<Json<file::Detail>> {
    if !asked.is_valid() {
        return Err(bad_path());
    }
    read(state, depot, "project_file_unknown", move |view| {
        file::look(view, &asked)
    })
    .await
}
