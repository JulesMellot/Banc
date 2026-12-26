//! Archiving a project, bringing it back, and deleting its content for good.

use banc_agent::project::free;
use banc_agent::project::ingest;
use banc_blobs::Hash;
use banc_proto::erase::{self, Look, LookRequest, Order, SignedOrder};
use banc_proto::manifest::Limits;
use banc_proto::project::{self as wire, Keep, Refusal};
use serde_json::{json, Value};

use super::*;

const RUSH: &str = "Rushes/D01/CamA/A001.mov";
const PROXY: &str = "Rushes/D01/CamA/Proxy/A001.mov";
const MUSIC: &str = "Audio/a.wav";
/// The session of the admin: 32 zeros.
const COOKIE: &str = "banc_session=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn settings() -> Options {
    Options {
        settle: Duration::from_millis(20),
        quiet: Duration::from_millis(20),
        ..Options::default()
    }
}

impl Studio {
    /// The status, and the answer.
    async fn http(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let state = &self.server.running.state;
        // Its row may be there already.
        let _ = store::create_session(
            &state.db(),
            &banc_server::auth::token_hash(&[0; 32]),
            1,
            NOW,
            NOW + 1_000_000,
        );
        let url = format!("http://{}{path}", self.server.running.http_addr);
        let answer = banc_agent::enroll::http_client()
            .unwrap()
            .request(method.parse().unwrap(), url)
            .header("cookie", COOKIE)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = answer.status().as_u16();
        let body = answer.bytes().await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or_default())
    }

    async fn standing(&self) -> Value {
        let path = format!("/api/v1/admin/projects/{}/archive", self.project.id);
        let (status, standing) = self.http("GET", &path, Value::Null).await;
        assert_eq!(status, 200, "{standing}");
        standing
    }

    /// `ok`, or the code of the refusal.
    async fn archive_with(&mut self, agreed: Value) -> String {
        let path = format!("/api/v1/admin/projects/{}/archive", self.project.id);
        let (status, answer) = self.http("POST", &path, agreed).await;
        self.look_again().await;
        match status {
            204 => "ok".to_owned(),
            _ => answer["error"].as_str().unwrap().to_owned(),
        }
    }

    async fn archive(&mut self) {
        assert_eq!(self.archive_with(json!({})).await, "ok");
        assert!(self.project.archived_at.is_some());
    }

    async fn reopen(&mut self) {
        let path = format!("/api/v1/admin/projects/{}/reopen", self.project.id);
        assert_eq!(self.http("POST", &path, Value::Null).await.0, 204);
        self.look_again().await;
        assert_eq!(self.project.archived_at, None);
    }

    /// The project as the workstations read it now.
    async fn look_again(&mut self) {
        let socket = &self.agents[0].socket;
        self.project = project::find(socket, "Film").await.unwrap();
    }

    async fn try_sync(&self, who: usize, options: &Options) -> Result<Report, String> {
        let socket = &self.agents[who].socket;
        project::sync(socket, &self.volume(who), &self.project, options, |_| {})
            .await
            .map_err(|error| error.code)
    }

    /// Frees all that can be, and gives what stays.
    async fn free_all(&self, who: usize) -> usize {
        let options = free::Options {
            settle: Duration::ZERO,
            resolve: || Some(false),
        };
        let (socket, volume) = (&self.agents[who].socket, self.volume(who));
        let plan = free::plan(socket, &volume, &self.project, &options, |_| {})
            .await
            .unwrap();
        let freed = free::free(
            socket,
            &volume,
            &self.project,
            &plan.files,
            &options,
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(freed.files, plan.files.len(), "{freed:?}");
        plan.kept.len()
    }

    /// What the window does with the admin key.
    async fn look_to_erase(&self) -> Look {
        let request =
            LookRequest::signed(&self.server.admin_key, Some(self.project.uid.clone()), NOW);
        let (status, look) = self.http("POST", erase::LOOK_PATH, json!(request)).await;
        assert_eq!(status, 200, "{look}");
        serde_json::from_value(look).unwrap()
    }

    async fn sign(&self) -> SignedOrder {
        let look = self.look_to_erase().await;
        let project = &look.projects[0];
        let order = Order::new(
            project.project.clone(),
            project.name.clone(),
            &look.files,
            NOW,
        );
        SignedOrder::sign(&self.server.admin_key, &order).unwrap()
    }

    async fn erase(&mut self) -> SignedOrder {
        let order = self.sign().await;
        let answer = self.http("POST", erase::ORDER_PATH, json!(order)).await;
        assert_eq!(answer.0, 204, "{answer:?}");
        self.look_again().await;
        assert!(self.project.erased);
        order
    }

    /// A folder of the agent of the depot.
    fn at_nas(&self, name: &str) -> PathBuf {
        let mut identities = std::fs::read_dir(self.depot().join("state/identities")).unwrap();
        identities.next().unwrap().unwrap().path().join(name)
    }

    fn nas_has(&self, content: &[u8]) -> bool {
        let data = self.at_nas("store/data");
        data.join(Hash::of(content).to_string()).exists()
    }

    fn record(&self, order: &SignedOrder) -> PathBuf {
        self.at_nas("erasures").join(format!("{}.json", order.id()))
    }

    /// What a server would answer if someone changed its database.
    fn write_order(&self, order: &SignedOrder, files: &[(Hash, u64)]) {
        let db = self.server.running.state.db();
        db.execute_batch("DELETE FROM erasure_files; DELETE FROM erasures;")
            .unwrap();
        db.execute(
            "INSERT INTO erasures (id, project_id, payload, signature, received_at)
             VALUES (1, 1, ?1, ?2, 1)",
            (&order.payload, json!(order.signature).to_string()),
        )
        .unwrap();
        for (hash, size) in files {
            let sql = "INSERT INTO erasure_files (erasure_id, hash, size) VALUES (1, ?1, ?2)";
            db.execute(sql, (hash.to_string(), *size as i64)).unwrap();
        }
    }

    /// The depot starts again, and has had the time to do what waits.
    async fn depot_looks(&mut self) {
        self.stop_depot().await;
        self.start_depot().await;
        let state = &self.server.running.state;
        banc_server::backup::now(state, Duration::from_secs(30))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    fn sql(&self, text: &str) {
        self.server.running.state.db().execute_batch(text).unwrap();
    }

    /// The depots that have not deleted the content yet.
    fn erasing(&self) -> usize {
        let waiting = banc_server::erasure::waiting(&self.server.running.state.db()).unwrap();
        waiting.values().map(Vec::len).sum()
    }

    async fn wait_erased(&self) {
        eventually("the depot to delete the content", || self.erasing() == 0).await;
    }

    /// Another project of the same team, with these files.
    async fn other(&self, name: &str, files: &[(&str, &[u8])]) -> Project {
        let socket = &self.agents[0].socket;
        let other = project::create(socket, name, None).await.unwrap();
        for (path, content) in files {
            let file = self.volume(0).join(name).join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, content).unwrap();
        }
        project::sync(socket, &self.volume(0), &other, &settings(), |_| {})
            .await
            .unwrap();
        other
    }

    async fn ask_server(&self, request: wire::Request) -> Reply {
        match self.agents[0].ask(&Request::Project { request }).await {
            Response::Project { reply } => reply,
            other => panic!("{other:?}"),
        }
    }

    /// Puts the database back to an earlier copy, as a restored server.
    async fn go_back_to(self, copy: &Path) -> Self {
        let database = self.database();
        let copy = copy.to_owned();
        self.restart_after(move || {
            for journal in ["-wal", "-shm"] {
                let mut name = database.clone().into_os_string();
                name.push(journal);
                let _ = std::fs::remove_file(name);
            }
            std::fs::copy(copy, database).unwrap();
        })
        .await
    }

    fn database(&self) -> PathBuf {
        self.server
            .running
            .state
            .db()
            .path()
            .map(PathBuf::from)
            .unwrap()
    }

    fn copy_database(&self) -> PathBuf {
        let copy = self.dir.path().join("before.db");
        self.sql(&format!("VACUUM INTO '{}'", copy.display()));
        copy
    }
}

