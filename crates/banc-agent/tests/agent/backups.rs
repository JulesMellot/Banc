//! The backups of the server on the depot, a server rebuilt from one of them
//! alone, and the files of a depot that its disk damaged.

use banc_proto::admin_key;
use banc_proto::hash::Hash;
use banc_proto::packages as wire;
use banc_server::backup::{self, NowError};
use iroh::endpoint::presets;
use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey as MachineKey};

use super::*;

const PATIENCE: Duration = Duration::from_secs(30);
const RUSH: &str = "Rushes/D01/CamA/A001.mov";

fn config(data_dir: &Path, port: u16) -> ServerConfig {
    let text = format!(
        "data_dir = '{}'\npublic_url = \"http://localhost:8080\"\n\
         [http]\nlisten = \"127.0.0.1:0\"\n\
         [iroh]\nlisten = \"127.0.0.1:{port}\"\npublic_addrs = [\"127.0.0.1:{port}\"]\n\
         [relay]\nenabled = false\n",
        data_dir.display()
    );
    ServerConfig::parse(&text, data_dir).unwrap()
}

fn only(folder: &Path) -> PathBuf {
    let mut entries = std::fs::read_dir(folder).unwrap();
    let entry = entries.next().unwrap().unwrap().path();
    assert!(entries.next().is_none(), "one entry in {folder:?}");
    entry
}

impl Studio {
    fn identity(&self) -> PathBuf {
        only(&self.depot().join("state").join("identities"))
    }

    /// The sealed backups on the depot, oldest first.
    fn sealed(&self) -> Vec<PathBuf> {
        let folder = self.identity().join("backups");
        let mut files: Vec<_> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|name| name == "backup"))
            .collect();
        files.sort();
        files
    }

    fn port(&self) -> u16 {
        let state = &self.server.running.state;
        state.server_info().direct_addrs[0].port()
    }

    fn damaged(&self) -> Vec<(String, i64, bool)> {
        let db = self.server.running.state.db();
        let mut query = db
            .prepare(
                "SELECT b.hash, d.machine_id, EXISTS (SELECT 1 FROM blob_locations l
                 WHERE l.blob_id = d.blob_id AND l.machine_id = d.machine_id)
                 FROM damaged_copies d JOIN blobs b ON b.id = d.blob_id",
            )
            .unwrap();
        let rows = query
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap();
        rows.map(Result::unwrap).collect()
    }

    /// Turns the depot off, lets the disk damage a file that is due for its
    /// monthly check, and turns the depot on.
    pub(super) async fn damage_at_depot(&mut self, content: &[u8]) -> PathBuf {
        let store = self.identity().join("store");
        self.stop_depot().await;
        let hash = Hash::of(content).to_string();
        let data = store.join("data").join(&hash);
        damage(&data);
        let record = store.join("blobs").join(format!("{hash}.json"));
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&record).unwrap()).unwrap();
        json["checked"] = 1_700_000_000.into();
        std::fs::write(&record, json.to_string()).unwrap();
        self.agents.push(Agent::start(&self.depot()));
        self.agents[2].wait_connection(Connection::Connected).await;
        data
    }
}

