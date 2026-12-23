//! The backups in the database.

use banc_backup::Library;
use banc_proto::hash::Hash;
use banc_proto::keys::PublicKey;
use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::store::{parse, Result};

/// Older rows go. A depot keeps no backup for longer than a year.
const KEPT: i64 = 400 * 24 * 3600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Backup {
    pub id: i64,
    pub made_at: i64,
    pub hash: Hash,
    pub size: u64,
    pub admin_key: PublicKey,
    pub library: Library,
}

/// A backup that a depot wrote, read again and confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Good {
    pub id: i64,
    pub made_at: i64,
    /// The only key that opens it.
    pub admin_key: PublicKey,
    /// The backup of the shared library inside, with its own date.
    pub library: Library,
}

pub(super) struct New<'a> {
    pub made_at: i64,
    pub hash: &'a Hash,
    pub size: u64,
    pub admin_key: &'a PublicKey,
    pub library: Library,
}

/// A depot of the team that is not revoked.
pub(super) struct Depot {
    pub id: i64,
    pub name: String,
    pub key: PublicKey,
}

const COLUMNS: &str = "b.id, b.made_at, b.hash, b.size, b.admin_key, b.library";

/// The copies that count: those of the depots still in the team.
const COPIES: &str = "backup_copies c JOIN machines m ON m.id = c.machine_id
    AND m.role = 'depot' AND m.revoked_at IS NULL";

fn key(row: &Row<'_>, column: usize) -> rusqlite::Result<PublicKey> {
    let bytes: [u8; 32] = row.get(column)?;
    PublicKey::from_bytes(&bytes).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Blob,
            Box::new(error),
        )
    })
}

fn backup(row: &Row<'_>) -> rusqlite::Result<Backup> {
    let library: String = row.get(5)?;
    Ok(Backup {
        id: row.get(0)?,
        made_at: row.get(1)?,
        hash: parse(row, 2)?,
        size: row.get::<_, i64>(3)?.unsigned_abs(),
        admin_key: key(row, 4)?,
        library: serde_json::from_str(&library).unwrap_or(Library::Missing),
    })
}

pub(super) fn insert(db: &mut Connection, new: &New<'_>) -> Result<i64> {
    let library = serde_json::to_string(&new.library)?;
    let tx = db.transaction()?;
    tx.execute(
        "INSERT INTO backups (made_at, hash, size, admin_key, library)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            new.made_at,
            new.hash.to_string(),
            new.size as i64,
            new.admin_key.as_bytes(),
            library
        ],
    )?;
    let id = tx.last_insert_rowid();
    tx.execute(
        "DELETE FROM backups WHERE made_at < ?1 AND id <> ?2",
        [new.made_at - KEPT, id],
    )?;
    tx.commit()?;
    Ok(id)
}

pub(super) fn latest(db: &Connection) -> Result<Option<Backup>> {
    Ok(db
        .query_row(
            &format!("SELECT {COLUMNS} FROM backups b ORDER BY b.id DESC LIMIT 1"),
            [],
            backup,
        )
        .optional()?)
}

/// The last backup that a depot of the team holds and has verified.
pub fn last_good(db: &Connection) -> Result<Option<Good>> {
    Ok(db
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM backups b WHERE EXISTS
                 (SELECT 1 FROM {COPIES} WHERE c.backup_id = b.id)
                 ORDER BY b.id DESC LIMIT 1"
            ),
            [],
            backup,
        )
        .optional()?
        .map(|backup| Good {
            id: backup.id,
            made_at: backup.made_at,
            admin_key: backup.admin_key,
            library: backup.library,
        }))
}

