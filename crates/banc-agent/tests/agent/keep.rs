//! What a workstation keeps of a project, and leaving it for good.

use std::cell::Cell;

use banc_agent::project::free::Reason;
use banc_agent::project::keep::{self, Offload};
use banc_agent::project::media;
use banc_agent::project::Progress;
use banc_proto::project::Keep;

use super::free::closed;
use super::*;

const RUSH: &str = "Rushes/D01/CamA/A001.mov";
const PROXY: &str = "Rushes/D01/CamA/Proxy/A001.mov";
const MUSIC: &str = "Audio/a.wav";
const EXPORT: &str = "Exports/v1.mov";
const ALL: [(&str, &[u8]); 4] = [
    (RUSH, b"rush"),
    (PROXY, b"proxy"),
    (MUSIC, b"music"),
    (EXPORT, b"export"),
];

fn options() -> Options {
    Options {
        settle: Duration::from_millis(20),
        quiet: Duration::from_millis(20),
        offload: closed(),
        disk: |_| {
            Ok(Space {
                available: 1 << 50,
                total: 1 << 50,
            })
        },
        ..Options::default()
    }
}

impl Studio {
    fn choose(&self, who: usize, keep: Keep) {
        keep::choose(&self.volume(who), &self.project, keep).unwrap();
    }

    async fn follow_with(
        &self,
        who: usize,
        options: &Options,
        progress: impl FnMut(Progress),
    ) -> Report {
        let socket = &self.agents[who].socket;
        project::sync(socket, &self.volume(who), &self.project, options, progress)
            .await
            .unwrap()
    }

    async fn keep(&self, who: usize, keep: Keep) -> Report {
        self.choose(who, keep);
        self.follow_with(who, &options(), |_| {}).await
    }

    /// The paths of [`ALL`] that are on this workstation.
    fn here(&self, who: usize) -> Vec<&'static str> {
        let paths = ALL.iter().map(|(path, _)| *path);
        paths.filter(|path| self.file(who, path).exists()).collect()
    }

    /// What is left in the folder of the project, hidden files too.
    fn left(&self, who: usize) -> Vec<String> {
        let entries = std::fs::read_dir(self.file(who, "")).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    fn index(&self, who: usize) -> serde_json::Value {
        let index = std::fs::read(self.file(who, ".banc/index.json")).unwrap();
        serde_json::from_slice(&index).unwrap()
    }
}

/// The same rules in a project with the numbered folders. The server alone
/// says which ones it has: the file for the session helper is lost, then wrong.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_numbered_project_goes_from_all_to_nothing_and_back() {
    const RUSH: &str = "01_RUSHES/D01/CAM_A/CARD_01/A001.mov";
    const LATER: &str = "01_RUSHES/D02/CAM_A/CARD_01/A002.mov";
    const EXPORT: &str = "05_EXPORTS/v1.mov";
    const STAY: [&str; 3] = [
        "01_RUSHES/D01/CAM_A/CARD_01/Proxy/A001.mov",
        "02_AUDIO/MUSIC/theme.wav",
        "02_AUDIO/VOICE/lea.wav",
    ];
    let mut studio = Studio::open_numbered().await;
    for path in STAY.into_iter().chain([RUSH, EXPORT]) {
        studio.write(0, path, path.as_bytes());
    }
    studio.sync(0, false).await;
    studio.wait_depot(5).await;
    let there = |studio: &Studio, path: &str| studio.file(0, path).exists();

    let folders = studio.file(0, ".banc/layout");
    std::fs::remove_file(&folders).unwrap();
    let report = studio.keep(0, Keep::Proxies).await;
    assert_eq!(offload(&report).files, 2, "{report:?}");
    assert_eq!(offload(&report).kept_files, 0);
    assert!(STAY.iter().all(|path| there(&studio, path)));
    assert!(!there(&studio, RUSH) && !there(&studio, EXPORT));
    assert!(there(&studio, "05_EXPORTS"), "Banc makes it");
    // Copied since the choice.
    studio.write(0, LATER, b"later");
    let report = studio.sync(0, false).await;
    assert_eq!((report.published, report.received), (1, 0));
    assert!(there(&studio, LATER));
    studio.wait_depot(6).await;

    // Without a proof, nothing goes.
    studio.stop_depot().await;
    std::fs::write(&folders, b"classic").unwrap();
    let report = studio.keep(0, Keep::Nothing).await;
    assert_eq!(
        (offload(&report).files, offload(&report).kept_files),
        (0, 4)
    );
    assert!(offload(&report).waiting);
    assert!(STAY.iter().all(|path| there(&studio, path)) && there(&studio, LATER));
    let agent = Agent::start(&studio.depot());
    agent.wait_connection(Connection::Connected).await;
    studio.agents.push(agent);
    studio.wait_depot(6).await;
    std::fs::write(&folders, b"classic").unwrap();
    let report = studio.sync(0, false).await;
    assert_eq!(offload(&report).files, 4, "{report:?}");
    assert_eq!(studio.left(0), [".banc"], "02_AUDIO and its folders too");

    let report = studio.keep(0, Keep::Proxies).await;
    assert_eq!(report.received, 3);
    for folder in Layout::Numbered.created() {
        assert!(studio.file(0, folder).is_dir(), "{folder}");
    }
    assert!(!there(&studio, "Rushes") && !there(&studio, RUSH));
    assert_eq!(studio.keep(0, Keep::Everything).await.received, 3);
    for path in STAY.into_iter().chain([RUSH, EXPORT]) {
        assert_eq!(studio.read(0, path), path.as_bytes());
    }
    studio.close().await;
}