/// What a machine gets when it asks for this backup itself.
async fn ask_for_backup(studio: &Studio, dir: &Path, hash: Hash) -> wire::Answer {
    let key = std::fs::read(dir.join("state/secrets/machine-key")).unwrap();
    let key = MachineKey::from_bytes(&key.try_into().unwrap());
    let endpoint = Endpoint::builder(presets::Minimal)
        .secret_key(key)
        .relay_mode(RelayMode::Disabled)
        .bind()
        .await
        .unwrap();
    let addr = EndpointAddr::new(studio.server.running.endpoint_id)
        .with_ip_addr(([127, 0, 0, 1], studio.port()).into());
    let connection = endpoint.connect(addr, wire::ALPN).await.unwrap();
    let (mut send, mut recv) = connection.open_bi().await.unwrap();
    control::write_frame(&mut send, &wire::Request::Backup { hash, from: 0 })
        .await
        .unwrap();
    let answer = control::read_frame(&mut recv).await.unwrap().unwrap();
    endpoint.close().await;
    answer
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_backup_is_good_once_the_depot_has_it() {
    let mut studio = Studio::open().await;
    let state = studio.server.running.state.clone();
    // The first one came with the depot, without anyone asking.
    eventually("the first backup", || {
        backup::last_good(&state.db()).unwrap().is_some()
    })
    .await;

    let good = backup::now(&state, PATIENCE).await.unwrap();
    assert_eq!(good.admin_key, studio.server.admin_key.public());
    assert_eq!(backup::last_good(&state.db()).unwrap(), Some(good.clone()));
    let sealed = studio.sealed();
    let newest = sealed.last().unwrap();
    let hash = Hash::of(&std::fs::read(newest).unwrap());
    assert!(newest.to_string_lossy().contains(&hash.to_string()));

    // It is not a file of a project: no catalog, and no other machine.
    let known: i64 = state
        .db()
        .query_row(
            "SELECT count(*) FROM blobs WHERE hash = ?1",
            [hash.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(known, 0);

    // Without the depot, nothing is said to be good that is not.
    studio.stop_depot().await;
    let before = good.id;
    assert!(matches!(
        backup::now(&state, Duration::from_secs(1)).await,
        Err(NowError::DepotOffline | NowError::TimedOut)
    ));
    assert_eq!(backup::last_good(&state.db()).unwrap().unwrap().id, before);
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_workstation_cannot_have_a_backup() {
    let mut studio = Studio::open().await;
    let state = studio.server.running.state.clone();
    backup::now(&state, PATIENCE).await.unwrap();
    // Without its depot, the next one waits on the server.
    studio.stop_depot().await;
    let (nas, paul) = (studio.depot(), studio.dir.path().join("paul"));
    // Lost on the server's side: it makes another at once.
    state.db().execute("DELETE FROM backup_copies", []).unwrap();
    state.backups.look();
    let waiting = studio.server.dir.path().join("data").join("backup");
    eventually("a backup that waits", || {
        std::fs::read_dir(&waiting).is_ok_and(|entries| {
            entries.flatten().any(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.parse::<Hash>().is_ok()
            })
        })
    })
    .await;
    let hash: Hash = only(&waiting)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .parse()
        .unwrap();
    studio.agents.remove(0).stop().await;
    assert_eq!(
        ask_for_backup(&studio, &paul, hash).await,
        wire::Answer::NotFound
    );
    assert!(matches!(
        ask_for_backup(&studio, &nas, hash).await,
        wire::Answer::Found { .. }
    ));
    studio.close().await;
}

/// The day the VPS is lost: nothing of the first server is used, only the
/// file of the depot and the recovery code.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_server_comes_back_from_the_backup_of_the_depot_alone() {
    let mut studio = Studio::open().await;
    studio.write(0, "Audio/a.wav", b"music");
    studio.sync(0, false).await;
    studio.wait_depot(1).await;
    backup::now(&studio.server.running.state, PATIENCE)
        .await
        .unwrap();
    // After the backup: the new server will not know this one.
    studio.write(0, "Audio/b.wav", b"later");
    studio.sync(0, false).await;

    let port = studio.port();
    let id = studio.server.running.endpoint_id;
    let admin_key = studio.server.admin_key.clone();
    let old = std::mem::replace(&mut studio.server, Server::start().await);
    old.running.shutdown().await.unwrap();
    drop(old.dir);

    let work = tempfile::tempdir().unwrap();
    let sealed = studio.sealed().pop().unwrap();
    let opened = work.path().join("opened");
    let wrong = admin_key::recovery_code(&SecretKey::generate());
    assert!(banc_agent::backup::open(&sealed, &opened, &wrong).is_err());
    assert!(!opened.exists());
    let code = admin_key::recovery_code(&admin_key);
    banc_agent::backup::open(&sealed, &opened, &code).unwrap();

    let data = work.path().join("data");
    let config = config(&data, port);
    let input = std::fs::File::open(opened.join("server.restore")).unwrap();
    let staged = backup::restore::stage(&config, input, NOW).unwrap();
    assert_eq!((staged.machines, staged.admins.len()), (3, 1));
    let running = server::start(&config, Arc::new(|| NOW)).await.unwrap();
    assert_eq!(running.endpoint_id, id, "the machines know this key");
    let unused = std::mem::replace(
        &mut studio.server,
        Server {
            dir: work,
            running,
            admin_key,
            config,
            clock: Arc::new(AtomicI64::new(NOW)),
        },
    );
    unused.running.shutdown().await.unwrap();

    // The machines come back by themselves.
    let state = studio.server.running.state.clone();
    eventually("the machines", || {
        let machines = store::list_machines(&state.db()).unwrap();
        let connected = |row: &&store::MachineRow| {
            state
                .connections
                .is_connected(&row.public_key.parse().unwrap())
        };
        machines.iter().filter(connected).count() == 3
    })
    .await;
    // Paul's file that came after the backup is published again, and Léa
    // gets both.
    let report = studio.sync(0, false).await;
    assert_eq!(counts(&report), (1, 0, 0));
    assert_eq!(counts(&studio.sync(1, false).await), (0, 2, 0));
    assert_eq!(studio.read(1, "Audio/b.wav"), b"later");
    // And the new server is backed up in turn.
    backup::now(&state, PATIENCE).await.unwrap();
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_damaged_file_of_the_depot_is_fetched_again() {
    let mut studio = Studio::open().await;
    studio.write(0, RUSH, b"a rush");
    studio.sync(0, false).await;
    studio.wait_depot(1).await;
    let data = studio.damage_at_depot(b"a rush").await;
    let state = studio.server.running.state.clone();
    eventually("the good copy", || {
        std::fs::read(&data).is_ok_and(|content| content == b"a rush")
            && banc_server::catalog::summary(&state.db()).unwrap().at_depot == 1
    })
    .await;
    assert_eq!(studio.damaged(), []);
    studio.close().await;
}

/// The only copy is damaged. It is kept, it counts for nothing, and the team
/// is told. The day someone has the file again, the depot takes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_damaged_last_copy_is_kept_and_counts_for_nothing() {
    let mut studio = Studio::open().await;
    studio.write(0, RUSH, b"a rush");
    studio.sync(0, false).await;
    studio.wait_depot(1).await;
    let content = banc_proto::local::Content {
        hash: Hash::of(b"a rush"),
        size: 6,
    };
    let at_depot = Request::AtDepot {
        files: vec![content],
        wait_ms: 5_000,
    };
    assert_eq!(
        studio.agents[1].ask(&at_depot).await,
        Response::AtDepot {
            held: vec![Some(true)]
        }
    );

    studio.agents.remove(0).stop().await;
    // `damage_at_depot` counts three machines.
    let lea = studio.agents.remove(0);
    let paul = Agent::start(&studio.dir.path().join("elsewhere"));
    studio.agents.insert(0, lea);
    studio.agents.insert(0, paul);
    let data = studio.damage_at_depot(b"a rush").await;
    let state = studio.server.running.state.clone();
    eventually("the report", || {
        studio.damaged() == [(content.hash.to_string(), 3, false)]
    })
    .await;
    assert_eq!(
        studio.agents[1].ask(&at_depot).await,
        Response::AtDepot {
            held: vec![Some(false)]
        }
    );
    let kept = std::fs::read(&data).unwrap();
    assert_eq!(kept.len(), 6, "the only copy is not deleted");
    assert_ne!(kept, b"a rush");

    // Paul is back.
    let elsewhere = std::mem::replace(
        &mut studio.agents[0],
        Agent::start(&studio.dir.path().join("paul")),
    );
    elsewhere.stop().await;
    eventually("the good copy", || {
        banc_server::catalog::summary(&state.db()).unwrap().at_depot == 1
    })
    .await;
    assert_eq!(std::fs::read(&data).unwrap(), b"a rush");
    assert_eq!(studio.damaged(), []);
    studio.close().await;
}
