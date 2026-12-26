//! How long the web admin takes to count the copies and to browse a depot
//! (docs/measurements.md): fills a new database and reads it.
//!
//! `safety_bench <new database file> [<projects> <files> <locations>]`
//!
//! Development tool, not shipped.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{ensure, Context};
use banc_server::depot::browse::{self, Asked, Sort};
use banc_server::depot::{space, View};
use banc_server::{db, safety, traffic};
use rusqlite::{params, Connection};

const NOW: i64 = 1_800_000_000;
const MACHINES: i64 = 20;
const VERSIONS: i64 = 20;

/// Numbers of the contents in no order, as after months of revisions: another
/// prime than those of `count`, so each one comes once.
fn shuffled(id: i64, count: i64) -> i64 {
    id * 7_368_787 % count + 1
}

fn fill(db: &mut Connection, projects: i64, files: i64, locations: i64) -> anyhow::Result<()> {
    let tx = db.transaction()?;
    for id in 1..=MACHINES {
        let role = if id == 1 { "depot" } else { "workstation" };
        let mut key = [0u8; 32];
        key[0] = u8::try_from(id)?;
        tx.execute(
            "INSERT INTO machines (id, name, public_key, os, arch, role, user_name, person_role,
                                   enrolled_at, last_seen_at, agent_version)
             VALUES (?1, 'M' || ?1, ?2, 'linux', 'x86_64', ?3, 'bench', 'editor', 0, ?4, '0.0.0')",
            params![id, key, role, NOW],
        )?;
    }
    for id in 1..=projects {
        tx.execute(
            "INSERT INTO projects (id, uid, name, name_key, created_at)
             VALUES (?1, ?1, 'Project ' || ?1, ?1, 0)",
            [id],
        )?;
    }
    {
        let mut blob = tx.prepare("INSERT INTO blobs VALUES (?1, ?2, ?3, 0, NULL)")?;
        let mut file = tx.prepare(
            "INSERT INTO project_files (project_id, path, path_key, blob_id, revision, change)
             VALUES (?1, ?2, lower(?2), ?3, 1, ?3)",
        )?;
        let mut revision = tx.prepare(
            "INSERT INTO project_file_revisions
                 (file_id, revision, blob_id, machine_id, published_at)
             VALUES (?1, 1, ?2, 2, ?2)",
        )?;
        let mut held = tx.prepare(
            "INSERT OR IGNORE INTO blob_locations (blob_id, machine_id, reported_at)
             VALUES (?1, ?2, ?3)",
        )?;
        let copies = locations / files;
        let mut version = tx.prepare(
            "INSERT INTO project_versions
                 (project_id, number, blob_id, machine_id, published_at, comment)
             VALUES (?1, ?2, ?3, 1, 0, '')",
        )?;
        let versions = projects * VERSIONS;
        for row in 1..=files + versions {
            let id = shuffled(row, files + versions);
            // Spread, like the hashes of real files.
            let hash = blake3::hash(&id.to_le_bytes()).to_hex();
            blob.execute(params![id, hash.as_str(), id * 1000])?;
            let folder = ["Rushes/D01/CamA", "Rushes/D01/CamA/Proxy", "Audio"][(id % 3) as usize];
            let path = format!("{folder}/A001_C{id:06}_0101AB_001.mov");
            // Files of several projects arrive at the same time.
            if row > files {
                let of = row - files - 1;
                version.execute([of % projects + 1, of / projects + 1, id])?;
            } else {
                file.execute(params![row % projects + 1, path, id])?;
                revision.execute([tx.last_insert_rowid(), id])?;
                // One in fifty is in two projects.
                if row % 50 == 0 {
                    file.execute(params![(row + 7) % projects + 1, format!("{path}.2"), id])?;
                    revision.execute([tx.last_insert_rowid(), id])?;
                }
            }
            // One file in a hundred is in one place only.
            let (first, last) = if id % 100 == 0 {
                (2, 2)
            } else {
                (1, copies + i64::from(id % files < locations % files))
            };
            for machine in first..=last {
                held.execute(params![id, machine, NOW - 1000])?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: safety_bench <new database file> [<projects> <files> <locations>]";
    let file = PathBuf::from(args.next().context(usage)?);
    ensure!(!file.exists(), "this file exists already");
    let mut number = |or: i64| args.next().map_or(Ok(or), |text| text.parse());
    let (projects, files, locations) = (number(200)?, number(300_000)?, number(1_000_000)?);
    let mut db = db::open(&file)?;
    fill(&mut db, projects, files, locations)?;
    drop(db);

    let mut out = std::io::stdout();
    // Like the server: a new connection, with SQLite's small cache.
    for round in 1..=4 {
        let db = Connection::open(&file)?;
        let started = Instant::now();
        let first = safety::look(&db, NOW, None)?;
        let elapsed = started.elapsed();
        let after = first.next.as_deref().and_then(|next| next.parse().ok());
        let started = Instant::now();
        let second = safety::look(&db, NOW, after)?;
        ensure!(first.total.missing == 0, "every file is somewhere");
        writeln!(
            out,
            "round {round}: {} files, {} not safe, first page {elapsed:?}, second {:?} ({} lines)",
            first.total.files,
            first.total.alone + first.total.unsure,
            started.elapsed(),
            second.files.len(),
        )?;
    }
    let started = Instant::now();
    traffic::by_month(&Connection::open(&file)?)?;
    writeln!(out, "traffic by month: {:?}", started.elapsed())?;
    for _ in 1..=2 {
        browse_depot(&file, &mut out)?;
    }
    Ok(())
}

/// Each request on a new connection too.
fn browse_depot(file: &Path, out: &mut impl Write) -> anyhow::Result<()> {
    let open = || Connection::open(file);
    let started = Instant::now();
    let db = open()?;
    let view = View::open(&db, 1, NOW, &|_| true)?.context("no depot")?;
    let found = space::look(&view)?;
    let took = started.elapsed();
    writeln!(out, "space of {} files: {took:?}", found.expected.files)?;
    let folder = |folder: &str| Asked {
        project: Some(1),
        folder: folder.to_owned(),
        ..Asked::default()
    };
    let everywhere = Asked::default();
    let largest = Asked {
        sort: Sort::Size,
        desc: true,
        ..folder("Rushes/D01/CamA")
    };
    let search = Asked {
        search: "c000123".to_owned(),
        ..everywhere.clone()
    };
    let absent = Asked {
        absent: true,
        ..everywhere
    };
    for (what, mut asked) in [
        ("top of a project", folder("")),
        ("folder by name", folder("Audio")),
        ("folder by size", largest),
        ("search everywhere", search),
        ("absent everywhere", absent),
    ] {
        for page in ["first", "second"] {
            let started = Instant::now();
            let db = open()?;
            let view = View::open(&db, 1, NOW, &|_| true)?.context("no depot")?;
            let found = browse::look(&view, &asked)?.context("no project")?;
            let took = started.elapsed();
            let files = found.totals.map_or(0, |totals| totals.files);
            let lines = found.entries.len();
            writeln!(
                out,
                "{what}, {page} page: {took:?} ({lines} lines, {files} files)"
            )?;
            asked.after = found.next;
            if asked.after.is_none() {
                break;
            }
        }
    }
    Ok(())
}
