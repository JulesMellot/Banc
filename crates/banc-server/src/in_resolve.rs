//! Which files of a project were ever in the Media Pool of Resolve, and whose
//! turn it is to add the others.
//!
//! The Media Pool is shared, and people rearrange it: a clip that someone
//! deleted must not come back at the next opening, on any workstation. So the
//! memory is here, per file, and never follows from what Resolve shows.

use banc_proto::project::{Class, Refusal, Reply, Unimported, IMPORT_TURN};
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

/// One page of the files that were never in the Media Pool, without the
/// exports and the proxies.
pub(crate) fn missing(db: &Connection, project: i64, after: i64, now: i64) -> Result<Reply> {
    let layout = projects::layout(db, project)?.unwrap_or_default();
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
        let published: i64 = row.get(2)?;
        files.push(Unimported {
            position: row.get(0)?,
            path,
            age: u32::try_from((now - published).max(0)).unwrap_or(u32::MAX),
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
    for path in paths {
        tx.execute(
            "UPDATE project_files SET in_resolve_at = ?3
             WHERE project_id = ?1 AND path_key = ?2 AND in_resolve_at IS NULL",
            params![project, path.to_lowercase(), now],
        )?;
    }
    tx.commit()?;
    Ok(Reply::Noted)
}

pub(crate) fn mark(db: &Connection, file: i64, now: i64) -> Result<()> {
    db.execute(
        "UPDATE project_files SET in_resolve_at = ?2 WHERE id = ?1 AND in_resolve_at IS NULL",
        params![file, now],
    )?;
    Ok(())
}

/// Forgets what came in after this date.
pub(crate) fn clear(db: &Connection, project: i64, after: i64) -> Result<()> {
    db.execute(
        "UPDATE project_files SET in_resolve_at = NULL
         WHERE project_id = ?1 AND in_resolve_at > ?2",
        params![project, after],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "in_resolve_tests.rs"]
mod tests;
