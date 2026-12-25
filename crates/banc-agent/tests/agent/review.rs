//! A link to an export, from the depot through the server to a browser.

use reqwest::{Method, StatusCode};
use serde_json::{json, Value};

use super::*;

/// Two seconds of a test pattern, H.264 and AAC, that starts at 10:00:00:00.
/// Made by ffmpeg, with its index at the end.
const MOVIE: &[u8] = include_bytes!("export.mov");
const EXPORT: &str = "Exports/Film v1.mov";

/// The movie, then enough for several parts.
fn movie(mark: u8) -> Vec<u8> {
    let more: Vec<u8> = (0..2_500_000u32).map(|i| (i / 7) as u8 ^ mark).collect();
    let size = (more.len() as u32 + 8).to_be_bytes();
    [MOVIE, &size, b"free", &more].concat()
}

struct Browser {
    client: reqwest::Client,
    server: String,
    cookie: String,
}

struct Answer {
    status: u16,
    headers: reqwest::header::HeaderMap,
    body: Result<Vec<u8>, reqwest::Error>,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(self.body.as_ref().unwrap()).unwrap_or(Value::Null)
    }

    fn error(&self) -> (u16, String) {
        let error = self.json()["error"].as_str().unwrap_or("").to_owned();
        (self.status, error)
    }

    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |v| v.to_str().unwrap())
    }
}

impl Browser {
    fn new(studio: &Studio, cookie: &str) -> Self {
        Self {
            client: reqwest::Client::new(),
            server: format!("http://{}", studio.server.running.http_addr),
            cookie: cookie.to_owned(),
        }
    }

    /// Signed in as the admin of the tests.
    fn admin(studio: &Studio) -> Self {
        let token = [7u8; 32];
        let hash = banc_server::auth::token_hash(&token);
        let state = &studio.server.running.state;
        store::create_session(&state.db(), &hash, 1, NOW, NOW + 1_000_000_000).unwrap();
        // 32 bytes of 7, as the server writes them in a cookie.
        let token = format!("{}c", "BwcH".repeat(10) + "Bw");
        Self::new(studio, &format!("banc_session={token}"))
    }

    async fn send(&self, method: Method, path: &str, range: &str, body: Option<Value>) -> Answer {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.server))
            .header("cookie", &self.cookie);
        if !range.is_empty() {
            request = request.header("range", range);
        }
        if let Some(body) = body {
            request = request
                .header("content-type", "application/json")
                .body(body.to_string());
        }
        let response = request.send().await.unwrap();
        Answer {
            status: response.status().as_u16(),
            headers: response.headers().clone(),
            body: response.bytes().await.map(|bytes| bytes.to_vec()),
        }
    }

    async fn get(&self, path: &str) -> Answer {
        self.send(Method::GET, path, "", None).await
    }

    async fn post(&self, path: &str, body: Value) -> Answer {
        self.send(Method::POST, path, "", Some(body)).await
    }

    /// Opens a link. The cookie that comes back is the only one kept.
    async fn open(&mut self, token: &str, password: Option<&str>) -> Result<String, Box<Answer>> {
        let asked = json!({ "token": token, "password": password });
        let answer = self.post("/api/v1/review/open", asked).await;
        if answer.status != 200 {
            return Err(Box::new(answer));
        }
        let view = answer.json()["view"].as_str().unwrap().to_owned();
        let cookie = answer.header("set-cookie").to_owned();
        for limit in ["HttpOnly", "SameSite=Strict"] {
            assert!(cookie.contains(limit), "{cookie}");
        }
        assert!(
            cookie.contains(&format!("Path=/api/v1/review/{view};")),
            "{cookie}"
        );
        self.cookie = cookie.split(';').next().unwrap().to_owned();
        Ok(format!("/api/v1/review/{view}"))
    }
}

fn token(answer: &Answer) -> String {
    let address = answer.json()["address"].as_str().unwrap().to_owned();
    let (page, token) = address.split_once('#').unwrap();
    assert_eq!(page, "http://localhost:8080/review/");
    assert_eq!(token.len(), 43);
    token.to_owned()
}

/// Published by Paul, and at the depot.
async fn publish(studio: &Studio, files: &[(&str, &[u8])], held: i64) {
    for (path, content) in files {
        studio.write(0, path, content);
    }
    let report = studio.sync(0, false).await;
    assert_eq!(report.issues.len(), 0, "{report:?}");
    studio.wait_depot(held).await;
}

