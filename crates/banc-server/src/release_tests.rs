use banc_proto::project::Request;

use super::*;
use crate::projects::tests::{key, Team};
use crate::store::active_machine;

const RUSH: &str = "Rushes/D01/CamA/A001.mov";
const PROXY: &str = "Rushes/D01/CamA/Proxy/A001.mov";
const PAUL: u8 = 1;
const LEA: u8 = 2;
const DEPOT: u8 = 3;

fn ask(team: &mut Team, machine: u8, path: &str, content: &[u8], witnesses: &[u8]) -> bool {
    ask_revision(team, machine, path, content, 1, witnesses)
}

fn ask_revision(
    team: &mut Team,
    machine: u8,
    path: &str,
    content: &[u8],
    revision: u32,
    witnesses: &[u8],
) -> bool {
    let machine = active_machine(&team.db, &key(machine)).unwrap().unwrap();
    let witnesses: Vec<_> = witnesses.iter().map(|seed| key(*seed)).collect();
    let asked = Asked {
        project: team.project,
        path,
        revision,
        hash: &Hash::of(content),
        witnesses: &witnesses,
    };
    release(&mut team.db, &machine, &asked).unwrap()
}

/// The machines that still count for a content.
fn located(team: &Team, content: &[u8]) -> Vec<u8> {
    let mut query = team
        .db
        .prepare(
            "SELECT l.machine_id FROM blob_locations l JOIN blobs b ON b.id = l.blob_id
             WHERE b.hash = ?1 ORDER BY 1",
        )
        .unwrap();
    let rows = query.query_map([Hash::of(content).to_string()], |row| row.get(0));
    rows.unwrap().map(|id| id.unwrap()).collect()
}

/// Published by Paul, and held by these other machines.
fn team(path: &str, others: &[u8]) -> Team {
    let mut team = Team::new();
    team.publish(PAUL, path, b"x", 0);
    for machine in others {
        team.announce(*machine, b"x");
    }
    team
}

#[test]
fn an_original_needs_a_depot_and_another_machine() {
    let mut team = team(RUSH, &[LEA, DEPOT]);
    let refused: [&[u8]; 6] = [
        &[],
        &[DEPOT],
        &[LEA],
        // The same one twice, and the machine itself, count for nothing.
        &[DEPOT, DEPOT],
        &[DEPOT, PAUL],
        &[LEA, PAUL],
    ];
    for witnesses in refused {
        assert!(
            !ask(&mut team, PAUL, RUSH, b"x", witnesses),
            "{witnesses:?}"
        );
        assert_eq!(located(&team, b"x"), [PAUL, LEA, DEPOT]);
    }
    assert!(ask(&mut team, PAUL, RUSH, b"x", &[DEPOT, LEA]));
    assert_eq!(located(&team, b"x"), [LEA, DEPOT]);
}

#[test]
fn two_workstations_never_free_the_same_original_both() {
    let mut team = team(RUSH, &[LEA, DEPOT]);
    // Each proved that the other had it, before either asked.
    assert!(ask(&mut team, PAUL, RUSH, b"x", &[DEPOT, LEA]));
    assert!(!ask(&mut team, LEA, RUSH, b"x", &[DEPOT, PAUL]));
    assert_eq!(located(&team, b"x"), [LEA, DEPOT]);
}

#[test]
fn a_witness_that_does_not_count_any_more_is_refused() {
    let mut team = team(RUSH, &[LEA, DEPOT]);
    let revoke = "UPDATE machines SET revoked_at = 1 WHERE id = ?1";
    team.db.execute(revoke, [LEA]).unwrap();
    assert!(!ask(&mut team, PAUL, RUSH, b"x", &[DEPOT, LEA]));
    team.db.execute(revoke, [DEPOT]).unwrap();
    assert!(!ask(&mut team, PAUL, RUSH, b"x", &[DEPOT, LEA]));
    assert_eq!(located(&team, b"x"), [PAUL, LEA, DEPOT]);
}

