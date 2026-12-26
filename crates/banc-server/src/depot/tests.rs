use banc_proto::hash::Hash;
use banc_proto::machine::{Inventory, Storage};
use rusqlite::params;

use super::browse::{Asked, Entry, Page, Sort, PAGE};
use super::rules::Use;
use super::*;
use crate::projects::tests::{key, Team, NOW};
use crate::safety::rules::{Standing, DEPOT_SILENT, UNCHECKED};

const PAUL: i64 = 1;
const LEA: i64 = 2;
const NAS: i64 = 3;

fn team() -> Team {
    let team = Team::new();
    team.db
        .execute("UPDATE machines SET last_seen_at = ?1", [NOW])
        .unwrap();
    team
}

/// Published by Paul, and held by the depot or not.
fn publish(team: &mut Team, path: &str, content: &[u8], held: bool) {
    team.publish(1, path, content, 0);
    if held {
        team.announce(3, content);
    }
    let sql = "UPDATE blob_locations SET reported_at = ?1 WHERE reported_at = 0";
    team.db.execute(sql, [NOW]).unwrap();
}

fn drop_copies(team: &Team, content: &[u8]) {
    let sql = "DELETE FROM blob_locations WHERE blob_id = (SELECT id FROM blobs WHERE hash = ?1)";
    team.db
        .execute(sql, [Hash::of(content).to_string()])
        .unwrap();
}

fn all_on(_: &PublicKey) -> bool {
    true
}

fn view<'a>(team: &'a Team, connected: Connected<'_>) -> View<'a> {
    View::open(&team.db, NAS, NOW, connected).unwrap().unwrap()
}

fn page(team: &Team, asked: Asked) -> Page {
    browse::look(&view(team, &all_on), &asked).unwrap().unwrap()
}

fn inside(team: &Team, folder: &str) -> Asked {
    Asked {
        project: Some(team.project),
        folder: folder.to_owned(),
        ..Asked::default()
    }
}

/// `name/ files absent`, or `name state`.
fn lines(page: &Page) -> Vec<String> {
    let line = |entry: &Entry| match entry {
        Entry::Folder { name, totals } => format!("{name}/ {} {}", totals.files, totals.absent),
        Entry::Versions { totals } => format!("versions {} {}", totals.files, totals.absent),
        Entry::File {
            path,
            version,
            state,
            ..
        } => format!(
            "{} {state:?}",
            path.clone()
                .unwrap_or_else(|| format!("v{}", version.unwrap()))
        ),
    };
    page.entries.iter().map(line).collect()
}

fn version(team: &Team, number: i64, content: &[u8], held: bool) {
    let hash = team.announce(1, content);
    if held {
        team.announce(3, content);
    }
    team.db
        .execute(
            "INSERT INTO project_versions
                 (project_id, number, blob_id, machine_id, published_at, comment)
             SELECT ?1, ?2, id, 1, ?3, '' FROM blobs WHERE hash = ?4",
            params![team.project, number, NOW, hash.to_string()],
        )
        .unwrap();
}

#[test]
fn folders_come_first_with_what_is_below() {
    let mut team = team();
    publish(&mut team, "Rushes/J01/CamA/a.mov", b"12345", true);
    publish(&mut team, "Rushes/J01/CamB/b.mov", b"123", false);
    publish(&mut team, "Rushes/J01.txt", b"1", true);
    publish(&mut team, "Rushes 2/c.mov", b"12", true);
    publish(&mut team, "notes.txt", b"1234", true);
    version(&team, 1, b"drp", false);

    let root = page(&team, inside(&team, ""));
    assert_eq!(
        lines(&root),
        [
            "Rushes/ 3 1",
            "Rushes 2/ 1 0",
            "versions 1 1",
            "notes.txt Held"
        ]
    );
    let totals = root.totals.unwrap();
    assert_eq!((totals.files, totals.bytes, totals.absent), (6, 18, 2));
    // The case of the address does not matter, as on a Mac or a PC.
    let rushes = page(&team, inside(&team, "rushes"));
    assert_eq!(lines(&rushes), ["J01/ 2 1", "Rushes/J01.txt Held"]);
    let day = page(&team, inside(&team, "Rushes/J01"));
    assert_eq!(lines(&day), ["CamA/ 1 0", "CamB/ 1 1"]);
    // Nothing of a neighbor whose name starts the same.
    assert_eq!(day.totals.unwrap().files, 2);
    assert!(lines(&page(&team, inside(&team, "Rushes/J0"))).is_empty());
}

