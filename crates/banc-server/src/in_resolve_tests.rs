use banc_proto::project::{Request, ResolveProject};

use super::*;
use crate::projects::tests::{Team, NOW};
use crate::resolve_link;

const PAUL: u8 = 1;
const LEA: u8 = 2;
const DEPOT: u8 = 3;
const RUSH: &str = "Rushes/D01/CamA/A001.mov";

impl Team {
    fn linked_to(&mut self, id: &str) {
        let resolve = ResolveProject {
            id: id.to_owned(),
            name: "Film".to_owned(),
        };
        let project = self.project;
        let reply = self.ask(PAUL, Request::LinkResolve { project, resolve });
        assert!(matches!(reply, Reply::Resolve { .. }), "{reply:?}");
    }

    fn turn(&mut self, machine: u8, hold: bool, now: i64) -> Reply {
        let project = self.project;
        self.ask_at(machine, Request::ImportTurn { project, hold }, now)
    }

    fn missing(&mut self, now: i64) -> Vec<(String, u32)> {
        let project = self.project;
        let mut found = Vec::new();
        let mut after = 0;
        loop {
            let request = Request::NotInResolve { project, after };
            let Reply::NotInResolve { files } = self.ask_at(LEA, request, now) else {
                panic!("files expected");
            };
            let Some(last) = files.last() else {
                return found;
            };
            assert!(files.len() <= PAGE);
            after = last.position;
            found.extend(files.into_iter().map(|file| (file.path, file.age)));
        }
    }

    fn note(&mut self, machine: u8, paths: &[&str]) -> Reply {
        let project = self.project;
        let paths = paths.iter().map(|&path| path.to_owned()).collect();
        self.ask(machine, Request::InResolve { project, paths })
    }

    fn commit_in_resolve(&mut self, path: &str, content: &[u8]) {
        let request = Request::Commit {
            project: self.project,
            path: path.to_owned(),
            hash: self.announce(PAUL, content),
            base: 0,
            timeline: None,
            by_hand: false,
            in_resolve: true,
        };
        let reply = self.ask(PAUL, request);
        assert!(matches!(reply, Reply::Committed { .. }), "{reply:?}");
    }
}

fn granted() -> Reply {
    Reply::ImportTurn { by: None }
}

fn held_by_paul() -> Reply {
    Reply::ImportTurn {
        by: Some("Paul".to_owned()),
    }
}

#[test]
fn one_machine_at_a_time_imports() {
    let mut team = Team::new();
    let refusal = refused(Refusal::NotAllowed);
    assert_eq!(team.turn(PAUL, true, NOW), refusal, "nothing to import in");
    team.linked_to("r1");
    let lasts = IMPORT_TURN.as_secs() as i64;
    assert_eq!(team.turn(DEPOT, true, NOW), refusal);
    assert_eq!(team.turn(PAUL, true, NOW), granted());
    assert_eq!(team.turn(LEA, true, NOW), held_by_paul());
    // Each batch makes it longer.
    assert_eq!(team.turn(PAUL, true, NOW + 60), granted());
    assert_eq!(team.turn(LEA, true, NOW + lasts), held_by_paul());
    // Only its holder gives it back.
    assert_eq!(team.turn(LEA, false, NOW + 61), granted());
    assert_eq!(team.turn(LEA, true, NOW + 61), held_by_paul());
    assert_eq!(team.turn(PAUL, false, NOW + 62), granted());
    assert_eq!(team.turn(LEA, true, NOW + 62), granted());
}

#[test]
fn a_turn_ends_by_itself() {
    let mut team = Team::new();
    team.linked_to("r1");
    let lasts = IMPORT_TURN.as_secs() as i64;
    assert_eq!(team.turn(PAUL, true, NOW), granted());
    assert_eq!(team.turn(LEA, true, NOW + lasts), granted());
    // A clock that goes back does not keep it for ever.
    assert_eq!(team.turn(PAUL, true, NOW), granted());
    // Nor does a machine that left the team.
    let revoke = "UPDATE machines SET revoked_at = 1 WHERE id = 1";
    team.db.execute(revoke, []).unwrap();
    assert_eq!(team.turn(LEA, true, NOW + 1), granted());
}

