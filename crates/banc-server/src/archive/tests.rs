use banc_proto::hash::Hash;
use banc_proto::project::{Reply, ResolveLink, ResolveProject};
use banc_proto::render;

use super::*;
use crate::projects::tests::{committed, Team, NOW};

const PAUL: u8 = 1;
const LEA: u8 = 2;
const DEPOT: u8 = 3;
const LOGO: &str = "Graphics/logo.png";
const RUSH: &str = "Rushes/D01/CamA/A001.mov";

impl Team {
    fn standing(&self, now: i64) -> Standing {
        let context = Context {
            present: &self.present,
            connected: &|_| false,
        };
        standing(&self.db, &context, self.project, now)
            .unwrap()
            .unwrap()
    }

    fn archive_with(&mut self, agreed: Agreed) -> Result<(), Failed> {
        let context = Context {
            present: &self.present,
            connected: &|_| false,
        };
        archive(&mut self.db, &context, 1, self.project, agreed, NOW).unwrap()
    }

    fn archive(&mut self) -> Result<(), Failed> {
        self.archive_with(Agreed::default())
    }

    fn refuses(&mut self, request: Request) -> Refusal {
        match self.ask(PAUL, request) {
            Reply::Refused { reason } => reason,
            other => panic!("{other:?}"),
        }
    }

    fn version(&mut self, content: &[u8]) -> Reply {
        let hash = self.announce(PAUL, content);
        let project = self.project;
        self.ask(
            PAUL,
            Request::PublishVersion {
                project,
                hash,
                base: None,
                comment: String::new(),
            },
        )
    }

    fn matches(&mut self, version: u32, ago: u32, now: i64) {
        let project = self.project;
        let request = Request::VersionMatches {
            project,
            version,
            ago,
        };
        assert_eq!(self.ask_at(PAUL, request, now), Reply::Noted);
    }
}

/// A project whose files are all at the depot.
fn team() -> Team {
    let mut team = Team::new();
    for (path, content) in [(LOGO, &b"logo"[..]), (RUSH, b"rush")] {
        team.publish(PAUL, path, content, 0);
        team.announce(DEPOT, content);
    }
    team
}

const BLOCKED: Result<(), Failed> = Err(Failed::Refused(Refused::Blocked));
const NOT_AGREED: Result<(), Failed> = Err(Failed::Refused(Refused::NotAgreed));

#[test]
fn an_archived_project_can_be_read_and_nothing_else() {
    let mut team = team();
    let before = team.files(0);
    assert_eq!(team.archive(), Ok(()));
    assert_eq!(team.archive(), Err(Failed::Moved));
    let project = team.project;
    let hash = team.announce(PAUL, b"late");
    let path = || LOGO.to_owned();
    for request in [
        Request::Commit {
            project,
            path: path(),
            hash,
            base: 1,
            timeline: None,
            on_proxies: None,
            by_hand: false,
            in_resolve: false,
        },
        Request::Restore {
            project,
            path: path(),
            revision: 1,
            base: 1,
        },
        Request::Retire {
            project,
            path: path(),
            revision: 1,
            retired: true,
        },
        Request::PublishVersion {
            project,
            hash,
            base: None,
            comment: String::new(),
        },
        Request::OpenInResolve { project },
        Request::LinkResolve {
            project,
            resolve: ResolveProject {
                id: "a".to_owned(),
                name: "Film".to_owned(),
            },
        },
    ] {
        assert_eq!(team.refuses(request), Refusal::Archived);
    }
    let (files, latest) = team.files(0);
    assert_eq!(files, before.0);
    assert!(latest > before.1);
    let Reply::Projects { projects, .. } = team.ask(
        LEA,
        Request::List {
            after: 0,
            numbered: true,
        },
    ) else {
        panic!("projects expected");
    };
    assert_eq!(projects[0].archived_at, Some(NOW));

    assert_eq!(reopen(&mut team.db, 1, project, NOW).unwrap(), Ok(()));
    assert_eq!(
        reopen(&mut team.db, 1, project, NOW).unwrap(),
        Err(Failed::Moved)
    );
    assert_eq!(team.publish(PAUL, LOGO, b"late", 1), committed(LOGO, 2));
}

