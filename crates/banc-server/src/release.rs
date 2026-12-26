//! A workstation that wants to delete its file to free some space.
//!
//! The server never asks for a deletion. It arbitrates one that a person
//! asked for: the workstation proved that other machines hold the content,
//! and gives up its own copy here before it deletes anything. Two machines
//! that rely on each other come one after the other, and the second one
//! finds that its witness is gone.

use std::collections::BTreeSet;
use std::net::SocketAddr;

use banc_proto::folders::Layout;
use banc_proto::hash::Hash;
use banc_proto::keys::PublicKey;
use banc_proto::machine::MachineRole;
use banc_proto::project::Class;
use banc_proto::services::{Holder, Reply, MAX_ADDRS, MAX_HOLDERS};
use rusqlite::{params, Connection, OptionalExtension};

use crate::projects::current;
use crate::store::{parse, MachineRow, Result};

/// Longest name of a machine shown to a person, so that a page of them fits
/// in a control frame.
const MAX_SHOWN: usize = 80;

/// The other machines that say they hold a content: the depots first, then
/// those that are connected.
pub(crate) fn holders(
    db: &Connection,
    machine: &MachineRow,
    hash: &Hash,
    connected: impl Fn(&PublicKey) -> Option<Vec<SocketAddr>>,
) -> Result<Reply> {
    let size: Option<i64> = db
        .query_row(
            "SELECT size FROM blobs WHERE hash = ?1",
            [hash.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    let Some(size) = size else {
        return Ok(Reply::Refused);
    };
    let mut query = db.prepare(
        "SELECT m.public_key, m.role, m.name, m.user_name
         FROM machines m JOIN blob_locations l ON l.machine_id = m.id
         JOIN blobs b ON b.id = l.blob_id
         WHERE b.hash = ?1 AND m.id <> ?2 AND m.revoked_at IS NULL
         ORDER BY l.reported_at DESC, m.id",
    )?;
    let rows = query.query_map(params![hash.to_string(), machine.id], |row| {
        Ok((
            row.get::<_, [u8; 32]>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    let mut holders = Vec::new();
    for row in rows {
        let (key, role, name, user) = row?;
        let (Ok(key), Ok(role)) = (PublicKey::from_bytes(&key), role.parse()) else {
            continue;
        };
        let shown = if user.is_empty() || user == name {
            name
        } else {
            format!("{name} ({user})")
        };
        holders.push(Holder {
            key,
            role,
            name: shown.chars().take(MAX_SHOWN).collect(),
            addresses: connected(&key).map(|mut addresses| {
                addresses.truncate(MAX_ADDRS);
                addresses
            }),
        });
    }
    holders.sort_by_key(|holder| {
        (
            holder.role != MachineRole::Depot,
            holder.addresses.is_none(),
        )
    });
    holders.truncate(MAX_HOLDERS);
    Ok(Reply::Holders {
        size: size.unsigned_abs(),
        holders,
    })
}

/// See [`banc_proto::services::Request::Release`].
pub(crate) struct Asked<'a> {
    pub project: i64,
    pub path: &'a str,
    pub revision: u32,
    pub hash: &'a Hash,
    pub witnesses: &'a [PublicKey],
}

/// Withdraws this machine's copy, if a depot and enough other machines still
/// count. `false`: nothing changed, and the file must stay.
pub(crate) fn release(
    db: &mut Connection,
    machine: &MachineRow,
    asked: &Asked<'_>,
) -> Result<bool> {
    if machine.role == MachineRole::Depot || asked.witnesses.len() > MAX_HOLDERS {
        return Ok(false);
    }
    let tx = db.transaction()?;
    let Some(file) = current(&tx, asked.project, asked.path)? else {
        return Ok(false);
    };
    let blob: Option<i64> = tx
        .query_row(
            "SELECT id FROM blobs WHERE hash = ?1",
            [asked.hash.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    // A retired file would not come back when someone asks for it.
    if file.path != asked.path
        || file.retired
        || file.revision != asked.revision
        || blob != Some(file.blob)
    {
        return Ok(false);
    }
    let mut copies = BTreeSet::new();
    let mut at_depot = false;
    for witness in asked.witnesses {
        let found: Option<(i64, String)> = tx
            .query_row(
                "SELECT m.id, m.role FROM machines m JOIN blob_locations l ON l.machine_id = m.id
                 WHERE m.public_key = ?1 AND m.revoked_at IS NULL AND l.blob_id = ?2",
                params![witness.as_bytes(), file.blob],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((id, role)) = found.filter(|(id, _)| *id != machine.id) else {
            continue;
        };
        at_depot |= role.parse() == Ok(MachineRole::Depot);
        copies.insert(id);
    }
    let needed = if is_original(&tx, file.blob)? { 2 } else { 1 };
    if !at_depot || copies.len() < needed {
        return Ok(false);
    }
    tx.execute(
        "DELETE FROM blob_locations WHERE blob_id = ?1 AND machine_id = ?2",
        params![file.blob, machine.id],
    )?;
    tx.commit()?;
    Ok(true)
}

/// Whether a rush anywhere has this content: the path given by the machine
/// is not enough to say that a content matters less.
fn is_original(db: &Connection, blob: i64) -> Result<bool> {
    let mut query = db.prepare(
        "SELECT f.path, p.layout FROM project_files f JOIN projects p ON p.id = f.project_id
         WHERE f.blob_id = ?1",
    )?;
    let paths = query.query_map([blob], |row| Ok((row.get::<_, String>(0)?, parse(row, 1)?)))?;
    for path in paths {
        let (path, layout): (_, Layout) = path?;
        if layout.class_of(&path) == Class::Original {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
#[path = "release_tests.rs"]
mod tests;
