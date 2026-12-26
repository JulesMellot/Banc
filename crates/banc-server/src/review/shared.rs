//! What a workstation of the team gets of the reviews of a project, to show
//! them in Resolve. Also those of a link that ended: the work goes on.

use banc_proto::project::Reply;
use banc_proto::review::{page, Comment, Reviewed};
use rusqlite::{params, Connection};

use crate::store::Result;

/// Read at once. What fits in a frame is sent, often less.
const MOST: i64 = 64;

/// One page of the exports that someone commented on. The address is added by
/// whoever knows it.
pub(crate) fn reviews(db: &Connection, project: i64, after: i64) -> Result<Reply> {
    let mut query = db.prepare_cached(
        "WITH shown AS (
           SELECT v.*, k.title, coalesce(
             (SELECT min(r.published_at) FROM project_file_revisions r
              JOIN project_files f ON f.id = r.file_id
              WHERE f.project_id = k.project_id AND r.blob_id = v.blob_id),
             v.added_at) AS published
           FROM review_versions v JOIN review_links k ON k.id = v.link_id
           WHERE k.project_id = ?1 AND v.id > ?2)
         SELECT s.id, s.link_id, s.title, s.number, s.path, s.timeline, s.published, s.width,
                s.height, s.rate_num, s.rate_den, s.frames, s.start_frame, s.drop_frame,
                count(c.id), count(c.drawing),
                (SELECT max(p.number) FROM project_versions p
                 WHERE p.project_id = ?1 AND p.published_at <= s.published),
                EXISTS (SELECT 1 FROM project_versions p
                 WHERE p.project_id = ?1 AND p.published_at > s.published)
         FROM shown s JOIN review_comments c ON c.version_id = s.id AND c.parent_id IS NULL
         GROUP BY s.id ORDER BY s.id LIMIT ?3",
    )?;
    let rows = query.query_map(params![project, after, MOST], |row| {
        Ok(Reviewed {
            id: row.get(0)?,
            link: row.get(1)?,
            title: row.get(2)?,
            number: row.get(3)?,
            path: row.get(4)?,
            timeline: row.get(5)?,
            at: row.get(6)?,
            width: row.get(7)?,
            height: row.get(8)?,
            rate: (row.get(9)?, row.get(10)?),
            frames: row.get(11)?,
            start_frame: row.get(12)?,
            drop_frame: row.get(13)?,
            comments: row.get(14)?,
            drawings: row.get(15)?,
            project_version: row.get(16)?,
            changed_since: row.get(17)?,
        })
    })?;
    let found: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
    let full = found.len() as i64 == MOST;
    let (reviews, more) = page(found);
    Ok(Reply::Reviews {
        reviews,
        more: more || full,
        address: None,
    })
}

/// One page of what was said of an export of this project, answers included.
pub(crate) fn comments(db: &Connection, project: i64, review: i64, after: i64) -> Result<Reply> {
    let mut query = db.prepare_cached(
        "SELECT c.id, c.parent_id, c.team, c.name, c.text, c.frame, c.drawing, c.at,
                c.done_at IS NOT NULL
         FROM review_comments c JOIN review_versions v ON v.id = c.version_id
         JOIN review_links k ON k.id = v.link_id
         WHERE k.project_id = ?1 AND v.id = ?2 AND c.id > ?3 ORDER BY c.id LIMIT ?4",
    )?;
    let rows = query.query_map(params![project, review, after, MOST], |row| {
        let drawing: Option<String> = row.get(6)?;
        Ok(Comment {
            id: row.get(0)?,
            parent: row.get(1)?,
            team: row.get(2)?,
            name: row.get(3)?,
            text: row.get(4)?,
            frame: row.get(5)?,
            // As on the page, one of a later version is not shown.
            drawing: drawing.and_then(|json| serde_json::from_str(&json).ok()),
            at: row.get(7)?,
            done: row.get(8)?,
        })
    })?;
    let found: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
    let full = found.len() as i64 == MOST;
    let (comments, more) = page(found);
    Ok(Reply::ReviewComments {
        comments,
        more: more || full,
    })
}
