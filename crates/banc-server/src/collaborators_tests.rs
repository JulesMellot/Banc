use banc_proto::collaborators::is_address;
use rusqlite::params;

use super::*;
use crate::projects::tests::{Team as Fixture, NOW};
use crate::store::active_machine;

/// The machines of [`Fixture`] are left out by role: these ones are added.
struct Machines(Connection);

fn key(machine: i64) -> PublicKey {
    banc_proto::keys::SecretKey::from_bytes(&[machine as u8 + 100; 32]).public()
}

impl Machines {
    fn new(systems: &[&str]) -> Self {
        let db = Fixture::new().db;
        db.execute("UPDATE machines SET role = 'depot'", [])
            .unwrap();
        for (index, os) in systems.iter().enumerate() {
            let id = index as i64 + 10;
            db.execute(
                "INSERT INTO machines (id, name, public_key, os, arch, role, user_name,
                 person_role, enrolled_at, last_seen_at, agent_version)
                 VALUES (?1, 'station', ?2, ?3, 'x86_64', 'workstation', 'Léa', 'editor', ?4, ?1, '1')",
                params![id, key(id).as_bytes(), os, NOW],
            )
            .unwrap();
        }
        Self(db)
    }

    fn team(&self, board: &Board, machine: i64) -> Team {
        let row = active_machine(&self.0, &key(machine)).unwrap().unwrap();
        match board.answer(&self.0, &row, false, |_| None).unwrap() {
            Reply::Collaborators { team } => team,
            other => panic!("{other:?}"),
        }
    }
}

fn open(board: &Board, machine: i64, linked: bool) {
    let entry = Entry {
        tunnels: 1,
        linked,
        elsewhere: false,
    };
    board.lock().insert(machine, entry);
}

#[test]
fn everyone_agrees_on_the_ports_and_addresses() {
    let machines = Machines::new(&["windows", "macos", "linux", "windows"]);
    let board = Board::default();
    let mut told = HashMap::new();
    for asking in 10..14 {
        let team = machines.team(&board, asking);
        assert!(team.is_valid());
        assert_eq!(team.machines.len(), 3);
        let own = told
            .entry(key(asking))
            .or_insert((team.address, team.first_port));
        assert_eq!(*own, (team.address, team.first_port));
        for one in team.machines {
            assert!(is_address(one.address));
            let place = told.entry(one.key).or_insert((one.address, one.first_port));
            assert_eq!(*place, (one.address, one.first_port));
        }
    }
    let ports: Vec<u16> = (10..14).map(|id| told[&key(id)].1).collect();
    assert_eq!(ports, [50059, 50063, 50067, 50059]);
}

#[test]
fn a_machine_that_leaves_moves_nobody() {
    let machines = Machines::new(&["macos", "macos", "macos"]);
    let board = Board::default();
    let before = machines.team(&board, 12);
    machines
        .0
        .execute("UPDATE machines SET revoked_at = 1 WHERE id = 10", [])
        .unwrap();
    let after = machines.team(&board, 12);
    assert_eq!(after.first_port, before.first_port);
    let left: Vec<_> = after.machines.iter().map(|one| one.key).collect();
    assert_eq!(left, [key(11)]);
    assert!(before.machines.contains(&after.machines[0]));
}

#[test]
fn a_depot_learns_nothing() {
    let machines = Machines::new(&["linux"]);
    machines
        .0
        .execute("UPDATE machines SET role = 'depot'", [])
        .unwrap();
    let row = active_machine(&machines.0, &key(10)).unwrap().unwrap();
    let reply = Board::default().answer(&machines.0, &row, false, |_| None);
    assert!(matches!(reply.unwrap(), Reply::Refused));
}

#[test]
fn those_in_the_library_come_first_in_a_large_team() {
    let machines = Machines::new(&vec!["windows"; MAX_MACHINES + 5]);
    let board = Board::default();
    // The first ones were seen the longest ago.
    open(&board, 11, true);
    open(&board, 12, false);
    let team = machines.team(&board, 10);
    assert!(team.is_valid());
    assert_eq!(team.machines.len(), MAX_MACHINES);
    assert_eq!(
        (team.machines[0].key, team.machines[0].open),
        (key(11), true)
    );
    // An older agent cannot be reached.
    assert!(team.machines[1..].iter().all(|one| !one.open));
}

#[test]
fn what_keeps_someone_apart_is_told() {
    let board = Board::default();
    assert_eq!(board.apart(1), None, "not in the library");
    open(&board, 1, false);
    open(&board, 2, true);
    assert_eq!(board.apart(1), Some(Apart::Agent));
    assert_eq!(board.apart(2), None);
    assert!(board.shares_address(true), "new");
    assert!(!board.shares_address(true), "told already");
    assert_eq!(board.apart(1), Some(Apart::Agent));
    assert_eq!(board.apart(2), Some(Apart::Server));
    assert!(!board.shares_address(false));
    assert_eq!(board.apart(2), None);

    let machines = Machines::new(&["windows"]);
    open(&board, 10, true);
    let row = active_machine(&machines.0, &key(10)).unwrap().unwrap();
    for (elsewhere, apart) in [(true, Some(Apart::Port)), (false, None)] {
        board
            .answer(&machines.0, &row, elsewhere, |_| None)
            .unwrap();
        assert_eq!(board.apart(10), apart);
    }
}
