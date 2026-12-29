//! HTTP API: enrollment, server information and the admin.
//!
//! Errors are JSON, `{"error": "<code>", "message": "<English text>"}`. The
//! web admin shows the French text matching the code.
//!
//! Admins authenticate with a session cookie (`HttpOnly`, `SameSite=Strict`).
//! Every admin request that changes something takes a JSON body, which a
//! cross-site form cannot send.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, State};
use axum::http::header::{CONTENT_TYPE, COOKIE, RETRY_AFTER, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post, put};
use axum::{Json, Router};
use banc_proto::collaborators::OlderResolve;
use banc_proto::direct::Way;
use banc_proto::enroll::{self, EnrollRequest, EnrollResponse, ServerInfo};
use banc_proto::invite::{Invite, InviteToken};
use banc_proto::keys::{AdminKeyRegistration, Fingerprint, PublicKey};
use banc_proto::machine::{MachineRole, PersonRole};
use banc_proto::manifest::{self, DraftRequest, Manifest, SignedManifest};
use banc_proto::project::{Project, Refusal, Reply};
use banc_proto::template::{NamedTemplate, Template};
use serde::{Deserialize, Serialize};

use crate::collaborators::older_resolves;
use crate::state::AppState;
use crate::store::{self, EnrollError, EnrollRefusal, StoreError};
use crate::switchover::{self, rules::Refused};
use crate::{
    auth, backup, history, packages, relay_proxy, resolve_link, safety, sign_in, templates, uploads,
};

/// Session cookie name.
const SESSION_COOKIE: &str = "banc_session";
/// An admin session lasts 12 hours.
const SESSION_LIFETIME_SECS: i64 = 12 * 3600;
/// Longest admin or user name.
const MAX_NAME_LEN: usize = 64;

pub(crate) type AppResult<T> = Result<T, ApiError>;

pub fn router(state: Arc<AppState>) -> Router {
    let api = Router::new()
        .route(enroll::INFO_PATH, get(info))
        .route(enroll::ENROLL_PATH, post(enroll_machine))
        .route("/api/v1/admin/setup", post(setup))
        .route("/api/v1/admin/logout", post(logout))
        .route("/api/v1/admin/me", get(me))
        .route("/api/v1/admin/server", get(about))
        .route(
            "/api/v1/admin/admin-key",
            get(get_admin_key).put(put_admin_key),
        )
        .route(
            "/api/v1/admin/invites",
            get(list_invites).post(create_invite),
        )
        .route("/api/v1/admin/invites/{id}/revoke", post(revoke_invite))
        .route("/api/v1/admin/machines", get(list_machines))
        .route(
            "/api/v1/admin/depot-updates",
            get(crate::depot_updates::list).post(crate::depot_updates::queue),
        )
        .route("/api/v1/admin/cache", get(cache_summary))
        .route("/api/v1/admin/projects", get(list_projects))
        .route(
            "/api/v1/admin/projects/{id}/forget-resolve",
            post(forget_resolve_project),
        )
        .route("/api/v1/admin/projects/{id}/title", put(rename_project))
        .route("/api/v1/admin/projects/{id}/files", get(browse_files))
        .route("/api/v1/admin/projects/{id}/history", get(file_history))
        .route(
            "/api/v1/admin/templates",
            get(list_templates).post(save_template),
        )
        .route("/api/v1/admin/templates/{id}", delete(delete_template))
        .route(
            "/api/v1/admin/diagnostics",
            get(diagnostics).post(interface_error),
        )
        .route("/api/v1/admin/machines/{id}/revoke", post(revoke_machine))
        .route("/api/v1/admin/machines/{id}/person", post(change_person))
        .route("/api/v1/admin/packages/files", get(list_package_files))
        .route(
            "/api/v1/admin/packages/files/{blake3}",
            delete(delete_package_file),
        )
        .route("/api/v1/admin/packages/uploads", post(start_upload))
        .route(
            "/api/v1/admin/packages/uploads/{id}",
            put(upload_piece).layer(DefaultBodyLimit::disable()),
        )
        .route("/api/v1/admin/packages/grid", get(packages_grid))
        .route(
            "/api/v1/admin/manifest",
            get(get_manifest).post(publish_manifest),
        )
        .route("/api/v1/admin/manifest/draft", put(put_manifest_draft))
        .route(manifest::DRAFT_PATH, post(read_draft_with_key))
        .route(manifest::PUBLISH_PATH, post(publish_with_key))
        .route(relay_proxy::RELAY_PATH, any(relay))
        .route(relay_proxy::PROBE_PATH, any(relay))
        .route(relay_proxy::CAPTIVE_PORTAL_PATH, any(relay));
    api.merge(sign_in::routes())
        .merge(backup::api::routes())
        .merge(crate::switchover::api::routes())
        .merge(safety::routes())
        .merge(crate::depot::api::routes())
        .merge(crate::archive::api::routes())
        .merge(crate::erasure::api::routes())
        .merge(crate::webhook::api::routes())
        .merge(crate::review::api::routes())
        .fallback(fallback)
        .with_state(state)
}

// ---------------------------------------------------------------- errors

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: String,
    /// Seconds to wait before trying again.
    retry_after: Option<i64>,
}