#[test]
fn only_what_a_bin_may_hold_is_listed() {
    let mut team = Team::new();
    for path in [
        RUSH,
        "Rushes/D01/CamA/Proxy/A001.mov",
        "rushes/D01/proxy/A002.mov",
        "Audio/Proxy/theme.wav",
        "Exports/v1.mov",
        "logo.png",
    ] {
        team.publish(PAUL, path, path.as_bytes(), 0);
    }
    let paths: Vec<_> = team.missing(NOW + 5);
    let wanted = [RUSH, "Audio/Proxy/theme.wav", "logo.png"];
    assert_eq!(paths, wanted.map(|path| (path.to_owned(), 5)));
}

#[test]
fn a_file_is_imported_once_whatever_becomes_of_it() {
    let mut team = Team::new();
    team.linked_to("r1");
    team.publish(PAUL, "Audio/theme.wav", b"one", 0);
    team.publish(PAUL, RUSH, b"rush", 0);
    assert_eq!(
        team.note(LEA, &["audio/THEME.wav", "gone.wav"]),
        Reply::Noted
    );
    let rush = vec![(RUSH.to_owned(), 0)];
    assert_eq!(team.missing(NOW), rush);

    // Another content, retired, brought back.
    team.publish(PAUL, "Audio/theme.wav", b"two", 1);
    assert_eq!(team.missing(NOW), rush);
    for retired in [true, false] {
        let request = Request::Retire {
            project: team.project,
            path: "Audio/theme.wav".to_owned(),
            revision: 2,
            retired,
        };
        assert!(matches!(team.ask(PAUL, request), Reply::Committed { .. }));
        assert_eq!(team.missing(NOW), rush);
    }
    assert_eq!(team.note(DEPOT, &[RUSH]), refused(Refusal::NotAllowed));
    assert_eq!(
        team.note(LEA, &[RUSH; PAGE + 1]),
        refused(Refusal::NotAllowed)
    );
    assert_eq!(team.missing(NOW), rush);
}

#[test]
fn a_retired_file_waits_until_it_is_back() {
    let mut team = Team::new();
    team.publish(PAUL, RUSH, b"rush", 0);
    let retire = |retired| Request::Retire {
        project: 1,
        path: RUSH.to_owned(),
        revision: 1,
        retired,
    };
    team.ask(PAUL, retire(true));
    assert_eq!(team.missing(NOW), []);
    team.ask(PAUL, retire(false));
    assert_eq!(team.missing(NOW).len(), 1);
}

#[test]
fn a_file_that_comes_from_resolve_is_already_there() {
    let mut team = Team::new();
    team.commit_in_resolve("Media/a.mov", b"a");
    assert_eq!(team.missing(NOW), []);
    // Under the name that it got, and only that one.
    team.publish(LEA, "Media/b.mov", b"of lea", 0);
    team.commit_in_resolve("Media/b.mov", b"of paul");
    assert_eq!(team.missing(NOW), [("Media/b.mov".to_owned(), 0)]);
    // Someone published it first.
    team.publish(LEA, "Media/c.mov", b"c", 0);
    assert_eq!(team.missing(NOW).len(), 2);
    team.commit_in_resolve("Media/c.mov", b"c");
    assert_eq!(team.missing(NOW).len(), 1);
}

#[test]
fn a_new_project_of_resolve_starts_over() {
    let mut team = Team::new();
    team.linked_to("r1");
    team.publish(PAUL, RUSH, b"rush", 0);
    team.note(PAUL, &[RUSH]);
    assert_eq!(team.missing(NOW), []);
    assert!(resolve_link::forget(&mut team.db, 1, team.project, NOW).unwrap());
    assert_eq!(team.missing(NOW).len(), 1);
}

#[test]
fn a_project_brought_back_keeps_what_its_version_holds() {
    let mut team = Team::new();
    for (path, at) in [("a.wav", NOW - 1), ("b.wav", NOW + 1)] {
        team.publish(PAUL, path, path.as_bytes(), 0);
        let project = team.project;
        let paths = vec![path.to_owned()];
        team.ask_at(PAUL, Request::InResolve { project, paths }, at);
    }
    clear(&team.db, team.project, NOW).unwrap();
    assert_eq!(team.missing(NOW), [("b.wav".to_owned(), 0)]);
}

#[test]
fn a_page_of_the_longest_paths_fits_in_a_frame() {
    use banc_proto::project::MAX_PATH;
    let file = Unimported {
        path: "é".repeat(MAX_PATH / 2),
        age: u32::MAX,
        position: i64::MAX,
    };
    let reply = Reply::NotInResolve {
        files: vec![file; PAGE],
    };
    let size = serde_json::to_vec(&reply).unwrap().len();
    assert!(size < 60 * 1024, "{size}");
}
