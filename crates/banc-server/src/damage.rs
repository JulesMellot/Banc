//! The monthly check of the files that the depots hold: when each was last
//! read whole, and those that were found damaged.

use banc_proto::hash::Hash;
use banc_proto::machine::MachineRole;
use banc_proto::services::{Reply, PAGE};
use rusqlite::{params, Connection};
use serde::Serialize;

use crate::store::{MachineRow, Result};

/// Most damaged files listed on the page.
const SHOWN: i64 = 50;

/// A depot read these files whole, and they are what they were.
pub(crate) fn checked(
    db: &mut Connection,
    machine: &MachineRow,
    files: &[(Hash, i64)],
    now: i64,
) -> Result<Reply> {
    if machine.role != MachineRole::Depot || files.len() > PAGE {
        return Ok(Reply::Refused);
    }
    let tx = db.transaction()?;
    for (hash, at) in files {
        tx.execute(
            "UPDATE blob_locations SET checked_at = ?3 WHERE machine_id = ?2 AND
             blob_id = (SELECT id FROM blobs WHERE hash = ?1)",
            params![hash.to_string(), machine.id, (*at).min(now)],
        )?;
    }
    tx.commit()?;
    Ok(Reply::Ok)
}

/// A depot found its copy damaged. It counts for nothing from here on, and
/// the depot looks for the file elsewhere.
pub(crate) fn damaged(
    db: &mut Connection,
    machine: &MachineRow,
    hash: &Hash,
    now: i64,
) -> Result<Reply> {
    if machine.role != MachineRole::Depot {
        return Ok(Reply::Refused);
    }
    let tx = db.transaction()?;
    tx.execute(
        "DELETE FROM blob_locations WHERE machine_id = ?2 AND
         blob_id = (SELECT id FROM blobs WHERE hash = ?1)",
        params![hash.to_string(), machine.id],
    )?;
    tx.execute(
        "INSERT INTO damaged_copies (blob_id, machine_id, found_at)
         SELECT id, ?2, ?3 FROM blobs WHERE hash = ?1
         ON CONFLICT DO NOTHING",
        params![hash.to_string(), machine.id, now],
    )?;
    tx.commit()?;
    Ok(Reply::Ok)
}

/// The machine announced this content again: it has a good copy.
pub(crate) fn repaired(db: &Connection, blob: &Hash, machine: i64) -> Result<()> {
    db.execute(
        "DELETE FROM damaged_copies WHERE machine_id = ?2 AND
         blob_id = (SELECT id FROM blobs WHERE hash = ?1)",
        params![blob.to_string(), machine],
    )?;
    Ok(())
}

/// How far the checks of the depots are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Verified {
    pub files: i64,
    /// Not read again since they arrived, before Banc kept that date.
    pub never: i64,
    /// Every other file was read whole since then.
    pub oldest: Option<i64>,
}

pub(crate) fn verified(db: &Connection) -> Result<Verified> {
    Ok(db.query_row(
        "SELECT count(*), count(*) - count(l.checked_at), min(l.checked_at)
         FROM blob_locations l JOIN machines m ON m.id = l.machine_id
         WHERE m.role = 'depot' AND m.revoked_at IS NULL",
        [],
        |row| {
            Ok(Verified {
                files: row.get(0)?,
                never: row.get(1)?,
                oldest: row.get(2)?,
            })
        },
    )?)
}

/// A file whose copy on a depot is damaged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Damaged {
    pub found_at: i64,
    pub depot: String,
    /// Where it is used. `None`: no project shows it any more.
    pub project: Option<String>,
    pub path: Option<String>,
    /// Another machine says it has it: the depot fetches it from there.
    pub elsewhere: bool,
}

pub(crate) fn list(db: &Connection) -> Result<Vec<Damaged>> {
    let mut query = db.prepare(
        "SELECT d.found_at, m.name, coalesce(p.title, p.name), f.path, EXISTS
             (SELECT 1 FROM blob_locations l JOIN machines o ON o.id = l.machine_id
              WHERE l.blob_id = d.blob_id AND o.revoked_at IS NULL) AS elsewhere
         FROM damaged_copies d
         JOIN machines m ON m.id = d.machine_id AND m.revoked_at IS NULL
         LEFT JOIN project_files f ON f.id =
             (SELECT file_id FROM project_file_revisions WHERE blob_id = d.blob_id
              ORDER BY published_at DESC LIMIT 1)
         LEFT JOIN projects p ON p.id = coalesce(f.project_id,
             (SELECT project_id FROM project_versions WHERE blob_id = d.blob_id LIMIT 1))
         ORDER BY elsewhere, d.found_at DESC LIMIT ?1",
    )?;
    let rows = query.query_map([SHOWN], |row| {
        Ok(Damaged {
            found_at: row.get(0)?,
            depot: row.get(1)?,
            project: row.get(2)?,
            path: row.get(3)?,
            elsewhere: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::tests::Team;

    #[test]
    fn a_damaged_copy_stops_counting_until_it_is_announced_again() {
        let mut db = Team::new().db;
        let hash = Hash::of(b"a rush");
        db.execute(
            "INSERT INTO blobs (id, hash, size, published_at) VALUES (70, ?1, 6, 0)",
            [hash.to_string()],
        )
        .unwrap();
        let hold = |db: &Connection, machine: i64| {
            db.execute(
                "INSERT INTO blob_locations (blob_id, machine_id, reported_at)
                 VALUES (70, ?1, 0)",
                [machine],
            )
            .unwrap();
        };
        hold(&db, 1);
        hold(&db, 3);
        let machine = |db: &Connection, id: i64| {
            let all = crate::store::list_machines(db).unwrap();
            all.into_iter().find(|machine| machine.id == id).unwrap()
        };
        let (paul, depot) = (machine(&db, 1), machine(&db, 3));

        assert_eq!(verified(&db).unwrap().never, 1);
        // From a clock ahead of this server's.
        checked(&mut db, &depot, &[(hash, 900)], 500).unwrap();
        let expected = Verified {
            files: 1,
            never: 0,
            oldest: Some(500),
        };
        assert_eq!(verified(&db).unwrap(), expected);

        // Only a depot checks its files.
        assert!(matches!(
            damaged(&mut db, &paul, &hash, 600).unwrap(),
            Reply::Refused
        ));
        assert!(matches!(
            checked(&mut db, &paul, &[], 600).unwrap(),
            Reply::Refused
        ));
        damaged(&mut db, &depot, &hash, 600).unwrap();
        damaged(&mut db, &depot, &hash, 700).unwrap();
        assert_eq!(verified(&db).unwrap().files, 0);
        let found = list(&db).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].found_at, found[0].elsewhere), (600, true));
        // The last other copy goes with its machine.
        db.execute("UPDATE machines SET revoked_at = 1 WHERE id = 1", [])
            .unwrap();
        assert!(!list(&db).unwrap()[0].elsewhere);

        repaired(&db, &hash, 3).unwrap();
        assert_eq!(list(&db).unwrap(), []);
    }
}
