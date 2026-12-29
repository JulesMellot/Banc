use banc_proto::project::Request;

use super::*;
use crate::projects::tests::{committed, Team, NOW};

const LOGO: &str = "Graphics/logo.png";

fn restore(team: &mut Team, machine: u8, revision: u32, base: u32) -> Reply {
    let project = team.project;
    team.ask(
        machine,
        Request::Restore {
            project,
            path: LOGO.to_owned(),
            revision,
            base,
        },
    )
}

fn retire(team: &mut Team, machine: u8, revision: u32, retired: bool) -> Reply {
    let project = team.project;
    team.ask(
        machine,
        Request::Retire {
            project,
            path: LOGO.to_owned(),
            revision,
            retired,
        },
    )
}

fn history(team: &mut Team, before: Option<u32>) -> Vec<FileRevision> {
    let project = team.project;
    let path = LOGO.to_owned();
    let request = Request::History {
        project,
        path,
        before,
    };
    match team.ask(1, request) {
        Reply::History { revisions } => revisions,
        other => panic!("{other:?}"),
    }
}

fn browse(team: &mut Team, search: &str, retired: bool, before: Option<i64>) -> Vec<FileSummary> {
    let request = Request::Browse {
        project: team.project,
        search: search.to_owned(),
        retired,
        before,
    };
    match team.ask(1, request) {
        Reply::Browsed { files } => files,
        other => panic!("{other:?}"),
    }
}

fn is_retired(team: &mut Team) -> bool {
    let request = Request::Files {
        project: team.project,
        after: 0,
    };
    let Reply::Files { files, .. } = team.ask(1, request) else {
        panic!("files expected");
    };
    files.iter().find(|file| file.path == LOGO).unwrap().retired
}

fn events(team: &Team, kind: &str) -> i64 {
    let count = "SELECT count(*) FROM events WHERE kind = ?1";
    team.db.query_row(count, [kind], |row| row.get(0)).unwrap()
}

fn role(team: &Team, machine: u8, role: &str) {
    let update = "UPDATE machines SET person_role = ?2 WHERE id = ?1";
    team.db.execute(update, params![machine, role]).unwrap();
}

#[test]
fn restoring_adds_a_revision_and_changes_no_other() {
    let mut team = Team::new();
    team.publish(1, LOGO, b"one", 0);
    team.publish(2, LOGO, b"two", 1);
    let before = history(&mut team, None);
    assert_eq!(restore(&mut team, 1, 1, 2), committed(LOGO, 3));
    // The same request again: the answer was lost on the way.
    assert_eq!(restore(&mut team, 1, 1, 2), committed(LOGO, 3));

    let after = history(&mut team, None);
    assert_eq!(after[1..], before);
    assert_eq!((after[0].revision, after[0].restored_from), (3, Some(1)));
    assert_eq!(after[0].hash, before[1].hash);
    assert_eq!(
        (after[0].user.as_str(), after[0].published_at),
        ("Paul", NOW)
    );
    assert_eq!(team.files(2), (vec![(LOGO.to_owned(), 3)], 3));
    assert_eq!(events(&team, "project_file_restored"), 1);
}

#[test]
fn restoring_over_a_change_nobody_saw_keeps_both() {
    let mut team = Team::new();
    team.publish(1, LOGO, b"one", 0);
    team.publish(1, LOGO, b"two", 1);
    team.publish(2, LOGO, b"three", 2);
    let kept = "Graphics/logo (Paul, 11-11).png";
    assert_eq!(restore(&mut team, 1, 1, 2), committed(kept, 1));
    assert_eq!(history(&mut team, None).len(), 3, "the path is untouched");
}

