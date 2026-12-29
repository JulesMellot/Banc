//! Which files of a project were ever in the Media Pool of Resolve, and whose
//! turn it is to add the others.
//!
//! The Media Pool is shared, and people rearrange it: a clip that someone
//! deleted must not come back at the next opening, on any workstation. So the
//! memory is here, per file, and never follows from what Resolve shows.

use std::collections::BTreeSet;

use banc_proto::folders::Layout;
use banc_proto::project::{Class, ProxyClip, Refusal, Reply, Unimported, IMPORT_TURN};
use banc_proto::proxies::{key_of_original, key_of_proxy};
use banc_proto::services::PAGE;
use rusqlite::{params, Connection, OptionalExtension};

use crate::projects::{self, refused};
use crate::store::{MachineRow, Result};

/// Gives the turn to a machine, or takes it back.
pub(crate) fn turn(
    db: &mut Connection,
    machine: &MachineRow,
    project: i64,
    hold: bool,
    now: i64,
) -> Result<Reply> {
    let tx = db.transaction()?;
    let known: Option<(Option<i64>, Option<i64>, Option<String>)> = tx
        .query_row(
            "SELECT r.importer_id, r.importing_at, m.user_name
             FROM resolve_projects r
             LEFT JOIN machines m ON m.id = r.importer_id AND m.revoked_at IS NULL
             WHERE r.project_id = ?1 AND r.resolve_id IS NOT NULL",
            [project],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    // Without a project of Resolve there is nothing to add to.
    let Some((importer, since, user)) = known else {
        return Ok(refused(Refusal::NotAllowed));
    };
    let lasts = IMPORT_TURN.as_secs() as i64;
    let runs = since.is_some_and(|since| (since..since + lasts).contains(&now));
    if let (true, Some(user)) = (runs && importer != Some(machine.id), user) {
        let by = hold.then_some(user);
        return Ok(Reply::ImportTurn { by });
    }
    tx.execute(
        "UPDATE resolve_projects SET importer_id = ?2, importing_at = ?3 WHERE project_id = ?1",
        params![project, hold.then_some(machine.id), hold.then_some(now)],
    )?;
    tx.commit()?;
    Ok(Reply::ImportTurn { by: None })
}

/// The paths of the files of a project that meet a condition.
fn paths(db: &Connection, project: i64, which: &str) -> Result<Vec<String>> {
    let mut query = db.prepare(&format!(
        "SELECT path FROM project_files WHERE project_id = ?1 AND {which}"
    ))?;
    let rows = query.query_map([project], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The originals whose proxy is or was a clip, in their place.
fn replaced_by_proxies(db: &Connection, project: i64, layout: Layout) -> Result<BTreeSet<String>> {
    let proxies = paths(db, project, "proxy_clip_at IS NOT NULL")?;
    let keys = proxies.iter().filter_map(|path| key_of_proxy(layout, path));
    Ok(keys.collect())
}

fn seconds(now: i64, since: i64) -> u32 {
    u32::try_from((now - since).max(0)).unwrap_or(u32::MAX)
}

/// One page of the files that were never in the Media Pool, without the
/// exports and the proxies. Nor the originals whose clip was made from their
/// proxy: they come into that clip, and an older workstation must not make a
/// second one.
pub(crate) fn missing(db: &Connection, project: i64, after: i64, now: i64) -> Result<Reply> {
    let layout = projects::layout(db, project)?.unwrap_or_default();
    let taken = replaced_by_proxies(db, project, layout)?;
    let mut query = db.prepare_cached(
        "SELECT f.id, f.path, r.published_at FROM project_files f
         JOIN project_file_revisions r ON r.file_id = f.id AND r.revision = f.revision
         WHERE f.project_id = ?1 AND f.id > ?2 AND f.in_resolve_at IS NULL
         AND f.retired_at IS NULL
         ORDER BY f.id",
    )?;
    let mut rows = query.query(params![project, after])?;
    // Until the page is full: an empty one is the last.
    let mut files = Vec::new();
    while files.len() < PAGE {
        let Some(row) = rows.next()? else { break };
        let path: String = row.get(1)?;
        if matches!(layout.class_of(&path), Class::Export | Class::Proxy) {
            continue;
        }
        if key_of_original(layout, &path).is_some_and(|key| taken.contains(&key)) {
            continue;
        }
        let published: i64 = row.get(2)?;
        files.push(Unimported {
            position: row.get(0)?,
            path,
            age: seconds(now, published),
        });
    }
    Ok(Reply::NotInResolve { files })
}

/// Files that a machine saw in the Media Pool. Its turn may be over: what it
/// saw is still true.
pub(crate) fn note(db: &mut Connection, project: i64, paths: &[String], now: i64) -> Result<Reply> {
    if paths.len() > PAGE {
        return Ok(refused(Refusal::NotAllowed));
    }
    let tx = db.transaction()?;
    let layout = projects::layout(&tx, project)?.unwrap_or_default();
    for path in paths {
        let column = if layout.class_of(path) == Class::Proxy {
            "proxy_clip_at"
        } else {
            "in_resolve_at"
        };
        tx.execute(
            &format!(
                "UPDATE project_files SET {column} = ?3
                 WHERE project_id = ?1 AND path_key = ?2 AND {column} IS NULL"
            ),
            params![project, path.to_lowercase(), now],
        )?;
    }
    tx.commit()?;
    Ok(Reply::Noted)
}

/// See [`banc_proto::project::Request::ProxyClips`].
pub(crate) fn proxies(db: &Connection, project: i64, after: i64, now: i64) -> Result<Reply> {
    let layout = projects::layout(db, project)?.unwrap_or_default();
    let mut taken = replaced_by_proxies(db, project, layout)?;
    let imported = paths(db, project, "in_resolve_at IS NOT NULL")?;
    // A proxy that came with the project it was brought in with counts too.
    taken.extend(
        imported.iter().filter_map(|path| {
            key_of_original(layout, path).or_else(|| key_of_proxy(layout, path))
        }),
    );
    let mut query = db.prepare_cached(
        "SELECT f.id, f.path, r.published_at, f.proxy_clip_at FROM project_files f
         JOIN project_file_revisions r ON r.file_id = f.id AND r.revision = f.revision
         WHERE f.project_id = ?1 AND f.id > ?2 AND f.proxy_replaced_at IS NULL
         AND (f.proxy_clip_at IS NOT NULL OR f.retired_at IS NULL)
         ORDER BY f.id",
    )?;
    let mut rows = query.query(params![project, after])?;
    let mut proxies = Vec::new();
    while proxies.len() < PAGE {
        let Some(row) = rows.next()? else { break };
        let path: String = row.get(1)?;
        let Some(key) = key_of_proxy(layout, &path) else {
            continue;
        };
        let made: Option<i64> = row.get(3)?;
        if made.is_none() && taken.contains(&key) {
            continue;
        }
        proxies.push(ProxyClip {
            position: row.get(0)?,
            path,
            clip: made.is_some(),
            age: seconds(now, made.unwrap_or(row.get(2)?)),
        });
    }
    Ok(Reply::ProxyClips { proxies })
}

/// The clips made from these proxies have their originals, which count as
/// imported from now on.
pub(crate) fn replaced(
    db: &mut Connection,
    project: i64,
    asked: &[String],
    now: i64,
) -> Result<Reply> {
    if asked.len() > PAGE {
        return Ok(refused(Refusal::NotAllowed));
    }
    let tx = db.transaction()?;
    let layout = projects::layout(&tx, project)?.unwrap_or_default();
    let mut keys = BTreeSet::new();
    for path in asked {
        let done = tx.execute(
            "UPDATE project_files SET proxy_replaced_at = ?3 WHERE project_id = ?1
             AND path_key = ?2 AND proxy_clip_at IS NOT NULL AND proxy_replaced_at IS NULL",
            params![project, path.to_lowercase(), now],
        )?;
        keys.extend(key_of_proxy(layout, path).filter(|_| done > 0));
    }
    for path in paths(&tx, project, "in_resolve_at IS NULL")? {
        if key_of_original(layout, &path).is_some_and(|key| keys.contains(&key)) {
            tx.execute(
                "UPDATE project_files SET in_resolve_at = ?3
                 WHERE project_id = ?1 AND path_key = ?2",
                params![project, path.to_lowercase(), now],
            )?;
        }
    }
    tx.commit()?;
    Ok(Reply::Noted)
}

/// How many clips wait for their original.
pub(crate) fn on_proxies(db: &Connection, project: i64) -> Result<u64> {
    let count: i64 = db.query_row(
        "SELECT count(*) FROM project_files WHERE project_id = ?1
         AND proxy_clip_at IS NOT NULL AND proxy_replaced_at IS NULL",
        [project],
        |row| row.get(0),
    )?;
    Ok(count.unsigned_abs())
}

pub(crate) fn mark(db: &Connection, file: i64, now: i64) -> Result<()> {
    db.execute(
        "UPDATE project_files SET in_resolve_at = ?2 WHERE id = ?1 AND in_resolve_at IS NULL",
        params![file, now],
    )?;
    Ok(())
}

/// Forgets what came in after this date. A clip that has its original since
/// is on its proxy again.
pub(crate) fn clear(db: &Connection, project: i64, after: i64) -> Result<()> {
    db.execute(
        "UPDATE project_files SET in_resolve_at = NULL
         WHERE project_id = ?1 AND in_resolve_at > ?2",
        params![project, after],
    )?;
    db.execute(
        "UPDATE project_files SET proxy_replaced_at = NULL
         WHERE project_id = ?1 AND proxy_replaced_at > ?2",
        params![project, after],
    )?;
    db.execute(
        "UPDATE project_files SET proxy_clip_at = NULL
         WHERE project_id = ?1 AND proxy_clip_at > ?2",
        params![project, after],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "in_resolve_tests.rs"]
mod tests;
