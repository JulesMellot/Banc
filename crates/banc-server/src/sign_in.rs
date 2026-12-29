//! Admin sign-in and second factor, over the HTTP API.
//!
//! The answer to a wrong password is the same whether the account exists or
//! not, and whether it has a second factor or not. A code is only asked for
//! once the password is right.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{ConnectInfo, State};
use axum::http::header::SET_COOKIE;
use axum::http::{Extensions, HeaderMap, HeaderValue, StatusCode};
use axum::response::{AppendHeaders, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};

use crate::api::{
    blocking, cookie_token, open_session, remember_public_url, session_token, set_cookie,
    AdminSession, ApiError, AppResult, Body,
};
use crate::state::AppState;
use crate::store::{self, Admin};
use crate::throttle::Key;
use crate::{auth, client_address, totp};

/// Recognizes a browser that has already signed in. It opens nothing.
const BROWSER_COOKIE: &str = "banc_browser";
const LOGIN_PATH: &str = "/api/v1/admin/login";

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(LOGIN_PATH, post(login))
        .route("/api/v1/admin/password", post(change_password))
        .route("/api/v1/admin/totp", get(status))
        .route("/api/v1/admin/totp/start", post(start))
        .route("/api/v1/admin/totp/enable", post(enable))
        .route("/api/v1/admin/totp/disable", post(disable))
        .route("/api/v1/admin/totp/recovery-codes", post(renew))
}

fn unauthorized(code: &'static str, message: &str) -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, code, message)
}

/// The admin is signed in, the change they ask for is refused. Not a 401,
/// which would mean an expired session.
fn forbidden(code: &'static str, message: &str) -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, code, message)
}

// ---------------------------------------------------------------- sign-in

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginRequest {
    name: String,
    password: String,
    /// One-time code or recovery code.
    #[serde(default)]
    code: Option<String>,
}

async fn login(
    State(state): State<Arc<AppState>>,
    extensions: Extensions,
    headers: HeaderMap,
    Body(request): Body<LoginRequest>,
) -> AppResult<Response> {
    let LoginRequest {
        name,
        password,
        code,
    } = request;
    let name = name.trim();
    let browser = cookie_token(&headers, BROWSER_COOKIE).map(|token| auth::token_hash(&token));
    let (found, known, just_reset) = {
        let db = state.db();
        let found = store::admin_by_name(&db, name)?;
        let (known, just_reset) = match &found {
            Some((admin, _)) => (
                match &browser {
                    Some(browser) => store::knows_browser(&db, admin.id, browser)?,
                    None => false,
                },
                store::is_reset_password(&db, admin.id, &password)?,
            ),
            None => (false, false),
        };
        (found, known, just_reset)
    };

    // Strangers failing on purpose slow down the account for other
    // strangers, never for a browser the admin already used, nor for the
    // password the reset command has just printed.
    let peer = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(peer)| peer.ip());
    let mut keys = Vec::new();
    match &browser {
        _ if just_reset => {}
        Some(browser) if known => keys.push(Key::Browser(browser)),
        _ => {
            keys.push(Key::Account(name));
            let address = client_address::client(peer, &headers, &state.trusted_proxies);
            keys.extend(address.map(Key::Address));
        }
    }
    let attempt = state
        .throttle
        .begin(&keys, state.now())
        .map_err(ApiError::too_many_attempts)?;

    let Some(room) = state.throttle.room(known || just_reset).await else {
        state.throttle.cancel(&attempt);
        return Err(ApiError::too_many_attempts(1));
    };
    let admin = blocking(move || {
        // Held by the check itself: a client that hangs up does not make
        // room for another check while this one runs.
        let _room = room;
        match found {
            Some((admin, hash)) if auth::verify_password(&hash, &password) => Some(admin),
            Some(_) => None,
            None => {
                auth::waste_a_check(&password);
                None
            }
        }
    })
    .await?;
    let Some(admin) = admin else {
        tracing::info!(name: "login_refused", "admin login refused");
        return Err(unauthorized("bad_credentials", "wrong name or password"));
    };

    {
        let mut db = state.db();
        if totp::enabled(&db, admin.id)? {
            let Some(code) = code.filter(|code| !code.trim().is_empty()) else {
                state.throttle.cancel(&attempt);
                return Err(unauthorized("code_required", "a one-time code is needed"));
            };
            if !totp::consume(&mut db, admin.id, &code, state.now())? {
                tracing::info!(name: "login_refused", "admin login refused");
                return Err(unauthorized("bad_code", "wrong or already used code"));
            }
        }
    }
    state.throttle.cancel(&attempt);
    match &browser {
        Some(browser) if known => state.throttle.clear(Key::Browser(browser)),
        _ => state.throttle.clear(Key::Account(name)),
    }

    tracing::info!(name: "login", admin = admin.id, "admin logged in");
    if let Err(error) = remember_public_url(&state, &headers) {
        tracing::warn!(name: "url_learning_failed", "public address not learned at login: {}", error.message());
    }
    signed_in(&state, admin, browser.filter(|_| known))
}

