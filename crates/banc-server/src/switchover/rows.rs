//! The changes of version in the database.

use rusqlite::{params, Connection, OptionalExtension};

use super::rules::{Change, Failure};
use crate::store::Result;

/// The last change, whatever became of it.
pub(super) fn latest(db: &Connection) -> Result<Option<Change>> {
    Ok(db
        .query_row(
            "SELECT id, version, at, postponed_to, cancelled_at, closing_at, closed_at, failure,
                dump, opened_at, upgrader, upgrading_at, upgraded_at
             FROM switchovers ORDER BY id DESC LIMIT 1",
            [],
            |row| {
                let failure: Option<String> = row.get(7)?;
                Ok(Change {
                    id: row.get(0)?,
                    version: row.get(1)?,
                    at: row.get(2)?,
                    postponed_to: row.get(3)?,
                    cancelled_at: row.get(4)?,
                    closing_at: row.get(5)?,
                    closed_at: row.get(6)?,
                    failure: failure.map(|text| parse(&text)),
                    dump: row.get(8)?,
                    opened_at: row.get(9)?,
                    upgrader: row.get(10)?,
                    upgrading_at: row.get(11)?,
                    upgraded_at: row.get(12)?,
                })
            },
        )
        .optional()?)
}

fn parse(failure: &str) -> Failure {
    serde_json::from_value(failure.into()).unwrap_or(Failure::BackupFailed)
}

fn text(failure: Failure) -> Option<String> {
    let value = serde_json::to_value(failure).ok()?;
    value.as_str().map(str::to_owned)
}

pub(super) fn insert(db: &Connection, version: &str, at: i64, now: i64) -> Result<()> {
    db.execute(
        "INSERT INTO switchovers (version, at, created_at) VALUES (?1, ?2, ?3)",
        params![version, at, now],
    )?;
    Ok(())
}

pub(super) fn cancel(db: &Connection, id: i64, now: i64) -> Result<()> {
    db.execute(
        "UPDATE switchovers SET cancelled_at = ?2 WHERE id = ?1",
        [id, now],
    )?;
    Ok(())
}

/// Back to the beginning, with the library as before. `to` moves the date,
/// `failure` says why.
pub(super) fn step_back(
    db: &Connection,
    id: i64,
    to: Option<i64>,
    failure: Option<Failure>,
) -> Result<()> {
    db.execute(
        "UPDATE switchovers SET postponed_to = coalesce(?2, postponed_to), failure = ?3,
            closing_at = NULL, closed_at = NULL, backup_id = NULL, dump = NULL, opened_at = NULL
         WHERE id = ?1",
        params![id, to, failure.and_then(text)],
    )?;
    Ok(())
}

pub(super) fn close(db: &Connection, id: i64, now: i64) -> Result<()> {
    db.execute(
        "UPDATE switchovers SET closing_at = ?2 WHERE id = ?1",
        [id, now],
    )?;
    Ok(())
}

pub(super) fn shut(db: &Connection, id: i64, now: i64) -> Result<()> {
    db.execute(
        "UPDATE switchovers SET closed_at = ?2 WHERE id = ?1",
        [id, now],
    )?;
    Ok(())
}

pub(super) fn failed(db: &Connection, id: i64, failure: Failure) -> Result<()> {
    db.execute(
        "UPDATE switchovers SET failure = ?2 WHERE id = ?1",
        params![id, text(failure)],
    )?;
    Ok(())
}

pub(super) fn open(db: &Connection, id: i64, now: i64, backup: i64, dump: &str) -> Result<()> {
    db.execute(
        "UPDATE switchovers SET opened_at = ?2, backup_id = ?3, dump = ?4, failure = NULL
         WHERE id = ?1",
        params![id, now, backup, dump],
    )?;
    Ok(())
}

pub(super) fn open_at_once(db: &Connection, id: i64, now: i64) -> Result<()> {
    db.execute(
        "UPDATE switchovers SET opened_at = ?2, upgraded_at = ?2, failure = NULL WHERE id = ?1",
        [id, now],
    )?;
    Ok(())
}

pub(super) fn give_turn(db: &Connection, id: i64, machine: i64, now: i64) -> Result<()> {
    db.execute(
        "UPDATE switchovers SET upgrader = ?2, upgrading_at = ?3 WHERE id = ?1",
        [id, machine, now],
    )?;
    Ok(())
}

pub(super) fn upgraded(db: &Connection, id: i64, now: i64) -> Result<()> {
    db.execute(
        "UPDATE switchovers SET upgraded_at = ?2 WHERE id = ?1",
        [id, now],
    )?;
    Ok(())
}
