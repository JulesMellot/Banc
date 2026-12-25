use banc_proto::project::{Request, ResolveProject};

use super::*;
use crate::projects::tests::{Team, NOW};

const PAUL: u8 = 1;
const LEA: u8 = 2;
const DEPOT: u8 = 3;
const KEPT: i64 = PRESENCE_KEPT.as_secs() as i64;

/// A team whose project is the project `film` of Resolve.
fn team() -> Team {
    let mut team = Team::new();
    let resolve = ResolveProject {
        id: "film".to_owned(),
        name: "Film".to_owned(),
    };
    let project = team.project;
    team.ask(PAUL, Request::LinkResolve { project, resolve });
    team
}

fn present(id: Option<&str>) -> Request {
    let resolve = id.map(str::to_owned);
    Request::Present {
        resolve,
        library: None,
    }
}

fn machines(reply: Reply) -> Vec<i64> {
    match reply {
        Reply::Presence { present, .. } => present.into_iter().map(|one| one.machine_id).collect(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn everyone_sees_who_has_the_project_open() {
    let mut team = team();
    assert_eq!(machines(team.ask(PAUL, present(Some("film")))), [1]);
    let Reply::Presence { present: seen, .. } = team.ask(LEA, Request::Presence) else {
        panic!("presence expected");
    };
    assert_eq!(
        (seen[0].project, seen[0].user.as_str()),
        (team.project, "Paul")
    );
    assert_eq!(machines(team.ask(LEA, present(Some("film")))), [1, 2]);
    // One project at a time, and none once it is closed.
    assert_eq!(machines(team.ask(PAUL, present(None))), [2]);
    // A project of the library that is not one of Banc's.
    assert_eq!(machines(team.ask(LEA, present(Some("other")))), [0i64; 0]);
}

#[test]
fn a_machine_that_goes_silent_is_forgotten() {
    let mut team = team();
    team.ask(PAUL, present(Some("film")));
    team.ask_at(LEA, present(Some("film")), NOW + 60);
    let mut at = |now| machines(team.ask_at(LEA, Request::Presence, now));
    assert_eq!(at(NOW + KEPT - 1), [1, 2]);
    assert_eq!(at(NOW + KEPT), [2]);
    assert_eq!(at(NOW - 1), [0i64; 0], "the clock went back");
}

#[test]
fn only_workstations_of_the_team_count() {
    let mut team = team();
    let refused = |reason| Reply::Refused { reason };
    for request in [present(Some("film")), Request::Presence] {
        assert_eq!(team.ask(DEPOT, request), refused(Refusal::NotAllowed));
    }
    let bad = team.ask(PAUL, present(Some("a b")));
    assert_eq!(bad, refused(Refusal::BadName));
    team.ask(PAUL, present(Some("film")));
    team.db
        .execute("UPDATE machines SET revoked_at = 1 WHERE id = 1", [])
        .unwrap();
    assert_eq!(machines(team.ask(LEA, Request::Presence)), [0i64; 0]);
}
