//! Admin sign-in through the HTTP API: second factor, slower attempts after
//! failures, password reset.

#![cfg(test)]

use std::net::SocketAddr;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Method, Request, StatusCode};
use banc_server::config::Config;
use banc_server::server::{self, Running};
use ring::hmac;
use serde_json::{json, Value};
use tower::ServiceExt;

const START: i64 = 1_800_000_000;
const PASSWORD: &str = "correct horse battery staple";
const WRONG: &str = "wrong password!";
const LOGIN: &str = "/api/v1/admin/login";

/// The proxy of a hosting platform.
const PROXY: &str = "172.18.0.3:40000";

struct Harness {
    dir: tempfile::TempDir,
    server: Running,
    time: Arc<AtomicI64>,
}

struct Answer {
    status: StatusCode,
    cookies: Vec<String>,
    retry_after: Option<i64>,
    json: Value,
}

impl Answer {
    fn error(&self) -> (u16, &str) {
        (
            self.status.as_u16(),
            self.json["error"].as_str().unwrap_or(""),
        )
    }

    fn cookie(&self, name: &str) -> Option<String> {
        self.cookies
            .iter()
            .filter_map(|cookie| cookie.split(';').next())
            .find(|pair| pair.starts_with(&format!("{name}=")))
            .map(str::to_owned)
    }
}

impl Harness {
    async fn start(http: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let text = format!(
            "data_dir = 'data'\npublic_url = \"https://banc.example.com\"\n\
             [http]\nlisten = \"127.0.0.1:0\"\n{http}\n\
             [iroh]\nlisten = \"127.0.0.1:0\"\n[relay]\nenabled = false\n"
        );
        let config = Config::parse(&text, dir.path()).unwrap();
        let time = Arc::new(AtomicI64::new(START));
        let clock = {
            let time = time.clone();
            Arc::new(move || time.load(Ordering::SeqCst))
        };
        let server = server::start(&config, clock).await.unwrap();
        Self { dir, server, time }
    }

    fn now(&self) -> i64 {
        self.time.load(Ordering::SeqCst)
    }

    fn advance(&self, seconds: i64) {
        self.time.fetch_add(seconds, Ordering::SeqCst);
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Value,
        cookie: &str,
        (peer, forwarded): (&str, &str),
    ) -> Answer {
        let peer: SocketAddr = peer.parse().unwrap();
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, cookie)
            .header("x-forwarded-for", forwarded)
            .extension(ConnectInfo(peer))
            .body(Body::from(body.to_string()))
            .unwrap();
        let router = banc_server::api::router(self.server.state.clone());
        let response = router.oneshot(request).await.unwrap();
        let headers = response.headers();
        let cookies = headers
            .get_all(header::SET_COOKIE)
            .iter()
            .map(|value| value.to_str().unwrap().to_owned())
            .collect();
        let retry_after = headers
            .get(header::RETRY_AFTER)
            .map(|value| value.to_str().unwrap().parse().unwrap());
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        Answer {
            status,
            cookies,
            retry_after,
            json: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }

    async fn post(&self, path: &str, body: Value, cookie: &str) -> Answer {
        self.send(Method::POST, path, body, cookie, (PROXY, "198.51.100.9"))
            .await
    }

    async fn login(&self, name: &str, password: &str, code: Option<&str>) -> Answer {
        let body = json!({ "name": name, "password": password, "code": code });
        self.post(LOGIN, body, "").await
    }

    /// Fails as often as allowed until the delay is over a minute.
    async fn attack(&self) {
        let mut wait = 0;
        while wait <= 60 {
            self.advance(wait);
            let answer = self.login("jules", WRONG, None).await;
            wait = answer.retry_after.unwrap_or(0);
        }
    }