fn new(path: &str) -> Value {
    json!({ "project": 1, "path": path, "title": "Bande-annonce", "days": 30 })
}

const REVIEWS: &str = "/api/v1/admin/reviews";

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_link_shows_one_export_and_nothing_else() {
    let studio = Studio::open().await;
    let first = movie(0);
    publish(
        &studio,
        &[(EXPORT, &first), ("Exports/Other.mov", &movie(1))],
        2,
    )
    .await;
    let admin = Browser::admin(&studio);

    let look = json!({ "project": 1, "path": EXPORT });
    let seen = admin.post(&format!("{REVIEWS}/look"), look).await;
    assert_eq!(seen.status, 200, "{}", seen.json());
    let seen = seen.json();
    assert_eq!(seen["rate"], json!([25, 1]));
    assert_eq!(
        (&seen["frames"], &seen["start_frame"]),
        (&json!(50), &json!(900_000))
    );
    assert_eq!((&seen["width"], &seen["height"]), (&json!(160), &json!(90)));
    assert_eq!(seen["sound"], "mp4a");

    let made = admin.post(REVIEWS, new(EXPORT)).await;
    assert_eq!(made.status, 201, "{}", made.json());
    let token = token(&made);
    let mut viewer = Browser::new(&studio, "");
    let view = viewer
        .open(&token, None)
        .await
        .unwrap_or_else(|a| panic!("{:?}", a.error()));

    let page = viewer.get(&view).await;
    assert_eq!(page.header("cache-control"), "no-store");
    assert_eq!(page.header("referrer-policy"), "no-referrer");
    assert_eq!(page.header("x-robots-tag"), "noindex, nofollow");
    let text = page.json().to_string();
    assert_eq!(page.json()["title"], "Bande-annonce");
    assert_eq!(page.json()["versions"][0]["state"], "ready");
    // No name of the team, of its files nor of its machines.
    let hash = blake3_of(&first);
    for inside in [
        "Film",
        "Exports",
        "jules",
        "nas",
        "paul",
        "L\u{e9}a",
        hash.as_str(),
    ] {
        assert!(!text.contains(inside), "{inside} in {text}");
    }

    let video = format!("{view}/video/1");
    let whole = viewer.get(&video).await;
    assert_eq!(
        (whole.status, whole.header("accept-ranges")),
        (200, "bytes")
    );
    assert_eq!(whole.header("content-type"), "video/mp4");
    assert!(whole.body.unwrap() == first);
    let size = first.len();
    for (range, bytes) in [
        ("bytes=0-0", 0..1),
        ("bytes=524287-524288", 524_287..524_289),
        ("bytes=100-1200000", 100..1_200_001),
        ("bytes=-5000", size - 5000..size),
    ] {
        let part = viewer.send(Method::GET, &video, range, None).await;
        assert_eq!(part.status, 206, "{range}");
        let said = format!("bytes {}-{}/{size}", bytes.start, bytes.end - 1);
        assert_eq!(part.header("content-range"), said);
        assert!(part.body.unwrap() == first[bytes], "{range}");
    }
    let past = viewer
        .send(Method::GET, &video, "bytes=99999999-", None)
        .await;
    assert_eq!(past.status, 416);

    // The cookie opens this view, and nothing else.
    assert_eq!(viewer.get(&format!("{view}/video/2")).await.status, 404);
    for (path, status) in [
        ("/api/v1/review/another", 401),
        ("/api/v1/review/another/video/1", 401),
        ("/api/v1/review/team-1", 401),
        ("/api/v1/admin/me", 401),
        ("/api/v1/admin/reviews?project=1", 401),
        ("/api/v1/admin/projects", 401),
        ("/api/v1/admin/projects/1/files", 401),
    ] {
        assert_eq!(viewer.get(path).await.status, status, "{path}");
    }
    let stranger = Browser::new(&studio, "");
    assert_eq!(
        stranger.get(&view).await.error(),
        (401, "review_closed".into())
    );
    assert_eq!(
        stranger.get(&video).await.error(),
        (401, "review_closed".into())
    );

    // The team watches with its own session, and does not count as watching.
    let listed = || admin.get("/api/v1/admin/reviews?project=1");
    assert_eq!(listed().await.json()[0]["watched_at"], NOW);
    let team = admin.get("/api/v1/review/team-1").await.json();
    assert_eq!(team["team"], true);
    assert_eq!(admin.get("/api/v1/review/team-9").await.error().0, 404);

    // Another version, once.
    let more = format!("{REVIEWS}/1/versions");
    let other = json!({ "path": "Exports/Other.mov" });
    assert_eq!(admin.post(&more, other.clone()).await.json(), 2);
    assert_eq!(
        admin.post(&more, other).await.error(),
        (409, "review_already".into())
    );
    let second = viewer.get(&format!("{view}/video/2")).await;
    assert!(second.body.unwrap() == movie(1));

    // Cut: at once, for whoever had it open too.
    let cut = format!("{REVIEWS}/1/cut");
    assert_eq!(admin.post(&cut, json!({})).await.status, 204);
    assert_eq!(admin.post(&cut, json!({})).await.status, 404);
    let gone = (404, "review_gone".to_owned());
    assert_eq!(viewer.get(&view).await.error(), gone);
    assert_eq!(viewer.get(&video).await.error(), gone);
    let mut late = Browser::new(&studio, "");
    assert_eq!(late.open(&token, None).await.unwrap_err().error(), gone);
    let prolong = format!("{REVIEWS}/1/prolong");
    assert_eq!(admin.post(&prolong, json!({ "days": 3 })).await.status, 404);

    // Another address for the same link: the old one stays closed.
    let renewed = admin
        .post(&format!("{REVIEWS}/1/renew"), json!({ "days": 3 }))
        .await;
    let renewed = super::review::token(&renewed);
    assert_eq!(late.open(&token, None).await.unwrap_err().error(), gone);
    assert_eq!(
        viewer.get(&view).await.error(),
        (401, "review_closed".into())
    );
    let view = late.open(&renewed, None).await.ok().unwrap();
    assert_eq!(late.get(&view).await.status, 200);
    // Ended.
    studio
        .server
        .clock
        .store(NOW + 3 * 24 * 3600, Ordering::Relaxed);
    assert_eq!(late.open(&renewed, None).await.unwrap_err().error(), gone);
    studio.close().await;
}

