//! How the files travel: bytes received directly, through the relay and from
//! the cache, per project and per month.
//!
//! The machines report what they received, by content. The server knows which
//! project it is of, and counts what leaves its cache itself. A table with
//! one line per project and month, and [`MONTHS`] of them: nothing a machine
//! says can make it grow.

use banc_proto::cache::Traffic;
use banc_proto::hash::Hash;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::store::Result;

/// Months kept, this one included.
const MONTHS: i64 = 24;
/// Far under what an SQLite integer holds.
const MOST: i64 = 1 << 60;

/// Bytes received in one month.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Month {
    pub direct: u64,
    pub relayed: u64,
    pub cached: u64,
}

impl Month {
    /// What the VPS sent out for them.
    pub fn outbound(&self) -> u64 {
        self.relayed.saturating_add(self.cached)
    }
}

/// `202612` for a date of December 2026.
pub fn month(db: &Connection, date: i64) -> Result<i64> {
    let sql = "SELECT CAST(strftime('%Y%m', ?1, 'unixepoch') AS INTEGER)";
    Ok(db.query_row(sql, [date], |row| row.get(0))?)
}

/// What a machine received from others. An unknown content, or one of no
/// project, does not count.
pub fn report(db: &mut Connection, entries: &[Traffic], now: i64) -> Result<()> {
    let tx = db.transaction()?;
    for entry in entries {
        let direct = Month {
            direct: entry.direct,
            relayed: entry.relayed,
            cached: 0,
        };
        add(&tx, &entry.hash, direct, now)?;
    }
    tx.commit()?;
    Ok(())
}

