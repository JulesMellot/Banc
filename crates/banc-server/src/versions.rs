//! The numbered versions of a project: exported `.drp` files, kept to render,
//! restore or archive it. The server gives the numbers and never replaces a
//! version.

use banc_proto::project::{valid_comment, Refusal, Reply, Version, VERSIONS_PAGE};
use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::projects::refused;
use crate::store::{parse, MachineRow, Result};

const VERSION: &str = "SELECT v.number, b.hash, b.size, m.name, m.user_name, v.published_at,
    v.comment, v.base FROM project_versions v
    JOIN blobs b ON b.id = v.blob_id JOIN machines m ON m.id = v.machine_id
    WHERE v.project_id = ?1";

fn version_row(row: &Row<'_>) -> rusqlite::Result<Version> {
    Ok(Version {
        number: row.get(0)?,
        hash: parse(row, 1)?,
        size: row.get::<_, i64>(2)?.unsigned_abs(),
        machine: row.get(3)?,
        user: row.get(4)?,
        published_at: row.get(5)?,
        comment: row.get(6)?,
        base: row.get(7)?,
    })
}

fn exists(db: &Connection, project: i64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM projects WHERE id = ?1)",
        [project],
        |row| row.get(0),
    )?)
}

/// Stores a content under the next number. The same request again, its
/// answer lost on the way, gets the version it already made.
pub(crate) fn publish(
    db: &mut Connection,
    machine: &MachineRow,
    project: i64,
    blob: i64,
    base: Option<u32>,
    comment: &str,
    now: i64,
) -> Result<Reply> {
    if !valid_comment(comment) {
        return Ok(refused(Refusal::BadComment));
    }
    let tx = db.transaction()?;
    if !exists(&tx, project)? {
        return Ok(refused(Refusal::UnknownProject));
    }
    // A server restored from a backup may not know the version this work
    // started from. That is no reason to refuse the work.
    let base: Option<u32> = tx
        .query_row(
            "SELECT number FROM project_versions WHERE project_id = ?1 AND number = ?2",
            params![project, base],
            |row| row.get(0),
        )
        .optional()?;
    let known: Option<u32> = tx
        .query_row(
            "SELECT number FROM project_versions
             WHERE project_id = ?1 AND machine_id = ?2 AND blob_id = ?3
             AND base IS ?4 AND comment = ?5",
            params![project, machine.id, blob, base, comment],
            |row| row.get(0),
        )
        .optional()?;
    let number = match known {
        Some(number) => number,
        None => tx.query_row(
            "INSERT INTO project_versions
             (project_id, number, blob_id, machine_id, published_at, comment, base)
             SELECT ?1, coalesce(max(number), 0) + 1, ?2, ?3, ?4, ?5, ?6
             FROM project_versions WHERE project_id = ?1
             RETURNING number",
            params![project, blob, machine.id, now, comment, base],
            |row| row.get::<_, u32>(0),
        )?,
    };
    let version = tx.query_row(
        &format!("{VERSION} AND v.number = ?2"),
        params![project, number],
        version_row,
    )?;
    tx.commit()?;
    Ok(Reply::Published { version })
}

/// The versions before this number, newest first.
pub(crate) fn list(db: &Connection, project: i64, before: Option<u32>) -> Result<Reply> {
    if !exists(db, project)? {
        return Ok(refused(Refusal::UnknownProject));
    }
    let mut query = db.prepare(&format!(
        "{VERSION} AND v.number < ?2 ORDER BY v.number DESC LIMIT ?3"
    ))?;
    let before = before.map_or(i64::MAX, i64::from);
    let rows = query.query_map(params![project, before, VERSIONS_PAGE as i64], version_row)?;
    Ok(Reply::Versions {
        versions: rows.collect::<rusqlite::Result<_>>()?,
    })
}

#[cfg(test)]
#[path = "versions_tests.rs"]
mod tests;