fn blake3_of(content: &[u8]) -> String {
    banc_blobs::Hash::of(content).to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_link_that_cannot_be_watched_is_refused_with_its_reason() {
    let mut studio = Studio::open().await;
    let mut prores = MOVIE.to_vec();
    let at = prores.windows(4).position(|name| name == b"avc1").unwrap();
    prores[at..at + 4].copy_from_slice(b"apcn");
    let files: [(&str, &[u8]); 4] = [
        (EXPORT, MOVIE),
        ("Exports/Master.mov", &prores),
        ("Exports/notes.txt", b"not a movie"),
        ("Audio/a.mov", &movie(3)),
    ];
    publish(&studio, &files, 4).await;
    let admin = Browser::admin(&studio);
    let refused = |body: Value| {
        let admin = &admin;
        async move { admin.post(REVIEWS, body).await.error() }
    };
    for (path, error) in [
        ("Exports/Master.mov", (409, "review_prores")),
        ("Exports/notes.txt", (409, "review_unreadable")),
        ("Audio/a.mov", (409, "review_not_export")),
        ("Exports/None.mov", (404, "not_found")),
    ] {
        assert_eq!(
            refused(new(path)).await,
            (error.0, error.1.to_owned()),
            "{path}"
        );
    }
    for (field, value, error) in [
        ("title", json!("  "), "review_bad_title"),
        ("title", json!("a\nb"), "review_bad_title"),
        ("title", json!("a".repeat(121)), "review_bad_title"),
        ("days", json!(0), "review_bad_days"),
        ("days", json!(366), "review_bad_days"),
        ("password", json!("short"), "review_bad_password_length"),
        (
            "password",
            json!("a".repeat(201)),
            "review_bad_password_length",
        ),
        ("token", json!("mine"), "bad_request"),
    ] {
        let mut body = new(EXPORT);
        body[field] = value;
        assert_eq!(refused(body).await, (400, error.to_owned()), "{field}");
    }
    let mut body = new(EXPORT);
    body["project"] = json!(9);
    assert_eq!(refused(body).await.0, 404);

    // A password: without it nothing is said, not even the title.
    let mut body = new(EXPORT);
    body["password"] = json!("correct horse");
    let token = token(&admin.post(REVIEWS, body).await);
    let mut viewer = Browser::new(&studio, "");
    let closed = viewer.open(&token, None).await.unwrap_err();
    assert_eq!(closed.error(), (401, "password_required".into()));
    assert!(!closed.json().to_string().contains("Bande"));
    let wrong = viewer.open(&token, Some("wrong horse")).await.unwrap_err();
    assert_eq!(wrong.error(), (401, "review_bad_password".into()));
    let view = viewer
        .open(&token, Some("correct horse"))
        .await
        .ok()
        .unwrap();
    let video = format!("{view}/video/1");
    assert_eq!(viewer.get(&video).await.status, 200);
    // Wrong ones in a row have to wait, and the right one with them.
    let mut last = (0, String::new());
    for _ in 0..20 {
        last = viewer
            .open(&token, Some("wrong horse"))
            .await
            .unwrap_err()
            .error();
        if last.0 == 429 {
            break;
        }
    }
    assert_eq!(last, (429, "too_many_attempts".into()));
    let right = viewer
        .open(&token, Some("correct horse"))
        .await
        .unwrap_err();
    assert_eq!(right.status, 429);
    let unknown = viewer.open("bm90IGEgdG9rZW4", None).await.unwrap_err();
    assert_eq!(unknown.error(), (404, "review_gone".into()));

    // The depot goes away: the page can say so.
    studio.stop_depot().await;
    let state = studio.server.running.state.clone();
    eventually("the depot is gone", || {
        !state.connections.is_connected(&depot_key(&state))
    })
    .await;
    assert_eq!(
        viewer.get(&view).await.json()["versions"][0]["state"],
        "offline"
    );
    assert_eq!(
        viewer.get(&video).await.error(),
        (503, "depot_offline".into())
    );
    assert_eq!(refused(new(EXPORT)).await, (503, "depot_offline".into()));

    // It says that it lost the file.
    let forget = "DELETE FROM blob_locations WHERE machine_id = 3";
    state.db().execute(forget, []).unwrap();
    assert_eq!(
        viewer.get(&view).await.json()["versions"][0]["state"],
        "missing"
    );
    assert_eq!(
        refused(new(EXPORT)).await,
        (409, "review_not_at_depot".into())
    );
    state
        .db()
        .execute("UPDATE projects SET archived_at = 1", [])
        .unwrap();
    assert_eq!(refused(new(EXPORT)).await, (409, "project_archived".into()));
    studio.close().await;
}

fn depot_key(state: &banc_server::state::AppState) -> banc_proto::keys::PublicKey {
    let machines = store::list_machines(&state.db()).unwrap();
    machines
        .iter()
        .find(|machine| machine.role == MachineRole::Depot)
        .unwrap()
        .public_key
        .parse()
        .unwrap()
}

/// The depot asks the server who may read a file. For the server itself the
/// answer is no, but for an export that a link shows.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_depot_gives_the_server_nothing_more() {
    let studio = Studio::open().await;
    publish(
        &studio,
        &[(EXPORT, MOVIE), ("Exports/Other.mov", &movie(1))],
        2,
    )
    .await;
    let admin = Browser::admin(&studio);
    let state = &studio.server.running.state;
    let needed = |content: &[u8]| {
        let hash = banc_blobs::Hash::of(content);
        banc_server::review::needs(state, &state.db(), &hash).unwrap()
    };
    assert!(!needed(MOVIE));
    let depot = depot_key(state);
    let read = |content: Vec<u8>| async move {
        let connection = state.depots.call(state, depot).await.unwrap();
        let (mut send, mut recv) = connection.open_bi().await.unwrap();
        let hash = banc_blobs::Hash::of(&content);
        let size = content.len() as u64;
        banc_blobs::transfer::prove(hash, size, &mut send, &mut recv).await
    };
    assert!(read(MOVIE.to_vec()).await.is_err());
    assert_eq!(
        admin.post(REVIEWS, new(EXPORT)).await.status,
        StatusCode::CREATED.as_u16()
    );
    assert!(needed(MOVIE) && !needed(&movie(1)));
    assert!(read(MOVIE.to_vec()).await.is_ok());
    assert!(read(movie(1)).await.is_err());
    assert_eq!(
        admin
            .post(&format!("{REVIEWS}/1/cut"), json!({}))
            .await
            .status,
        204
    );
    assert!(!needed(MOVIE));
    assert!(read(MOVIE.to_vec()).await.is_err());
    studio.close().await;
}