/// Counts bytes of one content. Each figure is worth its size at most: one
/// transfer brings no more.
pub fn add(db: &Connection, hash: &Hash, bytes: Month, now: i64) -> Result<()> {
    let found: Option<(i64, i64)> = db
        .query_row(
            "SELECT id, size FROM blobs WHERE hash = ?1",
            [hash.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((blob, size)) = found else {
        return Ok(());
    };
    let Some(project) = project_of(db, blob)? else {
        return Ok(());
    };
    let most = |bytes: u64| i64::try_from(bytes).unwrap_or(i64::MAX).min(size);
    let month = month(db, now)?;
    db.execute(
        "INSERT INTO traffic (month, project_id, direct, relayed, cached)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (month, project_id) DO UPDATE SET
            direct = min(?6, direct + excluded.direct),
            relayed = min(?6, relayed + excluded.relayed),
            cached = min(?6, cached + excluded.cached)",
        params![
            month,
            project,
            most(bytes.direct),
            most(bytes.relayed),
            most(bytes.cached),
            MOST
        ],
    )?;
    // 202612 less 24 months is 202412.
    let months = month / 100 * 12 + month % 100 - 1 - (MONTHS - 1);
    let oldest = months / 12 * 100 + months % 12 + 1;
    db.execute("DELETE FROM traffic WHERE month < ?1", [oldest])?;
    Ok(())
}

/// The first project with this content. An old revision is looked for last:
/// it is rarely fetched, and takes a longer look.
fn project_of(db: &Connection, blob: i64) -> Result<Option<i64>> {
    for sql in [
        "SELECT min(project_id) FROM project_files WHERE blob_id = ?1",
        "SELECT min(project_id) FROM project_versions WHERE blob_id = ?1",
        "SELECT min(f.project_id) FROM project_file_revisions r
         JOIN project_files f ON f.id = r.file_id WHERE r.blob_id = ?1",
    ] {
        let found: Option<i64> = db.query_row(sql, [blob], |row| row.get(0))?;
        if found.is_some() {
            return Ok(found);
        }
    }
    Ok(None)
}

/// The figures of each project over a month, as [`month`] writes it.
pub fn by_project(db: &Connection, month: i64) -> Result<Vec<(i64, Month)>> {
    let mut query = db.prepare(
        "SELECT project_id, direct, relayed, cached FROM traffic WHERE month = ?1
         ORDER BY project_id",
    )?;
    let rows = query.query_map([month], |row| {
        let bytes = |at| row.get::<_, i64>(at).map(i64::unsigned_abs);
        Ok((
            row.get(0)?,
            Month {
                direct: bytes(1)?,
                relayed: bytes(2)?,
                cached: bytes(3)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The figures of every month kept, the latest first.
pub fn by_month(db: &Connection) -> Result<Vec<(i64, Month)>> {
    let mut query = db.prepare(
        "SELECT month, total(direct), total(relayed), total(cached) FROM traffic
         GROUP BY month ORDER BY month DESC",
    )?;
    let rows = query.query_map([], |row| {
        // `total` cannot overflow. It is exact up to 9 PB.
        let bytes = |at| row.get::<_, f64>(at).map(|bytes| bytes as u64);
        Ok((
            row.get(0)?,
            Month {
                direct: bytes(1)?,
                relayed: bytes(2)?,
                cached: bytes(3)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The figures of all the projects together.
pub fn total(db: &Connection, month: i64) -> Result<Month> {
    let mut total = Month::default();
    for (_, project) in by_project(db, month)? {
        total.direct = total.direct.saturating_add(project.direct);
        total.relayed = total.relayed.saturating_add(project.relayed);
        total.cached = total.cached.saturating_add(project.cached);
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::tests::{Team, NOW};

    fn received(content: &[u8], direct: u64, relayed: u64) -> Traffic {
        Traffic {
            hash: Hash::of(content),
            direct,
            relayed,
        }
    }

    fn lines(team: &Team) -> i64 {
        let sql = "SELECT count(*) FROM traffic";
        team.db.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    #[test]
    fn bytes_add_up_per_project_and_month() {
        let mut team = Team::new();
        team.publish(1, "Audio/a.wav", b"music", 0);
        report(&mut team.db, &[received(b"music", 3, 2)], NOW).unwrap();
        report(&mut team.db, &[received(b"music", 4, 0)], NOW).unwrap();
        let cached = Month {
            cached: 5,
            ..Month::default()
        };
        add(&team.db, &Hash::of(b"music"), cached, NOW).unwrap();
        let expected = Month {
            direct: 7,
            relayed: 2,
            cached: 5,
        };
        assert_eq!(month(&team.db, NOW).unwrap(), 202_611);
        assert_eq!(
            by_project(&team.db, 202_611).unwrap(),
            [(team.project, expected)]
        );
        assert_eq!(total(&team.db, 202_611).unwrap().outbound(), 7);
        report(
            &mut team.db,
            &[received(b"music", 1, 0)],
            NOW + 31 * 24 * 3600,
        )
        .unwrap();
        let months = by_month(&team.db).unwrap();
        assert_eq!(months.len(), 2);
        assert_eq!((months[0].0, months[0].1.direct), (202_612, 1));
        assert_eq!(months[1], (202_611, expected));
        assert_eq!(total(&team.db, 202_701).unwrap(), Month::default());
    }

    #[test]
    fn no_report_can_fill_the_table_or_overflow_it() {
        let mut team = Team::new();
        team.publish(1, "Audio/a.wav", b"music", 0);
        team.announce(1, b"no project");
        let entries = [
            received(b"unknown", 9, 9),
            received(b"no project", 9, 9),
            received(b"music", u64::MAX, u64::MAX),
        ];
        for _ in 0..3 {
            report(&mut team.db, &entries, NOW).unwrap();
        }
        let found = total(&team.db, 202_611).unwrap();
        // The size of the content, each time.
        assert_eq!((found.direct, found.relayed), (15, 15));
        for later in 0..60 {
            let date = NOW + later * 31 * 24 * 3600;
            report(&mut team.db, &entries, date).unwrap();
        }
        assert!(lines(&team) <= MONTHS, "{}", lines(&team));
        assert!(lines(&team) >= MONTHS - 1);
    }

    #[test]
    fn an_old_revision_still_has_its_project() {
        let mut team = Team::new();
        team.publish(1, "Audio/a.wav", b"one", 0);
        team.publish(1, "Audio/a.wav", b"two", 1);
        report(&mut team.db, &[received(b"one", 3, 0)], NOW).unwrap();
        assert_eq!(total(&team.db, 202_611).unwrap().direct, 3);
    }
}
