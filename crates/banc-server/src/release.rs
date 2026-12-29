//! A workstation that wants to delete its file to free some space.
//!
//! The server never asks for a deletion. It arbitrates one that a person
//! asked for: the workstation just had a depot prove that it holds the
//! content, and gives up its own copy here before it deletes anything. Two
//! workstations never rely on each other: only a depot counts, and a depot
//! gives up nothing here.

use std::net::SocketAddr;

use banc_proto::hash::Hash;
use banc_proto::keys::PublicKey;
use banc_proto::machine::MachineRole;
use banc_proto::services::{Holder, Reply, MAX_ADDRS, MAX_HOLDERS};
use rusqlite::{params, Connection, OptionalExtension};

use crate::projects::current;
use crate::store::{MachineRow, Result};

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
    pub now: i64,
}

/// Withdraws this machine's copy, if one of the witnesses is a depot that
/// still counts. `false`: nothing changed, and the file must stay.
///
/// The one that leaves the content to the depots alone writes it down
/// (`blobs.offloaded_at`), in the same transaction: from then on nobody has to
/// be alarmed by it. When another workstation still says that it has the
/// content, nothing is written: how that copy ends is not known yet.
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
    let mut at_depot = false;
    for witness in asked.witnesses {
        let role: Option<String> = tx
            .query_row(
                "SELECT m.role FROM machines m JOIN blob_locations l ON l.machine_id = m.id
                 WHERE m.public_key = ?1 AND m.revoked_at IS NULL AND l.blob_id = ?2",
                params![witness.as_bytes(), file.blob],
                |row| row.get(0),
            )
            .optional()?;
        at_depot |= role.is_some_and(|role| role.parse() == Ok(MachineRole::Depot));
    }
    if !at_depot {
        return Ok(false);
    }
    let given_up = tx.execute(
        "DELETE FROM blob_locations WHERE blob_id = ?1 AND machine_id = ?2",
        params![file.blob, machine.id],
    )?;
    // Nothing given up: this machine lost its copy in another way.
    if given_up > 0 {
        tx.execute(
            "UPDATE blobs SET offloaded_at = ?2 WHERE id = ?1 AND NOT EXISTS
             (SELECT 1 FROM blob_locations l JOIN machines m ON m.id = l.machine_id
              WHERE l.blob_id = ?1 AND m.role <> 'depot' AND m.revoked_at IS NULL)",
            params![file.blob, asked.now],
        )?;
    }
    tx.commit()?;
    Ok(true)
}

/// A workstation has the content again. Whatever becomes of that copy, only
/// another release makes the depots its only place on purpose.
pub(crate) fn taken_back(db: &Connection, hash: &Hash) -> Result<()> {
    db.execute(
        "UPDATE blobs SET offloaded_at = NULL WHERE hash = ?1 AND offloaded_at IS NOT NULL",
        [hash.to_string()],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "release_tests.rs"]
mod tests;