    /// Creates the first admin.
    async fn first_admin(&self) -> Answer {
        let token = std::fs::read_to_string(self.dir.path().join("data/setup-token")).unwrap();
        let body = json!({ "token": token.trim(), "name": "jules", "password": PASSWORD });
        let answer = self.post("/api/v1/admin/setup", body, "").await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.json);
        answer
    }

    /// Turns the second factor on; returns the secret and recovery codes.
    async fn protect(&self, session: &str) -> (Vec<u8>, Vec<String>) {
        let body = json!({ "password": PASSWORD });
        let started = self.post("/api/v1/admin/totp/start", body, session).await;
        assert_eq!(started.status, StatusCode::OK, "{}", started.json);
        let text = started.json["secret"].as_str().unwrap();
        assert!(started.json["uri"].as_str().unwrap().contains(text));
        let secret = data_encoding::BASE32_NOPAD.decode(text.as_bytes()).unwrap();
        let body = json!({ "code": code(&secret, self.now()) });
        let enabled = self.post("/api/v1/admin/totp/enable", body, session).await;
        assert_eq!(enabled.status, StatusCode::OK, "{}", enabled.json);
        let codes = serde_json::from_value(enabled.json["recovery_codes"].clone()).unwrap();
        self.advance(60);
        (secret, codes)
    }
}