/// The whole life of a project: away from every workstation, then complete
/// on one that never had it.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn an_archived_project_leaves_the_workstations_and_comes_back_complete() {
    let mut studio = Studio::open().await;
    studio.write(0, RUSH, b"a rush");
    studio.write(0, PROXY, b"a proxy");
    studio.write(0, MUSIC, b"first");
    studio.sync(0, false).await;
    studio.wait_depot(3).await;
    studio.write(0, MUSIC, b"music");
    studio.sync(0, false).await;
    studio.wait_depot(4).await;
    studio.archive().await;

    // Nothing moves any more, on either side.
    studio.write(0, "Audio/late.wav", b"late");
    let report = studio.try_sync(0, &settings()).await.unwrap();
    assert_eq!((report.published, report.received), (0, 0));
    let issues: Vec<_> = report.issues.iter().map(|i| (&*i.path, i.kind)).collect();
    assert_eq!(issues, [("Audio/late.wav", IssueKind::Archived)]);
    let last = studio.last_sync(0);
    assert_eq!(last["report"]["issues"][0]["kind"], "archived");
    let refused = studio.try_sync(1, &settings()).await;
    assert_eq!(refused, Err("project_archived".to_owned()));
    assert!(!studio.volume(1).join("Film").exists(), "no empty folder");
    let originals = Options {
        originals: true,
        ..settings()
    };
    let refused = studio.try_sync(0, &originals).await;
    assert_eq!(refused, Err("project_archived".to_owned()));

    // The depot has everything but the late file.
    assert_eq!(studio.free_all(0).await, 1);
    assert!(!studio.file(0, PROXY).exists());
    assert!(!studio.file(0, MUSIC).exists());
    assert!(!studio.file(0, RUSH).exists());
    let report = studio.try_sync(0, &settings()).await.unwrap();
    assert_eq!(report.received, 0, "what was freed does not come back");

    studio.reopen().await;
    let report = studio.sync(1, true).await;
    assert_eq!(counts(&report), (0, 3, 0));
    assert_eq!(studio.read(1, RUSH), b"a rush");
    assert_eq!(studio.read(1, PROXY), b"a proxy");
    assert_eq!(studio.read(1, MUSIC), b"music");
    let lea = &studio.agents[1].socket;
    let restored = project::restore(lea, &studio.project, MUSIC, 1, 2).await;
    assert!(restored.is_ok(), "its history too: {restored:?}");
    // The late work was not lost.
    assert_eq!(studio.sync(0, false).await.published, 1);
    studio.sync(1, false).await;
    assert_eq!(studio.read(1, "Audio/late.wav"), b"late");
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn nothing_is_archived_before_the_depot_has_it() {
    let mut studio = Studio::open().await;
    studio.stop_depot().await;
    studio.write(0, MUSIC, b"music");
    studio.sync(0, false).await;
    let standing = studio.standing().await;
    assert_eq!(standing["waiting"]["names"], json!([MUSIC]), "{standing}");
    assert_eq!(studio.archive_with(json!({})).await, "archive_blocked");
    assert_eq!(studio.project.archived_at, None);

    studio.start_depot().await;
    studio.wait_depot(1).await;
    assert_eq!(studio.standing().await["waiting"]["files"], 0);
    // Someone has it open in Resolve.
    let present = |resolve: Option<&str>| wire::Request::Present {
        resolve: resolve.map(str::to_owned),
        library: None,
    };
    let link = wire::Request::LinkResolve {
        project: studio.project.id,
        resolve: ResolveProject {
            id: "film".to_owned(),
            name: "Film".to_owned(),
        },
    };
    studio.ask_server(link).await;
    studio.ask_server(present(Some("film"))).await;
    assert_eq!(studio.standing().await["open"], json!(["Léa"]));
    assert_eq!(studio.archive_with(json!({})).await, "archive_blocked");
    // Closed. No version was ever made: the admin has to know it.
    studio.ask_server(present(None)).await;
    assert_eq!(studio.standing().await["version"]["state"], "unsure");
    assert_eq!(studio.archive_with(json!({})).await, "archive_changed");
    let agreed = json!({ "without_version": true });
    assert_eq!(studio.archive_with(agreed.clone()).await, "ok");
    assert_eq!(studio.archive_with(agreed).await, "project_moved");
    // It opens no more.
    let open = wire::Request::OpenInResolve {
        project: studio.project.id,
    };
    let reason = Refusal::Archived;
    assert_eq!(studio.ask_server(open).await, Reply::Refused { reason });
    studio.close().await;
}

