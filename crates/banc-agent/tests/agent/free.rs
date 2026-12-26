//! Freeing space deletes files: most of this is about when it must not.

use std::collections::BTreeSet;

use banc_agent::project::free::{self, Freed, Options as Free, Plan, Reason, Shown};
use banc_proto::project as wire;

use super::*;

const RUSH: &str = "Rushes/D01/CamA/A001.mov";
const PROXY: &str = "Rushes/D01/CamA/Proxy/A001.mov";
const MUSIC: &str = "Audio/a.wav";

fn closed() -> Free {
    Free {
        settle: Duration::ZERO,
        resolve: || Some(false),
    }
}

impl Studio {
    /// Published by Paul, on the depot, and on Léa's workstation if asked.
    async fn with(files: &[(&str, &[u8])], lea_too: bool) -> Self {
        let studio = Self::open().await;
        for (path, content) in files {
            studio.write(0, path, content);
        }
        studio.sync(0, false).await;
        if lea_too {
            studio.sync(1, true).await;
        }
        let contents: BTreeSet<_> = files.iter().map(|(_, content)| *content).collect();
        studio.wait_depot(contents.len() as i64).await;
        studio
    }

    async fn look(&self, who: usize) -> Plan {
        let volume = self.volume(who);
        let socket = &self.agents[who].socket;
        free::plan(socket, &volume, &self.project, &closed(), |_| {})
            .await
            .unwrap()
    }

    async fn free_with(
        &self,
        who: usize,
        files: &[Shown],
        options: &Free,
    ) -> Result<Freed, String> {
        let volume = self.volume(who);
        let socket = &self.agents[who].socket;
        free::free(socket, &volume, &self.project, files, options, |_| {})
            .await
            .map_err(|error| error.code)
    }

    async fn free(&self, who: usize, files: &[Shown]) -> Freed {
        self.free_with(who, files, &closed()).await.unwrap()
    }

    /// As a list made earlier would name it.
    fn shown(&self, who: usize, path: &str) -> Shown {
        let file = self.file(who, path);
        let metadata = file.metadata().unwrap();
        let content = std::fs::read(file).unwrap();
        serde_json::from_value(serde_json::json!({
            "path": path,
            "hash": banc_blobs::Hash::of(&content),
            "size": metadata.len(),
            "modified": metadata.modified().unwrap(),
        }))
        .unwrap()
    }

    /// Who counts for this content, by the number of the machine.
    fn located(&self, content: &[u8]) -> Vec<i64> {
        let db = self.server.running.state.db();
        let mut query = db
            .prepare(
                "SELECT l.machine_id FROM blob_locations l JOIN blobs b ON b.id = l.blob_id
                 WHERE b.hash = ?1 ORDER BY 1",
            )
            .unwrap();
        let hash = banc_blobs::Hash::of(content).to_string();
        let rows = query.query_map([hash], |row| row.get(0)).unwrap();
        rows.map(|id| id.unwrap()).collect()
    }

    /// The look and the click both refuse, and the file is still there.
    async fn assert_stays(&self, who: usize, path: &str, reason: Reason) -> Option<String> {
        let plan = self.look(who).await;
        assert!(plan.files.iter().all(|file| file.path != path), "{plan:?}");
        let looked = plan.kept.iter().find(|kept| kept.path == path);
        assert_eq!(looked.expect("listed").reason, reason);
        let shown = self.shown(who, path);
        let freed = self.free(who, &[shown]).await;
        assert_eq!((freed.files, freed.kept.len()), (0, 1), "{freed:?}");
        assert_eq!(freed.kept[0].reason, reason);
        assert!(self.file(who, path).exists());
        freed.kept[0].machine.clone()
    }
}

