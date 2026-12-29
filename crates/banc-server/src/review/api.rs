//! What the web admin asks about the links, and what a viewer asks with one.
//!
//! A viewer opens a link once, with its token, and gets a cookie for one path:
//! `/api/v1/review/<view>`. The team uses the same page with its own session,
//! under the view `team-<number of the link>`.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, Query, State};
use axum::http::header::{
    ACCEPT_RANGES, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG, IF_RANGE,
    RANGE, SET_COOKIE,
};
use axum::http::{Extensions, HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::map_response;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use banc_blobs::Hash;
use banc_proto::project::Class;
use banc_proto::review::Drawing;
use banc_proto::viewer::Side;
use data_encoding::BASE64URL_NOPAD;
use serde::{Deserialize, Serialize};

use super::comments::{self, Author, Comment, Reader, Writer};
use super::direct::{self, Refused, Watching};
use super::links::{self, Added, Film, Link, Listed, NewLink, Version, LONGEST};
use super::movie::{self, Movie, Unsuitable};
use super::page::unseen;
use super::session::{Claim, Session, LIFETIME};
use super::source::{available, AtDepot, Content, Failed};
use super::stream::{self, Asked};
use crate::api::{
    blocking, cookie_token, session_token, set_cookie, AdminSession, ApiError, AppResult, Body,
};
use crate::state::AppState;
use crate::throttle::Key;
use crate::{archive, auth, client_address, projects, store};

const COOKIE: &str = "banc_review";
const TITLE: usize = 120;
const PASSWORD: std::ops::RangeInclusive<usize> = 8..=200;
/// What a viewer sends, a comment apart.
const LARGEST_REQUEST: usize = 4096;
/// The longest text, escaped, and the largest drawing.
const LARGEST_COMMENT: usize = 64 * 1024;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    let viewers = Router::new()
        .route("/api/v1/review/open", post(open))
        .route("/api/v1/review/{view}", get(look))
        .route("/api/v1/review/{view}/video/{number}", get(video))
        .route("/api/v1/review/{view}/direct", post(meet))
        .route("/api/v1/review/{view}/comments/{id}/done", post(set_done))
        .route("/api/v1/review/{view}/comments/{id}/remove", post(remove))
        .layer(DefaultBodyLimit::max(LARGEST_REQUEST))
        .route(
            "/api/v1/review/{view}/comments",
            get(said)
                .post(say)
                .layer(DefaultBodyLimit::max(LARGEST_COMMENT)),
        )
        .layer(map_response(private));
    Router::new()
        .route("/api/v1/admin/reviews", get(list).post(create))
        .route("/api/v1/admin/reviews/look", post(inspect))
        .route("/api/v1/admin/reviews/direct", get(way).post(set_way))
        .route("/api/v1/admin/reviews/{id}/versions", post(add_version))
        .route("/api/v1/admin/reviews/{id}/prolong", post(prolong))
        .route("/api/v1/admin/reviews/{id}/renew", post(renew))
        .route("/api/v1/admin/reviews/{id}/cut", post(cut))
        .merge(viewers)
        .merge(super::page::routes())
}

async fn private(mut response: Response) -> Response {
    let kept = HeaderValue::from_static("no-store");
    response.headers_mut().entry(CACHE_CONTROL).or_insert(kept);
    unseen(response)
}

fn conflict(code: &'static str, message: &str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, code, message)
}

impl From<Unsuitable> for ApiError {
    fn from(why: Unsuitable) -> Self {
        let code = match why {
            Unsuitable::ProRes => "review_prores",
            Unsuitable::Dnx => "review_dnxhr",
            Unsuitable::Codec => "review_codec",
            Unsuitable::Unreadable => "review_unreadable",
            Unsuitable::VariableRate => "review_variable_rate",
        };
        conflict(code, "browsers cannot play this file")
    }
}

impl From<Failed> for ApiError {
    fn from(why: Failed) -> Self {
        let unavailable =
            |code, message: &str| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, code, message);
        match why {
            Failed::Missing => conflict("review_not_at_depot", "no depot holds this file"),
            Failed::Offline => unavailable("depot_offline", "the depot does not answer"),
            Failed::Busy => unavailable("review_busy", "too many videos are being watched"),
            Failed::Gone => gone(),
        }
    }
}