/// The server says that the project is archived. Only the admin key says that
/// it may empty the workstations.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn an_archive_leaves_the_workstations_alone_only_if_it_was_signed() {
    let mut studio = Studio::open().await;
    studio.write(0, RUSH, b"a rush");
    studio.write(0, MUSIC, b"music");
    studio.sync(0, false).await;
    studio.sync(1, false).await;
    studio.wait_depot(2).await;
    studio.archive().await;
    let options = Options {
        offload: crate::free::closed(),
        ..settings()
    };
    let kept = |who: usize| {
        let volume = studio.volume(who);
        project::keep::of(&volume, "Film")
    };
    let report = studio.try_sync(0, &options).await.unwrap();
    assert_eq!((report.offload, kept(0)), (None, Keep::Proxies));
    assert!(studio.file(0, RUSH).exists(), "a person has to click");

    let manifest = Manifest {
        version: 1,
        resolve: None,
        resolve_next: None,
        packages: Vec::new(),
        limits: Limits {
            free_archived: true,
            ..Limits::default()
        },
    };
    // Signed by someone else, as a server could.
    let forged = SignedManifest::sign(&SecretKey::generate(), &manifest).unwrap();
    studio.server.send(1, &forged);
    tokio::time::sleep(Duration::from_millis(500)).await;
    studio.try_sync(0, &options).await.unwrap();
    assert!(studio.file(0, RUSH).exists());

    let manifest = Manifest {
        version: 2,
        ..manifest
    };
    let signed = SignedManifest::sign(&studio.server.admin_key, &manifest).unwrap();
    studio.server.send(2, &signed);
    for who in [0, 1] {
        let agent = &studio.agents[who];
        for _ in 0..200 {
            let Response::Status(status) = agent.ask(&Request::Status).await else {
                panic!("no status");
            };
            if status.packages.is_some_and(|report| report.frees_archived) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let report = studio.try_sync(who, &options).await.unwrap();
        assert_eq!(report.offload.unwrap().files, 2 - who, "of {who}");
        assert_eq!(kept(who), Keep::Nothing);
        assert!(!studio.file(who, MUSIC).exists());
    }

    // Reopened, it stays away until someone comes back.
    studio.reopen().await;
    assert_eq!(studio.try_sync(0, &options).await.unwrap().received, 0);
    project::keep::choose(&studio.volume(0), &studio.project, Keep::Everything).unwrap();
    assert_eq!(studio.try_sync(0, &options).await.unwrap().received, 2);
    assert_eq!(studio.read(0, RUSH), b"a rush");
    studio.close().await;
}

