//! Phase 1, server side, end to end in one process: first admin, admin key,
//! invitation, enrollment over HTTP, control channel over iroh, relay,
//! revocation.
//!
//! The HTTP API is called through the router itself; the iroh parts use real
//! endpoints on 127.0.0.1.

#![cfg(test)]

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use banc_proto::control::{self, close, AgentMessage, ServerMessage};
use banc_proto::enroll::{EnrollRequest, EnrollResponse, ENROLL_PATH, INFO_PATH};
use banc_proto::invite::Invite;
use banc_proto::keys::{AdminKeyRegistration, SecretKey};
use banc_proto::machine::{Inventory, Os, ResolveEdition, ResolveInstall, Storage};
use banc_server::config::Config;
use banc_server::server::{self, Running};
use iroh::endpoint::{presets, ConnectionError};
use iroh::{Endpoint, EndpointAddr, RelayMap, RelayMode, RelayUrl, Watcher};
use serde_json::{json, Value};
use tower::ServiceExt;

const START: i64 = 1_800_000_000;
const PASSWORD: &str = "correct horse battery staple";

struct Harness {
    _dir: tempfile::TempDir,
    data_dir: std::path::PathBuf,
    config: Config,
    server: Running,
    time: Arc<AtomicI64>,
}

impl Harness {
    async fn start(relay: bool) -> Self {
        Self::start_with(relay, "").await
    }

    /// `settings`: more lines for the top of the configuration.
    async fn start_with(relay: bool, settings: &str) -> Self {
        Self::launch(relay, settings, "off").await
    }

    /// With direct links on, and this service to ask.
    async fn start_asking(relay: bool, service: &str) -> Self {
        Self::launch(relay, "", service).await
    }

    async fn launch(relay: bool, settings: &str, discovery: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let text = format!(
            r#"
            data_dir = '{}'
            public_url = "http://localhost:8080"
            {settings}
            [http]
            listen = "127.0.0.1:0"
            [iroh]
            address_discovery = "{discovery}"
            listen = "127.0.0.1:0"
            [relay]
            enabled = {relay}
            listen = "127.0.0.1:0"
            "#,
            data_dir.display()
        );
        let config = Config::parse(&text, dir.path()).unwrap();
        let time = Arc::new(AtomicI64::new(START));
        let server = Self::serve(&config, &time).await;
        Self {
            _dir: dir,
            data_dir,
            config,
            server,
            time,
        }
    }

    async fn serve(config: &Config, time: &Arc<AtomicI64>) -> Running {
        let time = time.clone();
        let clock = Arc::new(move || time.load(Ordering::SeqCst));
        server::start(config, clock).await.unwrap()
    }

    /// Stops the server and starts it again on the same data.
    async fn restart(self) -> Self {
        self.server.shutdown().await.unwrap();
        let server = Self::serve(&self.config, &self.time).await;
        Self { server, ..self }
    }

