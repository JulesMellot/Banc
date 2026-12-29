//! Finished renders of Resolve brought to the team, and what a workstation
//! that renders does for the others.

use banc_agent::files::{fetch, publish};
use banc_agent::project::consolidate::{
    consolidate, Delay, Item, Options as Limits, Outcome, Render, Skip,
};
use banc_proto::project as wire;

use super::*;

const FILM: &str = "Exports/film.mov";
const SECOND: &str = "Exports/film 2.mov";

/// Larger than what a proof takes.
fn long(name: &str) -> Vec<u8> {
    name.bytes().cycle().take(100_000).collect()
}

impl Studio {
    /// A render of Paul, outside the volume.
    fn render(&self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.dir.path().join("Movies").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }

    async fn export(&self, file: &Path, timeline: &str) -> Outcome {
        let options = Limits {
            settle: Duration::from_millis(20),
            quiet: Duration::ZERO,
            ..Limits::exports()
        };
        let items = [Item {
            path: file.to_str().unwrap().to_owned(),
            agreed: false,
            render: Render {
                timeline: Some(timeline.to_owned()),
                on_proxies: Some(2),
            },
            folder: None,
        }];
        let socket = &self.agents[0].socket;
        let found = consolidate(socket, &self.volume(0), &self.project, &items, &options).await;
        found.unwrap().remove(0).outcome
    }

    /// The exports of the team, with their timeline.
    async fn exports(&self) -> Vec<(String, Option<String>)> {
        let request = Request::Project {
            request: wire::Request::Browse {
                project: self.project.id,
                search: "Exports/".to_owned(),
                retired: false,
                before: None,
            },
        };
        let Response::Project {
            reply: wire::Reply::Browsed { files },
        } = self.agents[1].ask(&request).await
        else {
            panic!("a list");
        };
        // Told by the render, and kept with the timeline.
        let seen = |f: &wire::FileSummary| f.on_proxies == f.timeline.as_ref().map(|_| 2);
        assert!(files.iter().all(seen), "{files:?}");
        let mut files: Vec<_> = files.into_iter().map(|f| (f.path, f.timeline)).collect();
        files.sort();
        files
    }

    /// As the session helper writes it. `left`: the job left the queue.
    fn unfinished(&self, path: &Path, left: bool) {
        let metadata = path.metadata().unwrap();
        let stamp = serde_json::json!({
            "size": metadata.len(), "modified": metadata.modified().unwrap(),
        });
        let entry = serde_json::json!([{
            "path": path.to_str().unwrap(), "left": left.then_some(stamp),
        }]);
        self.write(
            0,
            ".banc/renders/unfinished.json",
            entry.to_string().as_bytes(),
        );
    }

    fn names(&self, who: usize) -> Vec<String> {
        let entries = std::fs::read_dir(self.file(who, "Exports")).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }
}

fn target(outcome: &Outcome) -> &str {
    match outcome {
        Outcome::Ready { target, .. } => target,
        other => panic!("{other:?}"),
    }
}

fn exported(path: &str, timeline: &str) -> (String, Option<String>) {
    (path.to_owned(), Some(timeline.to_owned()))
}