/// The final version is made on a workstation. Once it matches, nobody is
/// asked for another, and the project restarts from it.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_last_version_is_the_one_that_comes_back() {
    let mut studio = Studio::open().await;
    let project = studio.project.id;
    let file = studio.dir.path().join("film.drp");
    std::fs::write(&file, b"a version").unwrap();
    let hash = banc_agent::files::publish(&studio.agents[0].socket, &file)
        .await
        .unwrap();
    let link = wire::Request::LinkResolve {
        project,
        resolve: ResolveProject {
            id: "film".to_owned(),
            name: "Film".to_owned(),
        },
    };
    studio.ask_server(link).await;
    let publish = wire::Request::PublishVersion {
        project,
        hash,
        base: None,
        comment: String::new(),
    };
    let Reply::Published { version } = studio.ask_server(publish).await else {
        panic!("a version expected");
    };
    studio.wait_depot(1).await;
    assert_eq!(studio.standing().await["version"]["state"], "unsure");
    let matches = wire::Request::VersionMatches {
        project,
        version: version.number,
        ago: 0,
    };
    assert_eq!(studio.ask_server(matches).await, Reply::Noted);
    assert_eq!(studio.standing().await["version"]["state"], "matches");
    studio.archive().await;
    studio.reopen().await;

    let open = wire::Request::OpenInResolve { project };
    let Reply::Resolve { link, .. } = studio.ask_server(open.clone()).await else {
        panic!("a link expected");
    };
    assert!(matches!(link, ResolveLink::Linked { .. }), "still there");
    // Deleted in Resolve meanwhile, and the admin said so.
    let path = format!("/api/v1/admin/projects/{project}/forget-resolve");
    assert_eq!(studio.http("POST", &path, Value::Null).await.0, 204);
    let Reply::Resolve { link, .. } = studio.ask_server(open).await else {
        panic!("a link expected");
    };
    assert_eq!(link, ResolveLink::Restore { version });
    studio.close().await;
}