#[test]
fn a_second_depot_is_another_copy() {
    let mut team = team(RUSH, &[LEA, DEPOT]);
    let role = "UPDATE machines SET role = 'depot' WHERE id = ?1";
    team.db.execute(role, [LEA]).unwrap();
    assert!(ask(&mut team, PAUL, RUSH, b"x", &[DEPOT, LEA]));
}

#[test]
fn a_depot_is_enough_for_what_is_not_an_original() {
    for path in [PROXY, "Audio/a.wav", "Exports/v1.mov"] {
        let mut team = team(path, &[LEA, DEPOT]);
        assert!(!ask(&mut team, PAUL, path, b"x", &[LEA]), "{path}");
        assert!(ask(&mut team, PAUL, path, b"x", &[DEPOT]), "{path}");
        assert!(ask(&mut team, LEA, path, b"x", &[DEPOT]), "{path}");
        assert_eq!(located(&team, b"x"), [DEPOT]);
    }
}

#[test]
fn the_path_given_does_not_hide_an_original() {
    let mut team = team(RUSH, &[LEA, DEPOT]);
    team.publish(PAUL, "Media/copy.mov", b"x", 0);
    assert!(!ask(&mut team, PAUL, "Media/copy.mov", b"x", &[DEPOT]));
}

#[test]
fn only_the_current_revision_of_a_published_file_goes() {
    let path = "Audio/a.wav";
    let mut team = team(path, &[DEPOT]);
    assert!(!ask(&mut team, PAUL, "Audio/b.wav", b"x", &[DEPOT]));
    assert!(!ask(&mut team, PAUL, "audio/A.wav", b"x", &[DEPOT]));
    assert!(!ask_revision(&mut team, PAUL, path, b"x", 2, &[DEPOT]));
    team.publish(LEA, path, b"y", 1);
    assert!(!ask(&mut team, PAUL, path, b"x", &[DEPOT]), "replaced");
    team.announce(DEPOT, b"y");
    assert!(ask_revision(&mut team, LEA, path, b"y", 2, &[DEPOT]));

    let project = team.project;
    team.announce(PAUL, b"y");
    let retire = Request::Retire {
        project,
        path: path.to_owned(),
        revision: 2,
        retired: true,
    };
    team.ask(PAUL, retire);
    let retired = ask_revision(&mut team, PAUL, path, b"y", 2, &[DEPOT]);
    assert!(!retired, "nobody would receive it again");
}

#[test]
fn a_depot_never_gives_up_a_copy() {
    let mut team = team("Audio/a.wav", &[LEA, DEPOT]);
    assert!(!ask(&mut team, DEPOT, "Audio/a.wav", b"x", &[PAUL, LEA]));
    team.db
        .execute("UPDATE machines SET role = 'depot' WHERE id = ?1", [LEA])
        .unwrap();
    assert!(!ask(&mut team, DEPOT, "Audio/a.wav", b"x", &[LEA]));
    assert_eq!(located(&team, b"x"), [PAUL, LEA, DEPOT]);
}

#[test]
fn the_holders_are_named_even_when_they_are_off() {
    let team = team(RUSH, &[LEA, DEPOT]);
    let paul = active_machine(&team.db, &key(PAUL)).unwrap().unwrap();
    let list = |hash: &Hash| {
        let connected = |one: &PublicKey| (*one == key(DEPOT)).then(Vec::new);
        holders(&team.db, &paul, hash, connected).unwrap()
    };
    let Reply::Holders { size, holders } = list(&Hash::of(b"x")) else {
        panic!("holders expected");
    };
    assert_eq!(size, 1);
    let found: Vec<_> = holders
        .iter()
        .map(|one| (one.name.as_str(), one.addresses.is_some()))
        .collect();
    assert_eq!(found, [("NAS", true), ("Léa/Zoé", false)]);
    assert!(matches!(list(&Hash::of(b"y")), Reply::Refused));
}