/// What an authenticator application shows.
fn code(secret: &[u8], now: i64) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret);
    let tag = hmac::sign(&key, &(now / 30).to_be_bytes());
    let tag = tag.as_ref();
    let at = usize::from(tag[19] & 15);
    let number = u32::from_be_bytes([tag[at] & 0x7f, tag[at + 1], tag[at + 2], tag[at + 3]]);
    format!("{:06}", number % 1_000_000)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn second_factor_from_start_to_end() {
    let harness = Harness::start("").await;
    let session = harness.first_admin().await.cookie("banc_session").unwrap();

    // Without it, the password is enough.
    let answer = harness.login("jules", PASSWORD, None).await;
    assert_eq!(answer.status, StatusCode::OK);

    // An open session is not enough to start, and a secret alone changes
    // nothing.
    let start = "/api/v1/admin/totp/start";
    let body = json!({ "password": WRONG });
    let refused = harness.post(start, body, &session).await;
    assert_eq!(refused.error(), (403, "bad_password"));
    let body = json!({ "password": PASSWORD });
    assert_eq!(harness.post(start, body, "").await.status, 401);
    let body = json!({ "password": PASSWORD });
    assert_eq!(harness.post(start, body, &session).await.status, 200);
    let enable = "/api/v1/admin/totp/enable";
    let refused = harness.post(enable, json!({ "code": "abc" }), &session);
    assert_eq!(refused.await.error(), (403, "bad_code"));
    let answer = harness.login("jules", PASSWORD, None).await;
    assert_eq!(answer.status, StatusCode::OK);

    let (secret, recovery) = harness.protect(&session).await;
    let answer = harness.login("jules", PASSWORD, None).await;
    assert_eq!(answer.error(), (401, "code_required"));
    assert!(answer.cookies.is_empty());
    let good = code(&secret, harness.now());
    let answer = harness.login("jules", PASSWORD, Some(&good)).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.json);
    let replayed = harness.login("jules", PASSWORD, Some(&good)).await;
    assert_eq!(replayed.error(), (401, "bad_code"));
    let answer = harness.login("jules", PASSWORD, Some(&recovery[0])).await;
    assert_eq!(answer.status, StatusCode::OK);
    let answer = harness.login("jules", PASSWORD, Some(&recovery[0])).await;
    assert_eq!(answer.error(), (401, "bad_code"));

    // New recovery codes and turning it off ask for both.
    let renew = "/api/v1/admin/totp/recovery-codes";
    let disable = "/api/v1/admin/totp/disable";
    for path in [renew, disable] {
        let body = json!({ "password": WRONG, "code": recovery[1] });
        let refused = harness.post(path, body, &session).await;
        assert_eq!(refused.error(), (403, "bad_password"));
        let body = json!({ "password": PASSWORD, "code": good });
        let refused = harness.post(path, body, &session).await;
        assert_eq!(refused.error(), (403, "bad_code"));
    }
    harness.advance(60);
    let body = json!({ "password": PASSWORD, "code": code(&secret, harness.now()) });
    let renewed = harness.post(renew, body, &session).await;
    assert_eq!(renewed.status, StatusCode::OK, "{}", renewed.json);
    let status = "/api/v1/admin/totp";
    let from = (PROXY, "");
    let answer = harness.send(Method::GET, status, Value::Null, &session, from);
    let expected = json!({ "enabled": true, "recovery_codes_left": 10 });
    assert_eq!(answer.await.json, expected);
    let body = json!({ "password": PASSWORD, "code": renewed.json["recovery_codes"][3] });
    let answer = harness.post(disable, body, &session).await;
    assert_eq!(answer.status, StatusCode::NO_CONTENT);
    let answer = harness.login("jules", PASSWORD, None).await;
    assert_eq!(answer.status, StatusCode::OK);

    harness.server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wrong_password_reveals_nothing() {
    let harness = Harness::start("").await;
    let session = harness.first_admin().await.cookie("banc_session").unwrap();
    let mut answers = vec![
        harness.login("jules", WRONG, None).await,
        harness.login("nobody", WRONG, None).await,
    ];
    let (secret, _) = harness.protect(&session).await;
    let good = code(&secret, harness.now());
    answers.push(harness.login("jules", WRONG, None).await);
    answers.push(harness.login("jules", WRONG, Some(&good)).await);
    answers.push(harness.login("nobody", WRONG, Some(&good)).await);
    for answer in &answers {
        assert_eq!(answer.error(), (401, "bad_credentials"));
        assert_eq!(answer.json, answers[0].json);
    }
    // The code sent with a wrong password was not used up.
    let answer = harness.login("jules", PASSWORD, Some(&good)).await;
    assert_eq!(answer.status, StatusCode::OK);

    // Slowed down at the same pace too.
    for name in ["jules", "nobody"] {
        harness.advance(7200);
        for _ in 0..5 {
            harness.login(name, WRONG, None).await;
        }
        let refused = harness.login(name, WRONG, None).await;
        assert_eq!(refused.error(), (429, "too_many_attempts"));
        assert_eq!(refused.retry_after, Some(2));
    }

    harness.server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_attacker_cannot_lock_the_only_admin_out() {
    let harness = Harness::start("").await;
    let created = harness.first_admin().await;
    let browser = created.cookie("banc_browser").unwrap();
    harness.attack().await;

    // Slowed down from an unknown browser, even with the right password.
    let answer = harness.login("jules", PASSWORD, None).await;
    assert_eq!(answer.status, StatusCode::TOO_MANY_REQUESTS);
    // Not from the admin's own, behind the same proxy address.
    let body = json!({ "name": "jules", "password": PASSWORD });
    let answer = harness.post(LOGIN, body, &browser).await;
    assert_eq!(answer.status, StatusCode::OK);
    // Which has its own limit.
    for _ in 0..5 {
        let body = json!({ "name": "jules", "password": WRONG });
        let answer = harness.post(LOGIN, body, &browser).await;
        assert_eq!(answer.error(), (401, "bad_credentials"));
    }
    let body = json!({ "name": "jules", "password": WRONG });
    let answer = harness.post(LOGIN, body, &browser).await;
    assert_eq!(answer.status, StatusCode::TOO_MANY_REQUESTS);

    // When the attack stops, an unknown browser waits 15 minutes at most.
    harness.advance(15 * 60);
    let answer = harness.login("jules", PASSWORD, None).await;
    assert_eq!(answer.status, StatusCode::OK);
    harness.server.shutdown().await.unwrap();
}

/// Even from an unknown browser, while the attack goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_reset_command_always_lets_the_admin_in() {
    let harness = Harness::start("").await;
    let created = harness.first_admin().await;
    let browser = created.cookie("banc_browser").unwrap();
    let session = created.cookie("banc_session").unwrap();
    harness.protect(&session).await;
    harness.attack().await;
    let answer = harness.login("jules", PASSWORD, None).await;
    assert_eq!(answer.status, StatusCode::TOO_MANY_REQUESTS);
    let database = harness.dir.path().join("data/banc.sqlite");
    let reset = banc_server::recovery::reset_password(&database, None, harness.now()).unwrap();
    let answer = harness.login("jules", &reset.password, None).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.json);
    // The browsers known before are forgotten.
    let known = |db: &rusqlite::Connection| -> i64 {
        let query = "SELECT count(*) FROM admin_browsers";
        db.query_row(query, [], |row| row.get(0)).unwrap()
    };
    // Only the one that has just signed in is left.
    assert_eq!(known(&harness.server.state.db()), 1);
    assert_ne!(answer.cookie("banc_browser").unwrap(), browser);

    harness.server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wrong_codes_count_as_failures() {
    let harness = Harness::start("").await;
    let session = harness.first_admin().await.cookie("banc_session").unwrap();
    let (secret, _) = harness.protect(&session).await;
    // Asking for the code is not a failure.
    for _ in 0..8 {
        let answer = harness.login("jules", PASSWORD, None).await;
        assert_eq!(answer.error(), (401, "code_required"));
    }
    for _ in 0..5 {
        let answer = harness.login("jules", PASSWORD, Some("12345x")).await;
        assert_eq!(answer.error(), (401, "bad_code"));
    }
    let good = code(&secret, harness.now());
    let answer = harness.login("jules", PASSWORD, Some(&good)).await;
    assert_eq!(answer.error(), (429, "too_many_attempts"));

    // The confirmations of a signed-in admin have a limit too.
    let disable = "/api/v1/admin/totp/disable";
    for _ in 0..5 {
        let body = json!({ "password": PASSWORD, "code": "12345x" });
        let answer = harness.post(disable, body, &session).await;
        assert_eq!(answer.error(), (403, "bad_code"));
    }
    let body = json!({ "password": PASSWORD, "code": good });
    let answer = harness.post(disable, body, &session).await;
    assert_eq!(answer.error(), (429, "too_many_attempts"));

    harness.server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_proxy_header_counts_only_from_a_trusted_proxy() {
    // Nothing configured: failures under many names do not close the door
    // to everyone behind the proxy.
    let harness = Harness::start("").await;
    harness.first_admin().await;
    for i in 0..12 {
        let answer = harness.login(&format!("name{i}"), WRONG, None).await;
        assert_eq!(answer.error(), (401, "bad_credentials"));
    }
    let answer = harness.login("jules", PASSWORD, None).await;
    assert_eq!(answer.status, StatusCode::OK);
    harness.server.shutdown().await.unwrap();

    // Declared: the address it reports is slowed, another one is not.
    let harness = Harness::start("trusted_proxies = [\"172.16.0.0/12\"]").await;
    harness.first_admin().await;
    for i in 0..5 {
        harness.login(&format!("name{i}"), WRONG, None).await;
    }
    let answer = harness.login("jules", PASSWORD, None).await;
    assert_eq!(answer.status, StatusCode::TOO_MANY_REQUESTS);
    let body = json!({ "name": "jules", "password": PASSWORD });
    // Two addresses may share a slot, very rarely: try a few.
    let mut accepted = false;
    for other in ["192.0.2.1", "192.0.2.2", "192.0.2.3"] {
        let forwarded = format!("198.51.100.9, {other}");
        let from = (PROXY, forwarded.as_str());
        let answer = harness.send(Method::POST, LOGIN, body.clone(), "", from);
        accepted |= answer.await.status == StatusCode::OK;
    }
    assert!(accepted);
    harness.server.shutdown().await.unwrap();
}

/// The real listener gives the peer's address to the API.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_listener_serves_the_sign_in() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let harness = Harness::start("").await;
    harness.first_admin().await;
    let body = json!({ "name": "jules", "password": PASSWORD }).to_string();
    let request = format!(
        "POST {LOGIN} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut stream = tokio::net::TcpStream::connect(harness.server.http_addr)
        .await
        .unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    harness.server.shutdown().await.unwrap();
}
