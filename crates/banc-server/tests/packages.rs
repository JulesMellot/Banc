//! The package store and the publication of manifests, through the HTTP API.

#![cfg(test)]

use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use banc_proto::keys::{AdminKeyRegistration, SecretKey};
use banc_proto::machine::Os;
use banc_proto::manifest::{
    DraftRequest, Manifest, Package, PackageBuild, PackageFile, PackageKind, Place, SignedManifest,
    DRAFT_PATH, PUBLISH_PATH,
};
use banc_server::config::Config;
use banc_server::server::{self, Running};
use serde_json::{json, Value};
use tower::ServiceExt;

const UPLOADS: &str = "/api/v1/admin/packages/uploads";
const PASSWORD: &str = "correct horse battery staple";

struct Harness {
    _dir: tempfile::TempDir,
    server: Running,
    cookie: String,
    admin_key: SecretKey,
}

async fn send(
    server: &Running,
    request: axum::http::request::Builder,
    body: Body,
) -> (StatusCode, Option<String>, Value) {
    let router = banc_server::api::router(server.state.clone());
    let response = router.oneshot(request.body(body).unwrap()).await.unwrap();
    let status = response.status();
    let cookie = response.headers().get(header::SET_COOKIE).map(|value| {
        value
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned()
    });
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 22)
        .await
        .unwrap();
    (
        status,
        cookie,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

impl Harness {
    async fn start() -> Self {
        Self::start_with("").await
    }

    /// With more lines at the end of its configuration.
    async fn start_with(more: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let text = format!(
            "data_dir = '{}'\npublic_url = \"http://localhost:8080\"\n[http]\nlisten = \"127.0.0.1:0\"\n\
             [iroh]\naddress_discovery = \"off\"\nlisten = \"127.0.0.1:0\"\n[relay]\nenabled = false\n{more}",
            dir.path().join("data").display()
        );
        let config = Config::parse(&text, dir.path()).unwrap();
        let server = server::start(&config, Arc::new(|| 1_800_000_000))
            .await
            .unwrap();
        let token = read_token(dir.path());
        let request = Request::builder()
            .method(Method::POST)
            .uri("/api/v1/admin/setup")
            .header(header::CONTENT_TYPE, "application/json");
        let body = json!({ "token": token, "name": "jules", "password": PASSWORD });
        let (status, cookie, _) = send(&server, request, Body::from(body.to_string())).await;
        assert_eq!(status, StatusCode::OK);
        let mut harness = Self {
            _dir: dir,
            server,
            cookie: cookie.unwrap(),
            admin_key: SecretKey::from_bytes(&[3; 32]),
        };
        harness.register_key().await;
        harness
    }

    async fn register_key(&mut self) {
        let registration = AdminKeyRegistration::signed(&self.admin_key);
        let body = serde_json::to_value(registration).unwrap();
        let (status, _) = self
            .json(Method::PUT, "/api/v1/admin/admin-key", Some(body))
            .await;
        assert_eq!(status, StatusCode::OK);
    }

    async fn json(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::COOKIE, &self.cookie);
        let body = match body {
            Some(body) => {
                request = request.header(header::CONTENT_TYPE, "application/json");
                Body::from(body.to_string())
            }
            None => Body::empty(),
        };
        let (status, _, json) = send(&self.server, request, body).await;
        (status, json)
    }

    async fn start_upload(&self, name: &str, size: usize) -> (StatusCode, Value) {
        let body = json!({ "name": name, "size": size, "modified": 7 });
        self.json(Method::POST, UPLOADS, Some(body)).await
    }

    async fn piece(
        &self,
        id: &str,
        name: &str,
        offset: usize,
        content: &'static [u8],
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(Method::PUT)
            .uri(format!("{UPLOADS}/{id}?offset={offset}&name={name}"))
            .header(header::COOKIE, &self.cookie)
            .header(header::CONTENT_TYPE, "application/octet-stream");
        let (status, _, json) = send(&self.server, request, Body::from(content)).await;
        (status, json)
    }

    /// In two pieces, as the web admin sends a large file.
    async fn upload(&self, name: &str, content: &'static [u8]) -> (StatusCode, Value) {
        let (status, started) = self.start_upload(name, content.len()).await;
        if status != StatusCode::OK || !started["file"].is_null() {
            return (status, started["file"].clone());
        }
        let id = started["id"].as_str().unwrap();
        let (first, rest) = content.split_at(content.len() / 2);
        let (status, sent) = self.piece(id, name, 0, first).await;
        assert_eq!(status, StatusCode::OK, "{sent}");
        assert_eq!(sent["received"], first.len());
        let (status, sent) = self.piece(id, name, first.len(), rest).await;
        (status, sent["file"].clone())
    }

    async fn stored_file(&self) -> PackageFile {
        let (status, row) = self.upload("Team.cube", b"lut").await;
        assert_eq!(status, StatusCode::OK, "{row}");
        PackageFile {
            blake3: row["blake3"].as_str().unwrap().to_owned(),
            size: row["size"].as_u64().unwrap(),
            name: "Team.cube".to_owned(),
        }
    }

    async fn publish(&self, signed: &SignedManifest) -> (StatusCode, Value) {
        let body = serde_json::to_value(signed).unwrap();
        self.json(Method::POST, "/api/v1/admin/manifest", Some(body))
            .await
    }
}

