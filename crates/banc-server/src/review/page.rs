//! The page of a link. Its address holds the token after `#`, which a browser
//! never sends.

use axum::extract::{Path, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS,
    X_FRAME_OPTIONS,
};
use axum::http::{HeaderName, HeaderValue};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;
use std::sync::Arc;

use crate::api::{content_type, safe_relative_path, ApiError};
use crate::state::AppState;

/// Nothing from elsewhere, nothing written in the page itself, no frame
/// around it.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; \
     media-src 'self'; font-src 'self'; connect-src 'self'; worker-src 'self'; \
     base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/review", get(|| async { Redirect::permanent("/review/") }))
        .route("/review/", get(index))
        .route("/review/{*path}", get(asset))
}

async fn index(State(state): State<Arc<AppState>>) -> Response {
    file(&state, "index.html").await
}

async fn asset(State(state): State<Arc<AppState>>, Path(path): Path<String>) -> Response {
    file(&state, &path).await
}

/// Unlike the web admin, an unknown path is not a page.
async fn file(state: &AppState, path: &str) -> Response {
    let found = match (&state.admin_ui, safe_relative_path(path)) {
        (Some(root), Some(relative)) => {
            let file = root.join("review").join(relative);
            let content = tokio::fs::read(&file).await.ok();
            content.map(|content| (content_type(&file), content))
        }
        _ => None,
    };
    let mut response = match found {
        Some((kind, content)) => ([(CONTENT_TYPE, kind)], content).into_response(),
        None => ApiError::not_found().into_response(),
    };
    let cache = if response.status().is_success() && path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(CONTENT_SECURITY_POLICY, HeaderValue::from_static(POLICY));
    headers.insert(X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    unseen(response)
}

/// For everything that a viewer receives: no search engine keeps it, and no
/// other site learns where it was opened.
pub(super) fn unseen(mut response: Response) -> Response {
    let headers = response.headers_mut();
    for (name, value) in [
        (REFERRER_POLICY, "no-referrer"),
        (X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (HeaderName::from_static("x-robots-tag"), "noindex, nofollow"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}