#[test]
fn every_content_has_to_be_at_the_depot() {
    let mut team = team();
    team.publish(PAUL, LOGO, b"second", 1);
    assert_eq!(team.standing(NOW).waiting.names, [LOGO]);
    assert_eq!(team.archive(), BLOCKED);
    team.announce(DEPOT, b"second");
    // An old revision too, as long as someone has it.
    team.publish(PAUL, LOGO, b"third", 2);
    team.announce(DEPOT, b"third");
    team.db
        .execute(
            "DELETE FROM blob_locations WHERE machine_id = 3
             AND blob_id = (SELECT id FROM blobs WHERE hash = ?1)",
            [Hash::of(b"second").to_string()],
        )
        .unwrap();
    assert_eq!(team.standing(NOW).waiting.names, ["Graphics/logo.png (2)"]);
    assert_eq!(team.archive(), BLOCKED);
    // Paul freed it, and nobody has it any more.
    team.db
        .execute(
            "DELETE FROM blob_locations WHERE blob_id =
             (SELECT id FROM blobs WHERE hash = ?1)",
            [Hash::of(b"second").to_string()],
        )
        .unwrap();
    let standing = team.standing(NOW);
    assert_eq!((standing.waiting.files, standing.lost.files), (0, 1));
    assert_eq!(standing.away, ["Paul"]);
    assert_eq!(team.archive(), NOT_AGREED);
    let agreed = Agreed {
        lost: 1,
        ..Agreed::default()
    };
    assert_eq!(team.archive_with(agreed), Ok(()));
}

#[test]
fn a_file_that_nobody_has_must_be_retired_first() {
    let mut team = team();
    team.db.execute("DELETE FROM blob_locations", []).unwrap();
    assert_eq!(team.standing(NOW).missing.files, 2);
    let agreed = Agreed {
        lost: 9,
        without_version: true,
        ..Agreed::default()
    };
    assert_eq!(team.archive_with(agreed), BLOCKED);
}

#[test]
fn the_last_version_counts_if_nobody_opened_the_project_since() {
    let mut team = team();
    assert_eq!(team.standing(NOW).version, Final::NotNeeded);
    let project = team.project;
    team.ask(
        PAUL,
        Request::LinkResolve {
            project,
            resolve: ResolveProject {
                id: "abc".to_owned(),
                name: "Film".to_owned(),
            },
        },
    );
    assert_eq!(team.standing(NOW).version, Final::Unsure { last: None });
    assert_eq!(team.archive(), NOT_AGREED);

    team.version(b"drp 1");
    team.announce(DEPOT, b"drp 1");
    let last = Some(Last {
        number: 1,
        published_at: NOW,
    });
    assert_eq!(team.standing(NOW).version, Final::Unsure { last });
    let good = Final::Matches {
        number: 1,
        published_at: NOW,
    };
    team.matches(1, 0, NOW + 10);
    assert_eq!(team.standing(NOW).version, good);

    // Someone opens it: it may change.
    let present = |resolve: Option<&str>| Request::Present {
        resolve: resolve.map(str::to_owned),
        library: None,
    };
    team.ask_at(LEA, present(Some("abc")), NOW + 20);
    let standing = team.standing(NOW + 20);
    assert_eq!(standing.open, ["Léa/Zoé"]);
    assert!(matches!(standing.version, Final::Unsure { .. }));
    team.ask_at(LEA, present(None), NOW + 30);
    // Exported before Léa opened it, and said only now.
    team.matches(1, 60, NOW + 40);
    assert!(matches!(
        team.standing(NOW + 40).version,
        Final::Unsure { .. }
    ));
    team.matches(1, 5, NOW + 40);
    assert_eq!(team.standing(NOW + 40).version, good);

    // Another version is the last one now. What is said of the first one
    // means nothing any more.
    team.version(b"drp 2");
    team.announce(DEPOT, b"drp 2");
    team.matches(1, 0, NOW + 50);
    assert!(matches!(
        team.standing(NOW + 50).version,
        Final::Unsure { .. }
    ));
    let agreed = Agreed {
        without_version: true,
        ..Agreed::default()
    };
    assert_eq!(team.archive_with(agreed), Ok(()));
    let version: u32 = team
        .db
        .query_row("SELECT final_version FROM projects", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 2);
}