fn paths(files: &[Shown]) -> Vec<&str> {
    files.iter().map(|file| file.path.as_str()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn nothing_goes_without_a_live_proof_of_the_depot() {
    let mut studio = Studio::with(&[(PROXY, b"proxy")], false).await;
    studio.stop_depot().await;
    // The server still believes that the depot has it.
    assert_eq!(studio.located(b"proxy").len(), 2);
    let machine = studio.assert_stays(0, PROXY, Reason::DepotSilent).await;
    assert!(machine.is_some(), "which one to switch on");

    // Never sent to the depot at all.
    studio.write(0, MUSIC, b"music");
    studio.sync(0, false).await;
    studio.assert_stays(0, MUSIC, Reason::NoDepot).await;

    // The depot is back, without the content.
    let stores = studio.depot().join("state/identities");
    for identity in std::fs::read_dir(stores).unwrap() {
        let store = identity.unwrap().path().join("store");
        std::fs::remove_dir_all(store.join("data")).unwrap();
    }
    let agent = Agent::start(&studio.depot());
    agent.wait_connection(Connection::Connected).await;
    studio.agents.push(agent);
    let plan = studio.look(0).await;
    assert!(!paths(&plan.files).contains(&PROXY), "{plan:?}");
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn an_original_needs_another_machine_that_answers() {
    let mut studio = Studio::with(&[(RUSH, b"rush")], false).await;
    studio.assert_stays(0, RUSH, Reason::OnlyCopy).await;

    studio.sync(1, true).await;
    assert_eq!(paths(&studio.look(0).await.files), [RUSH]);
    let shown = studio.shown(0, RUSH);
    // Deleted by hand at Léa's: the catalog still names her machine.
    std::fs::remove_file(studio.file(1, RUSH)).unwrap();
    assert_eq!(studio.located(b"rush").len(), 3);
    let freed = studio.free(0, std::slice::from_ref(&shown)).await;
    assert_eq!(freed.kept[0].reason, Reason::OnlyCopy, "{freed:?}");

    studio.sync(1, true).await;
    let depot = studio.agents.pop().unwrap();
    studio.agents.pop().unwrap().stop().await;
    studio.agents.push(depot);
    let volume = studio.volume(0);
    let socket = &studio.agents[0].socket;
    let freed = free::free(
        socket,
        &volume,
        &studio.project,
        &[shown],
        &closed(),
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(freed.kept[0].reason, Reason::OtherSilent, "{freed:?}");
    assert!(freed.kept[0].machine.is_some());
    assert_eq!(studio.read(0, RUSH), b"rush");
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn two_workstations_at_once_leave_one_original() {
    let studio = Studio::with(&[(RUSH, b"rush")], true).await;
    let (paul, lea) = (studio.shown(0, RUSH), studio.shown(1, RUSH));
    let lists = ([paul], [lea]);
    let (paul, lea) = tokio::join!(studio.free(0, &lists.0), studio.free(1, &lists.1));
    assert!(paul.files + lea.files <= 1, "{paul:?} {lea:?}");
    let left = [0, 1].map(|who| studio.file(who, RUSH).exists());
    assert_eq!(
        left.iter().filter(|left| !**left).count(),
        paul.files + lea.files
    );
    // Alone, the second one is refused too.
    for who in [0, 1] {
        if studio.file(who, RUSH).exists() && left != [true, true] {
            studio.assert_stays(who, RUSH, Reason::OnlyCopy).await;
        }
    }
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn only_what_was_shown_and_published_goes() {
    let studio = Studio::with(&[(MUSIC, b"music"), (PROXY, b"proxy")], false).await;
    let (music, proxy) = (studio.shown(0, MUSIC), studio.shown(0, PROXY));

    // Changed between the look and the click, then by someone else.
    studio.write(0, MUSIC, b"my own work");
    let freed = studio.free(0, std::slice::from_ref(&music)).await;
    assert_eq!(freed.kept[0].reason, Reason::Changed);
    studio.assert_stays(0, MUSIC, Reason::Changed).await;
    // The same size and date hide another content.
    damage(&studio.file(0, PROXY));
    let freed = studio.free(0, &[proxy]).await;
    assert_eq!(freed.kept[0].reason, Reason::Changed);
    assert!(studio.file(0, PROXY).exists());

    studio.write(0, "Audio/new.wav", b"new");
    studio
        .assert_stays(0, "Audio/new.wav", Reason::NotPublished)
        .await;

    // Older than the team's revision.
    studio.sync(1, false).await;
    studio.sync(0, false).await;
    studio.sync(1, false).await;
    studio.write(1, MUSIC, b"hers");
    studio.sync(1, false).await;
    // The three contents of the music, the proxy and the new file.
    studio.wait_depot(5).await;
    studio.assert_stays(0, MUSIC, Reason::Changed).await;

    // Paths that a list must not name.
    for path in [
        "../Film/Audio/a.wav",
        ".banc/index.json",
        "/etc/passwd",
        "Audio/../Audio/a.wav",
    ] {
        let mut wrong = music.clone();
        wrong.path = path.to_owned();
        let freed = studio.free(0, &[wrong]).await;
        assert_eq!((freed.files, freed.kept.len()), (0, 1), "{path}");
    }
    assert!(studio.file(0, ".banc/index.json").exists());
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_file_with_another_name_or_just_written_stays() {
    let studio = Studio::with(&[(MUSIC, b"music")], false).await;
    let shown = studio.shown(0, MUSIC);
    let settling = Free {
        settle: Duration::from_secs(3600),
        ..closed()
    };
    let freed = studio
        .free_with(0, std::slice::from_ref(&shown), &settling)
        .await
        .unwrap();
    assert_eq!(freed.kept[0].reason, Reason::Busy);

    std::fs::hard_link(
        studio.file(0, MUSIC),
        studio.dir.path().join("elsewhere.wav"),
    )
    .unwrap();
    let freed = studio.free(0, &[shown]).await;
    assert_eq!(freed.kept[0].reason, Reason::Link);
    assert!(studio.file(0, MUSIC).exists());
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_project_in_use_is_left_alone() {
    let studio = Studio::with(&[(MUSIC, b"music")], false).await;
    let shown = [studio.shown(0, MUSIC)];
    let open = Free {
        resolve: || Some(true),
        ..closed()
    };
    let untold = Free {
        resolve: || None,
        ..closed()
    };
    let unknown = Err("resolve_unknown".to_owned());
    assert_eq!(studio.free_with(0, &shown, &open).await, unknown);
    assert_eq!(studio.free_with(0, &shown, &untold).await, unknown);

    let socket = &studio.agents[0].socket;
    let paul = &studio.agents[0];
    let tell = |project: i64, id: &'static str| async move {
        let resolve = wire::ResolveProject {
            id: id.to_owned(),
            name: "Film".to_owned(),
        };
        for request in [
            wire::Request::OpenInResolve { project },
            wire::Request::LinkResolve { project, resolve },
            wire::Request::Present {
                resolve: Some(id.to_owned()),
                library: None,
            },
        ] {
            let request = Request::Project { request };
            let answer = paul.ask(&request).await;
            assert!(matches!(answer, Response::Project { .. }), "{answer:?}");
        }
    };
    tell(studio.project.id, "film-id").await;
    let this_one = Err("project_in_resolve".to_owned());
    assert_eq!(studio.free_with(0, &shown, &open).await, this_one);
    assert!(studio.file(0, MUSIC).exists());

    // Another project is open: this one is not in use.
    let other = project::create(socket, "Pub", None).await.unwrap();
    tell(other.id, "pub-id").await;
    let freed = studio.free_with(0, &shown, &open).await.unwrap();
    assert_eq!(freed.files, 1, "{freed:?}");
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn one_at_a_time_and_never_without_the_disk() {
    let studio = Studio::with(&[(MUSIC, b"music")], false).await;
    let shown = [studio.shown(0, MUSIC)];
    for (name, code) in [
        (".banc/lock", "project_syncing"),
        (".banc/ingest/lock", "ingest_running"),
    ] {
        let path = studio.file(0, name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let lock = std::fs::File::create(path).unwrap();
        lock.lock().unwrap();
        assert_eq!(
            studio.free_with(0, &shown, &closed()).await,
            Err(code.to_owned())
        );
    }
    let socket = &studio.agents[0].socket;
    let away = studio.dir.path().join("unplugged");
    let error = free::free(socket, &away, &studio.project, &shown, &closed(), |_| {})
        .await
        .unwrap_err();
    assert_eq!(error.code, "volume_missing");
    assert!(studio.file(0, MUSIC).exists());
    studio.close().await;
}

/// A server from before this lot closes the stream without an answer. The
/// closest here: no server at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_service_that_cannot_ask_never_says_safe() {
    let studio = Studio::with(&[(MUSIC, b"music")], false).await;
    let shown = [studio.shown(0, MUSIC)];
    let request = Request::Release {
        file: PlacedFile {
            project: "Film".to_owned(),
            path: MUSIC.to_owned(),
            hash: banc_blobs::Hash::of(b"music"),
        },
        size: 5,
        project: studio.project.id,
        layout: studio.project.layout,
        // Not the current one.
        revision: 9,
    };
    let answer = studio.agents[0].ask(&request).await;
    let Response::Standings { standings } = answer else {
        panic!("{answer:?}");
    };
    assert_eq!(standings, [banc_proto::local::Standing::Contested]);
    // Refused, so still served and announced as before.
    assert_eq!(studio.located(b"music").len(), 2);
    assert_eq!(counts(&studio.sync(1, false).await), (0, 1, 0));

    let Studio {
        server,
        dir,
        agents,
        project,
    } = studio;
    server.running.shutdown().await.unwrap();
    let volume = dir.path().join("paul/volume");
    let result = free::free(
        &agents[0].socket,
        &volume,
        &project,
        &shown,
        &closed(),
        |_| {},
    )
    .await;
    assert!(
        result.as_ref().is_err() || result.as_ref().is_ok_and(|freed| freed.files == 0),
        "{result:?}"
    );
    assert!(volume.join("Film").join(MUSIC).exists());
    for agent in agents {
        agent.stop().await;
    }
}

/// Cut after each step, the file is still there or known to be freed.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_cut_between_two_steps_loses_nothing() {
    let studio = Studio::with(&[(MUSIC, b"music")], false).await;
    let index = studio.file(0, ".banc/index.json");
    let edit = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&index).unwrap()).unwrap();
        change(&mut json);
        std::fs::write(&index, serde_json::to_vec(&json).unwrap()).unwrap();
    };
    let freed_here = || {
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&index).unwrap()).unwrap();
        json["freed"].as_object().unwrap().len()
    };
    // The mark is written, and nothing else.
    edit(&|json| json["freed"][MUSIC] = json["team"][MUSIC].clone());
    studio.sync(0, false).await;
    assert_eq!(
        (freed_here(), studio.read(0, MUSIC)),
        (0, b"music".to_vec())
    );

    // The service and the server let go, and the program is killed.
    edit(&|json| json["freed"][MUSIC] = json["team"][MUSIC].clone());
    let request = Request::Release {
        file: PlacedFile {
            project: "Film".to_owned(),
            path: MUSIC.to_owned(),
            hash: banc_blobs::Hash::of(b"music"),
        },
        size: 5,
        project: studio.project.id,
        layout: studio.project.layout,
        revision: 1,
    };
    let answer = studio.agents[0].ask(&request).await;
    let safe = vec![banc_proto::local::Standing::Safe];
    assert_eq!(answer, Response::Standings { standings: safe });
    assert_eq!(studio.located(b"music").len(), 1);
    assert_eq!(
        studio.read(0, MUSIC),
        b"music",
        "the service deletes nothing"
    );
    studio.sync(0, false).await;
    assert_eq!(studio.located(b"music").len(), 2, "announced again");
    assert_eq!(freed_here(), 0);

    // Deleted, and the end of the work never written.
    edit(&|json| json["freed"][MUSIC] = json["team"][MUSIC].clone());
    std::fs::remove_file(studio.file(0, MUSIC)).unwrap();
    let report = studio.sync(0, false).await;
    assert_eq!((counts(&report), report.freed), ((0, 0, 1), 1));
    assert!(!studio.file(0, MUSIC).exists());
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_freed_file_is_absent_on_purpose_until_someone_asks() {
    let files: [(&str, &[u8]); 3] = [(RUSH, b"rush"), (PROXY, b"proxy"), (MUSIC, b"music")];
    let studio = Studio::with(&files, true).await;
    let plan = studio.look(0).await;
    assert_eq!(paths(&plan.files), [MUSIC, RUSH, PROXY]);
    assert_eq!(plan.kept, []);
    let freed = studio.free(0, &plan.files).await;
    assert_eq!((freed.files, freed.bytes, freed.kept.len()), (3, 14, 0));
    for (path, content) in files {
        assert!(!studio.file(0, path).exists(), "{path}");
        assert_eq!(studio.located(content).len(), 2, "{path}");
        assert_eq!(studio.read(1, path), content, "{path}");
    }

    // The same list again: a second click, or an old window.
    let again = studio.free(0, &plan.files).await;
    assert_eq!((again.files, again.kept.len()), (0, 3));

    // Neither fetched again nor deleted for the others.
    let report = studio.sync(0, false).await;
    assert_eq!((counts(&report), report.freed), ((0, 0, 3), 2));
    assert_eq!(counts(&studio.sync(1, false).await), (0, 0, 0));

    // Someone publishes a new revision: still absent here, and it is the new
    // one that comes back.
    studio.write(1, MUSIC, b"new music");
    studio.sync(1, false).await;
    assert_eq!(counts(&studio.sync(0, false).await), (0, 0, 3));
    let options = Options {
        freed: true,
        settle: Duration::from_millis(20),
        ..Options::default()
    };
    let (socket, volume) = (&studio.agents[0].socket, studio.volume(0));
    let report = project::sync(socket, &volume, &studio.project, &options, |_| {})
        .await
        .unwrap();
    assert_eq!((counts(&report), report.freed), ((0, 2, 1), 0));
    assert_eq!(studio.read(0, MUSIC), b"new music");
    assert!(
        !studio.file(0, RUSH).exists(),
        "a rush waits for its request"
    );
    assert_eq!(counts(&studio.sync(0, true).await), (0, 1, 0));
    assert_eq!(studio.read(0, RUSH), b"rush");
    // Back for good.
    std::fs::remove_file(studio.file(0, PROXY)).unwrap();
    assert_eq!(counts(&studio.sync(0, false).await), (0, 1, 0));
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_lost_index_or_a_retired_file_costs_nothing() {
    let studio = Studio::with(&[(PROXY, b"proxy"), (MUSIC, b"music")], false).await;
    let plan = studio.look(0).await;
    assert_eq!(studio.free(0, &plan.files).await.files, 2);
    let retire = wire::Request::Retire {
        project: studio.project.id,
        path: MUSIC.to_owned(),
        revision: 1,
        retired: true,
    };
    let request = Request::Project { request: retire };
    studio.agents[0].ask(&request).await;
    let report = studio.sync(0, true).await;
    assert_eq!(counts(&report), (0, 1, 0), "the retired one stays away");
    studio.assert_stays_freeable(PROXY).await;

    // Lost, or written by an older version that drops the marks: what is
    // automatic comes back, nothing is published as deleted.
    std::fs::remove_file(studio.file(0, ".banc/index.json")).unwrap();
    assert_eq!(counts(&studio.sync(0, false).await), (0, 1, 0));
    assert_eq!(studio.read(0, PROXY), b"proxy");

    // Retired and still here: it would not come back, so it stays.
    let retire = wire::Request::Retire {
        project: studio.project.id,
        path: PROXY.to_owned(),
        revision: 1,
        retired: true,
    };
    let request = Request::Project { request: retire };
    studio.agents[0].ask(&request).await;
    studio.assert_stays(0, PROXY, Reason::Retired).await;
    studio.close().await;
}

/// What the window runs, with the list going out and back as JSON.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_window_shows_a_list_and_gives_it_back() {
    let studio = Studio::with(&[(MUSIC, b"music"), (RUSH, b"rush")], true).await;
    let none: [String; 0] = [];
    let hour = Duration::from_secs(3600);
    let recent = project_with_list(&studio, &["free", "--look"], &none).await;
    let kept = recent.last().unwrap()["plan"]["kept"].as_array().unwrap();
    assert!(kept.iter().all(|file| file["reason"] == "busy"), "{kept:?}");
    for path in [MUSIC, RUSH] {
        let file = std::fs::File::options()
            .write(true)
            .open(studio.file(1, path))
            .unwrap();
        file.set_modified(std::time::SystemTime::now() - hour)
            .unwrap();
    }
    studio.sync(1, false).await;

    let lines = project_with_list(&studio, &["free", "--look"], &none).await;
    let plan = &lines.last().unwrap()["plan"];
    let files = plan["files"].as_array().unwrap();
    assert_eq!(files.len(), 2, "{plan}");
    assert!(plan["opened_at"].is_i64());
    assert_eq!(plan["usage"][0]["here_bytes"], 4);
    assert!(studio.file(1, MUSIC).exists(), "looking deletes nothing");

    // Only what is chosen in the list.
    let lines = project_with_list(&studio, &["free"], &files[..1]).await;
    let freed = &lines.last().unwrap()["freed"];
    assert_eq!((&freed["files"], &freed["bytes"]), (&1.into(), &5.into()));
    assert!(!studio.file(1, MUSIC).exists() && studio.file(1, RUSH).exists());

    let lines = project_with_list(&studio, &["sync", "--freed"], &none).await;
    assert_eq!(lines.last().unwrap()["report"]["received"], 1);
    assert_eq!(studio.read(1, MUSIC), b"music");
    studio.close().await;
}

impl Studio {
    async fn assert_stays_freeable(&self, path: &str) {
        let files = self.look(0).await.files;
        assert_eq!(paths(&files), [path]);
        assert_eq!(self.free(0, &files).await.files, 1);
        assert_eq!(counts(&self.sync(0, false).await), (0, 0, 1));
    }
}