impl ApiError {
    pub(crate) fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            retry_after: None,
        }
    }

    pub(crate) fn too_many_attempts(wait: i64) -> Self {
        let mut error = Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_attempts",
            "too many attempts, wait before trying again",
        );
        error.retry_after = Some(wait);
        error
    }

    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    pub(crate) fn bad_request(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }

    pub(crate) fn internal(error: &dyn std::fmt::Display) -> Self {
        tracing::error!(name: "internal_error", "internal error: {error:#}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "server error",
        )
    }

    pub(crate) fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "not found")
    }
}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        Self::internal(&anyhow::Error::from(error))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        #[derive(Serialize)]
        struct Body<'a> {
            error: &'a str,
            message: &'a str,
        }
        let body = Body {
            error: self.code,
            message: &self.message,
        };
        let wait = self
            .retry_after
            .map(|wait| [(RETRY_AFTER, wait.to_string())]);
        (self.status, wait, Json(body)).into_response()
    }
}

/// JSON body, with JSON errors when it does not parse.
pub(crate) struct Body<T>(pub(crate) T);

impl<S, T> axum::extract::FromRequest<S> for Body<T>
where
    S: Send + Sync,
    T: serde::de::DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request(request: axum::extract::Request, state: &S) -> Result<Self, ApiError> {
        match Json::<T>::from_request(request, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => Err(ApiError::bad_request("bad_request", rejection.body_text())),
        }
    }
}

// ---------------------------------------------------------------- public

#[derive(Serialize)]
struct InfoResponse<'a> {
    #[serde(flatten)]
    server: &'a ServerInfo,
    /// No admin yet: the web admin shows the first-admin form.
    setup_required: bool,
}

async fn info(State(state): State<Arc<AppState>>) -> AppResult<Response> {
    let setup_required = state.setup().is_some();
    let server = state.server_info();
    let body = InfoResponse {
        server: &server,
        setup_required,
    };
    Ok(Json(body).into_response())
}

async fn enroll_machine(
    State(state): State<Arc<AppState>>,
    Body(request): Body<EnrollRequest>,
) -> AppResult<Json<EnrollResponse>> {
    if !request.is_signed() {
        return Err(ApiError::bad_request(
            "bad_signature",
            "the request is not signed with the machine key",
        ));
    }
    let name = enroll::clean_name(&request.name)
        .ok_or_else(|| ApiError::bad_request("bad_name", "invalid machine name"))?;
    if !short_ascii(&request.arch) || !short_ascii(&request.agent_version) {
        return Err(ApiError::bad_request(
            "bad_request",
            "invalid arch or version",
        ));
    }

    let machine = store::NewMachine {
        public_key: &request.machine_key,
        name,
        os: request.os,
        arch: &request.arch,
        agent_version: &request.agent_version,
    };
    let token_hash = auth::token_hash(request.token.as_bytes());
    let enrolled = store::enroll(&mut state.db(), &token_hash, &machine, state.now());
    let enrolled = match enrolled {
        Ok(enrolled) => enrolled,
        Err(EnrollError::Refused(refusal)) => {
            tracing::info!(name: "enrollment_refused", fault = refusal_code(refusal), key = %request.machine_key.fmt_short(), "enrollment refused: {refusal}");
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                refusal_code(refusal),
                refusal.to_string(),
            ));
        }
        Err(EnrollError::Store(error)) => return Err(error.into()),
    };
    tracing::info!(name: "enrolled",
        machine = enrolled.machine_id,
        name,
        os = %request.os,
        key = %request.machine_key.fmt_short(),
        "machine enrolled"
    );
    Ok(Json(EnrollResponse {
        machine_id: enrolled.machine_id,
        machine_role: enrolled.machine_role,
        person_role: enrolled.person_role,
        admin_key: enrolled.admin_key,
        server: state.server_info(),
    }))
}

fn refusal_code(refusal: EnrollRefusal) -> &'static str {
    match refusal {
        EnrollRefusal::UnknownInvite => "invite_unknown",
        EnrollRefusal::InviteUsed => "invite_used",
        EnrollRefusal::InviteRevoked => "invite_revoked",
        EnrollRefusal::InviteExpired => "invite_expired",
        EnrollRefusal::AdminKeyChanged => "invite_obsolete",
        EnrollRefusal::KeyAlreadyEnrolled => "machine_key_known",
    }
}

fn short_ascii(text: &str) -> bool {
    (1..=32).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+'))
}

// ---------------------------------------------------------------- sessions

/// The admin behind the request's session cookie.
pub struct AdminSession(pub(crate) store::Admin);

impl FromRequestParts<Arc<AppState>> for AdminSession {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, ApiError> {
        let unauthorized =
            || ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized", "log in first");
        let token = session_token(&parts.headers).ok_or_else(unauthorized)?;
        let admin = store::session_admin(&state.db(), &auth::token_hash(&token), state.now())?;
        admin.map(Self).ok_or_else(unauthorized)
    }
}

/// The session token of the cookie, decoded.
pub(crate) fn session_token(headers: &HeaderMap) -> Option<Vec<u8>> {
    cookie_token(headers, SESSION_COOKIE)
}

/// The random value of a cookie, decoded.
pub(crate) fn cookie_token(headers: &HeaderMap, cookie: &str) -> Option<Vec<u8>> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == cookie)
        .and_then(|(_, value)| data_encoding::BASE64URL_NOPAD.decode(value.as_bytes()).ok())
}

fn session_cookie(state: &AppState, value: &str, max_age: i64) -> AppResult<HeaderValue> {
    set_cookie(state, SESSION_COOKIE, value, "/", max_age)
}

pub(crate) fn set_cookie(
    state: &AppState,
    name: &str,
    value: &str,
    path: &str,
    max_age: i64,
) -> AppResult<HeaderValue> {
    let https = state
        .public_url()
        .is_some_and(|url| url.starts_with("https://"));
    let secure = if https { "; Secure" } else { "" };
    let cookie = format!(
        "{name}={value}; Path={path}; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}"
    );
    HeaderValue::from_str(&cookie).map_err(|e| ApiError::internal(&e))
}

