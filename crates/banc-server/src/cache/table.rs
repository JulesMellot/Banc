//! What the database says of the cache: which files may enter, which ones
//! are there, and what the workstations still have to hand over.

use banc_proto::cache::{HandOver, Offer, Verdict};
use banc_proto::folders::Layout;
use banc_proto::hash::Hash;
use banc_proto::machine::MachineRole;
use banc_proto::services::PAGE;
use rusqlite::{params, Connection, OptionalExtension};

use super::rules::{footprint, Kept, Use};
use crate::store::{parse, MachineRow, Result};

/// Whether a depot said that it holds the blob `b`.
const AT_DEPOT: &str =
    "EXISTS(SELECT 1 FROM blob_locations d JOIN machines m ON m.id = d.machine_id
    WHERE d.blob_id = b.id AND m.role = 'depot' AND m.revoked_at IS NULL)";

/// Whether a project shows the blob `b`, then whether one that is not
/// archived does.
const SHOWN: &str = "EXISTS(SELECT 1 FROM project_files f
    WHERE f.blob_id = b.id AND f.retired_at IS NULL)";
const ACTIVE: &str = "EXISTS(SELECT 1 FROM project_files f JOIN projects p ON p.id = f.project_id
    WHERE f.blob_id = b.id AND f.retired_at IS NULL AND p.archived_at IS NULL)";

/// A file of the cache, or one on its way.
#[derive(Debug, Clone)]
pub struct Row {
    pub hash: Hash,
    pub size: u64,
    pub complete: bool,
    pub changed_at: i64,
    pub kept: Kept,
}

pub fn rows(db: &Connection) -> Result<Vec<Row>> {
    let mut query = db.prepare(&format!(
        "SELECT b.id, b.hash, b.size, c.complete, c.changed_at, c.requested_at, c.requests, {AT_DEPOT},
         {SHOWN}, {ACTIVE}
         FROM cache_files c JOIN blobs b ON b.id = c.blob_id ORDER BY b.id"
    ))?;
    let rows = query.query_map([], |row| {
        let size = row.get::<_, i64>(2)?.unsigned_abs();
        let kept = Kept {
            blob: row.get(0)?,
            bytes: footprint(size),
            requested_at: row.get(5)?,
            requests: row.get(6)?,
            at_depot: row.get(7)?,
            used: match (row.get(8)?, row.get(9)?) {
                (_, true) => Use::Active,
                (true, false) => Use::Archived,
                (false, false) => Use::Past,
            },
        };
        let (hash, complete, changed_at) = (row.get::<_, String>(1)?, row.get(3)?, row.get(4)?);
        Ok(hash.parse().ok().map(|hash| Row {
            hash,
            size,
            complete,
            changed_at,
            kept,
        }))
    })?;
    let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().flatten().collect())
}

/// Whether every place of a content, in every project, is one of a proxy or
/// of a media file, at least one of them in use in a project that is not
/// archived. What the workstation claims does not count.
fn is_light(db: &Connection, blob: i64) -> Result<bool> {
    let mut query = db.prepare_cached(
        "SELECT f.path, f.retired_at IS NULL AND p.archived_at IS NULL, p.layout
         FROM project_files f JOIN projects p ON p.id = f.project_id WHERE f.blob_id = ?1",
    )?;
    let places = query.query_map([blob], |row| {
        let layout: Layout = parse(row, 2)?;
        let class = layout.class_of(&row.get::<_, String>(0)?);
        Ok((class, row.get::<_, bool>(1)?))
    })?;
    let mut used = false;
    for place in places {
        let (class, current) = place?;
        if !class.is_automatic() {
            return Ok(false);
        }
        used |= current;
    }
    Ok(used)
}

