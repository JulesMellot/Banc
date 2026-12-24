//! For the window that holds the admin key. No admin session: the signature
//! is the proof, as for the manifest.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use banc_proto::erase::{Look, LookRequest, SignedOrder, LOOK_PATH, ORDER_PATH, SKEW};

use super::{announce, files_of, look, receive, Failed};
use crate::api::{registered_admin_key, ApiError, AppResult, Body};
use crate::state::AppState;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(LOOK_PATH, post(read))
        .route(ORDER_PATH, post(take))
}

fn not_signed() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "admin_key_not_registered",
        "this request is not signed by the team's admin key",
    )
}

async fn read(
    State(state): State<Arc<AppState>>,
    Body(request): Body<LookRequest>,
) -> AppResult<Json<Look>> {
    let key = registered_admin_key(&state)?;
    if !request.is_valid(&key, state.now()) {
        return Err(not_signed());
    }
    Ok(Json(look(&state.db(), request.project.as_deref())?))
}

async fn take(
    State(state): State<Arc<AppState>>,
    Body(signed): Body<SignedOrder>,
) -> AppResult<StatusCode> {
    let key = registered_admin_key(&state)?;
    let order = signed.open(&key).map_err(|_| not_signed())?;
    let now = state.now();
    let conflict = |code, message| ApiError::new(StatusCode::CONFLICT, code, message);
    if order.at.abs_diff(now) > SKEW {
        return Err(conflict(
            "erase_changed",
            "this order was signed too long ago",
        ));
    }
    let done = receive(&mut state.db(), &signed, &order, now)?;
    match done {
        Ok(project) => {
            let files = files_of(&state.db(), project)?;
            announce(&state, project, &files);
            Ok(StatusCode::NO_CONTENT)
        }
        Err(Failed::Unknown) => Err(ApiError::not_found()),
        Err(Failed::NotArchived) => Err(conflict("project_moved", "the project is not archived")),
        Err(Failed::Changed) => Err(conflict(
            "erase_changed",
            "the content of the project is no longer what was signed",
        )),
    }
}