#[test]
fn a_content_the_machine_does_not_hold_is_not_restored() {
    let mut team = Team::new();
    team.publish(1, LOGO, b"one", 0);
    team.publish(1, LOGO, b"two", 1);
    let refusal = refused(Refusal::NotAnnounced);
    assert_eq!(restore(&mut team, 2, 1, 2), refusal);
    team.db.execute("DELETE FROM blob_locations", []).unwrap();
    assert_eq!(restore(&mut team, 1, 1, 2), refusal);
    assert_eq!(team.files(0), (vec![(LOGO.to_owned(), 2)], 2));
    let held: Vec<_> = history(&mut team, None).iter().map(|r| r.copies).collect();
    assert_eq!(held, [0, 0]);

    let unknown = refused(Refusal::UnknownFile);
    assert_eq!(restore(&mut team, 1, 9, 2), unknown);
    team.publish(1, "Audio/a.wav", b"a", 0);
    team.db
        .execute("DELETE FROM project_files WHERE path = ?1", [LOGO])
        .unwrap();
    assert_eq!(restore(&mut team, 1, 1, 2), unknown);
    assert_eq!(retire(&mut team, 1, 2, true), unknown);
}

#[test]
fn a_retired_file_keeps_everything_and_comes_back() {
    let mut team = Team::new();
    team.publish(1, LOGO, b"one", 0);
    team.announce(3, b"one");
    assert_eq!(retire(&mut team, 2, 1, true), committed(LOGO, 1));
    assert_eq!(retire(&mut team, 2, 1, true), committed(LOGO, 1));
    assert!(is_retired(&mut team));
    assert_eq!(team.files(1), (vec![(LOGO.to_owned(), 1)], 2), "once");
    let kept = &history(&mut team, None)[0];
    assert_eq!((kept.copies, kept.at_depot), (2, true));
    let count = crate::projects::all(&team.db).unwrap()[0].files;
    assert_eq!(count, 0);

    assert_eq!(retire(&mut team, 1, 1, false), committed(LOGO, 1));
    assert!(!is_retired(&mut team));
    assert_eq!(events(&team, "project_file_retired"), 1);
    assert_eq!(events(&team, "project_file_returned"), 1);
}

#[test]
fn nobody_retires_what_they_have_not_seen_or_may_not() {
    let mut team = Team::new();
    team.publish(1, LOGO, b"one", 0);
    team.publish(2, LOGO, b"two", 1);
    assert_eq!(retire(&mut team, 1, 1, true), refused(Refusal::Changed));
    role(&team, 1, "colorist");
    for (machine, revision) in [(1, 2), (3, 2)] {
        let answer = retire(&mut team, machine, revision, true);
        assert_eq!(answer, refused(Refusal::NotAllowed));
    }
    assert!(!is_retired(&mut team));
    // A colorist publishes, and so restores.
    assert_eq!(restore(&mut team, 1, 1, 2), committed(LOGO, 3));
    assert_eq!(restore(&mut team, 3, 1, 3), refused(Refusal::NotAllowed));
    role(&team, 1, "admin");
    assert_eq!(retire(&mut team, 1, 3, true), committed(LOGO, 3));
}

/// Whoever asks, an older agent included, a content the team already had
/// does not bring a retired file back, and changes nothing.
#[test]
fn a_retired_file_is_not_published_again_by_who_still_has_it() {
    let mut team = Team::new();
    team.publish(1, LOGO, b"one", 0);
    team.publish(1, LOGO, b"two", 1);
    retire(&mut team, 1, 2, true);
    let (_, position) = team.files(0);
    for _ in 0..2 {
        assert_eq!(team.publish(2, LOGO, b"two", 0), committed(LOGO, 2));
        assert_eq!(team.publish(2, LOGO, b"one", 0), committed(LOGO, 1));
    }
    assert!(is_retired(&mut team));
    assert_eq!(team.files(0).1, position, "nobody is told anything");
}