/// Opens a session, and remembers the browser. The session cookie comes
/// first: the Banc application only reads that one.
pub(crate) fn signed_in(
    state: &AppState,
    admin: Admin,
    known: Option<[u8; 32]>,
) -> AppResult<Response> {
    let mut cookies = vec![(SET_COOKIE, open_session(state, admin.id)?)];
    match known {
        Some(browser) => store::remember_browser(&state.db(), admin.id, &browser, state.now())?,
        None => cookies.push((SET_COOKIE, new_browser(state, admin.id)?)),
    }
    Ok((AppendHeaders(cookies), Json(admin)).into_response())
}

/// Remembers a browser, and returns the cookie that recognizes it.
fn new_browser(state: &AppState, admin_id: i64) -> AppResult<HeaderValue> {
    let token: [u8; 32] = auth::random_bytes().map_err(|e| ApiError::internal(&e))?;
    let value = data_encoding::BASE64URL_NOPAD.encode(&token);
    let lifetime = store::BROWSER_LIFETIME_SECS;
    let cookie = set_cookie(state, BROWSER_COOKIE, &value, LOGIN_PATH, lifetime)?;
    store::remember_browser(
        &state.db(),
        admin_id,
        &auth::token_hash(&token),
        state.now(),
    )?;
    Ok(cookie)
}

// ---------------------------------------------------------------- second factor

#[derive(Serialize)]
struct Status {
    enabled: bool,
    recovery_codes_left: i64,
}

async fn status(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
) -> AppResult<Json<Status>> {
    let db = state.db();
    Ok(Json(Status {
        enabled: totp::enabled(&db, admin.id)?,
        recovery_codes_left: totp::recovery_codes_left(&db, admin.id)?,
    }))
}