/// Opens a session and returns the cookie that carries it.
pub(crate) fn open_session(state: &AppState, admin_id: i64) -> AppResult<HeaderValue> {
    let token: [u8; 32] = auth::random_bytes().map_err(|e| ApiError::internal(&e))?;
    let now = state.now();
    store::create_session(
        &state.db(),
        &auth::token_hash(&token),
        admin_id,
        now,
        now + SESSION_LIFETIME_SECS,
    )?;
    let value = data_encoding::BASE64URL_NOPAD.encode(&token);
    session_cookie(state, &value, SESSION_LIFETIME_SECS)
}

fn clean_admin_name(name: &str) -> AppResult<&str> {
    let name = name.trim();
    let valid = !name.is_empty()
        && name.chars().count() <= MAX_NAME_LEN
        && !name.chars().any(char::is_control);
    if valid {
        Ok(name)
    } else {
        Err(ApiError::bad_request("bad_name", "invalid name"))
    }
}

/// Runs password hashing off the async threads.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> AppResult<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| ApiError::internal(&e))
}

/// The address the browser used to reach the server, as the proxy in front
/// reports it. `None` for anything but HTTPS, or `localhost` in development.
fn detect_public_url(headers: &HeaderMap) -> Option<String> {
    let first = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(',').next())
            .map(str::trim)
            .filter(|value| !value.is_empty())
    };
    let host = first("x-forwarded-host").or_else(|| first("host"))?;
    let scheme = first("x-forwarded-proto").unwrap_or("http");
    banc_proto::invite::normalize_server(&format!("{scheme}://{host}")).ok()
}

/// Without a configured address, the server keeps the one the admin used.
/// Only called once the request has proved it comes from an admin.
pub(crate) fn remember_public_url(state: &AppState, headers: &HeaderMap) -> AppResult<()> {
    if state.public_url().is_some() {
        return Ok(());
    }
    let url = detect_public_url(headers).ok_or_else(|| {
        ApiError::bad_request(
            "public_url_unknown",
            "open the server through its https:// address",
        )
    })?;
    store::set_public_url(&state.db(), &url, state.now())?;
    tracing::info!(name: "public_url_learned", url, "public address learned");
    state.adopt_public_url(url);
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetupRequest {
    token: String,
    name: String,
    password: String,
}

/// Creates the first admin, with the token the server wrote at its first
/// start.
async fn setup(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Body(request): Body<SetupRequest>,
) -> AppResult<Response> {
    let token_ok = |setup: &Option<crate::state::SetupToken>| {
        setup
            .as_ref()
            .is_some_and(|setup| setup.hash == auth::token_hash(request.token.trim().as_bytes()))
    };
    if !token_ok(&state.setup()) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "bad_setup_token",
            "invalid setup token",
        ));
    }
    let name = clean_admin_name(&request.name)?.to_owned();
    if !auth::password_acceptable(&request.password) {
        return Err(ApiError::bad_request("weak_password", "password too short"));
    }
    let password = request.password;
    let hash = blocking(move || auth::hash_password(&password))
        .await?
        .map_err(|e| ApiError::internal(&e))?;

    // Checked again under the lock: two simultaneous requests create one
    // admin.
    let mut setup = state.setup();
    if !token_ok(&setup) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "bad_setup_token",
            "invalid setup token",
        ));
    }
    remember_public_url(&state, &headers)?;
    let id = {
        let db = state.db();
        if store::admin_count(&db)? > 0 {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "already_set_up",
                "an admin already exists",
            ));
        }
        store::create_admin(&db, &name, &hash, state.now())?
            .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "name_taken", "name taken"))?
    };
    if let Some(file) = setup.take().and_then(|setup| setup.file) {
        if let Err(error) = std::fs::remove_file(&file) {
            tracing::warn!(name: "setup_cleanup_failed", file = %file.display(), "cannot delete the setup token file: {error}");
        }
    }
    drop(setup);
    tracing::info!(name: "admin_created", admin = id, "first admin created");
    sign_in::signed_in(&state, store::Admin { id, name }, None)
}

async fn logout(State(state): State<Arc<AppState>>, headers: HeaderMap) -> AppResult<Response> {
    if let Some(token) = session_token(&headers) {
        store::delete_session(&state.db(), &auth::token_hash(&token))?;
    }
    let cookie = session_cookie(&state, "", 0)?;
    Ok(([(SET_COOKIE, cookie)], StatusCode::NO_CONTENT).into_response())
}

async fn me(AdminSession(admin): AdminSession) -> Json<store::Admin> {
    Json(admin)
}

/// Which build answers, for the admin to see whether a redeployment worked.
/// Two builds may share a version: the next one is only numbered once the
/// previous one is released.
#[derive(Serialize)]
struct About {
    version: &'static str,
    revision: Option<&'static str>,
    /// Date of its commit.
    built_at: Option<i64>,
}

async fn about(_admin: AdminSession) -> Json<About> {
    Json(About {
        version: banc_proto::VERSION,
        revision: crate::diagnostics::server_revision(),
        built_at: option_env!("BANC_BUILT_AT").and_then(|at| at.parse().ok()),
    })
}

// ---------------------------------------------------------------- admin key

#[derive(Serialize)]
struct AdminKeyResponse {
    public_key: Option<PublicKey>,
    fingerprint: Option<Fingerprint>,
}

