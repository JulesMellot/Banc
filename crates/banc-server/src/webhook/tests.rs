use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use axum::http::{header, Method, Request, StatusCode};
use banc_proto::enroll::ServerInfo;
use iroh::tls::CaTlsConfig;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::rustls::pki_types::PrivatePkcs8KeyDer;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::TlsAcceptor;
use tower::ServiceExt;

use super::*;
use crate::projects::tests::{key, Team, NOW};

const DISCORD: &str = "https://discord.com/api/webhooks/12/very-secret";
const SLACK: &str = "https://hooks.slack.com/services/T0/B0/very-secret";
const NTFY: &str = "https://ntfy.sh/very-secret";
const PATH: &str = "/api/v1/admin/webhook";
/// Far more than a message takes, for a slow machine.
const LONG: Duration = Duration::from_secs(20);
const SHORT: Duration = Duration::from_millis(300);

/// Discord, Slack and ntfy, on this machine.
struct Receiver {
    address: SocketAddr,
    tls: CaTlsConfig,
    /// The head and the body of each request.
    received: Arc<Mutex<Vec<(String, String)>>>,
    /// What to answer to the next ones, `204` afterwards. Empty: nothing.
    answers: Arc<Mutex<Vec<&'static str>>>,
}

impl Receiver {
    async fn start() -> Self {
        let names = ["discord.com", "hooks.slack.com", "ntfy.sh"].map(str::to_owned);
        let made = rcgen::generate_simple_self_signed(names).unwrap();
        let certificate = made.cert.der().clone();
        let private = PrivatePkcs8KeyDer::from(made.signing_key.serialize_der());
        let config = ServerConfig::builder_with_provider(iroh::tls::default_provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![certificate.clone()], private.into())
            .unwrap();
        let acceptor = TlsAcceptor::from(Arc::new(config));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let receiver = Self {
            address: listener.local_addr().unwrap(),
            tls: CaTlsConfig::custom_roots([certificate]),
            received: Arc::default(),
            answers: Arc::default(),
        };
        let (received, answers) = (receiver.received.clone(), receiver.answers.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let Ok(mut stream) = acceptor.accept(stream).await else {
                    continue;
                };
                let mut request = Vec::new();
                let (head, body) = loop {
                    let mut piece = [0; 4096];
                    let read = stream.read(&mut piece).await.unwrap_or(0);
                    request.extend_from_slice(&piece[..read]);
                    let text = String::from_utf8_lossy(&request).into_owned();
                    let whole = text.split_once("\r\n\r\n").filter(|(head, body)| {
                        let length = head.lines().find_map(|line| {
                            line.to_lowercase()
                                .strip_prefix("content-length: ")?
                                .parse()
                                .ok()
                        });
                        body.len() >= length.unwrap_or(0)
                    });
                    match whole {
                        Some((head, body)) => break (head.to_owned(), body.to_owned()),
                        None if read == 0 => break (text, String::new()),
                        None => {}
                    }
                };
                let answer = {
                    let mut answers = answers.lock().unwrap();
                    if answers.is_empty() {
                        "204 No Content\r\n"
                    } else {
                        answers.remove(0)
                    }
                };
                received.lock().unwrap().push((head, body));
                if !answer.is_empty() {
                    let answer =
                        format!("HTTP/1.1 {answer}content-length: 0\r\nconnection: close\r\n\r\n");
                    let _ = stream.write_all(answer.as_bytes()).await;
                }
                let _ = stream.shutdown().await;
            }
        });
        receiver
    }

    fn answer(&self, answers: &[&'static str]) {
        self.answers.lock().unwrap().extend(answers);
    }

    fn count(&self) -> usize {
        self.received.lock().unwrap().len()
    }

    fn last(&self) -> (String, String) {
        self.received.lock().unwrap().last().unwrap().clone()
    }

    async fn wait_for(&self, count: usize) {
        until(|| self.count() >= count).await;
    }
}