    fn advance(&self, seconds: i64) {
        self.time.fetch_add(seconds, Ordering::SeqCst);
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        cookie: Option<&str>,
    ) -> (StatusCode, Option<String>, Value) {
        let mut request = Request::builder().method(method).uri(path);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        let body = match body {
            Some(body) => {
                request = request.header(header::CONTENT_TYPE, "application/json");
                Body::from(body.to_string())
            }
            None => Body::empty(),
        };
        let router = banc_server::api::router(self.server.state.clone());
        let response = router.oneshot(request.body(body).unwrap()).await.unwrap();
        let status = response.status();
        let set_cookie = response
            .headers()
            .get(header::SET_COOKIE)
            .map(|value| value.to_str().unwrap().to_owned());
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        let json = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, set_cookie, json)
    }

    /// Creates the first admin with the token file; returns the cookie.
    async fn first_admin(&self) -> String {
        let token = std::fs::read_to_string(self.data_dir.join("setup-token")).unwrap();
        let body = json!({ "token": token.trim(), "name": "jules", "password": PASSWORD });
        let (status, cookie, json) = self
            .call(Method::POST, "/api/v1/admin/setup", Some(body), None)
            .await;
        assert_eq!(status, StatusCode::OK, "{json}");
        assert_eq!(json["name"], "jules");
        cookie_pair(&cookie.unwrap())
    }

    async fn register_admin_key(&self, cookie: &str, secret: &SecretKey) -> Value {
        let body = serde_json::to_value(AdminKeyRegistration::signed(secret)).unwrap();
        let (status, _, json) = self
            .call(
                Method::PUT,
                "/api/v1/admin/admin-key",
                Some(body),
                Some(cookie),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{json}");
        json
    }

    async fn invite(&self, cookie: &str) -> Invite {
        let body = json!({ "user_name": "Léa", "person_role": "editor" });
        let (status, _, json) = self
            .call(
                Method::POST,
                "/api/v1/admin/invites",
                Some(body),
                Some(cookie),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{json}");
        let invite = Invite::parse_link(json["link"].as_str().unwrap()).unwrap();
        let from_key = Invite::from_server_and_key(
            json["server"].as_str().unwrap(),
            json["key"].as_str().unwrap(),
        )
        .unwrap();
        assert_eq!(invite, from_key);
        invite
    }

    async fn enroll(&self, invite: &Invite, machine: &SecretKey) -> (StatusCode, Value) {
        let request = EnrollRequest::signed(
            machine,
            invite.token,
            "Station 3".to_owned(),
            Os::Macos,
            "aarch64".to_owned(),
            "0.1.0".to_owned(),
        );
        let body = serde_json::to_value(request).unwrap();
        let (status, _, json) = self.call(Method::POST, ENROLL_PATH, Some(body), None).await;
        (status, json)
    }

    async fn machines(&self, cookie: &str) -> Vec<Value> {
        let (status, _, json) = self
            .call(Method::GET, "/api/v1/admin/machines", None, Some(cookie))
            .await;
        assert_eq!(status, StatusCode::OK, "{json}");
        json.as_array().unwrap().clone()
    }

    /// Everything up to an enrolled machine.
    async fn enrolled(&self, machine: &SecretKey) -> (String, EnrollResponse) {
        let cookie = self.first_admin().await;
        self.register_admin_key(&cookie, &SecretKey::generate())
            .await;
        let invite = self.invite(&cookie).await;
        let (status, json) = self.enroll(&invite, machine).await;
        assert_eq!(status, StatusCode::OK, "{json}");
        (cookie, serde_json::from_value(json).unwrap())
    }

    fn direct_addr(&self) -> EndpointAddr {
        let mut addr = EndpointAddr::new(self.server.endpoint_id);
        for socket in self.server.iroh_addrs() {
            addr = addr.with_ip_addr(socket);
        }
        addr
    }
}

/// `name=value` of a `Set-Cookie` header.
fn cookie_pair(set_cookie: &str) -> String {
    set_cookie.split(';').next().unwrap().to_owned()
}

async fn agent_endpoint(secret: SecretKey, relay: Option<RelayUrl>) -> Endpoint {
    let mode = match relay {
        Some(url) => RelayMode::Custom(RelayMap::from(url)),
        None => RelayMode::Disabled,
    };
    Endpoint::builder(presets::Minimal)
        .secret_key(secret)
        .relay_mode(mode)
        .bind()
        .await
        .unwrap()
}

fn inventory(version: &str) -> Inventory {
    Inventory {
        hostname: "station-3.local".to_owned(),
        os_version: "macOS 26.1".to_owned(),
        resolve: Some(ResolveInstall {
            edition: Some(ResolveEdition::Studio),
            version: version.to_owned(),
        }),
        storage: Some(Storage {
            missing: false,
            available: 5,
            total: 100,
        }),
    }
}

/// Connects, says hello and returns the streams with the welcome.
async fn say_hello(
    endpoint: &Endpoint,
    addr: EndpointAddr,
) -> (
    iroh::endpoint::Connection,
    iroh::endpoint::SendStream,
    iroh::endpoint::RecvStream,
    ServerMessage,
) {
    let connection = endpoint.connect(addr, control::ALPN).await.unwrap();
    let (mut send, mut recv) = connection.open_bi().await.unwrap();
    let hello = AgentMessage::Hello {
        numbered_folders: true,
        agent_version: "0.1.0".to_owned(),
        inventory: inventory("21.1"),
    };
    control::write_frame(&mut send, &hello).await.unwrap();
    let welcome = control::read_frame(&mut recv).await.unwrap().unwrap();
    (connection, send, recv, welcome)
}

/// Close code of a connection closed by the server.
async fn close_code(connection: &iroh::endpoint::Connection) -> u64 {
    let closed = tokio::time::timeout(Duration::from_secs(10), connection.closed())
        .await
        .unwrap();
    match closed {
        ConnectionError::ApplicationClosed(close) => close.error_code.into_inner(),
        other => panic!("unexpected end: {other:?}"),
    }
}

/// Waits until the admin API says the machine is online, or not.
async fn wait_online(harness: &Harness, cookie: &str, online: bool) -> Value {
    for _ in 0..100 {
        let machines = harness.machines(cookie).await;
        if machines[0]["online"] == online {
            return machines[0].clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("machine never became online={online}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn enrollment_then_control_channel_then_revocation() {
    let harness = Harness::start(false).await;
    let machine = SecretKey::generate();

    let (status, _, info) = harness.call(Method::GET, INFO_PATH, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(info["setup_required"], true);
    assert_eq!(info["endpoint_id"], harness.server.endpoint_id.to_string());

    let cookie = harness.first_admin().await;
    assert!(!harness.data_dir.join("setup-token").exists());
    let (_, _, info) = harness.call(Method::GET, INFO_PATH, None, None).await;
    assert_eq!(info["setup_required"], false);

    let admin_secret = SecretKey::generate();
    let key = harness.register_admin_key(&cookie, &admin_secret).await;
    assert_eq!(key["public_key"], admin_secret.public().to_string());

    // The invitation carries the fingerprint of the admin key, and the
    // enrollment answer the key itself: the workstation can check one
    // against the other.
    let invite = harness.invite(&cookie).await;
    assert!(invite.fingerprint.matches(&admin_secret.public()));
    assert_eq!(invite.server, "http://localhost:8080");
    let (status, json) = harness.enroll(&invite, &machine).await;
    assert_eq!(status, StatusCode::OK, "{json}");
    let enrolled: EnrollResponse = serde_json::from_value(json).unwrap();
    assert_eq!(enrolled.admin_key, admin_secret.public());
    assert_eq!(enrolled.server.endpoint_id, harness.server.endpoint_id);
    assert_eq!(enrolled.server.relay_url, None);

    // A token is single use.
    let (status, json) = harness.enroll(&invite, &SecretKey::generate()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(json["error"], "invite_used");

    let machines = harness.machines(&cookie).await;
    assert_eq!(machines.len(), 1);
    assert_eq!(machines[0]["name"], "Station 3");
    assert_eq!(machines[0]["online"], false);
    assert_eq!(machines[0]["resolve"], Value::Null);

    // Control channel: hello, welcome, heartbeat.
    let endpoint = agent_endpoint(machine.clone(), None).await;
    let (connection, mut send, _recv, welcome) = say_hello(&endpoint, harness.direct_addr()).await;
    assert_eq!(
        welcome,
        ServerMessage::Welcome {
            backups: true,
            erasures: true,
            machine_id: enrolled.machine_id,
            heartbeat_secs: 300,
            packages: true,
            services: true,
            tunnel: false,
            collaborators: true,
            discovery: Vec::new(),
            person: Some("editor".to_owned()),
        }
    );
    let online = wait_online(&harness, &cookie, true).await;
    assert_eq!(online["resolve"]["version"], "21.1");

    // The first page of the admin knows its disk, through a connection to
    // the database of its own.
    let path = "/api/v1/admin/safety";
    let (status, _, _) = harness.call(Method::GET, path, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, safety) = harness.call(Method::GET, path, None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK, "{safety}");
    assert_eq!(safety["machines"][0]["storage"]["available"], 5);
    assert_eq!(safety["machines"][0]["low"], true);
    assert_eq!(safety["machines"][0]["silent"], false);
    assert_eq!(
        (&safety["total"]["files"], &safety["next"]),
        (&0.into(), &Value::Null)
    );
    let path = "/api/v1/admin/traffic";
    let (status, _, months) = harness.call(Method::GET, path, None, Some(&cookie)).await;
    assert_eq!((status, months), (StatusCode::OK, serde_json::json!([])));

    assert_eq!(online["hostname"], "station-3.local");
    assert_eq!(online["last_seen_at"], START);

    harness.advance(300);
    control::write_frame(&mut send, &AgentMessage::Heartbeat)
        .await
        .unwrap();
    control::write_frame(
        &mut send,
        &AgentMessage::Report {
            inventory: inventory("21.2"),
        },
    )
    .await
    .unwrap();
    for _ in 0..100 {
        let machines = harness.machines(&cookie).await;
        if machines[0]["resolve"]["version"] == "21.2" {
            assert_eq!(machines[0]["last_seen_at"], START + 300);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        harness.machines(&cookie).await[0]["resolve"]["version"],
        "21.2"
    );

    // Revocation cuts the connection at once, and the machine can no longer
    // come back.
    let path = format!("/api/v1/admin/machines/{}/revoke", enrolled.machine_id);
    let (status, _, _) = harness.call(Method::POST, &path, None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(close_code(&connection).await, u64::from(close::REVOKED));
    let revoked = wait_online(&harness, &cookie, false).await;
    assert_eq!(revoked["revoked_at"], START + 300);

    let again = endpoint
        .connect(harness.direct_addr(), control::ALPN)
        .await
        .unwrap();
    assert_eq!(close_code(&again).await, u64::from(close::UNKNOWN_MACHINE));

    endpoint.close().await;
    harness.server.shutdown().await.unwrap();
}

/// A link to the page only while the page is there, and never for a depot,
/// whose link is pasted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_invitation_links_to_the_page_once_it_answers() {
    let there = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let shown = there.clone();
    let page = axum::Router::new().route(
        "/Banc/",
        axum::routing::get(move || {
            let there = shown.load(Ordering::SeqCst);
            async move {
                if there {
                    (
                        StatusCode::OK,
                        r#"<meta name="banc-invitation" content="1" />"#,
                    )
                } else {
                    (StatusCode::NOT_FOUND, "")
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let page_url = format!("http://{}/Banc/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, page).await });

    let harness = Harness::start_with(false, &format!("invite_page = '{page_url}'")).await;
    let cookie = harness.first_admin().await;
    let admin = SecretKey::generate();
    harness.register_admin_key(&cookie, &admin).await;
    for (answers, role, start, missing) in [
        (false, "workstation", "banc://join?", true),
        (true, "workstation", page_url.as_str(), false),
        (true, "render", page_url.as_str(), false),
        (true, "depot", "banc://join?", false),
    ] {
        there.store(answers, Ordering::SeqCst);
        let body = json!({ "user_name": "Léa", "person_role": "editor", "machine_role": role });
        let path = "/api/v1/admin/invites";
        let (status, _, json) = harness
            .call(Method::POST, path, Some(body), Some(&cookie))
            .await;
        assert_eq!(status, StatusCode::OK, "{json}");
        let link = json["link"].as_str().unwrap();
        assert!(link.starts_with(start), "{role}: {link}");
        assert_eq!(json["page_missing"], missing, "{role}");
        let (server, key) = (json["server"].as_str(), json["key"].as_str());
        let by_hand = Invite::from_server_and_key(server.unwrap(), key.unwrap()).unwrap();
        assert_eq!(Invite::parse_link(link), Ok(by_hand));
    }
    harness.server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unknown_machine_refused_on_the_control_channel() {
    let harness = Harness::start(false).await;
    let endpoint = agent_endpoint(SecretKey::generate(), None).await;
    let connection = endpoint
        .connect(harness.direct_addr(), control::ALPN)
        .await
        .unwrap();
    assert_eq!(
        close_code(&connection).await,
        u64::from(close::UNKNOWN_MACHINE)
    );
    endpoint.close().await;
    harness.server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn protocol_errors_close_the_connection() {
    let harness = Harness::start(false).await;
    let machine = SecretKey::generate();
    harness.enrolled(&machine).await;
    let endpoint = agent_endpoint(machine, None).await;

    // A heartbeat before the hello.
    let connection = endpoint
        .connect(harness.direct_addr(), control::ALPN)
        .await
        .unwrap();
    let (mut send, _recv) = connection.open_bi().await.unwrap();
    control::write_frame(&mut send, &AgentMessage::Heartbeat)
        .await
        .unwrap();
    assert_eq!(close_code(&connection).await, u64::from(close::PROTOCOL));

    // A second hello.
    let (connection, mut send, _recv, _) = say_hello(&endpoint, harness.direct_addr()).await;
    let hello = AgentMessage::Hello {
        numbered_folders: true,
        agent_version: "0.1.0".to_owned(),
        inventory: Inventory::default(),
    };
    control::write_frame(&mut send, &hello).await.unwrap();
    assert_eq!(close_code(&connection).await, u64::from(close::PROTOCOL));

    endpoint.close().await;
    harness.server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn relay_serves_the_team_only() {
    let harness = Harness::start(true).await;
    let relay_addr = harness.server.relay_addr.unwrap();
    let relay_url: RelayUrl = format!("http://{relay_addr}").parse().unwrap();

    // A stranger is turned away by the relay itself.
    let stranger = agent_endpoint(SecretKey::generate(), Some(relay_url.clone())).await;
    let mut denied = None;
    for _ in 0..200 {
        let status = stranger.home_relay_status().get();
        denied = status
            .iter()
            .find_map(|relay| relay.auth_denied_reason().map(str::to_owned));
        if denied.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(denied.as_deref(), Some("not a member of this team"));
    stranger.close().await;

    // An enrolled machine reaches the server through the relay alone.
    let machine = SecretKey::generate();
    harness.enrolled(&machine).await;
    let endpoint = agent_endpoint(machine, Some(relay_url.clone())).await;
    let by_relay = EndpointAddr::new(harness.server.endpoint_id).with_relay_url(relay_url);
    let (_connection, _send, _recv, welcome) = say_hello(&endpoint, by_relay).await;
    assert!(matches!(welcome, ServerMessage::Welcome { .. }));

    endpoint.close().await;
    harness.server.shutdown().await.unwrap();
}

/// It must send to each of them before they learn its address: see
/// `dev/direct-links.sh`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_has_the_other_relayed_machines_call_too() {
    // A service without an address: the discovery is on, and asks nobody.
    let harness = Harness::start_asking(true, "nobody.invalid").await;
    let relay_addr = harness.server.relay_addr.unwrap();
    let relay_url: RelayUrl = format!("http://{relay_addr}").parse().unwrap();
    let server = EndpointAddr::new(harness.server.endpoint_id).with_relay_url(relay_url.clone());
    let mut machines = Vec::new();
    let keys = [SecretKey::generate(), SecretKey::generate()];
    let (cookie, _) = harness.enrolled(&keys[0]).await;
    let invite = harness.invite(&cookie).await;
    let (status, _) = harness.enroll(&invite, &keys[1]).await;
    assert_eq!(status, StatusCode::OK);
    for machine in keys {
        let endpoint = Endpoint::builder(presets::Minimal)
            .secret_key(machine)
            .relay_mode(RelayMode::Custom(RelayMap::from(relay_url.clone())))
            // Never a direct path.
            .clear_ip_transports()
            .bind()
            .await
            .unwrap();
        let streams = say_hello(&endpoint, server.clone()).await;
        machines.push((endpoint, streams));
    }
    let calling = banc_proto::services::Request::Calling;
    assert!(matches!(
        rpc(&machines[0].1 .0, &calling).await,
        banc_proto::services::Reply::Ok
    ));
    let (_, (_, _, notices, _)) = &mut machines[1];
    let wanted = async {
        loop {
            let notice = control::read_frame::<_, ServerMessage>(notices).await;
            if matches!(notice.unwrap().unwrap(), ServerMessage::CallsWanted) {
                return;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), wanted)
        .await
        .unwrap();
    harness.server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn admin_api_needs_a_session() {
    let harness = Harness::start(false).await;
    for (method, path) in [
        (Method::GET, "/api/v1/admin/me"),
        (Method::GET, "/api/v1/admin/server"),
        (Method::GET, "/api/v1/admin/machines"),
        (Method::GET, "/api/v1/admin/invites"),
        (Method::GET, "/api/v1/admin/admin-key"),
        (Method::POST, "/api/v1/admin/machines/1/revoke"),
    ] {
        let (status, _, json) = harness.call(method, path, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(json["error"], "unauthorized");
        let (status, _, _) = harness
            .call(Method::GET, path, None, Some("banc_session=AAAA"))
            .await;
        assert!(status == StatusCode::UNAUTHORIZED || status == StatusCode::METHOD_NOT_ALLOWED);
    }

    // Setup: wrong token, weak password, then a second attempt once done.
    let body = json!({ "token": "nope", "name": "jules", "password": PASSWORD });
    let (status, _, json) = harness
        .call(Method::POST, "/api/v1/admin/setup", Some(body), None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(json["error"], "bad_setup_token");
    let token = std::fs::read_to_string(harness.data_dir.join("setup-token")).unwrap();
    let body = json!({ "token": token.trim(), "name": "jules", "password": "short" });
    let (status, _, json) = harness
        .call(Method::POST, "/api/v1/admin/setup", Some(body), None)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(json["error"], "weak_password");
    harness.first_admin().await;
    let body = json!({ "token": token.trim(), "name": "paul", "password": PASSWORD });
    let (status, _, _) = harness
        .call(Method::POST, "/api/v1/admin/setup", Some(body), None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Login.
    let body = json!({ "name": "jules", "password": "wrong password!" });
    let (status, cookie, json) = harness
        .call(Method::POST, "/api/v1/admin/login", Some(body), None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(json["error"], "bad_credentials");
    assert!(cookie.is_none());
    let body = json!({ "name": "nobody", "password": PASSWORD });
    let (status, _, _) = harness
        .call(Method::POST, "/api/v1/admin/login", Some(body), None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let body = json!({ "name": "jules", "password": PASSWORD });
    let (status, set_cookie, _) = harness
        .call(Method::POST, "/api/v1/admin/login", Some(body), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let set_cookie = set_cookie.unwrap();
    assert!(set_cookie.contains("HttpOnly"), "{set_cookie}");
    assert!(set_cookie.contains("SameSite=Strict"), "{set_cookie}");
    let cookie = cookie_pair(&set_cookie);
    let (status, _, json) = harness
        .call(Method::GET, "/api/v1/admin/me", None, Some(&cookie))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["name"], "jules");
    let (status, _, json) = harness
        .call(Method::GET, "/api/v1/admin/server", None, Some(&cookie))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["version"], banc_proto::VERSION);
    // A build made by hand has no date, and says so.
    assert!(json.as_object().unwrap().contains_key("built_at"));

    // The session expires after 12 hours.
    harness.advance(12 * 3600);
    let (status, _, _) = harness
        .call(Method::GET, "/api/v1/admin/me", None, Some(&cookie))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Logout ends the session.
    let body = json!({ "name": "jules", "password": PASSWORD });
    let (_, set_cookie, _) = harness
        .call(Method::POST, "/api/v1/admin/login", Some(body), None)
        .await;
    let cookie = cookie_pair(&set_cookie.unwrap());
    let (status, _, _) = harness
        .call(Method::POST, "/api/v1/admin/logout", None, Some(&cookie))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = harness
        .call(Method::GET, "/api/v1/admin/me", None, Some(&cookie))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    harness.server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn forgotten_password_is_reset_next_to_the_running_server() {
    let harness = Harness::start(false).await;
    let cookie = harness.first_admin().await;

    let database = harness.data_dir.join("banc.sqlite");
    let login = banc_server::recovery::reset_password(&database, None, START).unwrap();
    assert_eq!(login.name, "jules");

    // The open session is closed.
    let (status, _, _) = harness
        .call(Method::GET, "/api/v1/admin/me", None, Some(&cookie))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    for (password, expected) in [
        (PASSWORD, StatusCode::UNAUTHORIZED),
        (login.password.as_str(), StatusCode::OK),
    ] {
        let body = json!({ "name": "jules", "password": password });
        let (status, _, _) = harness
            .call(Method::POST, "/api/v1/admin/login", Some(body), None)
            .await;
        assert_eq!(status, expected);
    }

    harness.server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn admin_key_rules() {
    let harness = Harness::start(false).await;
    let cookie = harness.first_admin().await;

    // No invitation without an admin key.
    let body = json!({ "user_name": "Léa", "person_role": "editor" });
    let (status, _, json) = harness
        .call(
            Method::POST,
            "/api/v1/admin/invites",
            Some(body),
            Some(&cookie),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(json["error"], "admin_key_missing");

    // A registration signed by another key is refused.
    let mut forged = AdminKeyRegistration::signed(&SecretKey::generate());
    forged.public_key = SecretKey::generate().public();
    let body = serde_json::to_value(forged).unwrap();
    let (status, _, json) = harness
        .call(
            Method::PUT,
            "/api/v1/admin/admin-key",
            Some(body),
            Some(&cookie),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(json["error"], "bad_signature");

    let first = SecretKey::generate();
    harness.register_admin_key(&cookie, &first).await;
    // Registering the same key again changes nothing.
    harness.register_admin_key(&cookie, &first).await;
    let invite = harness.invite(&cookie).await;

    // Replacing it needs an explicit request, and makes pending invitations
    // obsolete.
    let second = SecretKey::generate();
    let body = serde_json::to_value(AdminKeyRegistration::signed(&second)).unwrap();
    let (status, _, json) = harness
        .call(
            Method::PUT,
            "/api/v1/admin/admin-key",
            Some(body.clone()),
            Some(&cookie),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(json["error"], "admin_key_exists");
    let mut replace = body;
    replace["replace"] = json!(true);
    let (status, _, json) = harness
        .call(
            Method::PUT,
            "/api/v1/admin/admin-key",
            Some(replace),
            Some(&cookie),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{json}");

    let (status, json) = harness.enroll(&invite, &SecretKey::generate()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(json["error"], "invite_obsolete");
    let (_, _, invites) = harness
        .call(Method::GET, "/api/v1/admin/invites", None, Some(&cookie))
        .await;
    assert_eq!(invites[0]["status"], "obsolete");

    harness.server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn enrollment_refusals() {
    let harness = Harness::start(false).await;
    let cookie = harness.first_admin().await;
    harness
        .register_admin_key(&cookie, &SecretKey::generate())
        .await;

    // Signed by another key than the one it enrolls.
    let invite = harness.invite(&cookie).await;
    let mut request = EnrollRequest::signed(
        &SecretKey::generate(),
        invite.token,
        "Station".to_owned(),
        Os::Linux,
        "x86_64".to_owned(),
        "0.1.0".to_owned(),
    );
    request.machine_key = SecretKey::generate().public();
    let body = serde_json::to_value(request).unwrap();
    let (status, _, json) = harness
        .call(Method::POST, ENROLL_PATH, Some(body), None)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(json["error"], "bad_signature");

    // Malformed JSON.
    let (status, _, json) = harness
        .call(Method::POST, ENROLL_PATH, Some(json!({ "token": 1 })), None)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(json["error"], "bad_request");

    // Revoked, then expired invitations.
    let (_, _, invites) = harness
        .call(Method::GET, "/api/v1/admin/invites", None, Some(&cookie))
        .await;
    let id = invites[0]["id"].as_i64().unwrap();
    let path = format!("/api/v1/admin/invites/{id}/revoke");
    let (status, _, _) = harness.call(Method::POST, &path, None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, json) = harness.enroll(&invite, &SecretKey::generate()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(json["error"], "invite_revoked");

    let invite = harness.invite(&cookie).await;
    harness.advance(7 * 24 * 3600);
    let (status, json) = harness.enroll(&invite, &SecretKey::generate()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(json["error"], "invite_expired");

    harness.server.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_key_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let text = format!(
        "data_dir = '{}'\npublic_url = \"http://localhost:8080\"\n\
         [http]\nlisten = \"127.0.0.1:0\"\n[iroh]\naddress_discovery = \"off\"\nlisten = \"127.0.0.1:0\"\n\
         [relay]\nenabled = false\n",
        dir.path().join("data").display()
    );
    let config = Config::parse(&text, dir.path()).unwrap();
    let first = server::start(&config, Arc::new(|| START)).await.unwrap();
    let id = first.endpoint_id;
    first.shutdown().await.unwrap();
    let second = server::start(&config, Arc::new(|| START)).await.unwrap();
    assert_eq!(second.endpoint_id, id);
    second.shutdown().await.unwrap();
}

async fn rpc(
    connection: &iroh::endpoint::Connection,
    request: &banc_proto::services::Request,
) -> banc_proto::services::Reply {
    let (mut send, mut recv) = connection.open_bi().await.unwrap();
    control::write_frame(&mut send, request).await.unwrap();
    send.finish().unwrap();
    control::read_frame(&mut recv).await.unwrap().unwrap()
}

#[tokio::test]
async fn diagnostics_are_authenticated_bounded_and_safe_to_share() {
    use banc_proto::diagnostics::{Component, Event, BATCH};
    use banc_proto::services::{Reply, Request as Service};

    let harness = Harness::start(false).await;
    let machine = SecretKey::generate();
    let (cookie, enrolled) = harness.enrolled(&machine).await;
    let endpoint = agent_endpoint(machine, None).await;
    let (connection, _send, _recv, _) = say_hello(&endpoint, harness.direct_addr()).await;
    let event: Event = serde_json::from_value(json!({
        "component":"agent", "level":"error", "code":"package_failed", "fault":"hash_mismatch",
        "build":[1,2,3], "line":8, "at_ms":12345, "run":12, "seq":1, "dropped":0
    }))
    .unwrap();
    let mut invalid = serde_json::to_value(event).unwrap();
    invalid["message"] = json!("private");
    assert!(serde_json::from_value::<Event>(invalid).is_err());
    let batch = Service::Diagnostics {
        events: vec![event, event],
    };
    assert!(matches!(rpc(&connection, &batch).await, Reply::Ok));
    // With the discovery off as with it on: the machine does not know.
    let calling = banc_proto::services::Request::Calling;
    assert!(matches!(rpc(&connection, &calling).await, Reply::Ok));
    for events in [
        vec![Event {
            component: Component::Server,
            ..event
        }],
        vec![event; BATCH + 1],
    ] {
        tokio::time::sleep(Duration::from_millis(270)).await;
        assert!(matches!(
            rpc(&connection, &Service::Diagnostics { events }).await,
            Reply::Refused
        ));
    }

    let path = "/api/v1/admin/diagnostics?export=true";
    assert_eq!(
        harness.call(Method::GET, path, None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, _, data) = harness.call(Method::GET, path, None, Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK, "{data}");
    assert_eq!(data["events"].as_array().unwrap().len(), 1);
    let row = &data["events"][0];
    assert_eq!(row["machine_id"], enrolled.machine_id);
    assert_eq!(row["received_at"], START);
    assert_eq!(row["fault"], "hash_mismatch");
    assert_eq!(data["machines"][0]["resolve"], "21.1");
    let offline =
        banc_server::diagnostics::export(&harness.data_dir.join("banc.sqlite"), START).unwrap();
    let offline = serde_json::to_value(offline).unwrap();
    assert_eq!(offline["events"], data["events"]);
    assert_eq!(offline["machines"][0]["online"], Value::Null);
    let text = data.to_string();
    for private in [
        "Station 3",
        "station-3.local",
        "Léa",
        &endpoint.id().to_string(),
        &cookie,
    ] {
        assert!(!text.contains(private), "{text}");
    }
    for filter in [
        "machine_id=999",
        "component=server",
        "level=debug",
        "before=1",
    ] {
        let path = format!("/api/v1/admin/diagnostics?{filter}");
        let (_, _, result) = harness.call(Method::GET, &path, None, Some(&cookie)).await;
        assert_eq!(result["events"], json!([]));
    }
    harness.advance(15 * 86400);
    let journal =
        banc_server::diagnostics::read(&harness.server.state, &Default::default()).unwrap();
    assert!(journal.events.is_empty());
    endpoint.close().await;
    harness.server.shutdown().await.unwrap();
}

#[tokio::test]
async fn web_interface_diagnostics_require_an_admin_and_refuse_free_text() {
    let harness = Harness::start(false).await;
    let cookie = harness.first_admin().await;
    let path = "/api/v1/admin/diagnostics";
    let issue = json!({"rejection":false, "line":8, "column":1});
    let post = |body, session| harness.call(Method::POST, path, Some(body), session);
    assert_eq!(post(issue.clone(), None).await.0, StatusCode::UNAUTHORIZED);
    let mut invalid = issue.clone();
    invalid["message"] = json!("private");
    assert_eq!(
        post(invalid, Some(&cookie)).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(post(issue, Some(&cookie)).await.0, StatusCode::NO_CONTENT);
    harness.server.shutdown().await.unwrap();
}

#[tokio::test]
async fn catalog_only_authorizes_active_peers_for_an_announced_hash() {
    use banc_proto::hash::Hash;
    use banc_proto::services::{Reply, Request as Service};
    let harness = Harness::start(false).await;
    let secret = SecretKey::generate();
    let (cookie, _) = harness.enrolled(&secret).await;
    let author = agent_endpoint(secret, None).await;
    let (connection, _send, _recv, _) = say_hello(&author, harness.direct_addr()).await;
    let hash = Hash::of(b"data");
    let peer = SecretKey::generate();
    let check = Service::Authorize {
        peer: peer.public(),
        hash,
    };
    assert!(matches!(
        rpc(
            &connection,
            &Service::Missing {
                after: 0,
                light: false
            }
        )
        .await,
        Reply::Refused
    ));
    assert!(matches!(
        rpc(&connection, &Service::Announce { hash, size: 0 }).await,
        Reply::Refused
    ));
    assert!(matches!(
        rpc(&connection, &Service::Announce { hash, size: 4 }).await,
        Reply::Ok
    ));
    assert!(matches!(
        rpc(&connection, &Service::Announce { hash, size: 9 }).await,
        Reply::Refused
    ));
    assert!(matches!(rpc(&connection, &check).await, Reply::Refused));
    let invite = harness.invite(&cookie).await;
    let (_, info) = harness.enroll(&invite, &peer).await;
    let reader = agent_endpoint(peer, None).await;
    let (_reader_conn, _send2, _recv2, _) = say_hello(&reader, harness.direct_addr()).await;
    assert!(matches!(rpc(&connection, &check).await, Reply::Ok));
    let other = Service::Authorize {
        peer: reader.id(),
        hash: Hash::of(b"other"),
    };
    assert!(matches!(rpc(&connection, &other).await, Reply::Refused));
    let revoke = format!("/api/v1/admin/machines/{}/revoke", info["machine_id"]);
    assert_eq!(
        harness
            .call(Method::POST, &revoke, None, Some(&cookie))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert!(matches!(rpc(&connection, &check).await, Reply::Refused));
    author.close().await;
    reader.close().await;
    harness.server.shutdown().await.unwrap();
}

mod versions {
    use banc_proto::hash::Hash;
    use banc_proto::project::{Reply, Request as Ask, Version};
    use banc_proto::services::{Reply as Answer, Request as Service};
    use iroh::endpoint::{Connection, RecvStream, SendStream};

    use super::*;

    /// A connected workstation. The streams keep its session open.
    struct Station {
        endpoint: Endpoint,
        connection: Connection,
        _streams: (SendStream, RecvStream),
    }

    impl Station {
        async fn connect(harness: &Harness, secret: &SecretKey) -> Self {
            let endpoint = agent_endpoint(secret.clone(), None).await;
            let (connection, send, recv, _) = say_hello(&endpoint, harness.direct_addr()).await;
            Self {
                endpoint,
                connection,
                _streams: (send, recv),
            }
        }

        async fn ask(&self, request: Ask) -> Reply {
            match rpc(&self.connection, &Service::Project { request }).await {
                Answer::Project { reply } => reply,
                other => panic!("project reply expected: {other:?}"),
            }
        }

        async fn announce(&self, content: &[u8]) -> Hash {
            let hash = Hash::of(content);
            let size = content.len() as u64;
            let answer = rpc(&self.connection, &Service::Announce { hash, size }).await;
            assert!(matches!(answer, Answer::Ok));
            hash
        }

        async fn publish(&self, project: i64, hash: Hash, base: Option<u32>) -> Version {
            let comment = "Montage".to_owned();
            let request = Ask::PublishVersion {
                project,
                hash,
                base,
                comment,
            };
            match self.ask(request).await {
                Reply::Published { version } => version,
                other => panic!("version expected: {other:?}"),
            }
        }

        async fn versions(&self, project: i64) -> Vec<Version> {
            let before = None;
            match self.ask(Ask::Versions { project, before }).await {
                Reply::Versions { versions } => versions,
                other => panic!("versions expected: {other:?}"),
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn versions_survive_races_a_restart_and_a_revocation() {
        let harness = Harness::start(false).await;
        let (one, two) = (SecretKey::generate(), SecretKey::generate());
        let (cookie, _) = harness.enrolled(&one).await;
        let invite = harness.invite(&cookie).await;
        let (status, info) = harness.enroll(&invite, &two).await;
        assert_eq!(status, StatusCode::OK);
        let first = Station::connect(&harness, &one).await;
        let second = Station::connect(&harness, &two).await;
        let name = "Film".to_owned();
        let Reply::Created { project } = first
            .ask(Ask::Create {
                name,
                template: None,
                layout: Default::default(),
            })
            .await
        else {
            panic!("project expected");
        };
        let film = project.id;

        // Two workstations publish at the same time, from the same version.
        let mut kept = Vec::new();
        for round in 0..5u8 {
            let base = kept.last().map(|version: &Version| version.number);
            let ours = first.announce(&[round, 1]).await;
            let theirs = second.announce(&[round, 2]).await;
            let (a, b) = tokio::join!(
                first.publish(film, ours, base),
                second.publish(film, theirs, base),
            );
            assert_eq!((a.hash, a.base, b.hash, b.base), (ours, base, theirs, base));
            kept.extend([a, b]);
            kept.sort_by_key(|version| version.number);
        }
        let numbers: Vec<u32> = kept.iter().map(|version| version.number).collect();
        assert_eq!(numbers, (1..=10).collect::<Vec<_>>());
        kept.reverse();
        assert_eq!(first.versions(film).await, kept);
        first.endpoint.close().await;
        second.endpoint.close().await;

        let harness = harness.restart().await;
        let first = Station::connect(&harness, &one).await;
        let second = Station::connect(&harness, &two).await;
        assert_eq!(first.versions(film).await, kept);
        // Published before the restart, asked again after it.
        let last = kept
            .iter()
            .find(|version| version.hash == Hash::of(&[4, 2]));
        let last = last.unwrap();
        assert_eq!(&second.publish(film, last.hash, last.base).await, last);
        let next = first.announce(b"next").await;
        assert_eq!(first.publish(film, next, Some(10)).await.number, 11);

        let revoke = format!("/api/v1/admin/machines/{}/revoke", info["machine_id"]);
        let (status, _, _) = harness
            .call(Method::POST, &revoke, None, Some(&cookie))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(
            close_code(&second.connection).await,
            u64::from(close::REVOKED)
        );
        assert!(second.connection.open_bi().await.is_err());
        let again = second
            .endpoint
            .connect(harness.direct_addr(), control::ALPN)
            .await
            .unwrap();
        assert_eq!(close_code(&again).await, u64::from(close::UNKNOWN_MACHINE));
        // What it published stays.
        assert_eq!(first.versions(film).await[1..], kept);

        first.endpoint.close().await;
        second.endpoint.close().await;
        harness.server.shutdown().await.unwrap();
    }

    /// Two render machines that ask at the same instant, over the network.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_render_is_announced_then_goes_to_one_machine() {
        use banc_proto::render::{Offer, Order, Reply as Given, Request as Render};

        let mut harness = Harness::start(false).await;
        let (one, two) = (SecretKey::generate(), SecretKey::generate());
        let (cookie, _) = harness.enrolled(&one).await;
        let invite = harness.invite(&cookie).await;
        harness.enroll(&invite, &two).await;
        let db = |sql: &str, harness: &Harness| {
            harness.server.state.db().execute_batch(sql).unwrap();
        };
        db("UPDATE machines SET role = 'render'", &harness);
        let first = Station::connect(&harness, &one).await;
        let name = "Film".to_owned();
        let template = None;
        let Reply::Created { project } = first
            .ask(Ask::Create {
                name,
                template,
                layout: Default::default(),
            })
            .await
        else {
            panic!("project expected");
        };
        let hash = first.announce(b"drp").await;
        first.publish(project.id, hash, None).await;
        let ask = |timeline: &str| Service::Render {
            request: Render::Ask {
                order: Order {
                    project: project.id,
                    version: 1,
                    timeline: timeline.to_owned(),
                    preset: "ProRes".to_owned(),
                    not_before: None,
                    own_only: false,
                },
            },
        };
        let next = Service::Render {
            request: Render::Next {
                offer: Offer {
                    idle: true,
                    for_others: true,
                },
            },
        };
        let mut second = Station::connect(&harness, &two).await;
        for round in 0..5 {
            let answer = rpc(&first.connection, &ask(&format!("Montage {round}"))).await;
            assert!(matches!(answer, Answer::Render { .. }), "{answer:?}");
            loop {
                let notice = control::read_frame(&mut second._streams.1).await.unwrap();
                if notice == Some(ServerMessage::RendersWaiting) {
                    break;
                }
            }
            let (a, b) = tokio::join!(
                rpc(&first.connection, &next),
                rpc(&second.connection, &next)
            );
            let taken = [a, b].into_iter().filter(|answer| {
                matches!(
                    answer,
                    Answer::Render {
                        reply: Given::Job { .. }
                    }
                )
            });
            assert_eq!(taken.count(), 1);
            db("UPDATE render_jobs SET state = 'done'", &harness);
        }

        // Both cut at once: only the machine that asks now is there.
        let answer = rpc(&first.connection, &ask("Dernier")).await;
        assert!(matches!(answer, Answer::Render { .. }));
        first.endpoint.close().await;
        second.endpoint.close().await;
        harness = harness.restart().await;
        let second = Station::connect(&harness, &two).await;
        let answer = rpc(&second.connection, &next).await;
        let Answer::Render {
            reply: Given::Job { job },
        } = answer
        else {
            panic!("{answer:?}");
        };
        assert_eq!(job.order.timeline, "Dernier");
        second.endpoint.close().await;
        harness.server.shutdown().await.unwrap();
    }

    /// What a server of today does with a request of tomorrow: no answer on
    /// that stream, and the connection goes on.
    #[tokio::test]
    async fn an_unknown_request_does_not_break_the_connection() {
        let harness = Harness::start(false).await;
        let secret = SecretKey::generate();
        harness.enrolled(&secret).await;
        let station = Station::connect(&harness, &secret).await;
        let unknown = json!({
            "type": "project", "request": { "type": "invented_later", "project": 1 }
        });
        let (mut send, mut recv) = station.connection.open_bi().await.unwrap();
        control::write_frame(&mut send, &unknown).await.unwrap();
        send.finish().unwrap();
        let answer = control::read_frame::<_, Answer>(&mut recv).await;
        assert!(!matches!(answer, Ok(Some(_))), "{answer:?}");
        let reply = station
            .ask(Ask::List {
                after: 0,
                numbered: true,
            })
            .await;
        assert!(matches!(reply, Reply::Projects { .. }));
        station.endpoint.close().await;
        harness.server.shutdown().await.unwrap();
    }
}
