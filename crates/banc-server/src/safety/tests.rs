use rusqlite::params;

use super::*;
use crate::projects::tests::{Team, NOW};

const PAUL: i64 = 1;
const LEA: i64 = 2;
const NAS: i64 = 3;

/// A team whose machines were all heard just now, and copies said just now.
fn team() -> Team {
    let team = Team::new();
    heard(&team, &[PAUL, LEA, NAS], NOW);
    team
}

fn heard(team: &Team, machines: &[i64], at: i64) {
    for machine in machines {
        let sql = "UPDATE machines SET last_seen_at = ?2 WHERE id = ?1";
        team.db.execute(sql, [*machine, at]).unwrap();
    }
}

/// Published by the first of these machines, and held by the others.
fn publish(team: &mut Team, path: &str, content: &[u8], machines: &[u8]) {
    team.publish(machines[0], path, content, 0);
    for machine in machines {
        team.announce(*machine, content);
    }
    let sql = "UPDATE blob_locations SET reported_at = ?1 WHERE reported_at = 0";
    team.db.execute(sql, [NOW]).unwrap();
}

fn see(team: &Team) -> Safety {
    look(&team.db, NOW, None).unwrap()
}

fn listed(safety: &Safety) -> Vec<(&str, Standing, &[i64])> {
    safety
        .files
        .iter()
        .map(|file| {
            let path = file.path.as_deref().unwrap_or("version");
            (path, file.standing, file.machines.as_slice())
        })
        .collect()
}

#[test]
fn the_rush_that_one_machine_holds_comes_first() {
    let mut team = team();
    publish(&mut team, "Rushes/a.mov", b"rush a", &[1, 3]);
    publish(&mut team, "Rushes/b.mov", b"rush b", &[2]);
    publish(&mut team, "Audio/a.wav", b"at the depot alone", &[1, 3]);
    publish(&mut team, "Audio/b.wav", b"a much larger sound", &[1]);
    publish(&mut team, "Rushes/Proxy/b.mov", b"proxy", &[1]);
    let sql = "DELETE FROM blob_locations WHERE machine_id = 1 AND blob_id = 3";
    team.db.execute(sql, []).unwrap();

    let safety = see(&team);
    assert_eq!(
        listed(&safety),
        [
            ("Rushes/b.mov", Standing::Alone, &[LEA][..]),
            ("Audio/b.wav", Standing::Alone, &[PAUL][..]),
        ]
    );
    let expected = Counts {
        files: 5,
        originals: 2,
        copies: [0, 4, 1, 0],
        alone: 2,
        alone_originals: 1,
        ..Counts::default()
    };
    assert_eq!(safety.total, expected);
    assert_eq!(safety.projects[0].counts, expected);
    let alone: Vec<_> = safety.machines.iter().map(|m| (m.id, m.alone)).collect();
    assert_eq!(alone, [(PAUL, 1), (LEA, 1), (NAS, 0)]);
    assert_eq!(safety.next, None);
}

#[test]
fn an_archived_project_can_still_lose_its_rushes() {
    let mut team = team();
    publish(&mut team, "Rushes/a.mov", b"rush", &[1, 3]);
    let sql = "UPDATE projects SET archived_at = 1";
    team.db.execute(sql, []).unwrap();
    assert_eq!(listed(&see(&team)), []);
    // The last workstation is gone: the depot is not enough for a rush.
    let sql = "DELETE FROM blob_locations WHERE machine_id = 1";
    team.db.execute(sql, []).unwrap();
    assert_eq!(
        listed(&see(&team)),
        [("Rushes/a.mov", Standing::Alone, &[NAS][..])]
    );
}

/// As the release of the last workstation leaves it.
fn offload(team: &Team, content: &[u8]) {
    let hash = banc_proto::hash::Hash::of(content).to_string();
    for sql in [
        "DELETE FROM blob_locations WHERE machine_id <> 3
         AND blob_id = (SELECT id FROM blobs WHERE hash = ?1)",
        "UPDATE blobs SET offloaded_at = 1 WHERE hash = ?1",
    ] {
        team.db.execute(sql, [&hash]).unwrap();
    }
}

