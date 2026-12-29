//! A link to an export, from the depot through the server to a browser.

use reqwest::{Method, StatusCode};
use serde_json::{json, Value};

use banc_blobs::transfer::ALPN;
use banc_proto::viewer::{self, Answer as DepotAnswer, Call};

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
        let connection = state.depots.call(state, depot, ALPN).await.unwrap();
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

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_viewer_comments_a_picture_and_the_team_answers() {
    let studio = Studio::open().await;
    publish(&studio, &[(EXPORT, &movie(1))], 1).await;
    let admin = Browser::admin(&studio);
    let asked = json!({ "project": 1, "path": EXPORT, "title": "Pub", "days": 1 });
    let made = admin.post("/api/v1/admin/reviews", asked.clone()).await;
    let (id, address) = (made.json()["id"].clone(), token(&made));
    let mut lou = Browser::new(&studio, "");
    let view = lou.open(&address, None).await.unwrap_or_default();
    let said = format!("{view}/comments");
    let team = format!("/api/v1/review/team-{id}/comments");

    let stroke = json!({ "tool": "arrow", "color": "red", "points": [[0, 0], [9000, 10000]] });
    let good = json!({
        "version": 1, "frame": 12, "name": "Lou", "text": "<b>Plus clair</b>",
        "drawing": { "strokes": [stroke] },
    });
    let first = lou.post(&said, good.clone()).await;
    assert_eq!(first.status, 201);
    let first = first.json()["id"].clone();

    let with = |name: &str, value: Value| {
        let mut body = good.clone();
        body[name] = value;
        body
    };
    let bad = |code: &str| (400, code.to_owned());
    for (body, expected) in [
        (with("name", json!("")), bad("review_bad_name")),
        (with("name", json!("a\nb")), bad("review_bad_name")),
        (with("name", json!("a".repeat(61))), bad("review_bad_name")),
        (
            with("text", json!("a".repeat(2001))),
            bad("review_bad_comment"),
        ),
        (with("text", json!("\u{202e}a")), bad("review_bad_comment")),
        (with("frame", json!(1_000_000)), bad("review_bad_comment")),
        (with("parent", first.clone()), bad("review_bad_comment")),
        (
            with("drawing", json!({ "strokes": [] })),
            bad("review_bad_comment"),
        ),
        (with("version", json!(2)), (404, "not_found".into())),
    ] {
        assert_eq!(
            lou.post(&said, body.clone()).await.error(),
            expected,
            "{body}"
        );
    }
    for body in [
        with("drawing", json!("<svg onload=alert(1)>")),
        with(
            "drawing",
            json!({ "strokes": [{ "tool": "pen", "color": "#f00", "points": [] }] }),
        ),
        with("frame", json!(-1)),
        with("frame", json!(1.5)),
        with("html", json!("a")),
        with("text", json!("a".repeat(70_000))),
    ] {
        let status = lou.post(&said, body.clone()).await.status;
        assert!((400..500).contains(&status), "{status}");
    }
    let empty = json!({ "version": 1, "frame": 1, "name": "Lou", "text": " " });
    assert_eq!(
        lou.post(&said, empty).await.error(),
        bad("review_bad_comment")
    );

    // The list of the admin says that something is new, until the page opens.
    let list = format!("/api/v1/admin/reviews?project={}", 1);
    assert_eq!(admin.get(&list).await.json()[0]["unseen"], 1);
    let read = admin.get(&team).await.json();
    assert_eq!(read["comments"][0]["drawing"]["strokes"][0], stroke);
    assert_eq!(admin.get(&list).await.json()[0]["unseen"], 0);

    let answer = json!({ "version": 1, "frame": 0, "parent": first, "text": "Fait" });
    assert_eq!(admin.post(&team, answer).await.status, 201);
    let done = json!({ "done": true });
    // Not for a viewer.
    let path = format!("/{first}/done");
    assert_eq!(
        lou.post(&(said.clone() + &path), done.clone()).await.status,
        404
    );
    assert_eq!(admin.post(&(team.clone() + &path), done).await.status, 204);

    let read = lou.get(&said).await;
    let comments = read.json()["comments"].clone();
    assert_eq!(comments[0]["text"], "<b>Plus clair</b>");
    assert_eq!(
        (&comments[0]["done"], &comments[1]["frame"]),
        (&json!(true), &json!(12))
    );
    // No name of the team, and nothing of the session of someone else.
    assert_eq!(
        (&comments[1]["team"], &comments[1]["name"]),
        (&json!(true), &json!(""))
    );
    let keys: Vec<_> = comments[1].as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 11, "{keys:?}");

    // Another visitor does not remove it, nor someone from another link.
    let mut sam = Browser::new(&studio, "");
    let other = sam.open(&address, None).await.unwrap_or_default();
    let gone = format!("/comments/{first}/remove");
    assert_eq!(sam.post(&(other + &gone), json!({})).await.status, 404);
    let second = admin.post("/api/v1/admin/reviews", asked).await;
    let elsewhere = format!("/api/v1/review/team-{}", second.json()["id"]);
    assert_eq!(
        admin
            .post(&(elsewhere.clone() + &gone), json!({}))
            .await
            .status,
        404
    );
    assert_eq!(
        admin.get(&(elsewhere + "/comments")).await.json()["comments"],
        json!([])
    );

    // At its pace.
    let quick = with("drawing", Value::Null);
    let mut slowed = 0;
    for _ in 0..20 {
        slowed += u32::from(lou.post(&said, quick.clone()).await.status == 429);
    }
    assert!(slowed > 0);

    // Cut: nobody reads or writes any more, except the team, who reads.
    let cut = format!("/api/v1/admin/reviews/{id}/cut");
    assert_eq!(admin.post(&cut, json!({})).await.status, 204);
    assert_eq!(lou.get(&said).await.status, 404);
    assert_eq!(lou.post(&said, quick.clone()).await.status, 404);
    let read = admin.get(&team).await.json();
    assert_eq!(read["comments"][0]["id"], first);
    assert_eq!(admin.post(&team, quick).await.status, 404);
    let page = admin.get(&format!("/api/v1/review/team-{id}")).await.json();
    assert_eq!(page["versions"][0]["state"], "ended");
    let video = format!("/api/v1/review/team-{id}/video/1");
    assert_eq!(admin.get(&video).await.status, 404);
    assert_eq!(
        admin
            .post(&(team + &format!("/{first}/remove")), json!({}))
            .await
            .status,
        204
    );
    studio.close().await;
}

