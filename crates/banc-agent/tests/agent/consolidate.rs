//! Files imported from elsewhere, brought into the project with a real
//! server and two workstations. The sources stay as they were in every test.

use banc_agent::project::consolidate::{
    consolidate, Delay, Found, Item, Options as Limits, Outcome, Render, Skip,
};

use super::*;

fn limits() -> Limits {
    Limits {
        settle: Duration::from_millis(20),
        quiet: Duration::ZERO,
        ask_above: 1000,
        exports: false,
    }
}

impl Studio {
    /// A file of Paul, outside the volume.
    fn download(&self, name: &str, content: &[u8]) -> String {
        let path = self.dir.path().join("downloads").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path.to_str().unwrap().to_owned()
    }

    async fn try_bring(&self, items: &[Item]) -> Result<Vec<Found>, String> {
        let socket = &self.agents[0].socket;
        consolidate(socket, &self.volume(0), &self.project, items, &limits())
            .await
            .map_err(|error| error.code)
    }

    async fn bring(&self, paths: &[&str]) -> Vec<Outcome> {
        let item = |path: &&str| Item {
            path: (*path).to_owned(),
            agreed: false,
            render: Render::default(),
            folder: None,
        };
        let items: Vec<_> = paths.iter().map(item).collect();
        let found = self.try_bring(&items).await.unwrap();
        found.into_iter().map(|one| one.outcome).collect()
    }

    fn ready(&self, target: &str) -> Outcome {
        // Written as the system does: with `\` alone on Windows.
        let file: PathBuf = self.file(0, target).components().collect();
        Outcome::Ready {
            target: target.to_owned(),
            bytes: file.metadata().unwrap().len(),
            file: file.to_str().unwrap().to_owned(),
        }
    }

    fn in_audio(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.file(0, "Audio")).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name());
        let mut names: Vec<_> = names.map(|name| name.into_string().unwrap()).collect();
        names.sort();
        names
    }
}