#[test]
fn a_rush_left_to_the_depot_on_purpose_is_told_apart() {
    let mut team = team();
    publish(&mut team, "Rushes/a.mov", b"chosen", &[1, 3]);
    publish(&mut team, "Rushes/b.mov", b"lost on the desk", &[1, 3]);
    publish(&mut team, "Audio/a.wav", b"sound", &[1, 3]);
    offload(&team, b"chosen");
    offload(&team, b"sound");
    // The other one left the workstation in another way.
    let sql = "DELETE FROM blob_locations WHERE machine_id = 1";
    team.db.execute(sql, []).unwrap();

    let safety = see(&team);
    assert_eq!(
        listed(&safety),
        [
            ("Rushes/b.mov", Standing::Alone, &[NAS][..]),
            ("Rushes/a.mov", Standing::Offloaded, &[NAS][..]),
        ]
    );
    let counts = &safety.total;
    let found = (counts.alone, counts.alone_originals, counts.offloaded);
    assert_eq!(found, (1, 1, 1));
    assert_eq!(&safety.projects[0].counts, counts);
    let nas = &safety.machines[2];
    assert_eq!((nas.alone, nas.offloaded), (1, 1));

    // The alert is back as soon as the depot promises nothing.
    heard(&team, &[NAS], NOW - rules::DEPOT_SILENT - 1);
    let counts = see(&team).total;
    assert_eq!((counts.alone_originals, counts.offloaded), (2, 0));
    heard(&team, &[NAS], NOW);
    let sql = "UPDATE blob_locations SET reported_at = ?1";
    team.db.execute(sql, [NOW - rules::UNCHECKED - 1]).unwrap();
    assert_eq!(see(&team).total.offloaded, 0);
    team.db.execute(sql, [NOW]).unwrap();

    // A server restored from a backup waits for the depot, then goes on.
    let sql = "INSERT INTO restores (restored_at, made_at) VALUES (?1, ?1)";
    team.db.execute(sql, [NOW + 1]).unwrap();
    assert_eq!(see(&team).total.offloaded, 0);
    heard(&team, &[NAS], NOW + 1);
    assert_eq!(see(&team).total.offloaded, 1);
}

#[test]
fn a_chosen_rush_found_damaged_is_an_alert_until_the_depot_has_it_again() {
    let mut team = team();
    publish(&mut team, "Rushes/a.mov", b"rush", &[1, 3]);
    offload(&team, b"rush");
    assert_eq!(see(&team).total.offloaded, 1);
    let depot = crate::store::active_machine(&team.db, &crate::projects::tests::key(3));
    let depot = depot.unwrap().unwrap();
    let hash = banc_proto::hash::Hash::of(b"rush");
    crate::damage::damaged(&mut team.db, &depot, &hash, NOW).unwrap();
    let counts = see(&team).total;
    assert_eq!((counts.damaged, counts.offloaded), (1, 0));

    // From the cache or another depot: no workstation had it meanwhile.
    team.announce(3, b"rush");
    let sql = "UPDATE blob_locations SET reported_at = ?1";
    team.db.execute(sql, [NOW]).unwrap();
    let still = see(&team).total;
    assert_eq!((still.alone, still.offloaded), (1, 0), "not repaired yet");
    crate::damage::repaired(&team.db, &hash, 3).unwrap();
    assert_eq!(see(&team).total.offloaded, 1);
}