fn read_token(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("data/setup-token"))
        .unwrap()
        .trim()
        .to_owned()
}

fn lut(file: PackageFile) -> Package {
    Package {
        id: "team-lut".to_owned(),
        version: "1.0".to_owned(),
        required: true,
        builds: vec![PackageBuild {
            os: Os::Macos,
            arch: None,
            kind: PackageKind::Copy,
            file: Some(file),
            place: Some(Place::Lut),
            args: Vec::new(),
            instructions: None,
            detect: Vec::new(),
        }],
    }
}

fn manifest(version: u64, packages: Vec<Package>) -> Manifest {
    Manifest {
        version,
        resolve: None,
        resolve_next: None,
        packages,
        limits: banc_proto::manifest::Limits::default(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_uploaded_file_is_kept_under_its_hash() {
    let harness = Harness::start().await;
    let file = harness.stored_file().await;
    assert_eq!(file.blake3, blake3::hash(b"lut").to_hex().as_str());
    let stored = harness.server.state.packages_dir.join(&file.blake3);
    assert_eq!(std::fs::read(stored).unwrap(), b"lut");

    let (status, files) = harness
        .json(Method::GET, "/api/v1/admin/packages/files", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(files[0]["name"], "Team.cube");

    // The same content again keeps one line.
    harness.stored_file().await;
    let (_, files) = harness
        .json(Method::GET, "/api/v1/admin/packages/files", None)
        .await;
    assert_eq!(files.as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_needs_a_session_a_binary_body_and_a_plain_name() {
    let harness = Harness::start().await;
    let (_, started) = harness.start_upload("a.cube", 1).await;
    let id = started["id"].as_str().unwrap();
    let path = &format!("{UPLOADS}/{id}?offset=0&name=a.cube");

    let anonymous = Request::builder()
        .method(Method::PUT)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/octet-stream");
    let (status, _, _) = send(&harness.server, anonymous, Body::from("x")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let form = Request::builder()
        .method(Method::PUT)
        .uri(path)
        .header(header::COOKIE, &harness.cookie)
        .header(header::CONTENT_TYPE, "text/plain");
    let (status, _, _) = send(&harness.server, form, Body::from("x")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, body) = harness.start_upload("../../evil", 1).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "bad_file_name");
    let (status, _) = harness.piece(id, "..%2Fevil", 0, b"x").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_says_what_is_wrong_and_carries_on() {
    let harness = Harness::start().await;
    for (size, expected) in [
        (0, StatusCode::BAD_REQUEST),
        (usize::MAX / 2, StatusCode::PAYLOAD_TOO_LARGE),
    ] {
        assert_eq!(harness.start_upload("a.zip", size).await.0, expected);
    }
    let (_, started) = harness.start_upload("a.zip", 5).await;
    let id = started["id"].as_str().unwrap();
    assert_eq!(
        harness.piece(id, "a.zip", 0, b"he").await.1["received"],
        2,
        "the first piece"
    );
    let (status, body) = harness.piece(id, "a.zip", 0, b"he").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "upload_elsewhere");
    let (status, body) = harness.piece("nothing", "a.zip", 0, b"he").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "upload_unknown");

    let (_, again) = harness.start_upload("a.zip", 5).await;
    assert_eq!(
        (again["id"].as_str(), &again["received"]),
        (Some(id), &json!(2))
    );
    let (_, whole) = harness.piece(id, "a.zip", 2, b"llo").await;
    assert_eq!(whole["file"]["size"], 5);
    let (_, missed) = harness.start_upload("a.zip", 5).await;
    assert_eq!(missed["file"], whole["file"], "the last answer was lost");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_is_deleted_once_no_manifest_uses_it() {
    let harness = Harness::start().await;
    let file = harness.stored_file().await;
    let path = format!("/api/v1/admin/packages/files/{}", file.blake3);
    let stored = harness.server.state.packages_dir.join(&file.blake3);
    let installer = json!({
        "version": "21.1",
        "builds": [{ "os": "linux", "kind": "run", "args": ["-i"], "file": {
            "blake3": file.blake3, "size": file.size, "name": "Resolve.run"
        }}],
    });
    let draft = "/api/v1/admin/manifest/draft";
    let (status, body) = harness
        .json(Method::PUT, draft, Some(json!({ "resolve": installer })))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, body) = harness.json(Method::DELETE, &path, None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "package_file_used");
    assert!(stored.exists());

    let (_, _) = harness.json(Method::PUT, draft, Some(json!({}))).await;
    let (status, _) = harness.json(Method::DELETE, &path, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!stored.exists());

    let mut wanted = manifest(1, vec![]);
    wanted.resolve = Some(serde_json::from_value(installer).unwrap());
    let signed = SignedManifest::sign(&harness.admin_key, &wanted).unwrap();
    let (status, body) = harness.publish(&signed).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "package_file_missing");

    // The same file, sent again after its deletion.
    harness.stored_file().await;
    assert!(stored.exists());
    assert_eq!(harness.publish(&signed).await.0, StatusCode::NO_CONTENT);
    let (_, _) = harness.json(Method::PUT, draft, Some(json!({}))).await;
    let (status, _) = harness.json(Method::DELETE, &path, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "still published");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_draft_is_checked_while_editing() {
    let harness = Harness::start().await;
    let path = "/api/v1/admin/manifest/draft";

    let unknown = PackageFile {
        blake3: "ab".repeat(32),
        size: 3,
        name: "Team.cube".to_owned(),
    };
    let draft = json!({ "packages": [lut(unknown)] });
    let (status, body) = harness.json(Method::PUT, path, Some(draft)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "package_file_missing");

    let mut bad = lut(harness.stored_file().await);
    bad.id = "Not Valid".to_owned();
    let (status, body) = harness
        .json(Method::PUT, path, Some(json!({ "packages": [bad] })))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "bad_manifest");

    let mut good = json!(lut(harness.stored_file().await));
    for rule in [
        json!({ "type": "command", "run": ["x"] }),
        json!({ "type": "file_exists", "path": "../x" }),
        json!({ "type": "registry", "key": "SOFTWARE\\X", "value": "V", "version": "1" }),
    ] {
        let mut bad = good.clone();
        bad["builds"][0]["detect"] = json!([rule]);
        let (status, body) = harness
            .json(Method::PUT, path, Some(json!({ "packages": [bad] })))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{rule}");
        assert_eq!(body["error"], "bad_manifest");
    }

    let rules = json!([{ "type": "file_exists", "path": "/Library/Team.cube" }]);
    good["builds"][0]["detect"] = rules.clone();
    let (status, _) = harness
        .json(Method::PUT, path, Some(json!({ "packages": [good] })))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (_, view) = harness
        .json(Method::GET, "/api/v1/admin/manifest", None)
        .await;
    assert_eq!(view["changed"], true);
    assert_eq!(view["next_version"], 1);
    assert_eq!(view["draft"]["packages"][0]["id"], "team-lut");
    let build = &view["draft"]["packages"][0]["builds"][0];
    assert_eq!(build["detect"], rules, "what the admin will read and sign");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_admin_key_can_publish() {
    let harness = Harness::start().await;
    let file = harness.stored_file().await;
    let wanted = manifest(1, vec![lut(file)]);

    let forged = SignedManifest::sign(&SecretKey::from_bytes(&[9; 32]), &wanted).unwrap();
    let (status, body) = harness.publish(&forged).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "bad_signature");

    let mut changed = SignedManifest::sign(&harness.admin_key, &wanted).unwrap();
    changed.payload = changed.payload.replace("team-lut", "evil-lut");
    let (status, _) = harness.publish(&changed).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (_, view) = harness
        .json(Method::GET, "/api/v1/admin/manifest", None)
        .await;
    assert_eq!(view["published"], Value::Null);

    let signed = SignedManifest::sign(&harness.admin_key, &wanted).unwrap();
    let (status, _) = harness.publish(&signed).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(*harness.server.state.manifest_version.borrow(), 1);

    let (_, view) = harness
        .json(Method::GET, "/api/v1/admin/manifest", None)
        .await;
    assert_eq!(view["published"]["version"], 1);
    assert_eq!(view["next_version"], 2);
    assert_eq!(view["changed"], false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn versions_follow_each_other_and_files_must_be_stored() {
    let harness = Harness::start().await;
    let file = harness.stored_file().await;

    let skipped = SignedManifest::sign(&harness.admin_key, &manifest(5, vec![])).unwrap();
    let (status, body) = harness.publish(&skipped).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "manifest_stale");

    let first = SignedManifest::sign(&harness.admin_key, &manifest(1, vec![])).unwrap();
    assert_eq!(harness.publish(&first).await.0, StatusCode::NO_CONTENT);
    let (status, _) = harness.publish(&first).await;
    assert_eq!(status, StatusCode::CONFLICT, "the same version again");

    let missing = PackageFile {
        blake3: "cd".repeat(32),
        ..file
    };
    let unknown =
        SignedManifest::sign(&harness.admin_key, &manifest(2, vec![lut(missing)])).unwrap();
    let (status, body) = harness.publish(&unknown).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "package_file_missing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_application_needs_only_the_admin_key() {
    let harness = Harness::start().await;
    let file = harness.stored_file().await;
    let draft = json!({ "packages": [lut(file.clone())] });
    let (status, _) = harness
        .json(Method::PUT, "/api/v1/admin/manifest/draft", Some(draft))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let no_session = |path: &str, body: Value| {
        let request = Request::builder()
            .method(Method::POST)
            .uri(path)
            .header(header::CONTENT_TYPE, "application/json");
        (request, Body::from(body.to_string()))
    };
    let now = harness.server.state.now();

    let forged = DraftRequest::signed(&SecretKey::from_bytes(&[9; 32]), now);
    let (request, body) = no_session(DRAFT_PATH, serde_json::to_value(&forged).unwrap());
    let (status, _, answer) = send(&harness.server, request, body).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(answer["error"], "admin_key_not_registered");

    let old = DraftRequest::signed(&harness.admin_key, now - 3600);
    let (request, body) = no_session(DRAFT_PATH, serde_json::to_value(&old).unwrap());
    let (status, _, _) = send(&harness.server, request, body).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "an old request is refused");

    let asked = DraftRequest::signed(&harness.admin_key, now);
    let (request, body) = no_session(DRAFT_PATH, serde_json::to_value(&asked).unwrap());
    let (status, _, view) = send(&harness.server, request, body).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["changed"], true);
    assert_eq!(view["draft"]["packages"][0]["id"], "team-lut");

    let wanted = manifest(1, vec![lut(file)]);
    let forged = SignedManifest::sign(&SecretKey::from_bytes(&[9; 32]), &wanted).unwrap();
    let (request, body) = no_session(PUBLISH_PATH, serde_json::to_value(&forged).unwrap());
    let (status, _, answer) = send(&harness.server, request, body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(answer["error"], "bad_signature");

    let signed = SignedManifest::sign(&harness.admin_key, &wanted).unwrap();
    let (request, body) = no_session(PUBLISH_PATH, serde_json::to_value(&signed).unwrap());
    let (status, _, _) = send(&harness.server, request, body).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(*harness.server.state.manifest_version.borrow(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_package_routes_need_a_session() {
    let harness = Harness::start().await;
    for (method, path) in [
        (Method::GET, "/api/v1/admin/packages/files"),
        (Method::DELETE, "/api/v1/admin/packages/files/ab"),
        (Method::GET, "/api/v1/admin/packages/grid"),
        (Method::POST, UPLOADS),
        (
            Method::PUT,
            "/api/v1/admin/packages/uploads/a?offset=0&name=a",
        ),
        (Method::GET, "/api/v1/admin/manifest"),
        (Method::GET, "/api/v1/admin/projects"),
        (Method::POST, "/api/v1/admin/projects/1/forget-resolve"),
        (Method::PUT, "/api/v1/admin/projects/1/title"),
        (Method::GET, "/api/v1/admin/projects/1/files"),
        (Method::GET, "/api/v1/admin/projects/1/history?path=a.png"),
        (Method::GET, "/api/v1/admin/templates"),
        (Method::POST, "/api/v1/admin/templates"),
        (Method::DELETE, "/api/v1/admin/templates/1"),
        (Method::GET, "/api/v1/admin/webhook"),
        (Method::PUT, "/api/v1/admin/webhook"),
        (Method::DELETE, "/api/v1/admin/webhook"),
        (Method::POST, "/api/v1/admin/webhook/test"),
    ] {
        let request = Request::builder().method(method).uri(path);
        let (status, _, _) = send(&harness.server, request, Body::empty()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
    let (status, projects) = harness
        .json(Method::GET, "/api/v1/admin/projects", None)
        .await;
    assert_eq!((status, projects), (StatusCode::OK, json!([])));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_admin_reads_the_history_and_renames_a_project() {
    let harness = Harness::start().await;
    let insert = "INSERT INTO projects (id, uid, name, name_key, created_at)
        VALUES (1, 'a', 'Film', 'film', 0), (2, 'b', 'Pub', 'pub', 0)";
    harness.server.state.db().execute(insert, []).unwrap();
    let title = |title: &str| Some(json!({ "title": title }));
    const TITLE: &str = "/api/v1/admin/projects/1/title";
    for (body, expected) in [
        (title(" Le Film "), StatusCode::NO_CONTENT),
        (title("PUB"), StatusCode::CONFLICT),
        (title("a/b"), StatusCode::BAD_REQUEST),
    ] {
        let (status, _) = harness.json(Method::PUT, TITLE, body).await;
        assert_eq!(status, expected);
    }
    let (_, projects) = harness
        .json(Method::GET, "/api/v1/admin/projects", None)
        .await;
    assert_eq!(projects[0]["title"], "Le Film");
    assert_eq!(projects[0]["name"], "Film");

    let files = "/api/v1/admin/projects/1/files?search=logo&retired=true";
    let (status, files) = harness.json(Method::GET, files, None).await;
    assert_eq!((status, &files["files"]), (StatusCode::OK, &json!([])));
    for path in ["1/history?path=a.png", "9/files"] {
        let path = format!("/api/v1/admin/projects/{path}");
        let (status, _) = harness.json(Method::GET, &path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn templates_are_a_closed_list_of_settings() {
    const TEMPLATES: &str = "/api/v1/admin/templates";
    let harness = Harness::start().await;
    let hd = json!({
        "name": " Pub ", "width": 1920, "height": 1080, "frame_rate": "25",
        "color": "davinci_yrgb", "proxy": "dnxhr_lb",
    });
    let (status, _) = harness
        .json(Method::POST, TEMPLATES, Some(hd.clone()))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, saved) = harness.json(Method::GET, TEMPLATES, None).await;
    assert_eq!(saved[0]["name"], "Pub");
    assert_eq!(saved[0]["frame_rate"], "25");

    for (field, value, code) in [
        ("frame_rate", json!("26"), "bad_request"),
        ("color", json!("import os"), "bad_request"),
        ("width", json!(1921), "bad_template"),
        ("name", json!("  "), "bad_name"),
    ] {
        let mut bad = hd.clone();
        bad[field] = value;
        let (status, answer) = harness.json(Method::POST, TEMPLATES, Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}");
        assert_eq!(answer["error"], code);
    }

    let one = format!("{TEMPLATES}/{}", saved[0]["id"]);
    let (status, _) = harness.json(Method::DELETE, &one, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = harness.json(Method::DELETE, &one, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let forget = "/api/v1/admin/projects/1/forget-resolve";
    let (status, _) = harness.json(Method::POST, forget, Some(json!({}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

const SWITCHOVER: &str = "/api/v1/admin/switchover";
const DRAFT: &str = "/api/v1/admin/manifest/draft";
/// The clock of these tests.
const NOW: i64 = 1_800_000_000;

impl Harness {
    /// Saves the draft, then signs and publishes it as the window does.
    async fn change_to(&self, version: u64, draft: Value) -> (StatusCode, Value) {
        let saved = self.json(Method::PUT, DRAFT, Some(draft.clone())).await;
        let mut manifest = draft;
        manifest["version"] = version.into();
        manifest["packages"] = json!([]);
        let manifest: Manifest = serde_json::from_value(manifest).unwrap();
        let signed = SignedManifest::sign(&self.admin_key, &manifest).unwrap();
        let published = self.publish(&signed).await;
        assert_eq!(
            published, saved,
            "the draft and the manifest follow one rule"
        );
        published
    }

    async fn act(&self, action: Value) -> (StatusCode, Value) {
        self.json(Method::POST, SWITCHOVER, Some(action)).await
    }

    async fn wait_change(&self, step: &str) -> Value {
        for _ in 0..200 {
            let (status, body) = self.json(Method::GET, SWITCHOVER, None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            if body["change"]["step"] == step {
                return body;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        panic!("the change never reaches {step}");
    }
}

fn next(version: &str, at: i64) -> Value {
    json!({ "at": at, "resolve": { "version": version } })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_library_changes_its_version_at_a_date_only() {
    let harness = Harness::start_with("[collaboration]\npostgres = \"127.0.0.1:1\"\n").await;
    let ok = StatusCode::NO_CONTENT;
    let old = json!({ "version": "21.1" });
    let first = harness.change_to(1, json!({ "resolve": old })).await;
    assert_eq!(first.0, ok, "the first version protects nothing");
    let (_, body) = harness.json(Method::GET, SWITCHOVER, None).await;
    assert_eq!(
        (&body["library"], &body["change"]),
        (&json!(true), &Value::Null)
    );

    let (status, body) = harness
        .change_to(2, json!({ "resolve": { "version": "22.0" } }))
        .await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::CONFLICT, &json!("resolve_needs_date"))
    );

    // The date has come, and nothing can keep the backup.
    let plan = json!({ "resolve": old, "resolve_next": next("22.0", NOW - 60) });
    assert_eq!(harness.change_to(2, plan.clone()).await.0, ok);
    let body = harness.wait_change("planned").await;
    let change = &body["change"];
    assert_eq!(change["missing"], "no_depot");
    assert_eq!(
        (&change["from"], &change["version"]),
        (&json!("21.1"), &json!("22.0"))
    );
    assert_eq!(change["can_be_undone"], true);

    // Later, never sooner than signed. Then not at all.
    for bad in [NOW - 120, NOW] {
        let (status, body) = harness
            .act(json!({ "action": "postpone", "to": bad }))
            .await;
        assert_eq!(
            (status, &body["error"]),
            (StatusCode::BAD_REQUEST, &json!("switchover_date"))
        );
    }
    let (status, body) = harness
        .act(json!({ "action": "postpone", "to": NOW + 90 }))
        .await;
    assert_eq!(
        (status, &body["change"]["starts_at"]),
        (StatusCode::OK, &json!(NOW + 90))
    );
    let (status, body) = harness.act(json!({ "action": "confirm" })).await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::CONFLICT, &json!("switchover_moved"))
    );
    assert_eq!(
        harness.act(json!({ "action": "cancel" })).await.1["change"]["step"],
        "cancelled"
    );
    assert_eq!(
        harness.act(json!({ "action": "retry" })).await.0,
        StatusCode::CONFLICT
    );

    // Cancelled for good: the same date does not bring it back.
    let (status, body) = harness.change_to(3, plan).await;
    assert_eq!(
        (status, &body["error"]),
        (StatusCode::CONFLICT, &json!("switchover_cancelled"))
    );
    let (_, view) = harness
        .json(Method::GET, "/api/v1/admin/manifest", None)
        .await;
    assert_eq!(view["draft"]["resolve"]["version"], "21.1");
    assert!(view["draft"]["resolve_next"].is_null(), "{view}");
    let again = json!({ "resolve": old, "resolve_next": next("22.0", NOW + 3600) });
    assert_eq!(harness.change_to(3, again).await.0, ok);
    harness.wait_change("planned").await;

    let anonymous = Request::builder().uri(SWITCHOVER);
    let (status, _, _) = send(&harness.server, anonymous, Body::empty()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_shared_library_the_date_is_enough() {
    let harness = Harness::start().await;
    let old = json!({ "version": "21.1" });
    let plan = json!({ "resolve": old, "resolve_next": next("22.0", NOW - 60) });
    assert_eq!(harness.change_to(1, plan).await.0, StatusCode::NO_CONTENT);
    let body = harness.wait_change("done").await;
    assert_eq!(
        (&body["library"], &body["change"]["missing"]),
        (&json!(false), &Value::Null)
    );
    // What the admin has left to publish: the new version, alone.
    let (_, view) = harness
        .json(Method::GET, "/api/v1/admin/manifest", None)
        .await;
    assert_eq!(view["draft"]["resolve"]["version"], "22.0");
    assert!(view["draft"]["resolve_next"].is_null(), "{view}");
    // And without a date, as before.
    let direct = json!({ "resolve": { "version": "22.1" } });
    assert_eq!(harness.change_to(2, direct).await.0, StatusCode::NO_CONTENT);
}
