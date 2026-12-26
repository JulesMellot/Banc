//! The links and the exports they show, in the database.

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use serde_json::json;

use super::comments;
use super::movie::Movie;
use crate::store::{log_event, parse, Actor, Result};
use banc_blobs::Hash;

const DAY: i64 = 24 * 3600;
/// Longest life of a link, in days, counted again when it is prolonged.
pub const LONGEST: i64 = 365;
/// Versions that one link can show.
pub const VERSIONS: i64 = 20;

/// Watched is written at most once a minute.
const WATCHED_EVERY: i64 = 60;

/// A link, whether it still opens or not: see [`Link::opens`].
#[derive(Debug, Clone)]
pub struct Link {
    pub id: i64,
    pub title: String,
    pub token_hash: [u8; 32],
    pub password_hash: Option<String>,
    pub expires_at: i64,
    pub cut_at: Option<i64>,
}

impl Link {
    pub fn opens(&self, now: i64) -> bool {
        self.cut_at.is_none() && now < self.expires_at
    }
}

const LINK: &str = "SELECT id, title, token_hash, password_hash, expires_at, cut_at
    FROM review_links WHERE";

fn link(row: &Row<'_>) -> rusqlite::Result<Link> {
    Ok(Link {
        id: row.get(0)?,
        title: row.get(1)?,
        token_hash: row.get(2)?,
        password_hash: row.get(3)?,
        expires_at: row.get(4)?,
        cut_at: row.get(5)?,
    })
}

pub fn by_token(db: &Connection, hash: &[u8; 32]) -> Result<Option<Link>> {
    let sql = format!("{LINK} token_hash = ?1");
    Ok(db.query_row(&sql, [hash], link).optional()?)
}

pub fn by_id(db: &Connection, id: i64) -> Result<Option<Link>> {
    let sql = format!("{LINK} id = ?1");
    Ok(db.query_row(&sql, [id], link).optional()?)
}

/// Whether a link that opens shows this content.
pub fn shows(db: &Connection, hash: &Hash, now: i64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM review_versions v
           JOIN review_links k ON k.id = v.link_id JOIN blobs b ON b.id = v.blob_id
           WHERE b.hash = ?1 AND k.cut_at IS NULL AND k.expires_at > ?2)",
        params![hash.to_string(), now],
        |row| row.get(0),
    )?)
}

/// The content of an export, and where it comes from.
#[derive(Debug, Clone)]
pub struct Film {
    pub blob: i64,
    pub hash: Hash,
    pub size: u64,
    pub path: String,
    pub timeline: Option<String>,
}

/// The current content of a file. `None` when it is retired or unknown.
pub fn film(db: &Connection, project: i64, path: &str) -> Result<Option<Film>> {
    Ok(db
        .query_row(
            "SELECT b.id, b.hash, b.size, f.path, r.timeline FROM project_files f
             JOIN blobs b ON b.id = f.blob_id
             LEFT JOIN project_file_revisions r
               ON r.file_id = f.id AND r.revision = f.revision
             WHERE f.project_id = ?1 AND f.path = ?2 AND f.retired_at IS NULL",
            params![project, path],
            |row| {
                Ok(Film {
                    blob: row.get(0)?,
                    hash: parse(row, 1)?,
                    size: row.get::<_, i64>(2)?.unsigned_abs(),
                    path: row.get(3)?,
                    timeline: row.get(4)?,
                })
            },
        )
        .optional()?)
}

/// What the page needs to show a version. No name of the team in it.
#[derive(Debug, Serialize)]
pub struct Version {
    #[serde(skip)]
    pub id: i64,
    #[serde(skip)]
    pub blob: i64,
    #[serde(skip)]
    pub hash: Hash,
    pub size: u64,
    pub number: i64,
    pub added_at: i64,
    pub video: String,
    pub sound: Option<String>,
    pub width: u32,
    pub height: u32,
    pub rate: (u32, u32),
    pub frames: u32,
    pub start_frame: Option<u32>,
    pub drop_frame: bool,
}

impl Version {
    /// What a browser takes when it plays, on average.
    pub fn bytes_per_second(&self) -> u64 {
        let frames = u128::from(self.frames) * u128::from(self.rate.1);
        let rate = u128::from(self.size) * u128::from(self.rate.0) / frames.max(1);
        u64::try_from(rate).unwrap_or(u64::MAX)
    }
}