/// A workstation was off, with work that nobody saw. It says so, and keeps
/// it.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn late_work_stays_on_its_workstation_and_is_said() {
    let mut studio = Studio::open().await;
    studio.write(0, MUSIC, b"music");
    studio.sync(0, false).await;
    studio.sync(1, false).await;
    studio.wait_depot(1).await;
    studio.write(1, MUSIC, b"changed by lea");
    studio.agents.remove(1).stop().await;
    let connected = || {
        let machines = store::list_machines(&studio.server.running.state.db()).unwrap();
        let connections = &studio.server.running.state.connections;
        connections.is_connected(&machines[1].public_key.parse().unwrap())
    };
    eventually("the workstation is off", || !connected()).await;
    let away = studio.standing().await["away"].clone();
    assert_eq!(away.as_array().unwrap().len(), 1, "{away}");
    studio.archive().await;

    let lea = Agent::start(&studio.dir.path().join("lea"));
    lea.wait_connection(Connection::Connected).await;
    studio.agents.insert(1, lea);
    let report = studio.try_sync(1, &settings()).await.unwrap();
    let issues: Vec<_> = report.issues.iter().map(|i| (&*i.path, i.kind)).collect();
    assert_eq!(issues, [(MUSIC, IssueKind::Archived)]);
    assert_eq!(studio.read(1, MUSIC), b"changed by lea");
    assert_eq!(studio.free_all(1).await, 1, "never offered to be freed");
    // Before a card is read for hours.
    let order = ingest::Order::card(studio.dir.path().to_owned(), 1, "A".to_owned());
    let (socket, volume) = (&studio.agents[1].socket, studio.volume(1));
    let team = ingest::Team::fetch(socket, &volume, &studio.project).await;
    let copied = ingest::copy(&volume, &studio.project, &order, &team.unwrap(), |_| {});
    assert_eq!(copied.unwrap_err().code, "project_archived");

    studio.reopen().await;
    assert_eq!(studio.sync(1, false).await.published, 1);
    studio.close().await;
}

/// What another project uses, even in an old revision or a version, stays on
/// the server, in the cache and on the depot.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn erasing_a_project_keeps_what_the_others_use() {
    let mut studio = Studio::with_cache().await;
    studio.write(0, PROXY, b"only here");
    studio.write(0, MUSIC, b"shared");
    studio.write(0, "Audio/old.wav", b"old elsewhere");
    studio.write(0, "Graphics/v.drp", b"a version elsewhere");
    studio.sync(0, false).await;
    let old: &[(&str, &[u8])] = &[(MUSIC, b"shared"), ("Audio/x.wav", b"old elsewhere")];
    let other = studio.other("Other", old).await;
    // The service serves a content from the last place it was found at, and
    // this one is about to change.
    studio.wait_depot(4).await;
    let changed: &[u8] = b"changed since";
    std::fs::write(studio.volume(0).join("Other/Audio/x.wav"), changed).unwrap();
    let socket = &studio.agents[0].socket;
    project::sync(socket, &studio.volume(0), &other, &settings(), |_| {})
        .await
        .unwrap();
    let publish = wire::Request::PublishVersion {
        project: other.id,
        hash: Hash::of(b"a version elsewhere"),
        base: None,
        comment: String::new(),
    };
    let published = studio.ask_server(publish).await;
    assert!(matches!(published, Reply::Published { .. }));
    studio.wait_depot(5).await;

    // Not archived: nothing can be erased.
    assert_eq!(studio.look_to_erase().await, Look::default());
    studio.archive().await;
    let look = studio.look_to_erase().await;
    assert_eq!((look.projects[0].files, look.projects[0].shared), (1, 3));
    studio.erase().await;
    studio.wait_erased().await;
    assert!(!studio.nas_has(b"only here"));
    let kept: [&[u8]; 4] = [b"shared", b"old elsewhere", b"a version elsewhere", changed];
    for content in kept {
        assert!(studio.nas_has(content), "{:?}", content.escape_ascii());
    }
    studio.sweep().await;
    // A workstation without the other project gets all of it.
    let lea = &studio.agents[1].socket;
    let report = project::sync(lea, &studio.volume(1), &other, &settings(), |_| {}).await;
    assert_eq!(counts(&report.unwrap()), (0, 2, 0));
    let restored = project::restore(lea, &other, "Audio/x.wav", 1, 2).await;
    assert!(restored.is_ok(), "{restored:?}");

    // The files of the workstations are theirs.
    assert_eq!(studio.read(0, PROXY), b"only here");
    for who in [0, 1] {
        let refused = studio.try_sync(who, &settings()).await;
        assert_eq!(refused, Err("project_erased".to_owned()));
    }
    // The name stays taken.
    let again = project::create(&studio.agents[0].socket, "Film", None).await;
    assert_eq!(again.unwrap_err().code, "project_name_taken");
    studio.close().await;
}