/// The page of a file and the first page never disagree.
#[test]
fn one_content_alone_stands_as_in_the_whole_list() {
    let mut team = team();
    publish(&mut team, "Audio/same.wav", b"both", &[1, 3]);
    publish(&mut team, "Rushes/same.wav", b"both", &[1]);
    publish(&mut team, "Audio/a.wav", b"sound", &[1, 3]);
    offload(&team, b"both");
    offload(&team, b"sound");
    let copies = [Copy {
        machine: NAS,
        depot: true,
        counts: true,
    }];
    let standing = |team: &Team, content: &[u8]| {
        let hash = banc_proto::hash::Hash::of(content).to_string();
        let sql = "SELECT id FROM blobs WHERE hash = ?1";
        let blob = team.db.query_row(sql, [hash], |row| row.get(0)).unwrap();
        standing_of(&team.db, blob, &copies).unwrap()
    };
    assert_eq!(see(&team).total.offloaded, 1);
    assert_eq!(standing(&team, b"both"), Some(Standing::Offloaded));
    assert_eq!(standing(&team, b"sound"), Some(Standing::Safe));
    let sql = "UPDATE project_files SET retired_at = 1";
    team.db.execute(sql, []).unwrap();
    assert_eq!(standing(&team, b"both"), None);
}

#[test]
fn a_silent_or_revoked_machine_does_not_make_a_file_safe() {
    let mut team = team();
    publish(&mut team, "Rushes/a.mov", b"rush", &[1, 3]);
    assert_eq!(listed(&see(&team)), []);

    heard(&team, &[NAS], NOW - rules::DEPOT_SILENT - 1);
    let safety = see(&team);
    assert_eq!(
        listed(&safety),
        [("Rushes/a.mov", Standing::Unsure, &[PAUL, NAS][..])]
    );
    assert_eq!(
        (safety.total.unsure, safety.total.copies),
        (1, [0, 1, 0, 0])
    );
    assert!(safety.machines[2].silent);

    // Out of the team: its copy is no longer one.
    let sql = "UPDATE machines SET revoked_at = 1 WHERE id = 3";
    team.db.execute(sql, []).unwrap();
    let safety = see(&team);
    assert_eq!(
        listed(&safety),
        [("Rushes/a.mov", Standing::Alone, &[PAUL][..])]
    );
    assert_eq!(safety.machines.len(), 2);
}

#[test]
fn a_restored_server_waits_for_the_machines_to_speak() {
    let mut team = team();
    publish(&mut team, "Rushes/a.mov", b"rush", &[1, 3]);
    let sql = "INSERT INTO restores (restored_at, made_at) VALUES (?1, ?1)";
    team.db.execute(sql, [NOW + 1]).unwrap();
    assert_eq!(see(&team).total.unsure, 1);
    heard(&team, &[PAUL, NAS], NOW + 1);
    assert_eq!(see(&team).total.unsure, 0);
}

#[test]
fn an_unplugged_disk_does_not_count_and_a_full_one_is_low() {
    let mut team = team();
    publish(&mut team, "Rushes/a.mov", b"rush", &[1, 3]);
    let report = |team: &mut Team, machine, storage| {
        let inventory = Inventory {
            storage: Some(storage),
            ..Inventory::default()
        };
        crate::store::record_report(&mut team.db, machine, &inventory, NOW).unwrap();
    };
    report(&mut team, PAUL, Storage::MISSING);
    let full = Storage {
        missing: false,
        available: 1,
        total: 100,
    };
    report(&mut team, NAS, full);
    let safety = see(&team);
    assert_eq!(safety.total.unsure, 1);
    let found: Vec<_> = safety.machines.iter().map(|m| (m.storage, m.low)).collect();
    // The second one runs an agent that does not say.
    assert_eq!(
        found,
        [
            (Some(Storage::MISSING), false),
            (None, false),
            (Some(full), true)
        ]
    );
}