/// Checks the password of an admin already signed in: an open session is not
/// enough to change how the account is protected. Returns the hash it matched.
async fn check_password(state: &AppState, admin: &Admin, password: String) -> AppResult<String> {
    let found = store::admin_by_name(&state.db(), &admin.name)?;
    let Some(room) = state.throttle.room(true).await else {
        return Err(ApiError::too_many_attempts(1));
    };
    let right = blocking(move || {
        let _room = room;
        found
            .map(|(_, hash)| hash)
            .filter(|hash| auth::verify_password(hash, &password))
    })
    .await?;
    right.ok_or_else(|| forbidden("bad_password", "wrong password"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartRequest {
    password: String,
}

/// Shown once: later, only the codes prove that the secret is known.
#[derive(Serialize)]
struct Started {
    secret: String,
    uri: String,
}

async fn start(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(request): Body<StartRequest>,
) -> AppResult<Json<Started>> {
    let key = Key::Session(admin.id);
    let attempt = state
        .throttle
        .begin(&[key], state.now())
        .map_err(ApiError::too_many_attempts)?;
    check_password(&state, &admin, request.password).await?;
    state.throttle.cancel(&attempt);
    let secret = auth::random_bytes().map_err(|e| ApiError::internal(&e))?;
    if !totp::start(&state.db(), admin.id, &secret)? {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "totp_enabled",
            "the second factor is already on",
        ));
    }
    Ok(Json(Started {
        secret: totp::secret_text(&secret),
        uri: totp::uri(&secret, &admin.name),
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EnableRequest {
    code: String,
}

/// Shown once: the server only keeps their hash.
#[derive(Serialize)]
struct RecoveryCodes {
    recovery_codes: Vec<String>,
}

async fn enable(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(request): Body<EnableRequest>,
) -> AppResult<Json<RecoveryCodes>> {
    let recovery_codes = totp::new_recovery_codes().map_err(|e| ApiError::internal(&e))?;
    let now = state.now();
    let mut db = state.db();
    if !totp::enable(&mut db, admin.id, &request.code, &recovery_codes, now)? {
        return Err(forbidden("bad_code", "wrong code"));
    }
    tracing::info!(name: "second_factor_enabled", admin = admin.id, "second factor turned on");
    Ok(Json(RecoveryCodes { recovery_codes }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfirmRequest {
    password: String,
    /// One-time code or recovery code.
    code: String,
}

/// The password, and a code unless the account has no second factor, before
/// changing the protection of an account. Returns the hash of the password.
async fn confirm(
    state: &AppState,
    admin: &Admin,
    password: String,
    code: Option<&str>,
) -> AppResult<String> {
    let key = Key::Session(admin.id);
    let attempt = state
        .throttle
        .begin(&[key], state.now())
        .map_err(ApiError::too_many_attempts)?;
    let hash = check_password(state, admin, password).await?;
    if let Some(code) = code {
        if !totp::consume(&mut state.db(), admin.id, code, state.now())? {
            return Err(forbidden("bad_code", "wrong or already used code"));
        }
    }
    state.throttle.cancel(&attempt);
    state.throttle.clear(key);
    Ok(hash)
}

async fn disable(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(request): Body<ConfirmRequest>,
) -> AppResult<StatusCode> {
    confirm(&state, &admin, request.password, Some(&request.code)).await?;
    totp::disable(&mut state.db(), admin.id, state.now())?;
    tracing::warn!(name: "second_factor_disabled", admin = admin.id, "second factor turned off");
    Ok(StatusCode::NO_CONTENT)
}

async fn renew(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(request): Body<ConfirmRequest>,
) -> AppResult<Json<RecoveryCodes>> {
    confirm(&state, &admin, request.password, Some(&request.code)).await?;
    let recovery_codes = totp::new_recovery_codes().map_err(|e| ApiError::internal(&e))?;
    totp::renew_recovery_codes(&mut state.db(), admin.id, &recovery_codes, state.now())?;
    tracing::info!(name: "recovery_codes_renewed", admin = admin.id, "recovery codes renewed");
    Ok(Json(RecoveryCodes { recovery_codes }))
}

// ---------------------------------------------------------------- password

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PasswordRequest {
    password: String,
    new_password: String,
    /// One-time code or recovery code, when the second factor is on.
    #[serde(default)]
    code: Option<String>,
}

/// The second factor stays as it is. The other sessions and every known
/// browser go: the password may be changed because someone else had it, and
/// their browser would keep its own count of attempts. The one that asks is
/// remembered again.
async fn change_password(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    headers: HeaderMap,
    Body(request): Body<PasswordRequest>,
) -> AppResult<Response> {
    let PasswordRequest {
        password,
        new_password,
        code,
    } = request;
    if !auth::password_acceptable(&new_password) {
        return Err(ApiError::bad_request("weak_password", "password too short"));
    }
    // Compared with what was typed: it tells nothing about the real one.
    if password == new_password {
        return Err(ApiError::bad_request(
            "same_password",
            "the new password is the current one",
        ));
    }
    let code = if totp::enabled(&state.db(), admin.id)? {
        let typed = code.filter(|code| !code.trim().is_empty());
        Some(typed.ok_or_else(|| forbidden("code_required", "a one-time code is needed"))?)
    } else {
        None
    };
    let old_hash = confirm(&state, &admin, password, code.as_deref()).await?;
    let new_hash = blocking(move || auth::hash_password(&new_password))
        .await?
        .map_err(|e| ApiError::internal(&e))?;
    let session = auth::token_hash(&session_token(&headers).unwrap_or_default());
    let now = state.now();
    let changed = store::change_admin_password(
        &mut state.db(),
        admin.id,
        &old_hash,
        &new_hash,
        &session,
        now,
    )?;
    if !changed {
        // Another change, or the reset command, went first.
        return Err(unauthorized("unauthorized", "log in first"));
    }
    tracing::info!(name: "admin_password_changed", admin = admin.id, "admin password changed");
    let cookie = new_browser(&state, admin.id)?;
    Ok((StatusCode::NO_CONTENT, [(SET_COOKIE, cookie)]).into_response())
}