/// What a browser says of itself. Nobody is at this address.
fn browser(addresses: &[&str]) -> Value {
    json!({
        "ufrag": "abcd",
        "password": "p".repeat(24),
        "fingerprint": "0a".repeat(32),
        "addresses": addresses,
    })
}

/// The two sides meet in `dev/direct-video.sh` and in the tests of
/// `banc-viewers`: here, no service tells the depot its address.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_direct_video_is_for_whoever_can_watch_it() {
    let review = "[review]\naddress_discovery = \"stun.invalid\"\n";
    let studio = Studio::open_on(Server::start_asking("relay.invalid", review).await).await;
    publish(&studio, &[(EXPORT, MOVIE)], 1).await;
    let admin = Browser::admin(&studio);
    let made = admin.post(REVIEWS, new(EXPORT)).await;
    let mut viewer = Browser::new(&studio, "");
    let view = viewer.open(&token(&made), None).await.unwrap_or_default();
    let direct = format!("{view}/direct");
    let ask = |version: i64, browser: Value| {
        let (viewer, direct) = (&viewer, &direct);
        let body = json!({ "version": version, "browser": browser });
        async move { viewer.post(direct, body).await.error() }
    };
    let public = || browser(&["5.6.7.8:40000"]);
    let none = (409, "review_not_direct".to_owned());

    let page = viewer.get(&view).await.json();
    assert_eq!(page["direct"], json!(["stun.invalid:3478"]));
    // The depot does not know its own address.
    assert_eq!(ask(1, public()).await, none);
    assert_eq!(ask(1, browser(&["192.168.1.5:40000"])).await, none);
    assert_eq!(ask(2, public()).await.0, 404);
    // Nothing else than what a session needs, and no other content.
    let mut more = public();
    more["hash"] = json!("00");
    assert_eq!(ask(1, more).await.0, 400);
    let stranger = Browser::new(&studio, "");
    let body = json!({ "version": 1, "browser": public() });
    let refused = stranger.post(&direct, body).await.error();
    assert_eq!(refused, (401, "review_closed".into()));

    // The admin turns it off, and on again.
    let way = format!("{REVIEWS}/direct");
    assert_eq!(viewer.get(&way).await.status, 401);
    let on = json!({ "allowed": true, "possible": true });
    assert_eq!(admin.get(&way).await.json(), on);
    for allowed in [false, true] {
        let set = admin.post(&way, json!({ "allowed": allowed })).await;
        assert_eq!(set.status, 204);
        let hosts = viewer.get(&view).await.json()["direct"].clone();
        assert_eq!(hosts != json!([]), allowed);
        assert_eq!(ask(1, public()).await, none);
    }

    // The depot only answers the server, for a file that it holds.
    let state = &studio.server.running.state;
    let depot = depot_key(state);
    let call = |content: &[u8]| Call {
        hash: banc_blobs::Hash::of(content),
        size: content.len() as u64,
        rate: 1,
        browser: serde_json::from_value(public()).unwrap(),
        discovery: vec!["stun.invalid:3478".into()],
    };
    let mut addr = iroh::EndpointAddr::new(depot);
    for (content, expected) in [
        (MOVIE, DepotAnswer::Unreachable),
        (&b"another file"[..], DepotAnswer::NotFound),
    ] {
        let connection = state.depots.call(state, depot, viewer::ALPN).await;
        let connection = connection.unwrap();
        let answer = answer_to(&connection, &call(content)).await;
        assert_eq!(answer, Some(expected));
        for path in connection.paths().iter() {
            if let iroh::TransportAddr::Ip(address) = path.remote_addr() {
                addr = addr.with_ip_addr(*address);
            }
        }
    }
    assert!(!addr.is_empty(), "the depot has an address of its own");
    let other = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal);
    let other = other.bind().await.unwrap();
    let connection = other.connect(addr, viewer::ALPN).await.unwrap();
    assert_eq!(answer_to(&connection, &call(MOVIE)).await, None);

    let cut = format!("{REVIEWS}/1/cut");
    assert_eq!(admin.post(&cut, json!({})).await.status, 204);
    assert_eq!(ask(1, public()).await, (404, "review_gone".into()));
    studio.close().await;
}

async fn answer_to(connection: &iroh::endpoint::Connection, call: &Call) -> Option<DepotAnswer> {
    let (mut send, mut recv) = connection.open_bi().await.ok()?;
    control::write_frame(&mut send, call).await.ok()?;
    control::read_frame(&mut recv).await.ok()?
}