#[test]
fn the_cache_a_damaged_copy_and_a_freed_file_are_not_copies() {
    let mut team = team();
    publish(&mut team, "Audio/a.wav", b"sound", &[1, 3]);
    let sql = "INSERT INTO cache_files (blob_id, complete, changed_at, requested_at)
               SELECT id, 1, 0, 0 FROM blobs";
    team.db.execute(sql, []).unwrap();
    // Freed on the workstation, then found damaged on the depot.
    let sql = "DELETE FROM blob_locations";
    team.db.execute(sql, []).unwrap();
    assert_eq!(
        listed(&see(&team)),
        [("Audio/a.wav", Standing::Missing, &[][..])]
    );
    let sql = "INSERT INTO damaged_copies SELECT id, 3, 0 FROM blobs";
    team.db.execute(sql, []).unwrap();
    let safety = see(&team);
    assert_eq!(
        listed(&safety),
        [("Audio/a.wav", Standing::Damaged, &[][..])]
    );
    assert_eq!((safety.total.damaged, safety.total.missing), (1, 0));
    // The depot left with its disk: nothing to look at there.
    let sql = "UPDATE machines SET revoked_at = 1 WHERE id = 3";
    team.db.execute(sql, []).unwrap();
    assert_eq!(see(&team).total.missing, 1);
}

#[test]
fn one_content_in_two_places_is_one_and_as_important_as_a_rush() {
    let mut team = team();
    publish(&mut team, "Audio/a.wav", b"same", &[1, 3]);
    publish(&mut team, "Audio/b.wav", b"same", &[1]);
    assert_eq!(see(&team).total.files, 1);
    // The same in another project, as a rush.
    let sql = "INSERT INTO projects (id, uid, name, name_key, created_at)
               VALUES (9, 'u', 'Autre', 'autre', 0)";
    team.db.execute(sql, []).unwrap();
    let sql = "INSERT INTO project_files (project_id, path, path_key, blob_id, revision, change)
               SELECT 9, 'Rushes/a.wav', 'rushes/a.wav', id, 1, 1 FROM blobs";
    team.db.execute(sql, []).unwrap();
    let sql = "DELETE FROM blob_locations WHERE machine_id = 1";
    team.db.execute(sql, []).unwrap();
    let safety = see(&team);
    assert_eq!(
        listed(&safety),
        [("Rushes/a.wav", Standing::Alone, &[NAS][..])]
    );
    assert_eq!(safety.files[0].project, 9);
    assert_eq!((safety.total.files, safety.total.alone_originals), (1, 1));
    for project in &safety.projects {
        assert_eq!((project.counts.files, project.counts.alone), (1, 1));
    }
}

#[test]
fn retired_files_and_old_revisions_are_left_out_and_versions_are_not() {
    let mut team = team();
    publish(&mut team, "Audio/a.wav", b"one", &[1]);
    publish(&mut team, "Audio/old.wav", b"retired", &[1]);
    team.publish(1, "Audio/a.wav", b"two", 1);
    let sql = "UPDATE project_files SET retired_at = 1 WHERE path = 'Audio/old.wav'";
    team.db.execute(sql, []).unwrap();
    team.announce(2, b"drp");
    team.db
        .execute(
            "INSERT INTO project_versions (project_id, number, blob_id, machine_id, published_at, comment)
             SELECT ?1, 12, id, 2, 0, '' FROM blobs WHERE size = 3 ORDER BY id DESC LIMIT 1",
            params![team.project],
        )
        .unwrap();
    let safety = see(&team);
    assert_eq!(safety.total.files, 2);
    let versions: Vec<_> = safety
        .files
        .iter()
        .filter_map(|file| file.version)
        .collect();
    assert_eq!(versions, [12]);
}

#[test]
fn the_pages_hold_every_file_once_and_the_largest_first() {
    let mut team = team();
    let count = 2 * PAGE + 3;
    for index in 0..count {
        let content = vec![b'x'; index + 1];
        publish(&mut team, &format!("Rushes/{index}.mov"), &content, &[1]);
    }
    let (mut sizes, mut after, mut pages) = (Vec::new(), None, 0);
    loop {
        let page = look(&team.db, NOW, after).unwrap();
        assert!(page.files.len() <= PAGE);
        assert_eq!(page.total.alone as usize, count);
        sizes.extend(page.files.iter().map(|file| file.size as usize));
        pages += 1;
        let Some(next) = page.next else { break };
        after = Some(next.parse::<Position>().unwrap());
    }
    assert_eq!(pages, 3);
    assert!(sizes.into_iter().eq((1..=count).rev()));
    for bad in ["", "1", "1-2", "a-b-c", "1-2-3-4"] {
        assert!(bad.parse::<Position>().is_err(), "{bad}");
    }
}