async fn until(done: impl Fn() -> bool) {
    tokio::time::timeout(LONG, async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("it did not happen");
}

struct Bench {
    state: Arc<AppState>,
    now: Arc<AtomicI64>,
    task: tokio::task::JoinHandle<()>,
    _dir: tempfile::TempDir,
}

impl Bench {
    fn new(receiver: &Receiver, pauses: &'static [Duration]) -> Self {
        Self::with(Team::new().db, receiver, pauses, |_| true)
    }

    fn with(
        db: Connection,
        receiver: &Receiver,
        pauses: &'static [Duration],
        allows: fn(std::net::IpAddr) -> bool,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let now = Arc::new(AtomicI64::new(NOW));
        let clock = now.clone();
        let info = ServerInfo {
            version: "0.0.0".to_owned(),
            endpoint_id: key(9),
            relay_url: None,
            direct_addrs: Vec::new(),
        };
        let admin = crate::store::create_admin(&db, "admin", "x", NOW).unwrap();
        if let Some(admin) = admin {
            let token = crate::auth::token_hash(b"token");
            crate::store::create_session(&db, &token, admin, NOW, i64::MAX).unwrap();
        }
        let mut state = AppState::new(
            db,
            Arc::new(move || clock.load(Ordering::Relaxed)),
            None,
            info,
            false,
            None,
            dir.path().join("packages"),
        )
        .unwrap();
        state.webhook = Webhook {
            outside: Outside::fake(receiver.address, allows, receiver.tls.clone()),
            gather: Duration::from_millis(50),
            pauses,
            ..Webhook::default()
        };
        let state = Arc::new(state);
        let task = tokio::spawn(run(state.clone()));
        Self {
            state,
            now,
            task,
            _dir: dir,
        }
    }

    async fn ask(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        let token = data_encoding::BASE64URL_NOPAD.encode(b"token");
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, format!("banc_session={token}"))
            .body(axum::body::Body::from(body.to_string()))
            .unwrap();
        let router = crate::api::router(self.state.clone());
        let response = router.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn turn_on(&self, service: &str, url: &str, names: bool) {
        let body = json!({ "service": service, "url": url, "names": names });
        let (status, body) = self.ask(Method::PUT, PATH, body).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    async fn status(&self) -> Value {
        self.ask(Method::GET, PATH, Value::Null).await.1
    }

    fn happen(&self, timeline: &str) {
        let event = Event::RenderDone {
            project: "Film".to_owned(),
            timeline: timeline.to_owned(),
        };
        let now = self.now.load(Ordering::Relaxed);
        add(&self.state.db(), &event, now).unwrap();
        crate::news::announce(&self.state, &self.state.db()).unwrap();
    }

    fn waiting(&self) -> i64 {
        self.state
            .db()
            .query_row("SELECT count(*) FROM webhook_events", [], |row| row.get(0))
            .unwrap()
    }
}

const QUICK: &[Duration] = &[Duration::from_millis(20)];
const SLOW: &[Duration] = &[Duration::from_secs(3600)];

#[tokio::test]
async fn nothing_leaves_nor_waits_before_an_admin_turns_it_on() {
    let receiver = Receiver::start().await;
    let bench = Bench::new(&receiver, QUICK);
    assert_eq!(bench.status().await, Value::Null);
    bench.happen("Cut");
    assert_eq!(bench.waiting(), 0);
    bench.turn_on("ntfy", NTFY, true).await;
    bench.happen("Cut");
    receiver.wait_for(1).await;
    let (status, _) = bench.ask(Method::DELETE, PATH, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    bench.happen("Cut");
    assert_eq!(bench.waiting(), 0);
    tokio::time::sleep(SHORT).await;
    assert_eq!(receiver.count(), 1);
}

#[tokio::test]
async fn team_language_is_independent_and_defaults_to_french() {
    let receiver = Receiver::start().await;
    let bench = Bench::new(&receiver, QUICK);
    bench.turn_on("ntfy", NTFY, true).await;
    assert_eq!(bench.status().await["language"], "fr");
    let (status, body) = bench
        .ask(
            Method::PUT,
            PATH,
            json!({"service":"ntfy","language":"en","names":false}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bench.status().await["language"], "en");
    bench.happen("Cut");
    receiver.wait_for(1).await;
    assert_eq!(receiver.last().1, "Banc: 1 render complete");
}

#[tokio::test]
async fn a_batch_is_one_message_in_the_form_of_each_service() {
    let receiver = Receiver::start().await;
    let bench = Bench::new(&receiver, QUICK);
    let services = [("discord", DISCORD), ("slack", SLACK), ("ntfy", NTFY)];
    for (number, (service, url)) in services.into_iter().enumerate() {
        bench.turn_on(service, url, true).await;
        bench.happen("Cut <1>");
        bench.happen("Cut 2");
        receiver.wait_for(number + 1).await;
        until(|| bench.waiting() == 0).await;
        let (head, body) = receiver.last();
        assert!(head.starts_with("POST /"), "{head}");
        assert!(head.contains("very-secret HTTP/1.1"), "{head}");
        let text = match service {
            "discord" => {
                let body: Value = serde_json::from_str(&body).unwrap();
                assert_eq!(body["allowed_mentions"]["parse"], json!([]));
                body["content"].as_str().unwrap().replace('\\', "")
            }
            "slack" => {
                let body: Value = serde_json::from_str(&body).unwrap();
                assert_eq!(body["mrkdwn"], false);
                let text = body["text"].as_str().unwrap();
                text.replace("&lt;", "<").replace("&gt;", ">")
            }
            _ => {
                assert!(head.to_lowercase().contains("title: banc"), "{head}");
                body
            }
        };
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].contains("« Cut <1> »"), "{text}");
    }
    tokio::time::sleep(SHORT).await;
    assert_eq!(receiver.count(), 3);
}

#[tokio::test]
async fn the_address_never_comes_out() {
    let receiver = Receiver::start().await;
    let bench = Bench::new(&receiver, QUICK);
    let on = json!({ "service": "discord", "url": DISCORD, "names": false });
    let (_, answer) = bench.ask(Method::PUT, PATH, on).await;
    assert_eq!(answer["host"], "discord.com");
    receiver.answer(&["404 Not Found\r\n"]);
    bench.happen("Cut");
    receiver.wait_for(1).await;
    until(|| bench.waiting() == 0).await;
    let status = bench.status().await;
    assert_eq!(status["failure"], "refused");
    let (_, tried) = bench
        .ask(
            Method::POST,
            "/api/v1/admin/webhook/test",
            json!({ "service": "slack", "url": "https://discord.com/very-secret" }),
        )
        .await;
    assert_eq!(tried["error"], "webhook_address");
    let events: String = bench
        .state
        .db()
        .query_row("SELECT group_concat(detail) FROM events", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(events.contains("discord"), "{events}");
    for said in [answer, status, tried, events.into()] {
        assert!(!said.to_string().contains("secret"), "{said}");
    }
    // Only the names change, and the address stays.
    let change = json!({ "service": "discord", "names": true });
    let (status, answer) = bench.ask(Method::PUT, PATH, change).await;
    assert_eq!((status, &answer["names"]), (StatusCode::OK, &json!(true)));
    let change = json!({ "service": "slack", "names": true });
    let (_, answer) = bench.ask(Method::PUT, PATH, change).await;
    assert_eq!(answer["error"], "webhook_missing");
}

#[tokio::test]
async fn a_service_that_asks_to_wait_is_given_the_time() {
    let receiver = Receiver::start().await;
    let bench = Bench::new(&receiver, QUICK);
    bench.turn_on("discord", DISCORD, true).await;
    receiver.answer(&["429 Too Many Requests\r\nretry-after: 1\r\n"]);
    bench.happen("Cut 1");
    receiver.wait_for(1).await;
    let start = std::time::Instant::now();
    until(|| !has_events(&bench.state.db()).unwrap() || start.elapsed() > SHORT).await;
    // What happens meanwhile goes with the rest.
    bench.happen("Cut 2");
    receiver.wait_for(2).await;
    assert!(start.elapsed() > Duration::from_millis(900));
    let (_, body) = receiver.last();
    assert!(body.contains("Cut 1") && body.contains("Cut 2"), "{body}");
    until(|| bench.waiting() == 0).await;
    assert_eq!(bench.status().await["failure"], Value::Null);
}

#[tokio::test]
async fn a_message_that_may_have_arrived_is_not_sent_twice() {
    let receiver = Receiver::start().await;
    let bench = Bench::new(&receiver, QUICK);
    bench.turn_on("ntfy", NTFY, true).await;
    for (answer, failure) in [
        ("", "no_answer"),
        ("504 Gateway Timeout\r\n", "no_answer"),
        ("302 Found\r\nlocation: https://127.0.0.1/\r\n", "refused"),
        ("403 Forbidden\r\n", "refused"),
    ] {
        let before = receiver.count();
        receiver.answer(&[answer]);
        bench.happen("Cut");
        receiver.wait_for(before + 1).await;
        until(|| bench.waiting() == 0).await;
        assert_eq!(bench.status().await["failure"], failure);
        tokio::time::sleep(SHORT).await;
        assert_eq!(receiver.count(), before + 1, "{answer}");
    }
}

#[tokio::test]
async fn an_unreachable_service_delays_nothing_and_a_new_address_starts_afresh() {
    let receiver = Receiver::start().await;
    let bench = Bench::new(&receiver, SLOW);
    bench.turn_on("ntfy", NTFY, true).await;
    receiver.answer(&["503 Service Unavailable\r\n"]);
    bench.happen("Cut 1");
    receiver.wait_for(1).await;
    until(|| has_events(&bench.state.db()).unwrap()).await;
    for number in 0..200 {
        bench.happen(&format!("Cut {number}"));
    }
    assert_eq!(bench.waiting(), MAX_WAITING);
    // An hour to wait, unless the address changes.
    bench.turn_on("discord", DISCORD, true).await;
    assert_eq!(bench.waiting(), 0);
    bench.happen("New");
    receiver.wait_for(2).await;
    let (_, body) = receiver.last();
    assert!(body.contains("New") && !body.contains("Cut"), "{body}");
}

#[tokio::test]
async fn a_private_address_is_never_connected_to() {
    let receiver = Receiver::start().await;
    let bench = Bench::with(Team::new().db, &receiver, QUICK, super::address::is_public);
    // A public name, which leads here.
    bench.turn_on("ntfy", NTFY, true).await;
    bench.happen("Cut");
    until(|| bench.waiting() == 0).await;
    assert_eq!(bench.status().await["failure"], "private_address");
    let test = json!({ "service": "ntfy", "url": "https://[::ffff:10.0.0.1]/team" });
    let (status, answer) = bench
        .ask(Method::POST, "/api/v1/admin/webhook/test", test)
        .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(answer["error"], "webhook_private_address");
    assert_eq!(receiver.count(), 0);
}

#[tokio::test]
async fn a_restart_forgets_what_was_on_its_way_and_sends_the_rest() {
    let receiver = Receiver::start().await;
    let team = Team::new();
    let address = Address::new(Service::Ntfy, NTFY).ok().unwrap();
    let settings = Settings {
        language: Default::default(),
        address,
        names: true,
    };
    set(&team.db, Some(&settings)).unwrap();
    for (timeline, sending) in [("On its way", 1), ("Waiting", 0)] {
        let event = Event::RenderDone {
            project: "Film".to_owned(),
            timeline: timeline.to_owned(),
        };
        add(&team.db, &event, NOW).unwrap();
        let sql = "UPDATE webhook_events SET sending = ?1 WHERE id = last_insert_rowid()";
        team.db.execute(sql, [sending]).unwrap();
    }
    let bench = Bench::with(team.db, &receiver, QUICK, |_| true);
    receiver.wait_for(1).await;
    let (_, body) = receiver.last();
    assert!(
        body.contains("Waiting") && !body.contains("On its way"),
        "{body}"
    );
    // Too old to be news.
    bench.task.abort();
    let event = Event::Unknown;
    add(&bench.state.db(), &event, NOW).unwrap();
    let taken = take(&mut bench.state.db(), NOW + TOO_OLD + 1).unwrap();
    assert!(taken.is_none());
}

#[tokio::test]
async fn the_button_sends_a_message_without_a_name() {
    let receiver = Receiver::start().await;
    let bench = Bench::new(&receiver, QUICK);
    let test = json!({ "service": "ntfy", "url": NTFY });
    let path = "/api/v1/admin/webhook/test";
    let (status, _) = bench.ask(Method::POST, path, test).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(receiver.last().1.contains("Banc"));
    assert_eq!(bench.status().await, Value::Null, "nothing was kept");
}