#[test]
fn someone_in_the_project_keeps_it_open() {
    let mut team = team();
    let project = team.project;
    let resolve = ResolveProject {
        id: "abc".to_owned(),
        name: "Film".to_owned(),
    };
    team.ask(PAUL, Request::LinkResolve { project, resolve });
    team.version(b"drp");
    team.announce(DEPOT, b"drp");
    let request = Request::Present {
        resolve: Some("abc".to_owned()),
        library: None,
    };
    team.ask(PAUL, request);
    let agreed = Agreed {
        without_version: true,
        ..Agreed::default()
    };
    assert_eq!(team.archive_with(agreed), BLOCKED);
}

#[test]
fn a_reopened_project_that_left_the_library_starts_from_its_last_version() {
    let mut team = team();
    let project = team.project;
    team.version(b"drp 1");
    team.announce(DEPOT, b"drp 1");
    team.matches(1, 0, NOW);
    let open = |team: &mut Team| match team.ask(PAUL, Request::OpenInResolve { project }) {
        Reply::Resolve { link, .. } => link,
        other => panic!("{other:?}"),
    };
    // Never archived: nothing changes.
    assert_eq!(open(&mut team), ResolveLink::Create);
    assert_eq!(team.archive(), Ok(()));
    reopen(&mut team.db, 1, project, NOW).unwrap().unwrap();
    team.version(b"drp 2");
    let ResolveLink::Restore { version } = open(&mut team) else {
        panic!("a version expected");
    };
    assert_eq!((version.number, version.hash), (2, Hash::of(b"drp 2")));
    // One machine at a time, as for a new project.
    let link = match team.ask(LEA, Request::OpenInResolve { project }) {
        Reply::Resolve { link, .. } => link,
        other => panic!("{other:?}"),
    };
    assert!(matches!(link, ResolveLink::Creating { .. }));
    let resolve = ResolveProject {
        id: "abc".to_owned(),
        name: "Film".to_owned(),
    };
    team.ask(
        PAUL,
        Request::LinkResolve {
            project,
            resolve: resolve.clone(),
        },
    );
    assert_eq!(open(&mut team), ResolveLink::Linked { project: resolve });
}

#[test]
fn renders_that_wait_are_cancelled_and_one_in_progress_blocks() {
    let mut team = team();
    team.version(b"drp");
    team.announce(DEPOT, b"drp");
    team.matches(1, 0, NOW);
    let job = |team: &Team, state: &str| {
        team.db
            .execute(
                "INSERT INTO render_jobs (project_id, version, timeline, preset, own_only,
                 asked_by, asked_at, state) VALUES (?1, 1, 'a', 'b', 0, 1, 0, ?2)",
                params![team.project, state],
            )
            .unwrap();
    };
    job(&team, "waiting");
    job(&team, "running");
    let standing = team.standing(NOW);
    assert_eq!((standing.queued, standing.rendering), (1, 1));
    assert_eq!(team.archive(), BLOCKED);
    team.db
        .execute("UPDATE render_jobs SET state = 'done' WHERE id = 2", [])
        .unwrap();
    assert_eq!(team.archive(), Ok(()));
    let cancelled: (String, String) = team
        .db
        .query_row(
            "SELECT state, failure FROM render_jobs WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    // Whoever asked for it waits for nothing any more.
    let told: Vec<String> = team
        .db
        .prepare("SELECT event FROM news")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("project_archived"), "{told:?}");
    let reason = render::Failure::ProjectArchived.as_str().to_owned();
    assert_eq!(cancelled, ("cancelled".to_owned(), reason));
}