async fn studio() -> Studio {
    let studio = Studio::open().await;
    studio.sync(0, false).await;
    studio
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_render_made_elsewhere_is_copied_and_published_with_its_timeline() {
    let studio = studio().await;
    let render = studio.render("film.mov", b"first cut");
    // The same outcome when the session helper asks again.
    for _ in 0..2 {
        assert_eq!(target(&studio.export(&render, "Montage v1").await), FILM);
    }
    assert_eq!(studio.exports().await, [exported(FILM, "Montage v1")]);
    assert_eq!(std::fs::read(&render).unwrap(), b"first cut");
    assert_eq!(studio.read(0, FILM), b"first cut");
    // On demand for the others.
    assert_eq!(counts(&studio.sync(1, false).await), (0, 0, 1));

    // Rendered again to the same path: another export, the first one stays.
    std::fs::write(&render, b"second cut").unwrap();
    assert_eq!(target(&studio.export(&render, "Montage v2").await), SECOND);
    let expected = [exported(SECOND, "Montage v2"), exported(FILM, "Montage v1")];
    assert_eq!(studio.exports().await, expected);
    // The same content under the same name in another folder: reused.
    let same = studio.render("again/film.mov", b"first cut");
    assert_eq!(target(&studio.export(&same, "Montage v1").await), FILM);
    assert_eq!(studio.names(0), ["film 2.mov", "film.mov"]);
    assert_eq!(counts(&studio.sync(0, false).await), (0, 0, 0));
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_render_made_in_the_exports_is_published_where_it_is() {
    let studio = studio().await;
    studio.write(0, FILM, b"first cut");
    let render = studio.file(0, FILM);
    assert_eq!(target(&studio.export(&render, "Montage").await), FILM);
    assert_eq!(studio.names(0), ["film.mov"], "without a copy");

    // Written over the published one, which the team keeps.
    studio.wait_depot(1).await;
    studio.write(0, FILM, b"second cut");
    for _ in 0..2 {
        assert_eq!(target(&studio.export(&render, "Montage").await), SECOND);
    }
    assert_eq!(studio.names(0), ["film 2.mov"], "moved, not copied");
    let expected = [exported(SECOND, "Montage"), exported(FILM, "Montage")];
    assert_eq!(studio.exports().await, expected);
    assert_eq!(counts(&studio.sync(0, false).await), (0, 0, 1));
    studio.wait_depot(2).await;
    studio.sync(1, true).await;
    assert_eq!(studio.read(1, SECOND), b"second cut");

    // Elsewhere in the project, it goes to the team as any file there.
    studio.write(0, "Media/flat.mov", b"flat");
    let media = studio.file(0, "Media/flat.mov");
    assert_eq!(studio.export(&media, "Montage").await, Outcome::Inside);
    studio.close().await;
}

/// Each step of a pass that is cut, without what it would have written.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_cut_export_makes_no_second_copy() {
    let studio = studio().await;
    let render = studio.render("film.mov", b"cut");
    let private = studio.file(0, ".banc/consolidation");
    std::fs::create_dir_all(&private).unwrap();
    // During the copy, then once in place and neither remembered nor
    // published.
    std::fs::write(private.join("copy.tmp"), b"cu").unwrap();
    studio.write(0, FILM, b"cut");
    assert_eq!(target(&studio.export(&render, "Montage").await), FILM);
    assert_eq!(studio.names(0), ["film.mov"]);
    // Copied and remembered, then any synchronization publishes it with its
    // timeline.
    let other = studio.render("teaser.mov", b"teaser");
    assert_eq!(
        target(&studio.export(&other, "Teaser").await),
        "Exports/teaser.mov"
    );
    let memory = private.join("exports.json");
    let json = std::fs::read_to_string(&memory).unwrap();
    let json = json.replace("teaser.mov", "trailer.mov");
    std::fs::write(&memory, json).unwrap();
    std::fs::rename(
        studio.file(0, "Exports/teaser.mov"),
        studio.file(0, "Exports/trailer.mov"),
    )
    .unwrap();
    assert_eq!(studio.sync(0, false).await.published, 1);
    let exports = studio.exports().await;
    assert!(exports.contains(&exported("Exports/trailer.mov", "Teaser")));
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn two_people_export_under_the_same_name() {
    let studio = studio().await;
    studio.sync(1, false).await;
    // Copied by Paul, not published yet when Léa publishes hers.
    let render = studio.render("film.mov", b"of paul");
    studio.export(&render, "Paul").await;
    let memory = studio.file(0, ".banc/consolidation/exports.json");
    let json = std::fs::read_to_string(&memory).unwrap();
    let json = json.replace(r#""published":true"#, r#""published":false"#);
    let json = json.replace(
        r#""target":"Exports/film.mov""#,
        r#""target":"Exports/cut.mov""#,
    );
    std::fs::write(&memory, json).unwrap();
    std::fs::rename(studio.file(0, FILM), studio.file(0, "Exports/cut.mov")).unwrap();
    studio.write(1, "Exports/cut.mov", b"of lea");
    studio.sync(1, false).await;

    let outcome = studio.export(&render, "Paul").await;
    assert_eq!(target(&outcome), "Exports/cut 2.mov");
    assert_eq!(studio.names(0), ["cut 2.mov"], "no second copy");
    let exports = studio.exports().await;
    assert!(exports.contains(&("Exports/cut.mov".to_owned(), None)));
    assert!(exports.contains(&exported("Exports/cut 2.mov", "Paul")));
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn what_is_not_one_finished_file_is_not_exported() {
    let studio = studio().await;
    let skipped = |reason| Outcome::Skipped { reason };
    let image = studio.render("film_00086400.dpx", b"x");
    assert_eq!(studio.export(&image, "A").await, skipped(Skip::Sequence));
    let folder = studio.dir.path().join("Movies");
    assert_eq!(studio.export(&folder, "A").await, skipped(Skip::NotAFile));
    let missing = folder.join("gone.mov");
    assert_eq!(studio.export(&missing, "A").await, Outcome::Absent);
    let empty = studio.render("empty.mov", b"");
    let busy = Outcome::Later {
        reason: Delay::Busy,
    };
    assert_eq!(studio.export(&empty, "A").await, busy);
    assert!(studio.names(0).is_empty());
    studio.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn an_unfinished_render_is_never_published() {
    let studio = studio().await;
    studio.write(0, FILM, b"half");
    let render = studio.file(0, FILM);
    for left in [false, true] {
        studio.unfinished(&render, left);
        let report = studio.sync(0, true).await;
        assert_eq!(report.published, 0);
        let kinds: Vec<_> = report.issues.iter().map(|issue| issue.kind).collect();
        assert_eq!(kinds, [IssueKind::Unfinished]);
    }
    assert!(studio.exports().await.is_empty());
    // The person put another file there after the job was removed.
    studio.write(0, FILM, b"by hand, complete");
    assert_eq!(counts(&studio.sync(0, false).await), (1, 0, 0));

    // Finished: its export goes, although the list still has it.
    studio.write(0, "Exports/next.mov", b"done");
    let next = studio.file(0, "Exports/next.mov");
    studio.unfinished(&next, false);
    assert_eq!(
        target(&studio.export(&next, "Next").await),
        "Exports/next.mov"
    );
    studio.close().await;
}

async fn say_busy(agent: &Agent, seconds: u32) {
    let answer = agent.ask(&Request::Busy { seconds }).await;
    assert_eq!(answer, Response::BusyNoted);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn a_workstation_that_renders_sends_nothing_and_still_proves() {
    let mut studio = studio().await;
    studio.stop_depot().await;
    let (rush, small) = ("Rushes/D01/CamA/A001.mov", "Audio/a.wav");
    studio.write(0, rush, &long("rush"));
    studio.write(0, small, b"small");
    studio.sync(0, false).await;
    say_busy(&studio.agents[0], 180).await;

    let report = studio.sync(1, true).await;
    let kinds: Vec<_> = report.issues.iter().map(|i| (&*i.path, i.kind)).collect();
    assert_eq!(kinds, [(rush, IssueKind::SourceRenders)], "it waits");
    // What a proof takes is still given, and holds the proofs true.
    assert_eq!(studio.read(1, small), b"small");

    // The render is over. Nothing was held against this machine.
    say_busy(&studio.agents[0], 0).await;
    assert_eq!(counts(&studio.sync(1, true).await), (0, 1, 0));
    assert_eq!(studio.read(1, rush), long("rush"));
    studio.close().await;
}

/// Whatever is said to it: nobody renders on a depot.
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn the_others_get_the_file_from_the_depot_meanwhile() {
    let studio = studio().await;
    let content = long("rush");
    let file = studio.render("rush.mov", &content);
    let hash = publish(&studio.agents[0].socket, &file).await.unwrap();
    studio.wait_depot(1).await;
    say_busy(&studio.agents[0], 180).await;
    say_busy(&studio.agents[2], 180).await;
    let received = studio.dir.path().join("received.mov");
    let socket = &studio.agents[1].socket;
    fetch(socket, hash, &received).await.unwrap();
    assert_eq!(std::fs::read(&received).unwrap(), content);

    // The workstation that renders still proves that it holds the file.
    say_busy(&studio.agents[1], 180).await;
    studio.close().await;
}
