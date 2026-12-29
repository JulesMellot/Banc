use banc_proto::project::Request;

use super::*;
use crate::projects::tests::{key, Team, NOW};
use crate::store::active_machine;

const PAUL: u8 = 1;
const LEA: u8 = 2;
const NAS: u8 = 3;
const LOGO: &str = "Graphics/logo.png";

fn told(team: &Team, machine: u8, seen: i64) -> Vec<Event> {
    let machine = active_machine(&team.db, &key(machine)).unwrap().unwrap();
    let Reply::News { news, .. } = after(&team.db, &machine, seen).unwrap() else {
        panic!("news expected");
    };
    news.into_iter().map(|news| news.event).collect()
}

fn latest(team: &Team) -> i64 {
    let machine = active_machine(&team.db, &key(PAUL)).unwrap().unwrap();
    match after(&team.db, &machine, i64::MAX).unwrap() {
        Reply::News { latest, .. } => latest,
        other => panic!("{other:?}"),
    }
}

fn commit(team: &mut Team, machine: u8, content: &[u8], base: u32, by_hand: bool) {
    let hash = team.announce(machine, content);
    let project = team.project;
    team.ask(
        machine,
        Request::Commit {
            project,
            path: LOGO.to_owned(),
            hash,
            base,
            timeline: None,
            on_proxies: None,
            by_hand,
            in_resolve: false,
        },
    );
}

#[test]
fn a_conflict_is_told_to_both_people_once() {
    let mut team = Team::new();
    commit(&mut team, PAUL, b"one", 0, false);
    commit(&mut team, PAUL, b"paul", 1, false);
    assert_eq!(told(&team, PAUL, 0), []);
    commit(&mut team, LEA, b"lea", 1, false);
    // The same request again: its answer was lost.
    commit(&mut team, LEA, b"lea", 1, false);
    let expected = Event::Conflict {
        project: "Film".to_owned(),
        path: LOGO.to_owned(),
        user: "Léa/Zoé".to_owned(),
        other: "Paul".to_owned(),
    };
    assert_eq!(told(&team, PAUL, 0), std::slice::from_ref(&expected));
    assert_eq!(told(&team, LEA, 0), [expected]);
    assert_eq!(told(&team, LEA, latest(&team)), []);
}

#[test]
fn whoever_sees_it_in_the_window_is_not_told_again() {
    let mut team = Team::new();
    commit(&mut team, PAUL, b"one", 0, false);
    commit(&mut team, PAUL, b"paul", 1, false);
    commit(&mut team, LEA, b"lea", 1, true);
    assert_eq!(told(&team, LEA, 0), []);
    assert_eq!(told(&team, PAUL, 0).len(), 1);
    // A workstation that lost its index is alone in its conflict.
    commit(&mut team, PAUL, b"paul again", 1, false);
    assert_eq!(told(&team, PAUL, 0).len(), 1);
}

#[test]
fn only_the_last_news_are_kept() {
    let team = Team::new();
    for number in 0..200 {
        let event = Event::RenderDone {
            project: "Film".to_owned(),
            timeline: number.to_string(),
        };
        tell(&team.db, 1, &event, NOW).unwrap();
    }
    let kept = told(&team, PAUL, 0);
    assert_eq!(kept.len(), NEWS_KEPT);
    assert!(
        matches!(&kept[NEWS_KEPT - 1], Event::RenderDone { timeline, .. } if timeline == "199")
    );
    tell(&team.db, 1, &Event::Unknown, NOW + FORGOTTEN + 1).unwrap();
    assert_eq!(told(&team, PAUL, 0).len(), 1);
}

/// Too large a reply would never leave, and the workstation would ask for the
/// same one for ever.
#[test]
fn long_names_do_not_stop_the_news() {
    let team = Team::new();
    for number in 0..NEWS_KEPT {
        let event = Event::Conflict {
            project: "\"".repeat(200),
            path: format!("{number}/{}", "a".repeat(500)),
            user: "\"".repeat(200),
            other: "\"".repeat(200),
        };
        tell(&team.db, 1, &event, NOW).unwrap();
    }
    let machine = active_machine(&team.db, &key(PAUL)).unwrap().unwrap();
    let reply = after(&team.db, &machine, 0).unwrap();
    let size = serde_json::to_vec(&reply).unwrap().len();
    assert!(size <= banc_proto::control::MAX_FRAME, "{size}");
    let Reply::News { latest, news } = reply else {
        panic!("news expected");
    };
    assert_eq!(latest, NEWS_KEPT as i64);
    assert_eq!(news.last().unwrap().id, latest);
    assert!(news.len() < NEWS_KEPT);
}

#[test]
fn a_restored_server_goes_on_after_what_was_seen() {
    let team = Team::new();
    tell(&team.db, 1, &Event::Unknown, NOW).unwrap();
    let seen = latest(&team) + 40;
    renumber(&team.db, NOW).unwrap();
    tell(&team.db, 1, &Event::Unknown, NOW).unwrap();
    assert_eq!(told(&team, PAUL, seen).len(), 1);
}

#[test]
fn only_the_machine_concerned_is_called() {
    let mut calls = Calls::default();
    calls.call(1);
    let seen = calls.count();
    assert!(calls.is_called(1, 0) && !calls.is_called(2, 0));
    calls.call(2);
    assert!(!calls.is_called(1, seen) && calls.is_called(2, seen));
}

#[test]
fn a_card_on_its_way_to_the_depot_waits_for_its_last_file() {
    let mut team = Team::new();
    let project = team.project;
    team.publish(PAUL, "Rushes/D01/CamA/1.mov", b"one", 0);
    team.publish(PAUL, "Rushes/D01/CamA/2.mov", b"two", 0);
    team.publish(PAUL, "Rushes/D01/CamA/Proxy/2.mov", b"proxy", 0);
    team.publish(LEA, "Rushes/D01/CamB/1.mov", b"of someone else", 0);
    let depot = i64::from(NAS);
    let waits = |team: &Team| waits(&team.db, depot, project, i64::from(PAUL)).unwrap();
    assert!(waits(&team));
    team.announce(NAS, b"one");
    assert!(waits(&team));
    team.announce(NAS, b"two");
    assert!(!waits(&team), "neither a proxy nor the card of Léa counts");
}