// ---------------------------------------------------------------- the team

#[derive(Deserialize)]
struct OfProject {
    project: i64,
}

async fn list(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
    Query(of): Query<OfProject>,
) -> AppResult<Json<Vec<Listed>>> {
    Ok(Json(links::of_project(&state.db(), of.project)?))
}

/// The export, if a link can show it now.
fn export(state: &AppState, project: i64, path: &str) -> AppResult<Film> {
    let db = state.db();
    let standing = archive::state(&db, project)?.ok_or_else(ApiError::not_found)?;
    if standing != archive::State::Active {
        return Err(conflict("project_archived", "the project is archived"));
    }
    let layout = projects::layout(&db, project)?.unwrap_or_default();
    if layout.class_of(path) != Class::Export {
        return Err(conflict("review_not_export", "only an export can be shown"));
    }
    links::film(&db, project, path)?.ok_or_else(ApiError::not_found)
}

async fn read(state: &AppState, project: i64, path: &str) -> AppResult<(Film, Movie)> {
    let film = export(state, project, path)?;
    available(state, film.blob)??;
    let _alone = state.review.looks.acquire().await;
    let _allowed = state.review.look_at(film.hash);
    let file = AtDepot {
        state,
        content: Content {
            blob: film.blob,
            hash: film.hash,
            size: film.size,
        },
    };
    match movie::read(&file).await {
        Ok(movie) => Ok((film, movie)),
        Err(movie::Failed::Read(why)) => Err(why.into()),
        Err(movie::Failed::Unsuitable(why)) => Err(why.into()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    project: i64,
    path: String,
}

/// What the page will get, before a link is made.
async fn inspect(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
    Body(asked): Body<Export>,
) -> AppResult<Json<Movie>> {
    Ok(Json(read(&state, asked.project, &asked.path).await?.1))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    project: i64,
    path: String,
    /// What the viewers read. The name of the file is only a suggestion.
    title: String,
    days: i64,
    #[serde(default)]
    password: Option<String>,
}

/// Shown once: the server only keeps its hash.
#[derive(Serialize)]
struct Address {
    id: i64,
    address: String,
}

fn check_days(days: i64) -> AppResult<()> {
    if (1..=LONGEST).contains(&days) {
        Ok(())
    } else {
        Err(ApiError::bad_request("review_bad_days", "1 to 365 days"))
    }
}

fn new_token(state: &AppState) -> AppResult<([u8; 32], String)> {
    let token: [u8; 32] = auth::random_bytes().map_err(|e| ApiError::internal(&e))?;
    let server = state.public_url().unwrap_or_default();
    let address = format!("{server}/review/#{}", BASE64URL_NOPAD.encode(&token));
    Ok((auth::token_hash(&token), address))
}

async fn create(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(asked): Body<Create>,
) -> AppResult<(StatusCode, Json<Address>)> {
    let title = asked.title.trim();
    let length = title.chars().count();
    if !(1..=TITLE).contains(&length) || title.chars().any(char::is_control) {
        return Err(ApiError::bad_request("review_bad_title", "invalid title"));
    }
    check_days(asked.days)?;
    if let Some(password) = &asked.password {
        if !PASSWORD.contains(&password.chars().count()) {
            return Err(ApiError::bad_request(
                "review_bad_password_length",
                "8 to 200 characters",
            ));
        }
    }
    let (film, movie) = read(&state, asked.project, &asked.path).await?;
    let password_hash = match asked.password {
        Some(password) => Some(
            blocking(move || auth::hash_password(&password))
                .await?
                .map_err(|e| ApiError::internal(&e))?,
        ),
        None => None,
    };
    let (token_hash, address) = new_token(&state)?;
    let new = NewLink {
        project: asked.project,
        token_hash,
        title,
        password_hash: password_hash.as_deref(),
        days: asked.days,
    };
    let id = links::create(&mut state.db(), admin.id, &new, &film, &movie, state.now())?;
    tracing::info!(name: "review_link_made", admin = admin.id, number = id, "a review link was made");
    Ok((StatusCode::CREATED, Json(Address { id, address })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewVersion {
    path: String,
}

/// Also on a link that ended: it is there when the link is prolonged.
async fn add_version(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Path(id): Path<i64>,
    Body(asked): Body<NewVersion>,
) -> AppResult<Json<i64>> {
    let project = links::project(&state.db(), id)?.ok_or_else(ApiError::not_found)?;
    let (film, movie) = read(&state, project, &asked.path).await?;
    let added = links::add_version(&mut state.db(), admin.id, id, &film, &movie, state.now())?;
    match added {
        Added::Version(number) => {
            tracing::info!(name: "review_version_added", admin = admin.id, number = id, "a review link has a new version");
            Ok(Json(number))
        }
        Added::Already => Err(conflict("review_already", "the link shows this export")),
        Added::Full => Err(conflict("review_full", "the link shows 20 versions")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Until {
    days: i64,
}

async fn prolong(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Path(id): Path<i64>,
    Body(until): Body<Until>,
) -> AppResult<StatusCode> {
    check_days(until.days)?;
    if !links::prolong(&state.db(), admin.id, id, until.days, state.now())? {
        return Err(ApiError::not_found());
    }
    tracing::info!(name: "review_link_prolonged", admin = admin.id, number = id, "a review link lasts longer");
    Ok(StatusCode::NO_CONTENT)
}

async fn renew(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Path(id): Path<i64>,
    Body(until): Body<Until>,
) -> AppResult<Json<Address>> {
    check_days(until.days)?;
    let (token_hash, address) = new_token(&state)?;
    let now = state.now();
    if !links::renew(&state.db(), admin.id, id, token_hash, until.days, now)? {
        return Err(ApiError::not_found());
    }
    // Whoever watched had the old address.
    state.review.stop(id);
    tracing::info!(name: "review_link_renewed", admin = admin.id, number = id, "a review link has a new address");
    Ok(Json(Address { id, address }))
}

/// With a body, even an empty one: a form of another site cannot send JSON.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Serialize)]
struct Way {
    /// The admin lets a video go straight from the depot to a browser.
    allowed: bool,
    /// `false`: the configuration of the server names nobody to tell the
    /// addresses.
    possible: bool,
}

async fn way(State(state): State<Arc<AppState>>, _admin: AdminSession) -> AppResult<Json<Way>> {
    Ok(Json(Way {
        allowed: direct::is_allowed(&state.db())?,
        possible: !state.browser_hosts.is_empty(),
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetWay {
    allowed: bool,
}

async fn set_way(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(SetWay { allowed }): Body<SetWay>,
) -> AppResult<StatusCode> {
    direct::allow(&state.db(), admin.id, allowed, state.now())?;
    if !allowed {
        state.review.views.stop_all();
    }
    tracing::info!(name: "review_direct_changed", admin = admin.id, allowed, "the way of the videos changed");
    Ok(StatusCode::NO_CONTENT)
}

async fn cut(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Path(id): Path<i64>,
    Body(Nothing {}): Body<Nothing>,
) -> AppResult<StatusCode> {
    if !links::cut(&state.db(), admin.id, id, state.now())? {
        return Err(ApiError::not_found());
    }
    state.review.stop(id);
    tracing::info!(name: "review_link_cut", admin = admin.id, number = id, "a review link was cut");
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------- viewers

/// The same for a link that never existed, that ended and that was cut.
fn gone() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "review_gone", "no such link")
}

fn unauthorized(code: &'static str, message: &str) -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, code, message)
}

fn closed() -> ApiError {
    unauthorized("review_closed", "open the link first")
}

/// The address of whoever asks, when it is known.
fn client(state: &AppState, extensions: &Extensions, headers: &HeaderMap) -> Option<IpAddr> {
    let peer = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(peer)| peer.ip());
    client_address::client(peer, headers, &state.trusted_proxies)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    token: String,
    #[serde(default)]
    password: Option<String>,
}

#[derive(Serialize)]
struct Opened {
    view: String,
}

async fn open(
    State(state): State<Arc<AppState>>,
    extensions: Extensions,
    headers: HeaderMap,
    Body(asked): Body<Open>,
) -> AppResult<Response> {
    let token = BASE64URL_NOPAD
        .decode(asked.token.as_bytes())
        .map_err(|_| gone())?;
    let now = state.now();
    let link = links::by_token(&state.db(), &auth::token_hash(&token))?
        .filter(|link| link.opens(now))
        .ok_or_else(gone)?;
    if let Some(hash) = link.password_hash.clone() {
        let Some(password) = asked.password.filter(|password| !password.is_empty()) else {
            return Err(unauthorized("password_required", "a password is needed"));
        };
        let address = client(&state, &extensions, &headers);
        let mut keys = vec![Key::Link(link.id)];
        keys.extend(address.map(Key::Viewer));
        let attempt = state
            .throttle
            .begin(&keys, now)
            .map_err(ApiError::too_many_attempts)?;
        let Some(room) = state.throttle.room_for_viewer().await else {
            state.throttle.cancel(&attempt);
            return Err(ApiError::too_many_attempts(1));
        };
        let right = blocking(move || {
            // Held by the check itself, as at the sign-in of an admin.
            let _room = room;
            password.chars().count() <= *PASSWORD.end() && auth::verify_password(&hash, &password)
        })
        .await?;
        if !right {
            tracing::info!(name: "review_refused", number = link.id, "wrong password for a review link");
            return Err(unauthorized("review_bad_password", "wrong password"));
        }
        state.throttle.cancel(&attempt);
    }

    let random = |_| ApiError::internal(&"the system random generator failed");
    let view: [u8; 16] = auth::random_bytes().map_err(random)?;
    let view = BASE64URL_NOPAD.encode(&view);
    let session = Session {
        link: link.id,
        viewer: auth::random_bytes().map_err(random)?,
        expires_at: now + LIFETIME,
    };
    let value = state.review.seal.close(&session, &view, &link);
    let path = format!("/api/v1/review/{view}");
    let cookie = set_cookie(&state, COOKIE, &value, &path, LIFETIME)?;
    Ok(([(SET_COOKIE, cookie)], Json(Opened { view })).into_response())
}

struct Entered {
    /// Open, unless the team reads what was said of a link that ended.
    link: Link,
    viewer: [u8; 16],
    /// The admin, when the team watches.
    admin: Option<store::Admin>,
    /// The end of the session. The one of an admin is looked at again when
    /// the browser asks for something.
    until: i64,
}

/// Whoever asks for something under a view.
fn enter(state: &AppState, headers: &HeaderMap, view: &str) -> AppResult<Entered> {
    let now = state.now();
    let db = state.db();
    if let Some(link) = view.strip_prefix("team-") {
        let token = session_token(headers).ok_or_else(closed)?;
        let admin =
            store::session_admin(&db, &auth::token_hash(&token), now)?.ok_or_else(closed)?;
        let link = match link.parse() {
            Ok(id) => links::by_id(&db, id)?,
            Err(_) => None,
        };
        let mut viewer = [0; 16];
        viewer[..8].copy_from_slice(&admin.id.to_be_bytes());
        return Ok(Entered {
            link: link.ok_or_else(gone)?,
            viewer,
            admin: Some(admin),
            until: now + LIFETIME,
        });
    }
    let claim = cookie_token(headers, COOKIE)
        .and_then(|bytes| Claim::read(&bytes))
        .ok_or_else(closed)?;
    // The seal first: a forged cookie does not learn which numbers exist.
    let link = links::by_id(&db, claim.session.link)?
        .filter(|link| state.review.seal.is_ours(&claim, view, link, now))
        .ok_or_else(closed)?;
    if !link.opens(now) {
        return Err(gone());
    }
    Ok(Entered {
        link,
        viewer: claim.session.viewer,
        admin: None,
        until: claim.session.expires_at,
    })
}

/// The same, for what a link that ended no longer gives to anyone.
fn enter_open(state: &AppState, headers: &HeaderMap, view: &str) -> AppResult<Entered> {
    let entered = enter(state, headers, view)?;
    if entered.link.opens(state.now()) {
        Ok(entered)
    } else {
        Err(gone())
    }
}

#[derive(Serialize)]
struct Shown {
    title: String,
    expires_at: i64,
    team: bool,
    versions: Vec<ShownVersion>,
    /// Who tells the browser its address, to get the video straight from
    /// where it is kept. Empty: not here.
    direct: Vec<String>,
}

#[derive(Serialize)]
struct ShownVersion {
    #[serde(flatten)]
    version: Version,
    /// `ready`, `offline`, `missing`, or `ended` with the link.
    state: &'static str,
}

async fn look(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(view): Path<String>,
) -> AppResult<Json<Shown>> {
    let entered = enter(&state, &headers, &view)?;
    let versions = links::versions(&state.db(), entered.link.id)?;
    let opens = entered.link.opens(state.now());
    let versions = versions
        .into_iter()
        .map(|version| {
            let state = match available(&state, version.blob)? {
                _ if !opens => "ended",
                Ok(()) => "ready",
                Err(Failed::Missing) => "missing",
                Err(_) => "offline",
            };
            Ok(ShownVersion { version, state })
        })
        .collect::<AppResult<_>>()?;
    let direct = match opens {
        true => direct::services(&state, &state.db())?,
        false => Vec::new(),
    };
    Ok(Json(Shown {
        direct,
        title: entered.link.title,
        expires_at: entered.link.expires_at,
        team: entered.admin.is_some(),
        versions,
    }))
}

impl Entered {
    fn reader(&self) -> Reader {
        if self.admin.is_some() {
            Reader::Team
        } else {
            Reader::Viewer(self.viewer)
        }
    }
}

#[derive(Serialize)]
struct Said {
    comments: Vec<Comment>,
}

async fn said(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(view): Path<String>,
) -> AppResult<Json<Said>> {
    let entered = enter(&state, &headers, &view)?;
    let db = state.db();
    let comments = comments::of_link(&db, entered.link.id, entered.reader())?;
    if let (Some(_), Some(last)) = (&entered.admin, comments.last()) {
        comments::seen(&db, entered.link.id, last.id)?;
    }
    Ok(Json(Said { comments }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Say {
    version: i64,
    /// The comment it answers, whose frame it takes.
    #[serde(default)]
    parent: Option<i64>,
    frame: u32,
    /// Not read when the team writes: its session says who.
    #[serde(default)]
    name: String,
    text: String,
    #[serde(default)]
    drawing: Option<Drawing>,
}

#[derive(Serialize)]
struct Written {
    id: i64,
}

async fn say(
    State(state): State<Arc<AppState>>,
    extensions: Extensions,
    headers: HeaderMap,
    Path(view): Path<String>,
    Body(asked): Body<Say>,
) -> AppResult<(StatusCode, Json<Written>)> {
    let entered = enter_open(&state, &headers, &view)?;
    let link = entered.link.id;
    let refused = |message| Err(ApiError::bad_request("review_bad_comment", message));
    let author = match &entered.admin {
        Some(admin) => Author::Team(admin),
        None => match comments::name(&asked.name) {
            Some(name) => Author::Viewer {
                session: entered.viewer,
                name,
            },
            None => return Err(ApiError::bad_request("review_bad_name", "invalid name")),
        },
    };
    let Some(text) = comments::text(&asked.text) else {
        return refused("the text is too long, or not plain text");
    };
    if text.is_empty() && asked.drawing.is_none() {
        return refused("nothing is said");
    }
    if asked
        .drawing
        .as_ref()
        .is_some_and(|drawing| !drawing.is_valid())
    {
        return refused("not a drawing");
    }
    if asked.parent.is_some() && asked.drawing.is_some() {
        return refused("an answer has no drawing");
    }
    let now = state.now();
    let writer =
        client(&state, &extensions, &headers).map_or(Writer::Session(entered.viewer), Writer::at);
    let slower = state.review.pace.take(link, writer, now);
    slower.map_err(ApiError::too_many_attempts)?;
    let new = comments::New {
        version: asked.version,
        parent: asked.parent,
        frame: asked.frame,
        text: &text,
        drawing: asked.drawing.as_ref(),
    };
    match comments::add(&mut state.db(), link, &author, &new, now)? {
        comments::Added::Comment(id) => Ok((StatusCode::CREATED, Json(Written { id }))),
        comments::Added::Unknown => Err(ApiError::not_found()),
        comments::Added::Outside => refused("after the last picture"),
        comments::Added::Full => Err(conflict("review_comments_full", "too many comments")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Done {
    done: bool,
}

/// For the team, also on a link that ended: the work goes on.
async fn set_done(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((view, id)): Path<(String, i64)>,
    Body(Done { done }): Body<Done>,
) -> AppResult<StatusCode> {
    let entered = enter(&state, &headers, &view)?;
    let admin = entered.admin.ok_or_else(ApiError::not_found)?;
    let link = entered.link.id;
    if comments::set_done(&state.db(), link, id, admin.id, done, state.now())? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}

async fn remove(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((view, id)): Path<(String, i64)>,
    Body(Nothing {}): Body<Nothing>,
) -> AppResult<StatusCode> {
    let entered = enter(&state, &headers, &view)?;
    if comments::remove(&state.db(), entered.link.id, id, entered.reader())? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found())
    }
}

fn version(state: &AppState, link: i64, number: i64) -> AppResult<Version> {
    links::versions(&state.db(), link)?
        .into_iter()
        .find(|version| version.number == number)
        .ok_or_else(ApiError::not_found)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Meet {
    version: i64,
    browser: Side,
}

/// For the browser alone. The hash is what the page checks the video with:
/// it does not believe the depot, nor the way there.
#[derive(Serialize)]
struct Met {
    depot: Side,
    hash: Hash,
    size: u64,
}

/// A video straight from the depot: see [`direct`].
async fn meet(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(view): Path<String>,
    Body(asked): Body<Meet>,
) -> AppResult<Json<Met>> {
    let entered = enter_open(&state, &headers, &view)?;
    let link = entered.link.id;
    let version = version(&state, link, asked.version)?;
    let (hash, size) = (version.hash, version.size);
    let watching = Watching {
        link,
        viewer: entered.viewer,
        counted: entered.admin.is_none(),
        until: entered.until,
        version,
    };
    match direct::meet(&state, watching, asked.browser).await {
        Ok(depot) => Ok(Json(Met { depot, hash, size })),
        Err(Refused::Busy) => Err(Failed::Busy.into()),
        Err(Refused::Off | Refused::Unreachable) => {
            Err(conflict("review_not_direct", "no direct way to the video"))
        }
    }
}

async fn video(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path((view, number)): Path<(String, i64)>,
) -> AppResult<Response> {
    let entered = enter_open(&state, &headers, &view)?;
    let link = entered.link.id;
    let version = version(&state, link, number)?;
    // A version never changes. Its number says nothing of the file.
    let tag = format!("\"{}\"", version.id);
    let text = |name: HeaderName| headers.get(name).and_then(|value| value.to_str().ok());
    let same = text(IF_RANGE).is_none_or(|known| known == tag);
    let size = version.size;
    let mut answer = HeaderMap::new();
    let mut set = |name: HeaderName, value: String| -> AppResult<()> {
        let value = HeaderValue::from_str(&value).map_err(|e| ApiError::internal(&e))?;
        answer.insert(name, value);
        Ok(())
    };
    set(ACCEPT_RANGES, "bytes".to_owned())?;
    set(ETAG, tag.clone())?;
    let (status, bytes) = match stream::asked(text(RANGE).filter(|_| same), size) {
        Asked::Whole => (StatusCode::OK, 0..size),
        Asked::Part(bytes) => {
            let range = format!("bytes {}-{}/{size}", bytes.start, bytes.end - 1);
            set(CONTENT_RANGE, range)?;
            (StatusCode::PARTIAL_CONTENT, bytes)
        }
        Asked::Outside => {
            set(CONTENT_RANGE, format!("bytes */{size}"))?;
            return Ok((StatusCode::RANGE_NOT_SATISFIABLE, answer).into_response());
        }
    };
    set(CONTENT_LENGTH, (bytes.end - bytes.start).to_string())?;
    // A MOV with H.264 is an MP4 for a browser, which refuses its own type.
    set(CONTENT_TYPE, "video/mp4".to_owned())?;
    set(CACHE_CONTROL, "private, max-age=3600".to_owned())?;
    let content = Content {
        blob: version.blob,
        hash: version.hash,
        size,
    };
    let body = stream::send(&state, link, entered.viewer, content, bytes).await?;
    if entered.admin.is_none() {
        let direct = state.review.views.is_direct(link);
        links::watched(&state.db(), link, direct, state.now())?;
    }
    Ok((status, answer, body).into_response())
}