#[test]
fn someones_work_brings_a_retired_file_back() {
    // Changed after it was retired.
    let mut team = Team::new();
    team.publish(1, LOGO, b"one", 0);
    retire(&mut team, 1, 1, true);
    assert_eq!(team.publish(2, LOGO, b"changed", 1), committed(LOGO, 2));
    assert!(!is_retired(&mut team));
    // Another file under the same path: the old ones stay in the history.
    retire(&mut team, 1, 2, true);
    assert_eq!(team.publish(2, LOGO, b"new", 0), committed(LOGO, 3));
    assert!(!is_retired(&mut team));
    assert_eq!(history(&mut team, None).len(), 3);
    // Changed from a revision that was no longer the last one.
    retire(&mut team, 1, 3, true);
    let kept = "Graphics/logo (Paul, 11-11).png";
    assert_eq!(team.publish(1, LOGO, b"late", 2), committed(kept, 1));
    assert!(is_retired(&mut team));
    // By restoring, the last revision or another one.
    team.announce(1, b"new");
    assert_eq!(restore(&mut team, 1, 3, 3), committed(LOGO, 3));
    assert!(!is_retired(&mut team));
    retire(&mut team, 1, 3, true);
    // Never as if it were a new file.
    let beside = "Graphics/logo (Paul, 11-11, 2).png";
    assert_eq!(restore(&mut team, 1, 1, 0), committed(beside, 1));
    assert_eq!(restore(&mut team, 1, 1, 3), committed(LOGO, 4));
    assert!(!is_retired(&mut team));
}

#[test]
fn a_retired_rush_still_never_changes() {
    let mut team = Team::new();
    let rush = "Rushes/D01/CamA/A001.mov";
    team.publish(1, rush, b"rush", 0);
    let project = team.project;
    let request = Request::Retire {
        project,
        path: rush.to_owned(),
        revision: 1,
        retired: true,
    };
    assert_eq!(team.ask(1, request), committed(rush, 1));
    let answer = team.publish(2, rush, b"another", 0);
    assert_eq!(answer, refused(Refusal::Immutable));
}

#[test]
fn lists_come_in_pages() {
    let mut team = Team::new();
    let count = HISTORY_PAGE as u32 + 3;
    for n in 0..count {
        team.publish(1, LOGO, format!("{n}").as_bytes(), n);
        team.publish(1, &format!("Audio/Été {n}.wav"), b"a", 0);
    }
    let first = history(&mut team, None);
    assert_eq!(first.len(), HISTORY_PAGE);
    assert_eq!(first[0].revision, count);
    let rest = history(&mut team, first.last().map(|r| r.revision));
    assert_eq!(rest.last().unwrap().revision, 1);
    assert_eq!(rest.len(), 3);

    let page = browse(&mut team, "", false, None);
    assert_eq!(page.len(), HISTORY_PAGE);
    assert_eq!(page[1].path, LOGO);
    let rest = browse(&mut team, "", false, page.last().map(|f| f.change));
    assert_eq!(page.len() + rest.len(), count as usize + 1);
    assert_eq!(browse(&mut team, "ÉTÉ 1.", false, None).len(), 1);
    assert_eq!(browse(&mut team, "%", false, None), []);
    assert_eq!(browse(&mut team, "", true, None), []);
    retire(&mut team, 1, count, true);
    let retired = browse(&mut team, "logo", true, None);
    assert_eq!(retired[0].retired_at, Some(NOW));
    assert_eq!(browse(&mut team, "logo", false, None), []);
}

#[test]
fn a_new_title_leaves_the_name() {
    let mut team = Team::new();
    let film = team.project;
    let create = |name: &str| Request::Create {
        name: name.to_owned(),
        template: None,
        layout: Default::default(),
    };
    team.db
        .execute(
            "INSERT INTO admins (id, name, password_hash, created_at) VALUES (1, 'a', '', 0)",
            [],
        )
        .unwrap();
    let to = |team: &mut Team, title: &str| rename(&mut team.db, 1, film, title, NOW).unwrap();
    assert_eq!(to(&mut team, "Le Film"), Ok(()));
    let project = &crate::projects::all(&team.db).unwrap()[0];
    assert_eq!(project.name, "Film");
    assert_eq!(project.title.as_deref(), Some("Le Film"));
    let taken = refused(Refusal::NameTaken);
    assert_eq!(team.ask(1, create("LE FILM")), taken);
    assert!(matches!(team.ask(1, create("Pub")), Reply::Created { .. }));
    assert_eq!(to(&mut team, "pub"), Err(Refusal::NameTaken));
    assert_eq!(to(&mut team, "a/b"), Err(Refusal::BadName));
    // Back to the name.
    assert_eq!(to(&mut team, "Film"), Ok(()));
    assert_eq!(to(&mut team, "Film"), Ok(()));
    assert_eq!(crate::projects::all(&team.db).unwrap()[0].title, None);
    assert_eq!(events(&team, "project_renamed"), 2);
    let unknown = rename(&mut team.db, 1, 99, "x", NOW).unwrap();
    assert_eq!(unknown, Err(Refusal::UnknownProject));
}