fn offload(report: &Report) -> &Offload {
    report.offload.as_ref().expect("something to free")
}

fn reasons(report: &Report) -> Vec<(&str, Reason)> {
    let kept = offload(report).kept.iter();
    kept.map(|file| (file.path.as_str(), file.reason)).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_workstation_goes_from_all_to_nothing_and_back() {
    let studio = Studio::with(&ALL, false).await;
    let report = studio.follow_with(1, &options(), |_| {}).await;
    assert_eq!((report.keep, report.offload), (Keep::Proxies, None));
    assert_eq!(
        studio.here(1),
        [PROXY, MUSIC],
        "as before this choice existed"
    );

    assert_eq!(studio.keep(1, Keep::Everything).await.received, 2);
    assert_eq!(studio.here(1).len(), 4);
    // Those that come later, without asking.
    let later = "Rushes/D02/CamA/A002.mov";
    studio.write(0, later, b"later");
    studio.sync(0, false).await;
    studio.wait_depot(5).await;
    assert_eq!(studio.sync(1, false).await.received, 1);

    let report = studio.keep(1, Keep::Proxies).await;
    let gone = offload(&report);
    assert_eq!((gone.files, gone.bytes, gone.alone), (3, 15, 0));
    assert_eq!((gone.kept_files, gone.waiting), (0, false));
    assert_eq!(studio.here(1), [PROXY, MUSIC]);
    assert!(!studio.file(1, "Rushes/D02").exists(), "an empty folder");
    // Asked for since: the choice does not take it back.
    studio.sync(1, true).await;
    assert_eq!(studio.here(1).len(), 4);
    studio.sync(1, false).await;
    assert_eq!(studio.here(1).len(), 4);

    let report = studio.keep(1, Keep::Nothing).await;
    assert_eq!(offload(&report).files, 5, "{report:?}");
    assert_eq!(studio.left(1), [".banc"]);
    assert_eq!(studio.here(0).len(), 4, "nobody else loses anything");

    // Nothing comes any more, not even what is new.
    studio.write(0, MUSIC, b"new music");
    studio.sync(0, false).await;
    let report = studio.sync(1, false).await;
    assert_eq!((report.received, offload(&report).files), (0, 0));
    assert_eq!((report.on_demand, report.freed), (5, 2));
    assert_eq!(studio.left(1), [".banc"]);
    let all = Options {
        originals: true,
        ..options()
    };
    let socket = &studio.agents[1].socket;
    let refused = project::sync(socket, &studio.volume(1), &studio.project, &all, |_| {}).await;
    assert_eq!(refused.unwrap_err().code, "project_offloaded");

    assert_eq!(studio.keep(1, Keep::Proxies).await.received, 2);
    assert_eq!(studio.read(1, MUSIC), b"new music");
    assert_eq!(studio.keep(1, Keep::Everything).await.received, 3);
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn what_the_depot_does_not_prove_stays_and_goes_later() {
    let mut studio = Studio::with(&ALL, false).await;
    studio.stop_depot().await;
    studio.write(0, "Audio/new.wav", b"new");
    // The new file is published first. The server still believes that the
    // depot has the others.
    let report = studio.keep(0, Keep::Nothing).await;
    assert_eq!((report.published, offload(&report).files), (1, 0));
    assert!(offload(&report).waiting);
    let found = reasons(&report);
    assert_eq!(found.len(), 5, "{found:?}");
    let silent = |(_, reason): &(&str, Reason)| *reason == Reason::DepotSilent;
    assert!(found.iter().any(silent), "{found:?}");
    assert_eq!(studio.here(0).len(), 4);
    assert_eq!(studio.read(0, "Audio/new.wav"), b"new");

    let agent = Agent::start(&studio.depot());
    agent.wait_connection(Connection::Connected).await;
    studio.agents.push(agent);
    studio.wait_depot(5).await;
    let report = studio.sync(0, false).await;
    assert_eq!(offload(&report).files, 5, "{report:?}");
    assert_eq!(offload(&report).alone, 5);
    assert!(!offload(&report).waiting);
    assert_eq!(studio.left(0), [".banc"]);
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_depot_lost_in_the_middle_keeps_the_rest() {
    let studio = Studio::with(&ALL, false).await;
    studio.choose(0, Keep::Nothing);
    let state = &studio.server.running.state;
    // Revoked between the look, where it proved all of them, and the third
    // file.
    let report = studio
        .follow_with(0, &options(), |progress| {
            if progress.frees && progress.done == 2 {
                let revoke = "UPDATE machines SET revoked_at = 1 WHERE role = 'depot'";
                state.db().execute(revoke, []).unwrap();
            }
        })
        .await;
    assert_eq!(offload(&report).files, 2, "{report:?}");
    assert_eq!(studio.here(0).len(), 2);
    assert!(offload(&report).waiting);
    for (_, reason) in reasons(&report) {
        assert_eq!(reason, Reason::NoDepot);
    }
    // Those that stay are served and announced as before.
    let report = studio.sync(0, false).await;
    assert_eq!((offload(&report).files, studio.here(0).len()), (0, 2));
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_last_choice_made_during_a_run_wins() {
    let studio = Studio::with(&ALL, false).await;
    studio.choose(0, Keep::Nothing);
    let changes = Cell::new(0);
    let report = studio
        .follow_with(0, &options(), |progress| {
            if progress.frees && progress.done == 2 && changes.replace(1) == 0 {
                studio.choose(0, Keep::Everything);
            }
        })
        .await;
    assert_eq!(changes.get(), 1);
    assert_eq!(report.keep, Keep::Everything);
    // At most the file that was already on its way out.
    assert_eq!(report.received, offload(&report).files);
    assert!((2..4).contains(&report.received), "{report:?}");
    assert_eq!(studio.here(0).len(), 4);
    let index = studio.index(0);
    assert_eq!(index["freed"], serde_json::json!({}), "no mark is left");

    // The other way, while files come.
    studio.choose(1, Keep::Everything);
    let changes = Cell::new(0);
    let report = studio
        .follow_with(1, &options(), |progress| {
            if !progress.frees && changes.replace(1) == 0 {
                studio.choose(1, Keep::Nothing);
            }
        })
        .await;
    assert_eq!(report.keep, Keep::Nothing);
    assert_eq!(studio.left(1), [".banc"]);
    studio.close().await;
}

/// A choice is written, then the program is killed after each step.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_cut_loses_nothing_and_the_next_run_ends_the_work() {
    let studio = Studio::with(&ALL, false).await;
    // Only the choice.
    studio.choose(0, Keep::Nothing);
    let edit = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut index = studio.index(0);
        change(&mut index);
        let json = serde_json::to_vec(&index).unwrap();
        std::fs::write(studio.file(0, ".banc/index.json"), json).unwrap();
    };
    // The marks too, two files released, one of them deleted.
    edit(&|index| {
        for path in [RUSH, MUSIC] {
            index["freed"][path] = index["team"][path].clone();
        }
    });
    for (path, content) in [(RUSH, &b"rush"[..]), (MUSIC, b"music")] {
        let release = Request::Release {
            file: PlacedFile {
                project: "Film".to_owned(),
                path: path.to_owned(),
                hash: banc_blobs::Hash::of(content),
            },
            size: content.len() as u64,
            project: studio.project.id,
            revision: 1,
            layout: studio.project.layout,
        };
        let answer = studio.agents[0].ask(&release).await;
        assert!(matches!(answer, Response::Standings { .. }), "{answer:?}");
    }
    std::fs::remove_file(studio.file(0, MUSIC)).unwrap();
    assert_eq!(studio.here(0), [RUSH, PROXY, EXPORT]);

    let report = studio.sync(0, false).await;
    assert_eq!(offload(&report).files, 3, "{report:?}");
    assert_eq!(studio.left(0), [".banc"]);
    for (_, content) in ALL {
        assert_eq!(studio.located(content).len(), 1, "the depot");
    }

    // All gone, and the index lost: nothing is taken for deleted, nothing
    // comes back, and the choice still counts.
    std::fs::remove_file(studio.file(0, ".banc/index.json")).unwrap();
    let report = studio.sync(0, false).await;
    assert_eq!((report.published, report.received), (0, 0));
    assert_eq!(studio.left(0), [".banc"]);
    assert_eq!(studio.keep(0, Keep::Everything).await.received, 4);
    assert_eq!(studio.read(0, RUSH), b"rush");
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn two_workstations_leave_at_the_same_time() {
    let studio = Studio::with(&ALL, true).await;
    let (paul, lea) = tokio::join!(studio.keep(0, Keep::Nothing), studio.keep(1, Keep::Nothing));
    assert_eq!((offload(&paul).files, offload(&lea).files), (4, 4));
    for (_, content) in ALL {
        assert_eq!(studio.located(content).len(), 1, "the depot");
    }
    let rush = |studio: &Studio| {
        let state = &studio.server.running.state;
        let look = banc_server::safety::look(&state.db(), state.now(), None);
        let total = look.unwrap().total;
        (total.alone, total.offloaded)
    };
    assert_eq!(rush(&studio), (0, 1), "on the depot alone, on purpose");
    assert_eq!(studio.keep(1, Keep::Everything).await.received, 4);
    assert_eq!(rush(&studio), (0, 0));
    // Lost in another way: nobody chose that.
    let sql = "DELETE FROM blob_locations WHERE machine_id <>
               (SELECT id FROM machines WHERE role = 'depot')";
    studio.server.running.state.db().execute(sql, []).unwrap();
    assert_eq!(rush(&studio), (1, 0));
    for (path, content) in ALL {
        assert_eq!(studio.read(1, path), content, "{path}");
    }
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_disk_almost_full_stops_the_rushes_and_says_so() {
    let studio = Studio::with(&ALL, false).await;
    studio.choose(1, Keep::Everything);
    let small = Options {
        disk: |_| {
            Ok(Space {
                available: 30_000_000_000,
                total: 1_000_000_000_000,
            })
        },
        ..options()
    };
    let report = studio.follow_with(1, &small, |_| {}).await;
    assert_eq!(counts(&report), (0, 2, 0), "not one failure each");
    assert_eq!((report.left_out, report.left_out_bytes), (2, 10));
    assert_eq!(studio.here(1), [PROXY, MUSIC]);
    // Once there is some room.
    let report = studio.sync(1, false).await;
    assert_eq!((report.received, report.left_out), (2, 0));
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn only_empty_folders_go_with_the_files() {
    let studio = Studio::with(&ALL, false).await;
    studio.write(0, "Rushes/D01/CamA/.DS_Store", b"finder");
    studio.write(0, "Rushes/Thumbs.db", b"explorer");
    studio.write(0, "Exports/.notes", b"mine");
    std::fs::create_dir(studio.file(0, "Audio/Mine")).unwrap();
    studio.write(0, "Graphics/empty.txt", b"");
    let report = studio.keep(0, Keep::Nothing).await;
    assert_eq!(offload(&report).files, 4, "{report:?}");
    assert_eq!(reasons(&report), [("Graphics/empty.txt", Reason::Empty)]);
    assert_eq!(studio.left(0), [".banc", "Audio", "Exports", "Graphics"]);
    assert!(studio.file(0, "Audio/Mine").exists());
    assert_eq!(studio.read(0, "Exports/.notes"), b"mine");
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_project_open_in_resolve_waits() {
    let studio = Studio::with(&ALL, false).await;
    studio.choose(0, Keep::Nothing);
    let mut open = options();
    open.offload.resolve = || Some(true);
    let report = studio.follow_with(0, &open, |_| {}).await;
    assert!(offload(&report).waiting && report.issues.is_empty());
    assert_eq!(offload(&report).kept_files, 4);
    assert_eq!(reasons(&report)[0].1, Reason::InUse);
    assert_eq!(studio.here(0).len(), 4);

    // So does one that receives a card.
    let copies = studio.file(0, ".banc/ingest");
    std::fs::create_dir_all(&copies).unwrap();
    let lock = std::fs::File::create(copies.join("lock")).unwrap();
    lock.lock().unwrap();
    let report = studio.sync(0, false).await;
    assert_eq!(reasons(&report)[0].1, Reason::Copying);
    assert_eq!(studio.here(0).len(), 4);
    drop(lock);
    assert_eq!(offload(&studio.sync(0, false).await).files, 4);
    studio.close().await;
}

/// A render of the queue asks for its files one by one.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_list_still_comes_where_nothing_is_kept() {
    let studio = Studio::with(&ALL, false).await;
    studio.keep(1, Keep::Nothing).await;
    let list = Options {
        listed: [RUSH.to_owned(), MUSIC.to_owned()].into(),
        ..options()
    };
    let report = studio.follow_with(1, &list, |_| {}).await;
    assert_eq!((report.received, report.offload), (2, None));
    studio.sync(1, false).await;
    assert_eq!(studio.here(1), [RUSH, MUSIC], "the render may take hours");

    let mut index = studio.index(1);
    for path in [RUSH, MUSIC] {
        index["asked"][path] = 1.into();
    }
    let index = serde_json::to_vec(&index).unwrap();
    std::fs::write(studio.file(1, ".banc/index.json"), index).unwrap();
    assert_eq!(offload(&studio.sync(1, false).await).files, 2);
    assert_eq!(studio.left(1), [".banc"]);
    studio.close().await;
}

/// What the window and a terminal run.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_command_waits_for_the_one_that_runs() {
    let studio = Studio::with(&[(MUSIC, b"music")], false).await;
    studio.sync(1, false).await;
    let lock = std::fs::File::create(studio.file(1, ".banc/lock")).unwrap();
    lock.lock().unwrap();
    let release = async {
        let choice = studio.file(1, ".banc/keep.json");
        while !choice.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        drop(lock);
    };
    let run = |keep: &'static str| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_banc-agent"));
        command.arg("--socket").arg(&studio.agents[1].socket);
        command.args(["project", "keep", "--volume"]);
        command.arg(studio.volume(1)).args(["--", "Film", keep]);
        command
    };
    let mut everything = run("everything");
    let command = tokio::task::spawn_blocking(move || everything.output().unwrap());
    let (output, ()) = tokio::join!(command, release);
    let last = String::from_utf8(output.unwrap().stdout).unwrap();
    let last: serde_json::Value = serde_json::from_str(last.lines().last().unwrap()).unwrap();
    assert_eq!(last["type"], "done", "{last}");
    assert_eq!(last["report"]["keep"], "everything");
    assert_eq!(keep::of(&studio.volume(1), "Film"), Keep::Everything);
    studio.close().await;
}

/// The workstation of a camera assistant sends its cards, and brings nothing
/// of the others by itself. Its role never makes a file go.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_camera_assistant_receives_nothing_unasked() {
    let studio = Studio::open().await;
    for (path, content) in ALL {
        studio.write(0, path, content);
    }
    studio.sync(0, false).await;
    let own = "Rushes/D01/CamB/B001.mov";
    studio.write(1, own, b"own");
    let state = studio.server.running.state.clone();
    let lea = studio.server.machines()[1].id;
    let change = |role| {
        assert!(store::change_person_role(&mut state.db(), lea, 1, role, NOW).unwrap());
        state.connections.tell_persons();
    };
    change(PersonRole::Camera);
    studio.agents[1].wait_person(PersonRole::Camera).await;

    let report = studio.sync(1, false).await;
    assert_eq!((report.published, report.received), (1, 0), "{report:?}");
    assert_eq!(studio.here(1), Vec::<&str>::new());
    assert!(studio.file(1, own).exists());
    let socket = &studio.agents[1].socket;
    let volume = studio.volume(1);
    let media = media::look(socket, &volume, &studio.project);
    let media = media.await.unwrap();
    assert!(!media.arrives);
    assert_eq!(media.to_receive.files, 0);

    // What someone asks for comes, and so does everything for who wants it.
    let listed = Options {
        listed: [RUSH.to_owned()].into(),
        ..options()
    };
    studio.follow_with(1, &listed, |_| {}).await;
    assert_eq!(studio.here(1), [RUSH]);
    studio.keep(1, Keep::Everything).await;
    assert_eq!(studio.here(1).len(), ALL.len());

    // An editor again: as before.
    std::fs::remove_file(studio.file(1, ".banc/keep.json")).unwrap();
    std::fs::remove_file(studio.file(1, PROXY)).unwrap();
    studio.sync(1, false).await;
    assert!(!studio.file(1, PROXY).exists());
    change(PersonRole::Editor);
    studio.agents[1].wait_person(PersonRole::Editor).await;
    studio.sync(1, false).await;
    assert!(studio.file(1, PROXY).exists());
    studio.close().await;
}
