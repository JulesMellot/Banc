//! When the team is told that a link was commented on.
//!
//! Someone who watches an export writes for ten minutes, one comment after the
//! other. The team is told once, when they seem to be done. What waits is in
//! the database, so a restart loses nothing.

use rusqlite::{params, Connection};

use crate::news;
use crate::store::Result;

/// Nothing more came for this long, in seconds: the person is done.
const QUIET: i64 = 3 * 60;
/// Someone who never stops does not hold the news for longer.
const LONGEST: i64 = 15 * 60;

/// A viewer wrote. The team does not tell itself what it wrote.
pub(super) fn wrote(db: &Connection, link: i64, now: i64) -> Result<()> {
    db.execute(
        "UPDATE review_links SET untold_since = coalesce(untold_since, ?2) WHERE id = ?1",
        [link, now],
    )?;
    Ok(())
}

/// Whether it is time to tell, `since` being the first comment.
fn is_time(since: i64, last: i64, now: i64) -> bool {
    // After a clock set back, now rather than never.
    now < last || now - last >= QUIET || now - since >= LONGEST
}

struct Waiting {
    link: i64,
    project: i64,
    title: String,
    since: i64,
    /// Of what the team has not seen and is still there.
    last: Option<i64>,
    count: usize,
}

/// Tells what waited long enough. Asked again and again, on a small table.
pub(crate) fn tell(db: &mut Connection, now: i64) -> Result<()> {
    let tx = db.transaction()?;
    let waiting: Vec<Waiting> = {
        let mut query = tx.prepare_cached(
            "SELECT k.id, k.project_id, k.title, k.untold_since, max(c.at), count(c.id)
             FROM review_links k LEFT JOIN review_versions v ON v.link_id = k.id
             LEFT JOIN review_comments c ON c.version_id = v.id AND c.team = 0
               AND c.at >= k.untold_since AND c.id > k.seen_comment
             WHERE k.untold_since IS NOT NULL GROUP BY k.id",
        )?;
        let rows = query.query_map([], |row| {
            Ok(Waiting {
                link: row.get(0)?,
                project: row.get(1)?,
                title: row.get(2)?,
                since: row.get(3)?,
                last: row.get(4)?,
                count: row.get::<_, u32>(5)? as usize,
            })
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for one in waiting {
        // Without any left, the team saw them on the page, or they are gone.
        if let Some(last) = one.last {
            if !is_time(one.since, last, now) {
                continue;
            }
            news::commented(&tx, one.project, &one.title, one.count, now)?;
        }
        tx.execute(
            "UPDATE review_links SET untold_since = NULL WHERE id = ?1",
            params![one.link],
        )?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn someone_who_writes_is_left_to_finish() {
        assert!(!is_time(0, 0, 0));
        assert!(!is_time(0, 0, QUIET - 1));
        assert!(is_time(0, 0, QUIET));
        assert!(!is_time(0, 600, 600 + QUIET - 1));
        assert!(is_time(0, LONGEST, LONGEST));
        assert!(is_time(1_000, 1_000, 10));
    }
}