/// The depot was off during all of it. Meanwhile, someone added the same
/// file to another project.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_depot_that_was_off_looks_again_before_it_deletes() {
    let mut studio = Studio::open().await;
    studio.write(0, MUSIC, b"used again");
    studio.write(0, PROXY, b"never again");
    studio.sync(0, false).await;
    studio.wait_depot(2).await;
    studio.archive().await;
    studio.stop_depot().await;
    studio.erase().await;
    assert_eq!(studio.erasing(), 1, "the admin sees which depot is late");
    let other = studio.other("Other", &[(MUSIC, b"used again")]).await;
    assert!(studio.nas_has(b"never again"));

    studio.start_depot().await;
    studio.wait_erased().await;
    assert!(!studio.nas_has(b"never again"));
    studio.wait_depot(1).await;
    assert!(studio.nas_has(b"used again"));
    let lea = &studio.agents[1].socket;
    let report = project::sync(lea, &studio.volume(1), &other, &settings(), |_| {}).await;
    assert_eq!(counts(&report.unwrap()), (0, 1, 0));
    studio.close().await;
}

/// Cut after the first file, the depot goes on with the others.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_depot_cut_in_the_middle_goes_on() {
    let mut studio = Studio::open().await;
    studio.write(0, MUSIC, b"first");
    studio.write(0, PROXY, b"second");
    studio.sync(0, false).await;
    studio.wait_depot(2).await;
    studio.archive().await;
    let look = studio.look_to_erase().await;
    studio.stop_depot().await;
    let order = studio.erase().await;
    let record = json!({ "order": order, "files": look.files, "done": false });
    std::fs::create_dir_all(studio.at_nas("erasures")).unwrap();
    std::fs::write(studio.record(&order), record.to_string()).unwrap();
    let hash = Hash::of(b"first");
    for file in [
        format!("data/{hash}"),
        format!("blobs/{hash}.json"),
        format!("blobs/{hash}.obao"),
    ] {
        std::fs::remove_file(studio.at_nas("store").join(file)).unwrap();
    }
    studio.start_depot().await;
    studio.wait_erased().await;
    assert!(!studio.nas_has(b"second"));
    let record: Value =
        serde_json::from_slice(&std::fs::read(studio.record(&order)).unwrap()).unwrap();
    assert_eq!(record["done"], true);
    studio.close().await;
}