#[test]
fn what_is_not_there_says_why() {
    let mut team = team();
    for (path, content) in [("Audio/a.wav", b"a"), ("Audio/b.wav", b"b")] {
        publish(&mut team, path, content, false);
    }
    publish(&mut team, "Audio/c.wav", b"c", true);
    publish(&mut team, "Audio/lost.wav", b"lost", false);
    drop_copies(&team, b"lost");
    publish(&mut team, "Audio/hurt.wav", b"hurt", false);
    drop_copies(&team, b"hurt");
    team.db
        .execute(
            "INSERT INTO damaged_copies SELECT id, ?1, 0 FROM blobs WHERE hash = ?2",
            params![NAS, Hash::of(b"hurt").to_string()],
        )
        .unwrap();
    let audio = || inside(&team, "Audio");
    let expected = [
        "Audio/a.wav Coming",
        "Audio/b.wav Coming",
        "Audio/c.wav Held",
        "Audio/hurt.wav Damaged",
        "Audio/lost.wav Missing",
    ];
    assert_eq!(lines(&page(&team, audio())), expected);

    // The only machine that has them is off.
    let nas_alone = |key_: &PublicKey| *key_ == key(3);
    let look = browse::look(&view(&team, &nas_alone), &audio())
        .unwrap()
        .unwrap();
    assert_eq!(lines(&look)[0], "Audio/a.wav Waiting");
    let space = space::look(&view(&team, &nas_alone)).unwrap();
    let count = &space.expected;
    assert_eq!(
        (count.files, count.waiting, count.missing, count.damaged),
        (5, 2, 1, 1)
    );
    assert_eq!(count.absent_bytes, 10);

    let absent = Asked {
        absent: true,
        ..Asked::default()
    };
    assert_eq!(page(&team, absent).entries.len(), 4);
}

#[test]
fn a_cached_file_is_on_its_way_without_being_a_copy() {
    let mut team = team();
    publish(&mut team, "Audio/a.wav", b"a", false);
    drop_copies(&team, b"a");
    let sql = "INSERT INTO cache_files (blob_id, complete, changed_at, requested_at)
               SELECT id, ?1, 0, 0 FROM blobs";
    team.db.execute(sql, [0]).unwrap();
    let state = |team: &Team| lines(&page(team, inside(team, "Audio")));
    assert_eq!(state(&team), ["Audio/a.wav Missing"]);
    team.db
        .execute("UPDATE cache_files SET complete = 1", [])
        .unwrap();
    assert_eq!(state(&team), ["Audio/a.wav Coming"]);
}

#[test]
fn a_silent_depot_promises_nothing_and_still_shows_its_files() {
    let mut team = team();
    publish(&mut team, "Audio/a.wav", b"a", true);
    let sql = "UPDATE machines SET last_seen_at = ?1 WHERE id = 3";
    team.db.execute(sql, [NOW - DEPOT_SILENT - 1]).unwrap();
    let off = |_: &PublicKey| false;
    let view = view(&team, &off);
    assert!(view.depot.silent && !view.depot.connected);
    let look = browse::look(&view, &inside(&team, "")).unwrap().unwrap();
    let totals = look.totals.unwrap();
    assert_eq!((totals.files, totals.absent, totals.unsure), (1, 0, 1));
    let space = space::look(&view).unwrap();
    assert_eq!((space.expected.unsure, space.expected.coming), (1, 0));
    assert_eq!(space.projects[0].bytes[&Use::Media], 1);
}