/// The versions of a link, the oldest first.
pub fn versions(db: &Connection, link: i64) -> Result<Vec<Version>> {
    let mut query = db.prepare(
        "SELECT v.id, v.blob_id, b.hash, b.size, v.number, v.added_at, v.video, v.sound,
                v.width, v.height, v.rate_num, v.rate_den, v.frames, v.start_frame, v.drop_frame
         FROM review_versions v JOIN blobs b ON b.id = v.blob_id
         WHERE v.link_id = ?1 ORDER BY v.number",
    )?;
    let rows = query.query_map([link], |row| {
        Ok(Version {
            id: row.get(0)?,
            blob: row.get(1)?,
            hash: parse(row, 2)?,
            size: row.get::<_, i64>(3)?.unsigned_abs(),
            number: row.get(4)?,
            added_at: row.get(5)?,
            video: row.get(6)?,
            sound: row.get(7)?,
            width: row.get(8)?,
            height: row.get(9)?,
            rate: (row.get(10)?, row.get(11)?),
            frames: row.get(12)?,
            start_frame: row.get(13)?,
            drop_frame: row.get(14)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub struct NewLink<'a> {
    pub project: i64,
    pub token_hash: [u8; 32],
    pub title: &'a str,
    pub password_hash: Option<&'a str>,
    pub days: i64,
}

pub fn create(
    db: &mut Connection,
    admin: i64,
    new: &NewLink<'_>,
    film: &Film,
    movie: &Movie,
    now: i64,
) -> Result<i64> {
    let tx = db.transaction()?;
    tx.execute(
        "INSERT INTO review_links
           (project_id, token_hash, title, password_hash, created_by, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            new.project,
            new.token_hash,
            new.title,
            new.password_hash,
            admin,
            now,
            now + new.days * DAY
        ],
    )?;
    let id = tx.last_insert_rowid();
    insert_version(&tx, id, 1, film, movie, now)?;
    let detail = json!({ "link": id, "project": new.project, "days": new.days });
    log_event(
        &tx,
        now,
        Actor::Admin(admin),
        "review_link_made",
        None,
        &detail,
    )?;
    tx.commit()?;
    Ok(id)
}

fn insert_version(
    db: &Connection,
    link: i64,
    number: i64,
    film: &Film,
    movie: &Movie,
    now: i64,
) -> Result<()> {
    db.execute(
        "INSERT INTO review_versions
           (link_id, number, blob_id, path, timeline, added_at, video, sound, width, height,
            rate_num, rate_den, frames, start_frame, drop_frame)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            link,
            number,
            film.blob,
            film.path,
            film.timeline,
            now,
            movie.video,
            movie.sound,
            movie.width,
            movie.height,
            movie.rate.0,
            movie.rate.1,
            movie.frames,
            movie.start_frame,
            movie.drop_frame,
        ],
    )?;
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    Version(i64),
    /// The link already shows this content.
    Already,
    Full,
}

pub fn add_version(
    db: &mut Connection,
    admin: i64,
    link: i64,
    film: &Film,
    movie: &Movie,
    now: i64,
) -> Result<Added> {
    let tx = db.transaction()?;
    let (last, already): (i64, bool) = tx.query_row(
        "SELECT coalesce(max(number), 0), coalesce(max(blob_id = ?2), 0)
         FROM review_versions WHERE link_id = ?1",
        params![link, film.blob],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if already {
        return Ok(Added::Already);
    }
    if last >= VERSIONS {
        return Ok(Added::Full);
    }
    insert_version(&tx, link, last + 1, film, movie, now)?;
    let detail = json!({ "link": link, "version": last + 1 });
    let actor = Actor::Admin(admin);
    log_event(&tx, now, actor, "review_version_added", None, &detail)?;
    tx.commit()?;
    Ok(Added::Version(last + 1))
}

/// The project of a link, even one that no longer opens.
pub fn project(db: &Connection, link: i64) -> Result<Option<i64>> {
    let sql = "SELECT project_id FROM review_links WHERE id = ?1";
    Ok(db.query_row(sql, [link], |row| row.get(0)).optional()?)
}

/// `false`: there is no such link, or it is cut already.
pub fn cut(db: &Connection, admin: i64, link: i64, now: i64) -> Result<bool> {
    let changed = db.execute(
        "UPDATE review_links SET cut_at = ?2 WHERE id = ?1 AND cut_at IS NULL",
        params![link, now],
    )?;
    if changed > 0 {
        let detail = json!({ "link": link });
        log_event(
            db,
            now,
            Actor::Admin(admin),
            "review_link_cut",
            None,
            &detail,
        )?;
    }
    Ok(changed > 0)
}

/// The same address, until later. Not for a link that was cut: whoever cut it
/// wanted that address to stop.
pub fn prolong(db: &Connection, admin: i64, link: i64, days: i64, now: i64) -> Result<bool> {
    let changed = db.execute(
        "UPDATE review_links SET expires_at = ?2 WHERE id = ?1 AND cut_at IS NULL",
        params![link, now + days * DAY],
    )?;
    if changed > 0 {
        let detail = json!({ "link": link, "days": days });
        let actor = Actor::Admin(admin);
        log_event(db, now, actor, "review_link_prolonged", None, &detail)?;
    }
    Ok(changed > 0)
}

/// Another address for the same link: the old one, and whoever had opened it,
/// see nothing any more.
pub fn renew(
    db: &Connection,
    admin: i64,
    link: i64,
    token_hash: [u8; 32],
    days: i64,
    now: i64,
) -> Result<bool> {
    let changed = db.execute(
        "UPDATE review_links SET token_hash = ?2, expires_at = ?3, cut_at = NULL WHERE id = ?1",
        params![link, token_hash, now + days * DAY],
    )?;
    if changed > 0 {
        let detail = json!({ "link": link, "days": days });
        let actor = Actor::Admin(admin);
        log_event(db, now, actor, "review_link_renewed", None, &detail)?;
    }
    Ok(changed > 0)
}

/// `direct`: straight from a depot, which is written at once. Every video
/// begins through the server.
pub fn watched(db: &Connection, link: i64, direct: bool, now: i64) -> Result<()> {
    db.execute(
        "UPDATE review_links SET watched_at = ?2, watched_direct = ?4
         WHERE id = ?1 AND (watched_at IS NULL OR watched_at <= ?2 - ?3
           OR (?4 AND NOT watched_direct))",
        params![link, now, WATCHED_EVERY, direct],
    )?;
    Ok(())
}

/// A link in the list of the web admin.
#[derive(Debug, Serialize)]
pub struct Listed {
    pub id: i64,
    pub title: String,
    pub private: bool,
    pub created_at: i64,
    pub expires_at: i64,
    pub cut_at: Option<i64>,
    pub watched_at: Option<i64>,
    /// That time, straight from a depot and not through the server.
    pub watched_direct: bool,
    pub versions: Vec<ListedVersion>,
    pub comments: i64,
    /// Written by viewers since the team last opened the page.
    pub unseen: i64,
}

#[derive(Debug, Serialize)]
pub struct ListedVersion {
    pub number: i64,
    pub path: String,
    pub added_at: i64,
}

pub fn of_project(db: &Connection, project: i64) -> Result<Vec<Listed>> {
    let mut query = db.prepare(
        "SELECT id, title, password_hash IS NOT NULL, created_at, expires_at, cut_at, watched_at,
                watched_direct
         FROM review_links WHERE project_id = ?1 ORDER BY id DESC",
    )?;
    let mut links = query
        .query_map([project], |row| {
            Ok(Listed {
                id: row.get(0)?,
                title: row.get(1)?,
                private: row.get(2)?,
                created_at: row.get(3)?,
                expires_at: row.get(4)?,
                cut_at: row.get(5)?,
                watched_at: row.get(6)?,
                watched_direct: row.get(7)?,
                versions: Vec::new(),
                comments: 0,
                unseen: 0,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut query = db.prepare(
        "SELECT v.number, v.path, v.added_at
         FROM review_versions v WHERE v.link_id = ?1 ORDER BY v.number",
    )?;
    for link in &mut links {
        let rows = query.query_map([link.id], |row| {
            Ok(ListedVersion {
                number: row.get(0)?,
                path: row.get(1)?,
                added_at: row.get(2)?,
            })
        })?;
        link.versions = rows.collect::<rusqlite::Result<_>>()?;
        (link.comments, link.unseen) = comments::counts(db, link.id)?;
    }
    Ok(links)
}