/// The numbers of the contents do not follow the rows that use them: a file
/// is revised, a content is shared, a version comes before a file.
#[test]
fn contents_used_in_any_order_are_all_found() {
    let team = team();
    let sql = "INSERT INTO projects (id, uid, name, name_key, created_at)
               VALUES (9, 'u', 'Autre', 'autre', 0)";
    team.db.execute(sql, []).unwrap();
    // Content 5 on one machine, the others on two.
    for blob in 1..=9i64 {
        let sql = "INSERT INTO blobs VALUES (?1, ?2, ?1, 0, NULL)";
        let hash = format!("{blob:064}");
        team.db.execute(sql, params![blob, hash]).unwrap();
        for machine in [NAS, PAUL] {
            if blob != 5 || machine == PAUL {
                let sql = "INSERT INTO blob_locations (blob_id, machine_id, reported_at)
                           VALUES (?1, ?2, ?3)";
                team.db.execute(sql, [blob, machine, NOW]).unwrap();
            }
        }
    }
    let first = team.project;
    // Row numbers go up while the contents go down, versions in between.
    for (project, path, blob) in [
        (first, "Rushes/revised.mov", 1),
        (first, "Rushes/shared.mov", 7),
        (first, "Rushes/alone.mov", 5),
        (first, "Rushes/c.mov", 3),
        (9, "Rushes/d.mov", 2),
        (9, "Audio/shared.mov", 7),
    ] {
        let sql =
            "INSERT INTO project_files (project_id, path, path_key, blob_id, revision, change)
                   VALUES (?1, ?2, lower(?2), ?3, 1, 1)";
        team.db.execute(sql, params![project, path, blob]).unwrap();
    }
    let sql = "UPDATE project_files SET blob_id = 9, revision = 2 WHERE blob_id = 1";
    team.db.execute(sql, []).unwrap();
    for (project, number, blob) in [(first, 1, 8), (first, 2, 4), (9, 1, 6)] {
        let sql = "INSERT INTO project_versions
                       (project_id, number, blob_id, machine_id, published_at, comment)
                   VALUES (?1, ?2, ?3, 1, 0, '')";
        team.db.execute(sql, [project, number, blob]).unwrap();
    }

    let safety = see(&team);
    assert_eq!(
        listed(&safety),
        [("Rushes/alone.mov", Standing::Alone, &[PAUL][..])]
    );
    // Every content but the replaced one, and the shared one once.
    assert_eq!(
        safety.total,
        Counts {
            files: 8,
            originals: 5,
            copies: [0, 1, 7, 0],
            alone: 1,
            alone_originals: 1,
            ..Counts::default()
        }
    );
    let files: Vec<_> = safety
        .projects
        .iter()
        .map(|project| (project.id, project.counts.files))
        .collect();
    assert_eq!(files, [(first, 6), (9, 3)]);
}

#[test]
fn both_lists_come_in_order_without_a_sort() {
    let team = team();
    let plan = |sql: &str| -> Vec<String> {
        let mut query = team
            .db
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        let steps = query.query_map([], |row| row.get(3)).unwrap();
        steps.collect::<rusqlite::Result<_>>().unwrap()
    };
    let used = plan(USED);
    assert!(used.contains(&"MERGE (UNION ALL)".into()), "{used:?}");
    assert_eq!(plan(HELD), ["SCAN blob_locations"]);
    assert!(!used.iter().any(|step| step.contains("TEMP B-TREE")));
}