/// The keys of the good backups, with the date of the last one of each.
pub(super) fn keys(db: &Connection) -> Result<Vec<(PublicKey, i64)>> {
    let mut query = db.prepare(&format!(
        "SELECT b.admin_key, max(b.made_at) FROM backups b WHERE EXISTS
         (SELECT 1 FROM {COPIES} WHERE c.backup_id = b.id)
         GROUP BY b.admin_key ORDER BY 2 DESC"
    ))?;
    let rows = query.query_map([], |row| Ok((key(row, 0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn depots(db: &Connection) -> Result<Vec<Depot>> {
    let mut query = db.prepare(
        "SELECT id, name, public_key FROM machines
         WHERE role = 'depot' AND revoked_at IS NULL ORDER BY id",
    )?;
    let rows = query.query_map([], |row| {
        Ok(Depot {
            id: row.get(0)?,
            name: row.get(1)?,
            key: key(row, 2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn has_copy(db: &Connection, id: i64) -> Result<bool> {
    let sql = format!("SELECT EXISTS (SELECT 1 FROM {COPIES} WHERE c.backup_id = ?1)");
    Ok(db.query_row(&sql, [id], |row| row.get(0))?)
}

pub(super) fn is_copied(db: &Connection, id: i64, machine: i64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM backup_copies WHERE backup_id = ?1 AND machine_id = ?2)",
        [id, machine],
        |row| row.get(0),
    )?)
}

/// Whether every depot of the team has it.
pub(super) fn is_everywhere(db: &Connection, id: i64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT NOT EXISTS (SELECT 1 FROM machines m
         WHERE m.role = 'depot' AND m.revoked_at IS NULL AND NOT EXISTS
         (SELECT 1 FROM backup_copies c WHERE c.backup_id = ?1 AND c.machine_id = m.id))",
        [id],
        |row| row.get(0),
    )?)
}

/// `None`: this server does not know this backup, or no longer.
pub(super) fn confirm(db: &Connection, hash: &Hash, machine: i64, now: i64) -> Result<Option<i64>> {
    Ok(db
        .query_row(
            "INSERT INTO backup_copies (backup_id, machine_id, confirmed_at)
             SELECT id, ?2, ?3 FROM backups WHERE hash = ?1
             ON CONFLICT (backup_id, machine_id) DO UPDATE SET confirmed_at = excluded.confirmed_at
             RETURNING backup_id",
            params![hash.to_string(), machine, now],
            |row| row.get(0),
        )
        .optional()?)
}

pub(super) fn lost(db: &Connection, hash: &Hash, machine: i64) -> Result<()> {
    db.execute(
        "DELETE FROM backup_copies WHERE machine_id = ?2 AND
         backup_id = (SELECT id FROM backups WHERE hash = ?1)",
        params![hash.to_string(), machine],
    )?;
    Ok(())
}

/// Changes each time this server is restored from a backup, 0 if it never was.
pub fn restored(db: &Connection) -> Result<i64> {
    Ok(db.query_row(
        "SELECT coalesce(max(restored_at), 0) FROM restores",
        [],
        |row| row.get(0),
    )?)
}

#[cfg(test)]
mod tests {
    use banc_proto::keys::SecretKey;

    use super::*;
    use crate::projects::tests::Team;

    const DEPOT: i64 = 3;

    fn key(seed: u8) -> PublicKey {
        SecretKey::from_bytes(&[seed; 32]).public()
    }

    fn made(db: &mut Connection, made_at: i64, admin_key: &PublicKey) -> (i64, Hash) {
        let hash = Hash::of(&made_at.to_le_bytes());
        let new = New {
            made_at,
            hash: &hash,
            size: 1,
            admin_key,
            library: Library::Included { made_at: 5 },
        };
        (insert(db, &new).unwrap(), hash)
    }

    #[test]
    fn a_backup_is_good_once_a_depot_of_the_team_has_it() {
        let mut db = Team::new().db;
        let good = |db: &Connection| last_good(db).unwrap().map(|good| good.id);
        assert_eq!(depots(&db).unwrap().len(), 1);
        let (first, hash) = made(&mut db, 100, &key(1));
        assert_eq!(good(&db), None, "made is not enough");
        assert!(!is_everywhere(&db, first).unwrap());

        assert_eq!(confirm(&db, &hash, DEPOT, 110).unwrap(), Some(first));
        // Said twice after a cut.
        assert_eq!(confirm(&db, &hash, DEPOT, 120).unwrap(), Some(first));
        assert_eq!(confirm(&db, &Hash::of(b"?"), DEPOT, 120).unwrap(), None);
        let found = last_good(&db).unwrap().unwrap();
        assert_eq!((found.made_at, found.admin_key), (100, key(1)));
        assert_eq!(found.library, Library::Included { made_at: 5 });
        assert!(is_everywhere(&db, first).unwrap());

        // The next one, for another key, does not count before its turn.
        let (second, hash) = made(&mut db, 200, &key(2));
        assert_eq!(good(&db), Some(first));
        confirm(&db, &hash, DEPOT, 210).unwrap();
        assert_eq!(good(&db), Some(second));
        assert_eq!(keys(&db).unwrap(), [(key(2), 200), (key(1), 100)]);

        // Damaged on the depot: the one before is the good one again.
        lost(&db, &hash, DEPOT).unwrap();
        assert_eq!(good(&db), Some(first));

        db.execute("UPDATE machines SET revoked_at = 1 WHERE id = ?1", [DEPOT])
            .unwrap();
        assert_eq!(good(&db), None, "its disk left the team");
        assert!(!has_copy(&db, first).unwrap());
    }

    #[test]
    fn rows_older_than_the_depots_keep_go() {
        let mut db = Team::new().db;
        made(&mut db, 100, &key(1));
        let (last, _) = made(&mut db, 101 + KEPT, &key(1));
        assert_eq!(latest(&db).unwrap().unwrap().id, last);
        let count: i64 = db
            .query_row("SELECT count(*) FROM backups", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }
}