/// The blob of an offer, or why the cache does not take it. Looks at
/// everything but the space.
pub fn admit(
    db: &Connection,
    machine: &MachineRow,
    offer: &Offer,
) -> Result<std::result::Result<i64, Verdict>> {
    if machine.role == MachineRole::Depot {
        return Ok(Err(Verdict::NotAllowed));
    }
    let found: Option<(i64, bool)> = db
        .query_row(
            &format!(
                "SELECT b.id, {AT_DEPOT} FROM blobs b
                 JOIN blob_locations l ON l.blob_id = b.id AND l.machine_id = ?3
                 WHERE b.hash = ?1 AND b.size = ?2"
            ),
            params![
                offer.hash.to_string(),
                i64::try_from(offer.size).unwrap_or(i64::MAX),
                machine.id
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(match found {
        None => Err(Verdict::NotAllowed),
        Some((blob, _)) if !is_light(db, blob)? => Err(Verdict::NotAllowed),
        Some((_, true)) => Err(Verdict::AtDepot),
        Some((blob, false)) => Ok(blob),
    })
}

/// Holds the place of a file before its first byte.
pub fn reserve(db: &Connection, blob: i64, now: i64) -> Result<()> {
    db.execute(
        "INSERT INTO cache_files (blob_id, changed_at, requested_at) VALUES (?1, ?2, ?2)
         ON CONFLICT (blob_id) DO UPDATE SET changed_at = excluded.changed_at",
        params![blob, now],
    )?;
    Ok(())
}

/// Something arrived. Complete: the file is whole and verified.
pub fn progressed(db: &Connection, blob: i64, complete: bool, now: i64) -> Result<()> {
    db.execute(
        "UPDATE cache_files SET complete = ?2, changed_at = ?3, requested_at = ?3
         WHERE blob_id = ?1",
        params![blob, complete, now],
    )?;
    Ok(())
}

/// Before the file itself is deleted. With `confirmed`, only while the
/// catalog still says that a depot has it. `false`: nothing changed.
pub fn remove(db: &Connection, blob: i64, confirmed: bool) -> Result<bool> {
    let sql = format!(
        "DELETE FROM cache_files WHERE blob_id = ?1
         AND (NOT ?2 OR EXISTS(SELECT 1 FROM blobs b WHERE b.id = ?1 AND {AT_DEPOT}))"
    );
    Ok(db.execute(&sql, params![blob, confirmed])? > 0)
}

/// The size of a whole file of the cache, with its blob.
pub fn find(db: &Connection, hash: &Hash) -> Result<Option<(i64, u64)>> {
    Ok(db
        .query_row(
            "SELECT b.id, b.size FROM cache_files c JOIN blobs b ON b.id = c.blob_id
             WHERE b.hash = ?1 AND c.complete",
            [hash.to_string()],
            |row| Ok((row.get(0)?, row.get::<_, i64>(1)?.unsigned_abs())),
        )
        .optional()?)
}

/// A machine asked for it.
pub fn requested(db: &Connection, blob: i64, now: i64) -> Result<()> {
    db.execute(
        "UPDATE cache_files SET requests = requests + 1, requested_at = ?2 WHERE blob_id = ?1",
        params![blob, now],
    )?;
    Ok(())
}

/// The depots that say they hold a blob.
pub fn depots(db: &Connection, blob: i64) -> Result<Vec<[u8; 32]>> {
    let mut query = db.prepare(
        "SELECT m.public_key FROM blob_locations l JOIN machines m ON m.id = l.machine_id
         WHERE l.blob_id = ?1 AND m.role = 'depot' AND m.revoked_at IS NULL ORDER BY m.id",
    )?;
    let keys = query.query_map([blob], |row| row.get(0))?;
    Ok(keys.collect::<rusqlite::Result<_>>()?)
}

/// Files a machine should offer.
pub struct Page {
    pub files: Vec<(i64, Hash, u64)>,
    /// Where to go on.
    pub next: Option<i64>,
}

pub fn to_cache(db: &Connection, machine: i64, after: i64) -> Result<Page> {
    let mut query = db.prepare(&format!(
        "SELECT b.id, b.hash, b.size FROM blob_locations l JOIN blobs b ON b.id = l.blob_id
         WHERE l.machine_id = ?1 AND b.id > ?2 AND NOT {AT_DEPOT}
         AND NOT EXISTS(SELECT 1 FROM cache_files c WHERE c.blob_id = b.id AND c.complete)
         ORDER BY b.id LIMIT ?3"
    ))?;
    let found = query
        .query_map(params![machine, after, PAGE as i64], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?.unsigned_abs(),
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let next = (found.len() == PAGE)
        .then(|| found.last().map(|(blob, ..)| *blob))
        .flatten();
    let mut files = Vec::new();
    for (blob, hash, size) in found {
        if let (Ok(hash), true) = (hash.parse(), is_light(db, blob)?) {
            files.push((blob, hash, size));
        }
    }
    Ok(Page { files, next })
}

/// What a workstation still has to hand over. A content that nothing uses
/// any more does not count.
pub fn hand_over(db: &Connection, machine: i64, standing: &mut HandOver) -> Result<()> {
    let mut query = db.prepare(&format!(
        "SELECT b.id, b.size, EXISTS(SELECT 1 FROM cache_files c WHERE c.blob_id = b.id AND c.complete)
         FROM blob_locations l JOIN blobs b ON b.id = l.blob_id
         WHERE l.machine_id = ?1 AND NOT {AT_DEPOT}
         AND (EXISTS(SELECT 1 FROM project_files f WHERE f.blob_id = b.id AND f.retired_at IS NULL)
              OR EXISTS(SELECT 1 FROM project_versions v WHERE v.blob_id = b.id))"
    ))?;
    let files = query.query_map([machine], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?.unsigned_abs(),
            row.get::<_, bool>(2)?,
        ))
    })?;
    for file in files {
        let (blob, size, cached) = file?;
        if cached {
            standing.cached.add(size);
        } else if is_light(db, blob)? {
            standing.waiting.add(size);
        } else {
            standing.for_depot.add(size);
        }
    }
    Ok(())
}