/// Synchronized once, as a project open in Resolve is.
async fn studio() -> Studio {
    let studio = Studio::open().await;
    studio.sync(0, false).await;
    studio
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_file_of_downloads_reaches_the_team() {
    let studio = studio().await;
    let music = studio.download("theme.wav", b"music");
    let logo = studio.download("logo.png", b"logo");
    let outcomes = studio.bring(&[&music, &logo]).await;
    let expected = [
        studio.ready("Audio/theme.wav"),
        studio.ready("Graphics/logo.png"),
    ];
    assert_eq!(outcomes, expected);
    assert_eq!(std::fs::read(&music).unwrap(), b"music");
    assert_eq!(counts(&studio.sync(1, false).await), (0, 2, 0));
    assert_eq!(studio.read(1, "Audio/theme.wav"), b"music");
    // They have their clips: nobody imports them.
    for who in [0, 1] {
        assert_eq!(studio.fresh(who).await, [""; 0]);
    }
    assert!(!studio.file(0, ".banc/consolidation/copy.tmp").exists());

    // The replacement waits, and is asked again: nothing more is written.
    // Even once the source is gone, or the copy has a newer revision.
    assert_eq!(studio.bring(&[&music]).await, expected[..1]);
    studio.write(0, "Audio/theme.wav", b"mixed again");
    studio.sync(0, false).await;
    assert_eq!(
        studio.bring(&[&music]).await,
        [studio.ready("Audio/theme.wav")]
    );
    std::fs::remove_file(&music).unwrap();
    assert_eq!(
        studio.bring(&[&music]).await,
        [studio.ready("Audio/theme.wav")]
    );
    assert_eq!(studio.in_audio(), ["theme.wav"]);
    studio.close().await;
}

/// Each step of a pass that is cut, without what it would have written.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_cut_pass_never_makes_a_second_copy() {
    let studio = studio().await;
    let music = studio.download("theme.wav", b"music");
    let private = studio.file(0, ".banc/consolidation");
    std::fs::create_dir_all(&private).unwrap();
    // During the copy.
    std::fs::write(private.join("copy.tmp"), b"mus").unwrap();
    // In place, not remembered, not published.
    studio.write(0, "Audio/theme.wav", b"music");
    assert_eq!(
        studio.bring(&[&music]).await,
        [studio.ready("Audio/theme.wav")]
    );
    // Published, and the memory is lost or unreadable.
    std::fs::write(private.join("copies.json"), b"{").unwrap();
    assert_eq!(
        studio.bring(&[&music]).await,
        [studio.ready("Audio/theme.wav")]
    );
    assert_eq!(studio.in_audio(), ["theme.wav"]);
    assert!(!private.join("copy.tmp").exists());
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn another_file_with_the_same_name_is_renamed() {
    let studio = studio().await;
    studio.write(1, "Audio/Theme.wav", b"of Lea");
    studio.sync(1, false).await;
    // Paul has not received it yet.
    let first = studio.download("1/theme.wav", b"first");
    let same = studio.download("2/theme.wav", b"first");
    let theirs = studio.download("3/theme.wav", b"of Lea");
    let outcomes = studio.bring(&[&first, &same, &theirs]).await;
    let second = studio.ready("Audio/theme 2.wav");
    let expected = [second.clone(), second, studio.ready("Audio/Theme.wav")];
    assert_eq!(outcomes, expected);
    assert_eq!(studio.in_audio(), ["Theme.wav", "theme 2.wav"]);
    assert_eq!(studio.read(0, "Audio/Theme.wav"), b"of Lea");
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn what_must_wait_or_stay_is_not_copied() {
    let studio = studio().await;
    let large = studio.download("large.wav", &[1; 1001]);
    let empty = studio.download("empty.wav", b"");
    let raw = studio.download("a.braw", b"raw");
    let odd = studio.download("a.xyz", b"odd");
    let absent = "/Users/lea/theme.wav";
    let outcomes = studio.bring(&[&large, &empty, &raw, &odd, absent]).await;
    let skipped = |reason| Outcome::Skipped { reason };
    let busy = Outcome::Later {
        reason: Delay::Busy,
    };
    let expected = [
        Outcome::Ask { bytes: 1001 },
        busy.clone(),
        skipped(Skip::Camera),
        skipped(Skip::UnknownType),
        Outcome::Absent,
    ];
    assert_eq!(outcomes, expected);
    assert!(studio.in_audio().is_empty());

    // Written a moment ago: perhaps not finished.
    let recent = studio.download("recent.wav", b"x");
    let item = |path: &str, agreed| Item {
        path: path.to_owned(),
        agreed,
        render: Render::default(),
        folder: None,
    };
    let options = Limits {
        quiet: Duration::from_secs(60),
        ..limits()
    };
    let items = [item(&recent, true)];
    let (socket, volume) = (&studio.agents[0].socket, studio.volume(0));
    let found = consolidate(socket, &volume, &studio.project, &items, &options).await;
    assert_eq!(found.unwrap()[0].outcome, busy);

    // Someone agreed.
    let found = studio.try_bring(&[item(&large, true)]).await.unwrap();
    assert_eq!(found[0].outcome, studio.ready("Audio/large.wav"));
    studio.close().await;
}

/// Decided: a colleague may not have the other project.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_file_of_another_project_is_copied_and_one_of_this_project_is_not() {
    let studio = studio().await;
    let other = studio.volume(0).join("Pub/Audio/jingle.wav");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    std::fs::write(&other, b"jingle").unwrap();
    studio.write(0, "Audio/own.wav", b"own");
    let own = studio.file(0, "Audio/own.wav");
    let outcomes = studio
        .bring(&[other.to_str().unwrap(), own.to_str().unwrap()])
        .await;
    assert_eq!(
        outcomes,
        [studio.ready("Audio/jingle.wav"), Outcome::Inside]
    );
    assert_eq!(std::fs::read(&other).unwrap(), b"jingle");
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn nothing_is_copied_while_something_else_works_on_the_project() {
    let studio = studio().await;
    let path = studio.download("theme.wav", b"music");
    let items = [Item {
        path,
        agreed: false,
        render: Render::default(),
        folder: None,
    }];
    for (file, code) in [
        (".banc/lock", "project_syncing"),
        (".banc/ingest/lock", "ingest_running"),
    ] {
        let file = studio.file(0, file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let held = std::fs::File::create(file).unwrap();
        held.lock().unwrap();
        assert_eq!(studio.try_bring(&items).await.unwrap_err(), code);
    }
    assert!(studio.in_audio().is_empty());
    studio.close().await;
}