/// A server that someone took over cannot make the depot delete anything
/// that the admin did not sign.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_lying_server_deletes_nothing() {
    let mut studio = Studio::open().await;
    studio.write(0, MUSIC, b"music");
    studio.write(0, PROXY, b"proxy");
    studio.sync(0, false).await;
    studio.other("Other", &[("Audio/b.wav", b"other")]).await;
    studio.wait_depot(3).await;
    studio.archive().await;
    let look = studio.look_to_erase().await;
    let uid = studio.project.uid.clone();
    let order = Order::new(uid, "Film".to_owned(), &look.files, NOW);
    let forged = SignedOrder::sign(&SecretKey::generate(), &order).unwrap();
    let answer = studio.http("POST", erase::ORDER_PATH, json!(forged)).await;
    assert_eq!(answer.0, 403, "refused by an honest server");
    studio.write_order(&forged, &look.files);
    // Even with nothing left in the catalog to protect them.
    studio.sql("DELETE FROM project_file_revisions; DELETE FROM project_files;");
    let all: [&[u8]; 3] = [b"music", b"proxy", b"other"];
    studio.depot_looks().await;
    assert!(all.iter().all(|content| studio.nas_has(content)));

    // A true signature, with one more file in the list.
    let signed = SignedOrder::sign(&studio.server.admin_key, &order).unwrap();
    let mut longer = look.files.clone();
    longer.push((Hash::of(b"other"), 5));
    // Or with another one in the place of a file.
    let mut other = look.files.clone();
    other[0] = (Hash::of(b"other"), 5);
    for files in [longer, other] {
        studio.write_order(&signed, &files);
        studio.depot_looks().await;
        assert!(all.iter().all(|content| studio.nas_has(content)));
        assert!(!studio.record(&signed).exists());
    }

    // The same with the true list: only what was signed goes. Nobody else
    // has it in the catalog, or the depot would fetch it again.
    studio.sql("DELETE FROM blob_locations WHERE machine_id <> 3");
    studio.write_order(&signed, &look.files);
    studio.depot_looks().await;
    studio.wait_erased().await;
    let left = all.map(|content| studio.nas_has(content));
    assert_eq!(left, [false, false, true]);
    studio.close().await;
}

/// The server comes back from a backup older than the order. The depot
/// repeats it with its signature, and the server believes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_restored_server_learns_what_was_erased() {
    let mut studio = Studio::open().await;
    studio.write(0, MUSIC, b"music");
    studio.sync(0, false).await;
    studio.wait_depot(1).await;
    studio.archive().await;
    let copy = studio.copy_database();
    studio.erase().await;
    studio.wait_erased().await;
    let mut studio = studio.go_back_to(&copy).await;
    let state = studio.server.running.state.clone();
    let erased = || -> bool {
        let sql = "SELECT erased_at IS NOT NULL FROM projects WHERE id = 1";
        state.db().query_row(sql, [], |row| row.get(0)).unwrap()
    };
    eventually("the project is erased again", erased).await;
    studio.look_again().await;
    assert!(studio.project.erased);
    assert_eq!(studio.erasing(), 0);
    studio.close().await;
}

/// The same, with a backup in which the project was still at work and had
/// other files: the server keeps it, and no longer counts on the depot for
/// what is gone. The depot takes it again from whoever has it.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_project_that_comes_back_does_not_count_on_what_was_deleted() {
    let mut studio = Studio::open().await;
    studio.write(0, MUSIC, b"music");
    studio.sync(0, false).await;
    studio.wait_depot(1).await;
    let copy = studio.copy_database();
    studio.write(0, PROXY, b"later");
    studio.sync(0, false).await;
    studio.wait_depot(2).await;
    studio.archive().await;
    studio.erase().await;
    studio.wait_erased().await;
    assert!(!studio.nas_has(b"music"));
    let mut studio = studio.go_back_to(&copy).await;
    eventually("the depot has it again", || studio.nas_has(b"music")).await;
    studio.look_again().await;
    assert!(!studio.project.erased);
    assert_eq!(studio.project.archived_at, None);
    studio.close().await;
}

/// The monthly check does not care that a project is archived.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn an_archived_project_is_still_checked_every_month() {
    let mut studio = Studio::open().await;
    studio.write(0, RUSH, b"a rush");
    studio.sync(0, false).await;
    studio.wait_depot(1).await;
    studio.archive().await;
    let data = studio.damage_at_depot(b"a rush").await;
    let state = studio.server.running.state.clone();
    eventually("the good copy", || {
        std::fs::read(&data).is_ok_and(|content| content == b"a rush")
            && banc_server::catalog::summary(&state.db()).unwrap().at_depot == 1
    })
    .await;
    studio.close().await;
}
