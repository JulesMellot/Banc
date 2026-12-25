use super::links::*;
use super::movie::Movie;
use crate::projects::tests::{Team, NOW};
use banc_blobs::Hash;

const DAY: i64 = 24 * 3600;
const EXPORT: &str = "Exports/Film v1.mov";

fn movie() -> Movie {
    Movie {
        video: "avc1.640028".into(),
        sound: None,
        width: 1920,
        height: 1080,
        rate: (25, 1),
        frames: 100,
        start_frame: Some(90_000),
        drop_frame: false,
    }
}

impl Team {
    /// A link to the export, for ten days.
    fn share(&mut self, token: u8) -> i64 {
        crate::store::create_admin(&self.db, "admin", "hash", NOW).unwrap();
        let film = film(&self.db, self.project, EXPORT).unwrap().unwrap();
        let new = NewLink {
            project: self.project,
            token_hash: [token; 32],
            title: "Pub",
            password_hash: None,
            days: 10,
        };
        create(&mut self.db, 1, &new, &film, &movie(), NOW).unwrap()
    }

    fn shows(&self, content: &[u8], now: i64) -> bool {
        shows(&self.db, &Hash::of(content), now).unwrap()
    }
}

#[test]
fn a_link_takes_other_versions_once_each() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    team.publish(1, "Exports/Film v2.mov", b"two", 0);
    assert!(team.shows(b"one", NOW) && !team.shows(b"two", NOW));

    let film = film(&team.db, team.project, "Exports/Film v2.mov");
    let film = film.unwrap().unwrap();
    let mut add = |film: &Film| add_version(&mut team.db, 1, link, film, &movie(), NOW).unwrap();
    assert_eq!(add(&film), Added::Version(2));
    assert_eq!(add(&film), Added::Already);
    for number in 3..=VERSIONS {
        let content = [number as u8];
        let hash = team.announce(1, &content);
        let blob = "SELECT id FROM blobs WHERE hash = ?1";
        let blob = team
            .db
            .query_row(blob, [hash.to_string()], |row| row.get(0));
        let film = Film {
            blob: blob.unwrap(),
            hash,
            ..film.clone()
        };
        let added = add_version(&mut team.db, 1, link, &film, &movie(), NOW).unwrap();
        assert_eq!(added, Added::Version(number));
    }
    team.publish(1, "Exports/last.mov", b"last", 0);
    let last = super::links::film(&team.db, team.project, "Exports/last.mov");
    let last = last.unwrap().unwrap();
    let full = add_version(&mut team.db, 1, link, &last, &movie(), NOW).unwrap();
    assert_eq!(full, Added::Full);
    let numbers: Vec<_> = versions(&team.db, link).unwrap();
    assert_eq!(numbers.len() as i64, VERSIONS);
    assert_eq!(numbers[1].start_frame, Some(90_000));
}

#[test]
fn a_link_ends_or_is_cut_and_gives_nothing_more() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    let end = NOW + 10 * DAY;
    assert!(team.shows(b"one", end - 1) && !team.shows(b"one", end));
    assert!(prolong(&team.db, 1, link, 5, end).unwrap());
    assert!(team.shows(b"one", end + 5 * DAY - 1));

    assert!(cut(&team.db, 1, link, NOW + 1).unwrap());
    assert!(!cut(&team.db, 1, link, NOW + 2).unwrap());
    assert!(!prolong(&team.db, 1, link, 5, NOW + 2).unwrap());
    assert!(!team.shows(b"one", NOW + 2));
    // Opened again, but not at the old address.
    assert!(renew(&team.db, 1, link, [8; 32], 1, NOW + 3).unwrap());
    assert!(by_token(&team.db, &[7; 32]).unwrap().is_none());
    let found = by_token(&team.db, &[8; 32]).unwrap().unwrap();
    assert!(found.opens(NOW + 3) && !found.opens(NOW + 3 + DAY));
    for unknown in [link + 1, 0, -1] {
        assert!(!cut(&team.db, 1, unknown, NOW).unwrap());
        assert!(!renew(&team.db, 1, unknown, [9; 32], 1, NOW).unwrap());
    }
}

#[test]
fn a_watched_link_is_written_once_a_minute() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    let seen = |team: &Team| of_project(&team.db, team.project).unwrap()[0].watched_at;
    assert_eq!(seen(&team), None);
    for (at, kept) in [(0, 0), (59, 0), (60, 60), (61, 60)] {
        watched(&team.db, link, NOW + at).unwrap();
        assert_eq!(seen(&team), Some(NOW + kept));
    }
}

/// Retired: the link goes on, its content is still at the depot.
#[test]
fn a_retired_export_makes_no_new_link() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    team.share(7);
    team.db
        .execute("UPDATE project_files SET retired_at = 1", [])
        .unwrap();
    assert!(film(&team.db, team.project, EXPORT).unwrap().is_none());
    assert!(team.shows(b"one", NOW));
}