async fn get_admin_key(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<AdminKeyResponse>> {
    let key = store::admin_key(&state.db())?;
    Ok(Json(AdminKeyResponse {
        public_key: key,
        fingerprint: key.as_ref().map(Fingerprint::of),
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdminKeyRequest {
    #[serde(flatten)]
    registration: AdminKeyRegistration,
    /// Replacing an existing key cuts every workstation off from future
    /// manifests: it must be asked for explicitly.
    #[serde(default)]
    replace: bool,
}

/// Registers the admin key, sent by the admin's Banc application.
async fn put_admin_key(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(request): Body<AdminKeyRequest>,
) -> AppResult<Json<AdminKeyResponse>> {
    let registration = request.registration;
    if !registration.is_valid() {
        return Err(ApiError::bad_request(
            "bad_signature",
            "the registration is not signed with the key",
        ));
    }
    let key = registration.public_key;
    let mut db = state.db();
    match store::admin_key(&db)? {
        Some(current) if current == key => {}
        Some(_) if !request.replace => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "admin_key_exists",
                "an admin key is already registered",
            ));
        }
        _ => {
            store::set_admin_key(&mut db, &key, admin.id, state.now())?;
            tracing::warn!(name: "admin_key_registered", admin = admin.id, key = %key.fmt_short(), "admin key registered");
            state.backups.look();
        }
    }
    Ok(Json(AdminKeyResponse {
        public_key: Some(key),
        fingerprint: Some(Fingerprint::of(&key)),
    }))
}

// ---------------------------------------------------------------- invitations

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InviteRequest {
    user_name: String,
    person_role: PersonRole,
    #[serde(default = "default_machine_role")]
    machine_role: MachineRole,
}

fn default_machine_role() -> MachineRole {
    MachineRole::Workstation
}

#[derive(Serialize)]
struct InviteCreated {
    invite: store::InviteRow,
    /// Shown once: the server only keeps the token's hash. To the page that
    /// helps to install Banc, or `banc://` for a depot or without that page.
    link: String,
    /// The page was wanted and does not answer: this link needs Banc on the
    /// computer.
    page_missing: bool,
    key: String,
    server: String,
}

async fn create_invite(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(request): Body<InviteRequest>,
) -> AppResult<Json<InviteCreated>> {
    let user_name = clean_admin_name(&request.user_name)?;
    let server = state.public_url().ok_or_else(|| {
        ApiError::new(
            StatusCode::CONFLICT,
            "public_url_unknown",
            "open the server through its https:// address",
        )
    })?;
    // The link of a depot is pasted, never clicked.
    let page = match &state.invite_page {
        Some(page) if request.machine_role != MachineRole::Depot => Some(page.found().await),
        _ => None,
    };
    let db = state.db();
    let admin_key = store::admin_key(&db)?.ok_or_else(|| {
        ApiError::new(
            StatusCode::CONFLICT,
            "admin_key_missing",
            "register the admin key from the Banc application first",
        )
    })?;
    let token = InviteToken::from_bytes(auth::random_bytes().map_err(|e| ApiError::internal(&e))?);
    let new = store::NewInvite {
        token_hash: &auth::token_hash(token.as_bytes()),
        user_name,
        person_role: request.person_role,
        machine_role: request.machine_role,
        admin_key: &admin_key,
        created_by: admin.id,
    };
    let row = store::create_invite(&db, &new, state.now())?;
    tracing::info!(name: "invitation_created", admin = admin.id, invite = row.id, "invitation created");
    let invite = Invite {
        server,
        token,
        fingerprint: Fingerprint::of(&admin_key),
    };
    Ok(Json(InviteCreated {
        invite: row,
        link: match page {
            Some(Some(page)) => invite.page_link(page),
            _ => invite.link(),
        },
        page_missing: page == Some(None),
        key: invite.key(),
        server: invite.server,
    }))
}

async fn list_invites(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<Vec<store::InviteRow>>> {
    Ok(Json(store::list_invites(&state.db(), state.now())?))
}

async fn revoke_invite(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    if store::revoke_invite(&state.db(), id, admin.id, state.now())? {
        tracing::info!(name: "invitation_revoked", admin = admin.id, invite = id, "invitation revoked");
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}

// ---------------------------------------------------------------- machines

#[derive(Serialize)]
struct MachineView {
    #[serde(flatten)]
    machine: store::MachineRow,
    /// Its control connection is open right now.
    online: bool,
    /// How this connection travels, seen from the server.
    #[serde(skip_serializing_if = "Option::is_none")]
    way: Option<Way>,
    /// Set while the library is open there and on a machine with a newer one.
    #[serde(skip_serializing_if = "Option::is_none")]
    older_resolve: Option<OlderResolve>,
}

async fn interface_error(
    _admin: AdminSession,
    Body(issue): Body<banc_proto::diagnostics::InterfaceError>,
) -> StatusCode {
    banc_platform::logging::capture::interface_error(issue);
    StatusCode::NO_CONTENT
}

async fn diagnostics(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
    Query(filter): Query<crate::diagnostics::Filter>,
) -> AppResult<Response> {
    let export = filter.export;
    let mut response = blocking(move || {
        crate::diagnostics::read(&state, &filter).map(|journal| Json(journal).into_response())
    })
    .await??;
    response
        .headers_mut()
        .insert("cache-control", HeaderValue::from_static("no-store"));
    if export {
        response.headers_mut().insert(
            "content-disposition",
            HeaderValue::from_static("attachment; filename=\"banc-diagnostics.json\""),
        );
    }
    Ok(response)
}

async fn list_machines(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<Vec<MachineView>>> {
    let machines = store::list_machines(&state.db())?;
    let mut older = older_resolves(&machines, &state.in_library(state.now()));
    let mut ways = state.connections.ways();
    let views = machines
        .into_iter()
        .map(|machine| {
            let key = machine.public_key.parse::<PublicKey>().ok();
            let online = key.is_some_and(|key| state.connections.is_connected(&key));
            let found = older.iter().position(|one| one.machine_id == machine.id);
            MachineView {
                older_resolve: found.map(|index| older.swap_remove(index)),
                machine,
                online,
                way: key.filter(|_| online).and_then(|key| ways.remove(&key)),
            }
        })
        .collect();
    Ok(Json(views))
}

#[derive(Serialize)]
struct ProjectView {
    #[serde(flatten)]
    project: Project,
    /// Name of its project in Resolve, once someone opened it.
    resolve: Option<String>,
    /// The depots that have not deleted its content yet, once it is erased.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    erasing: Vec<String>,
}

async fn cache_summary(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<crate::cache::Summary>> {
    Ok(Json(crate::cache::summary(&state)?))
}

async fn list_projects(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<Vec<ProjectView>>> {
    let db = state.db();
    let mut names: HashMap<_, _> = resolve_link::names(&db)?.into_iter().collect();
    let mut erasing = crate::erasure::waiting(&db)?;
    let views = crate::projects::all(&db)?
        .into_iter()
        .map(|project| ProjectView {
            erasing: erasing.remove(&project.id).unwrap_or_default(),
            resolve: names.remove(&project.id),
            project,
        })
        .collect();
    Ok(Json(views))
}

async fn forget_resolve_project(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    if resolve_link::forget(&mut state.db(), admin.id, id, state.now())? {
        tracing::info!(name: "resolve_project_forgotten", admin = admin.id, number = id, "project {id} will get another project in Resolve");
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}

#[derive(Deserialize)]
struct TitleRequest {
    title: String,
}

async fn rename_project(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Path(id): Path<i64>,
    Body(request): Body<TitleRequest>,
) -> AppResult<StatusCode> {
    let title = request.title.trim();
    match history::rename(&mut state.db(), admin.id, id, title, state.now())? {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(reason) => Err(refusal(reason)),
    }
}

fn refusal(reason: Refusal) -> ApiError {
    match reason {
        Refusal::BadName => ApiError::bad_request("bad_name", "invalid name"),
        Refusal::NameTaken => ApiError::new(
            StatusCode::CONFLICT,
            "project_name_taken",
            "another project has this name",
        ),
        _ => ApiError::not_found(),
    }
}

/// The lists the workstations also ask for.
fn history_reply(reply: Reply) -> AppResult<Json<Reply>> {
    match reply {
        Reply::Refused { reason } => Err(refusal(reason)),
        reply => Ok(Json(reply)),
    }
}

#[derive(Deserialize)]
struct BrowseQuery {
    #[serde(default)]
    search: String,
    #[serde(default)]
    retired: bool,
    before: Option<i64>,
}

async fn browse_files(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
    Path(id): Path<i64>,
    Query(query): Query<BrowseQuery>,
) -> AppResult<Json<Reply>> {
    let BrowseQuery {
        search,
        retired,
        before,
    } = query;
    history_reply(history::browse(&state.db(), id, &search, retired, before)?)
}

#[derive(Deserialize)]
struct HistoryQuery {
    path: String,
    before: Option<u32>,
}

async fn file_history(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
    Path(id): Path<i64>,
    Query(query): Query<HistoryQuery>,
) -> AppResult<Json<Reply>> {
    history_reply(history::list(&state.db(), id, &query.path, query.before)?)
}

async fn list_templates(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<Vec<NamedTemplate>>> {
    Ok(Json(templates::all(&state.db())?))
}

#[derive(Deserialize)]
struct TemplateRequest {
    name: String,
    #[serde(flatten)]
    template: Template,
}

async fn save_template(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(request): Body<TemplateRequest>,
) -> AppResult<StatusCode> {
    let name = request.name.trim();
    let now = state.now();
    let saved = templates::save(&mut state.db(), admin.id, name, &request.template, now)?;
    match saved {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(templates::Refused::BadName) => {
            Err(ApiError::bad_request("bad_name", "invalid template name"))
        }
        Err(templates::Refused::BadSettings) => Err(ApiError::bad_request(
            "bad_template",
            "invalid template settings",
        )),
        Err(templates::Refused::TooMany) => Err(ApiError::bad_request(
            "too_many_templates",
            "too many templates",
        )),
    }
}

async fn delete_template(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    if templates::delete(&mut state.db(), admin.id, id, state.now())? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PersonRequest {
    person_role: PersonRole,
}

/// Another role for the person of a workstation, which hears of it at once or
/// when it connects again.
async fn change_person(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Path(id): Path<i64>,
    Body(request): Body<PersonRequest>,
) -> AppResult<StatusCode> {
    let role = request.person_role;
    if !store::change_person_role(&mut state.db(), id, admin.id, role, state.now())? {
        return Err(ApiError::not_found());
    }
    state.connections.tell_persons();
    tracing::info!(name: "person_role_changed", admin = admin.id, machine = id, "role of a person changed: {role}");
    Ok(StatusCode::NO_CONTENT)
}

async fn revoke_machine(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    let key = store::revoke_machine(&state.db(), id, admin.id, state.now())?;
    let Some(key) = key else {
        return Err(ApiError::not_found());
    };
    state.connections.disconnect(&key);
    tracing::warn!(name: "machine_revoked", admin = admin.id, machine = id, "machine revoked");
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- packages

async fn list_package_files(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<Vec<store::PackageFileRow>>> {
    Ok(Json(store::list_package_files(&state.db())?))
}

#[derive(Deserialize)]
struct NewUpload {
    name: String,
    size: u64,
    /// When the file was last changed, to tell it from another one.
    modified: i64,
}

#[derive(Serialize)]
struct UploadView {
    /// Goes in the address of the next pieces.
    id: String,
    received: u64,
    /// The stored file, once it is whole.
    file: Option<store::PackageFileRow>,
}

fn upload_error(error: uploads::UploadError) -> ApiError {
    use uploads::UploadError as E;
    let message = error.to_string();
    let (status, code) = match error {
        E::Empty => (StatusCode::BAD_REQUEST, "package_empty"),
        E::TooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "package_too_large"),
        E::NoSpace => (StatusCode::INSUFFICIENT_STORAGE, "server_full"),
        E::Unknown => (StatusCode::NOT_FOUND, "upload_unknown"),
        E::Elsewhere => (StatusCode::CONFLICT, "upload_elsewhere"),
        E::Io(error) if error.kind() == std::io::ErrorKind::StorageFull => {
            (StatusCode::INSUFFICIENT_STORAGE, "server_full")
        }
        E::Io(error) => return ApiError::internal(&error),
    };
    ApiError::new(status, code, message)
}

fn upload_view(
    id: String,
    progress: uploads::Progress,
    file: Option<store::PackageFileRow>,
) -> UploadView {
    let (uploads::Progress::Partial(received) | uploads::Progress::Whole { size: received, .. }) =
        progress;
    UploadView { id, received, file }
}

/// Announces a file. The same one, announced again, carries on.
async fn start_upload(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(new): Body<NewUpload>,
) -> AppResult<Json<UploadView>> {
    if !manifest::is_file_name(&new.name) {
        return Err(ApiError::bad_request("bad_file_name", "invalid file name"));
    }
    let (admin, modified) = (admin.id.to_string(), new.modified.to_string());
    // The name last: nothing in it can pass for another part.
    let key = [admin.as_str(), &modified, &new.name];
    let started = state.uploads.start(&key, new.size, state.now()).await;
    let (id, progress) = started.map_err(upload_error)?;
    let uploads::Progress::Whole { blake3, .. } = &progress else {
        return Ok(Json(upload_view(id, progress, None)));
    };
    let files = store::list_package_files(&state.db())?;
    if let Some(file) = files.into_iter().find(|file| file.blake3 == *blake3) {
        return Ok(Json(upload_view(id, progress, Some(file))));
    }
    // Deleted since.
    state.uploads.restart(&id);
    let started = state.uploads.start(&key, new.size, state.now()).await;
    let (id, progress) = started.map_err(upload_error)?;
    Ok(Json(upload_view(id, progress, None)))
}

#[derive(Deserialize)]
struct PieceQuery {
    offset: u64,
    name: String,
}

/// Receives a piece. Its raw content is the body: the content type is one a
/// cross-site form cannot send.
async fn upload_piece(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Path(id): Path<String>,
    Query(query): Query<PieceQuery>,
    headers: HeaderMap,
    body: axum::body::Body,
) -> AppResult<Json<UploadView>> {
    let binary = headers
        .get(CONTENT_TYPE)
        .is_some_and(|value| value.as_bytes() == b"application/octet-stream");
    if !binary {
        return Err(ApiError::bad_request(
            "bad_request",
            "the file must be sent as application/octet-stream",
        ));
    }
    if !manifest::is_file_name(&query.name) {
        return Err(ApiError::bad_request("bad_file_name", "invalid file name"));
    }
    // On its own: a browser that leaves must not stop a write halfway.
    let work = async move {
        let now = state.now();
        let piece = body.into_data_stream();
        let progress = state.uploads.append(&id, query.offset, now, piece).await;
        let progress = progress.map_err(upload_error)?;
        let file = match &progress {
            uploads::Progress::Partial(_) => None,
            uploads::Progress::Whole { blake3, size } => {
                let row = store::PackageFileRow {
                    blake3: blake3.clone(),
                    name: query.name,
                    size: *size,
                    uploaded_at: now,
                };
                let row = store::add_package_file(&state.db(), &row, admin.id)?;
                tracing::info!(name: "package_stored", admin = admin.id, file = %row.name, size = row.size, "package file stored");
                Some(row)
            }
        };
        Ok(Json(upload_view(id, progress, file)))
    };
    tokio::spawn(work)
        .await
        .map_err(|error| ApiError::internal(&error))?
}

/// Deletes a file that neither the published manifest nor the draft uses.
async fn delete_package_file(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Path(blake3): Path<String>,
) -> AppResult<StatusCode> {
    let path = packages::file_path(&state.packages_dir, &blake3)
        .ok_or_else(|| ApiError::bad_request("bad_request", "not a hash"))?;
    let published = latest_manifest(&state)?.map(|view| view.manifest);
    {
        // The same lock for the look and the deletion.
        let db = state.db();
        let draft = store::manifest_draft(&db)?.map(|draft| draft.into_manifest(1));
        let used = [published, draft]
            .iter()
            .flatten()
            .any(|manifest| manifest.files().any(|file| file.blake3 == blake3));
        if used {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "package_file_used",
                "a manifest uses this file",
            ));
        }
        store::delete_package_file(&db, &blake3, admin.id, state.now())?;
    }
    match tokio::fs::remove_file(path).await {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            return Err(ApiError::internal(&error));
        }
        _ => {}
    }
    tracing::warn!(name: "package_file_deleted", admin = admin.id, file = %blake3, "package file deleted");
    Ok(StatusCode::NO_CONTENT)
}

async fn packages_grid(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<Vec<store::MachinePackages>>> {
    Ok(Json(store::machine_packages(&state.db())?))
}

#[derive(Serialize)]
struct PublishedView {
    version: u64,
    published_at: i64,
    manifest: Manifest,
}

#[derive(Serialize)]
struct ManifestView {
    /// The manifest that applies, as the server received it.
    published: Option<PublishedView>,
    /// What the next publication will contain.
    draft: store::ManifestDraft,
    /// Whether the draft differs from what is published.
    changed: bool,
    /// The version the next publication must carry.
    next_version: u64,
}

fn latest_manifest(state: &AppState) -> AppResult<Option<PublishedView>> {
    let Some(latest) = store::latest_manifest(&state.db())? else {
        return Ok(None);
    };
    let manifest =
        serde_json::from_str(&latest.signed.payload).map_err(|e| ApiError::internal(&e))?;
    Ok(Some(PublishedView {
        version: latest.version,
        published_at: latest.published_at,
        manifest,
    }))
}

async fn get_manifest(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<ManifestView>> {
    manifest_view(&state).map(Json)
}

/// The same view for the application that holds the admin key: the signature
/// replaces the admin session.
async fn read_draft_with_key(
    State(state): State<Arc<AppState>>,
    Body(request): Body<DraftRequest>,
) -> AppResult<Json<ManifestView>> {
    let key = registered_admin_key(&state)?;
    if !request.is_valid(&key, state.now()) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "admin_key_not_registered",
            "this request is not signed by the team's admin key",
        ));
    }
    manifest_view(&state).map(Json)
}

pub(crate) fn registered_admin_key(state: &AppState) -> AppResult<PublicKey> {
    store::admin_key(&state.db())?.ok_or_else(|| {
        ApiError::new(
            StatusCode::CONFLICT,
            "admin_key_missing",
            "register the admin key from the Banc application first",
        )
    })
}

fn manifest_view(state: &AppState) -> AppResult<ManifestView> {
    let published = latest_manifest(state)?;
    let current = published
        .as_ref()
        .map(|view| store::ManifestDraft::from(view.manifest.clone()));
    let draft = store::manifest_draft(&state.db())?;
    // Over, a change leaves something to publish.
    let settled = published
        .as_ref()
        .map(|view| {
            let mut next = view.manifest.clone();
            switchover::settle(state, &mut next).map(|()| store::ManifestDraft::from(next))
        })
        .transpose()?;
    let draft = draft.or(settled);
    let changed = draft.is_some() && draft != current;
    let next_version = published.as_ref().map_or(1, |view| view.version + 1);
    Ok(ManifestView {
        published,
        draft: draft.or(current).unwrap_or_default(),
        changed,
        next_version,
    })
}

/// The library of the team only changes its version after a backup.
fn check_switchover(state: &AppState, manifest: &Manifest) -> AppResult<()> {
    let (code, message) = match switchover::may_publish(state, manifest)? {
        Ok(()) => return Ok(()),
        Err(Refused::NeedsSwitchover) => (
            "resolve_needs_date",
            "the shared library only changes its version at a date",
        ),
        Err(Refused::Running) => (
            "switchover_running",
            "a workstation is upgrading the shared library",
        ),
        Err(Refused::Cancelled) => (
            "switchover_cancelled",
            "this change was cancelled: it needs another date",
        ),
    };
    Err(ApiError::new(StatusCode::CONFLICT, code, message))
}

/// Every file a manifest lists must be in the store, with the same size.
fn check_files(state: &AppState, manifest: &Manifest) -> AppResult<()> {
    let db = state.db();
    for file in manifest.files() {
        if store::package_file_size(&db, &file.blake3)? != Some(file.size) {
            return Err(ApiError::bad_request(
                "package_file_missing",
                format!("the file `{}` is not in the package store", file.name),
            ));
        }
    }
    Ok(())
}

/// Saves the draft. It is checked now, so that the admin learns about a
/// mistake while editing rather than when signing.
async fn put_manifest_draft(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(draft): Body<store::ManifestDraft>,
) -> AppResult<StatusCode> {
    let manifest = draft.clone().into_manifest(1);
    manifest
        .check()
        .map_err(|error| ApiError::bad_request("bad_manifest", error.to_string()))?;
    check_files(&state, &manifest)?;
    check_switchover(&state, &manifest)?;
    store::save_manifest_draft(&state.db(), &draft, admin.id, state.now())?;
    Ok(StatusCode::NO_CONTENT)
}

/// Publishes a manifest signed by the admin's application. The server only
/// holds on to what the team's admin key signed.
async fn publish_manifest(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(signed): Body<SignedManifest>,
) -> AppResult<StatusCode> {
    store_signed_manifest(&state, &signed, Some(admin.id))
}

/// Publishes from the application. The manifest's own signature is the
/// proof: nothing else can make the server accept it.
async fn publish_with_key(
    State(state): State<Arc<AppState>>,
    Body(signed): Body<SignedManifest>,
) -> AppResult<StatusCode> {
    store_signed_manifest(&state, &signed, None)
}

fn store_signed_manifest(
    state: &AppState,
    signed: &SignedManifest,
    admin: Option<i64>,
) -> AppResult<StatusCode> {
    let key = registered_admin_key(state)?;
    let manifest = signed
        .open(&key, None)
        .map_err(|error| ApiError::bad_request("bad_signature", error.to_string()))?;
    check_files(state, &manifest)?;
    check_switchover(state, &manifest)?;
    let version = manifest.version;
    {
        let mut db = state.db();
        let next = store::latest_manifest(&db)?.map_or(1, |latest| latest.version + 1);
        if version != next {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "manifest_stale",
                format!("the next manifest is version {next}"),
            ));
        }
        store::publish_manifest(&mut db, version, signed, admin, state.now())?;
    }
    state.manifest_version.send_replace(version);
    tracing::warn!(name: "manifest_published", ?admin, version, "manifest published");
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- relay

/// The relay's paths, on the same port as the API: a hosting platform gives
/// the server one domain and one HTTP port.
async fn relay(
    State(state): State<Arc<AppState>>,
    request: axum::extract::Request,
) -> AppResult<Response> {
    let Some(relay) = state.relay_addr.get().copied() else {
        return Err(ApiError::not_found());
    };
    relay_proxy::forward(relay, request).await.map_err(|error| {
        tracing::warn!(name: "relay_failed", "relay proxy: {error}");
        ApiError::new(
            StatusCode::BAD_GATEWAY,
            "relay_unavailable",
            "relay unavailable",
        )
    })
}

// ---------------------------------------------------------------- web admin

/// Outside the API: files of the web admin, `index.html` for the paths of
/// the single-page application.
async fn fallback(State(state): State<Arc<AppState>>, uri: Uri) -> Response {
    let path = uri.path();
    if path.starts_with("/api/") {
        return ApiError::not_found().into_response();
    }
    let Some(root) = &state.admin_ui else {
        return ApiError::not_found().into_response();
    };
    let Some(relative) = safe_relative_path(path) else {
        return ApiError::not_found().into_response();
    };
    let file = root.join(&relative);
    let (file, content) = match tokio::fs::read(&file).await {
        Ok(content) => (file, content),
        // An unknown path without an extension is a route of the
        // application.
        Err(_) if !relative.contains('.') => {
            let index = root.join("index.html");
            match tokio::fs::read(&index).await {
                Ok(content) => (index, content),
                Err(_) => return ApiError::not_found().into_response(),
            }
        }
        Err(_) => return ApiError::not_found().into_response(),
    };
    let content_type = content_type(&file);
    let cache = if relative.starts_with("assets/") {
        // Vite puts a hash in these names.
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    (
        [
            (CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (
                axum::http::header::CACHE_CONTROL,
                HeaderValue::from_static(cache),
            ),
            (
                axum::http::header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
        ],
        content,
    )
        .into_response()
}

/// The request path as a relative file path, `index.html` for `/`. `None`
/// for anything that could leave the folder.
pub(crate) fn safe_relative_path(path: &str) -> Option<String> {
    let trimmed = path.strip_prefix('/').unwrap_or(path);
    if trimmed.is_empty() {
        return Some("index.html".to_owned());
    }
    let safe = trimmed.split('/').all(|part| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && !part.contains(['\\', ':', '%'])
            && !part.starts_with('.')
    });
    safe.then(|| trimmed.to_owned())
}

pub(crate) fn content_type(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_paths() {
        assert_eq!(safe_relative_path("/").as_deref(), Some("index.html"));
        assert_eq!(
            safe_relative_path("/assets/index-abc.js").as_deref(),
            Some("assets/index-abc.js")
        );
        assert_eq!(safe_relative_path("/machines").as_deref(), Some("machines"));
        for path in [
            "/../etc/passwd",
            "/assets/../../x",
            "/./x",
            "//x",
            "/a\\b",
            "/c:/x",
            "/%2e%2e/x",
            "/.env",
        ] {
            assert_eq!(safe_relative_path(path), None, "{path}");
        }
    }

    #[test]
    fn cookie_parsing() {
        let mut headers = HeaderMap::new();
        headers.insert(
            COOKIE,
            HeaderValue::from_static("theme=dark; banc_session=AQID"),
        );
        assert_eq!(session_token(&headers), Some(vec![1, 2, 3]));
        headers.insert(COOKIE, HeaderValue::from_static("banc_session=***"));
        assert_eq!(session_token(&headers), None);
        assert_eq!(session_token(&HeaderMap::new()), None);
    }

    #[test]
    fn public_address_from_the_proxy() {
        let headers = |pairs: &[(&'static str, &'static str)]| {
            let mut map = HeaderMap::new();
            for (name, value) in pairs {
                map.insert(*name, HeaderValue::from_static(value));
            }
            map
        };
        let behind_proxy = headers(&[
            ("host", "banc:8080"),
            ("x-forwarded-host", "banc.example.com"),
            ("x-forwarded-proto", "https"),
        ]);
        assert_eq!(
            detect_public_url(&behind_proxy).as_deref(),
            Some("https://banc.example.com")
        );
        let chain = headers(&[
            ("host", "banc.example.com"),
            ("x-forwarded-proto", "https, http"),
        ]);
        assert_eq!(
            detect_public_url(&chain).as_deref(),
            Some("https://banc.example.com")
        );
        let local = headers(&[("host", "localhost:8080")]);
        assert_eq!(
            detect_public_url(&local).as_deref(),
            Some("http://localhost:8080")
        );
        // Plain HTTP on a real address would put an insecure link in invitations.
        for refused in [
            headers(&[("host", "banc.example.com")]),
            headers(&[("host", "203.0.113.5:8080"), ("x-forwarded-proto", "http")]),
            headers(&[("x-forwarded-proto", "https")]),
        ] {
            assert_eq!(detect_public_url(&refused), None);
        }
    }

    #[test]
    fn version_and_arch_text() {
        assert!(short_ascii("aarch64"));
        assert!(short_ascii("0.1.0-dev+abc"));
        assert!(!short_ascii(""));
        assert!(!short_ascii("x86 64"));
        assert!(!short_ascii(&"x".repeat(33)));
    }
}