#[test]
fn an_export_keeps_its_timeline() {
    const FILM: &str = "Exports/film.mov";
    let mut team = Team::new();
    let project = team.project;
    let mut publish = |path: &str, content: &[u8], timeline: Option<&str>| {
        let hash = team.announce(1, content);
        let request = Request::Commit {
            project,
            path: path.to_owned(),
            hash,
            base: 0,
            timeline: timeline.map(str::to_owned),
            on_proxies: None,
            by_hand: false,
            in_resolve: false,
        };
        assert_eq!(team.ask(1, request), committed(path, 1));
    };
    publish(FILM, b"one", Some("Montage v3"));
    // Sent again after a lost answer.
    publish(FILM, b"one", None);
    publish("Exports/by hand.mov", b"two", None);
    // Only information: the file is not refused.
    publish("Exports/strange.mov", b"three", Some("a\nb"));
    publish(LOGO, b"four", Some("Montage v3"));

    let timeline = |team: &mut Team, path: &str| {
        let mut found = browse(team, path, false, None);
        assert_eq!(found.len(), 1, "{path}");
        found.remove(0).timeline
    };
    assert_eq!(timeline(&mut team, FILM).as_deref(), Some("Montage v3"));
    for path in ["Exports/by hand.mov", "Exports/strange.mov", LOGO] {
        assert_eq!(timeline(&mut team, path), None, "{path}");
    }

    // An older workstation does not send the field.
    let old = format!(
        r#"{{"type":"commit","project":1,"path":"{FILM}","hash":"{}","base":0}}"#,
        banc_proto::hash::Hash::of(b"one")
    );
    let read: Request = serde_json::from_str(&old).unwrap();
    assert!(matches!(read, Request::Commit { timeline: None, .. }));
}

#[test]
fn a_camera_assistant_brings_files_and_decides_nothing() {
    let mut team = Team::new();
    let project = team.project;
    team.publish(1, LOGO, b"one", 0);
    role(&team, 2, "camera");
    let hash = team.announce(2, b"two");
    let commit = Request::Commit {
        project,
        path: "Rushes/CamA/a.mov".to_owned(),
        hash,
        base: 0,
        timeline: None,
        on_proxies: None,
        by_hand: false,
        in_resolve: false,
    };
    assert!(matches!(team.ask(2, commit), Reply::Committed { .. }));
    // It holds this content, and gives it back.
    team.announce(2, b"one");
    assert_eq!(restore(&mut team, 2, 1, 1), committed(LOGO, 1));
    // It has the clips, so it reads them for the team.
    let clips = Vec::new();
    assert_eq!(
        team.ask(2, Request::ReadClips { project, clips }),
        Reply::Noted
    );
    assert!(matches!(
        team.ask(2, Request::ClipFacts { project, after: 0 }),
        Reply::ClipFacts { .. }
    ));

    let not_allowed = Reply::Refused {
        reason: Refusal::NotAllowed,
    };
    assert_eq!(retire(&mut team, 2, 1, true), not_allowed);
    let version = team.announce(2, b"version");
    for request in [
        Request::PublishVersion {
            project,
            hash: version,
            base: None,
            comment: String::new(),
        },
        Request::VersionMatches {
            project,
            version: 1,
            ago: 0,
        },
        Request::OpenInResolve { project },
        Request::ImportTurn {
            project,
            hold: true,
        },
        Request::InResolve {
            project,
            paths: vec![LOGO.to_owned()],
        },
    ] {
        assert_eq!(team.ask(2, request.clone()), not_allowed, "{request:?}");
    }
    assert!(!is_retired(&mut team));
    // Nothing is lost for the person who becomes an editor again.
    role(&team, 2, "editor");
    assert_eq!(retire(&mut team, 2, 1, true), committed(LOGO, 1));
}