#[test]
fn a_copy_not_read_for_months_is_not_sure() {
    let mut team = team();
    publish(&mut team, "Audio/a.wav", b"a", true);
    let sql = "UPDATE blob_locations SET reported_at = ?1, checked_at = ?1";
    team.db.execute(sql, [NOW - UNCHECKED - 1]).unwrap();
    assert_eq!(
        lines(&page(&team, inside(&team, "Audio"))),
        ["Audio/a.wav Unsure"]
    );
}

#[test]
fn pages_follow_one_another_in_every_order() {
    let mut team = team();
    let count = PAGE * 2 + 7;
    let path = |i: usize| format!("VFX/plan_{i:05}.exr");
    let project = team.project;
    let tx = team.db.transaction().unwrap();
    for i in 0..count {
        let id = 1000 + i as i64;
        tx.execute(
            "INSERT INTO blobs VALUES (?1, ?2, ?3, 0, NULL)",
            // Many of the same size.
            params![id, Hash::of(&i.to_le_bytes()).to_string(), (i % 5) as i64],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO project_files (id, project_id, path, path_key, blob_id, revision, change)
             VALUES (?1, ?2, ?3, lower(?3), ?1, 1, 1)",
            params![id, project, path(i)],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO project_file_revisions (file_id, revision, blob_id, published_at)
             VALUES (?1, 1, ?1, ?2)",
            params![id, NOW - (i % 7) as i64],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    publish(&mut team, "VFX/sub/x.exr", b"sub", true);

    for (sort, desc) in [
        (Sort::Name, false),
        (Sort::Name, true),
        (Sort::Size, false),
        (Sort::Size, true),
        (Sort::Date, true),
    ] {
        let mut asked = Asked {
            sort,
            desc,
            ..inside(&team, "VFX")
        };
        let mut seen = Vec::new();
        let mut pages = 0;
        loop {
            let page = page(&team, asked.clone());
            assert_eq!(page.totals.is_some(), pages == 0);
            assert!(page.entries.len() <= PAGE);
            seen.extend(page.entries);
            pages += 1;
            asked.after = page.next;
            if asked.after.is_none() {
                break;
            }
        }
        assert_eq!((pages, seen.len()), (3, count + 1), "{sort:?} {desc}");
        assert!(matches!(&seen[0], Entry::Folder { name, .. } if name == "sub"));
        let files: Vec<_> = seen[1..]
            .iter()
            .map(|entry| match entry {
                Entry::File {
                    path: Some(path),
                    size,
                    changed_at,
                    ..
                } => (path.clone(), *size, *changed_at),
                other => panic!("{other:?}"),
            })
            .collect();
        let mut expected = files.clone();
        expected.sort_by(|a, b| {
            let value = match sort {
                Sort::Name => std::cmp::Ordering::Equal,
                Sort::Size => a.1.cmp(&b.1),
                Sort::Date => a.2.cmp(&b.2),
            };
            let name = a.0.cmp(&b.0);
            match (sort, desc) {
                (Sort::Name, true) => name.reverse(),
                (_, true) => value.reverse().then(name),
                _ => value.then(name),
            }
        });
        expected.dedup();
        assert_eq!(files, expected, "{sort:?} {desc}");
    }
}

#[test]
fn a_search_looks_below_the_folder_only() {
    let mut team = team();
    publish(&mut team, "Audio/Été/VOIX.wav", b"1", true);
    publish(&mut team, "Audio/Été/mer.wav", b"2", true);
    publish(&mut team, "Exports/voix.mov", b"3", true);
    let find = |folder: &str, search: &str| {
        let asked = Asked {
            search: search.to_owned(),
            ..inside(&team, folder)
        };
        lines(&page(&team, asked))
    };
    assert_eq!(find("", "voix").len(), 2);
    assert_eq!(find("Audio/Été", " voix "), ["Audio/Été/VOIX.wav Held"]);
    // The name of the folder itself is not a find.
    assert!(find("Audio/Été", "été").is_empty());
    // Not a pattern.
    assert!(find("", "%").is_empty());
    let everywhere = Asked {
        search: "voix".to_owned(),
        ..Asked::default()
    };
    assert_eq!(page(&team, everywhere).entries.len(), 2);
}

#[test]
fn the_space_is_counted_once() {
    let mut team = team();
    publish(&mut team, "Rushes/a.mov", b"1234567", true);
    publish(&mut team, "Rushes/Proxy/a.mov", b"12", true);
    // The same content twice in a project counts as what matters most.
    publish(&mut team, "Audio/a.mov", b"1234567", true);
    publish(&mut team, "Graphics/logo.png", b"old", true);
    team.publish(1, "Graphics/logo.png", b"newer", 1);
    team.announce(3, b"newer");
    version(&team, 1, b"a version", true);
    team.announce(3, b"nobody uses this");
    // In two projects.
    team.db
        .execute_batch(
            "INSERT INTO projects (id, uid, name, name_key, created_at)
             VALUES (9, 'u', 'Autre', 'autre', 0)",
        )
        .unwrap();
    publish(&mut team, "Audio/jingle.wav", b"jingle", true);
    team.db
        .execute(
            "INSERT INTO project_files (project_id, path, path_key, blob_id, revision, change)
             SELECT 9, 'Audio/j.wav', 'audio/j.wav', id, 1, 1 FROM blobs WHERE hash = ?1",
            [Hash::of(b"jingle").to_string()],
        )
        .unwrap();
    team.db
        .execute_batch(&format!(
            "INSERT INTO backups VALUES (1, 0, '{}', 100, zeroblob(32), '{{}}');
             INSERT INTO backup_copies VALUES (1, {NAS}, 0)",
            "a".repeat(64)
        ))
        .unwrap();
    let report = Inventory {
        storage: Some(Storage {
            missing: false,
            available: 1000,
            total: 1200,
        }),
        ..Inventory::default()
    };
    team.db
        .execute(
            "UPDATE machines SET last_report = ?1 WHERE id = ?2",
            params![serde_json::to_string(&report).unwrap(), NAS],
        )
        .unwrap();

    let space = space::look(&view(&team, &all_on)).unwrap();
    let names: Vec<_> = space.projects.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Autre", "Film"]);
    let bytes: Vec<_> = space.projects[1].bytes.clone().into_iter().collect();
    assert_eq!(
        bytes,
        [
            (Use::Original, 7),
            (Use::Media, 5),
            (Use::Proxy, 2),
            (Use::Version, 9),
            (Use::Past, 3)
        ]
    );
    assert_eq!((space.shared, space.unused, space.backups), (6, 16, 100));
    assert_eq!(space.elsewhere, Some(200 - 26 - 6 - 16 - 100));
    // Places, not contents: this is what the folders show.
    assert_eq!(space.projects[1].expected.files, 6);
    assert_eq!(space.projects[0].expected.files, 1);
    assert_eq!(space.expected.files, 7);
    assert_eq!((space.checks.files, space.checks.never), (7, 7));
}

#[test]
fn a_file_says_who_has_it() {
    let mut team = team();
    publish(&mut team, "Audio/a.wav", b"a", true);
    team.announce(2, b"a");
    let sql = "UPDATE machines SET last_seen_at = 0 WHERE id = 2";
    team.db.execute(sql, []).unwrap();
    let asked = file::Asked {
        project: team.project,
        path: Some("audio/A.wav".to_owned()),
        version: None,
    };
    let detail = file::look(&view(&team, &all_on), &asked).unwrap().unwrap();
    assert_eq!(detail.path.as_deref(), Some("Audio/a.wav"));
    assert_eq!((detail.state, detail.used), (State::Held, Use::Media));
    assert_eq!(detail.user, "Paul");
    let holders: Vec<_> = detail.holders.iter().map(|h| (h.id, h.counts)).collect();
    assert_eq!(holders, [(NAS, true), (PAUL, true), (LEA, false)]);

    assert_eq!(detail.standing, Some(Standing::Safe));

    // A rush that only this depot has: as the first page says it.
    publish(&mut team, "Rushes/a.mov", b"rush", true);
    let rush = file::Asked {
        path: Some("Rushes/a.mov".to_owned()),
        ..asked.clone()
    };
    let standing = |team: &Team| {
        let detail = file::look(&view(team, &all_on), &rush).unwrap().unwrap();
        (detail.state, detail.standing.unwrap())
    };
    let sql = "DELETE FROM blob_locations WHERE machine_id = 1";
    team.db.execute(sql, []).unwrap();
    assert_eq!(standing(&team), (State::Held, Standing::Alone));
    let sql = "UPDATE blobs SET offloaded_at = 1";
    team.db.execute(sql, []).unwrap();
    assert_eq!(standing(&team), (State::Held, Standing::Offloaded));

    let gone = file::Asked {
        path: Some("Audio/b.wav".to_owned()),
        ..asked
    };
    assert!(file::look(&view(&team, &all_on), &gone).unwrap().is_none());
}

#[test]
fn only_a_depot_of_the_team_is_shown() {
    let team = team();
    let open = |id| View::open(&team.db, id, NOW, &all_on).unwrap();
    assert!(open(NAS).is_some());
    assert!(open(PAUL).is_none());
    team.db
        .execute("UPDATE machines SET revoked_at = 1 WHERE id = 3", [])
        .unwrap();
    assert!(open(NAS).is_none());
    assert!(depots(&team.db, NOW, &all_on).unwrap().is_empty());
}

#[test]
fn a_depot_that_does_not_tell_its_disk_still_has_a_page() {
    let mut team = team();
    publish(&mut team, "Audio/a.wav", b"a", true);
    let depots = depots(&team.db, NOW, &all_on).unwrap();
    assert_eq!((depots[0].storage, depots[0].low), (None, false));
    let space = space::look(&view(&team, &all_on)).unwrap();
    assert_eq!((space.elsewhere, space.expected.files), (None, 1));
}

#[test]
fn a_path_is_checked_before_anything_is_read() {
    let ok = |project, folder: &str| {
        Asked {
            project,
            folder: folder.to_owned(),
            ..Asked::default()
        }
        .is_valid()
    };
    assert!(ok(Some(1), "") && ok(Some(1), "Rushes/J01") && ok(None, ""));
    for bad in ["../x", "/etc", "Rushes/", "a//b", ".banc"] {
        assert!(!ok(Some(1), bad), "{bad}");
    }
    assert!(!ok(None, "Rushes"));
    let file = |path: Option<&str>, version| {
        file::Asked {
            project: 1,
            path: path.map(str::to_owned),
            version,
        }
        .is_valid()
    };
    assert!(file(Some("Audio/a.wav"), None) && file(None, Some(1)));
    assert!(!file(Some("../a"), None) && !file(None, None) && !file(Some("a"), Some(1)));
}

#[test]
fn the_long_reads_follow_an_index_and_sort_nothing() {
    let team = team();
    let plan = |sql: &str| -> String {
        let mut query = team
            .db
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        // The parameters stay NULL.
        let mut rows = query.raw_query();
        let mut steps = String::new();
        while let Some(row) = rows.next().unwrap() {
            steps += &row.get::<_, String>(3).unwrap();
            steps.push('\n');
        }
        steps
    };
    for sql in [space::USED, space::HELD, browse::FOLDER] {
        let plan = plan(sql);
        assert!(!plan.contains("TEMP B-TREE"), "{plan}");
    }
    let folder = plan(browse::FOLDER);
    assert!(
        folder.contains("(project_id=? AND path_key>? AND path_key<?)"),
        "{folder}"
    );
}
