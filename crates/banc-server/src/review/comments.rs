//! What is said of the versions of a link, and the pace at which it may come.
//!
//! The words and the names are typed by people nobody knows. They are kept as
//! text, bounded in length and number, and shown as text.

use std::collections::VecDeque;
use std::net::IpAddr;
use std::sync::Mutex;

use banc_proto::review::Drawing;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use super::{held, told};
use crate::store::{Admin, Result};

pub const LONGEST_TEXT: usize = 2_000;
pub const LONGEST_NAME: usize = 60;
/// For one link, answers included.
pub const MOST: i64 = 500;
/// The drawings of one link, in bytes: all of them go to each viewer.
pub const DRAWN: i64 = 2 * 1024 * 1024;

/// Who writes.
pub enum Author<'a> {
    Viewer { session: [u8; 16], name: &'a str },
    Team(&'a Admin),
}

pub struct New<'a> {
    pub version: i64,
    pub parent: Option<i64>,
    pub frame: u32,
    pub text: &'a str,
    pub drawing: Option<&'a Drawing>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    Comment(i64),
    /// The version, or the comment to answer, is not of this link.
    Unknown,
    /// After the last picture of the version.
    Outside,
    Full,
}

pub fn add(
    db: &mut Connection,
    link: i64,
    author: &Author<'_>,
    new: &New<'_>,
    now: i64,
) -> Result<Added> {
    let drawing = new.drawing.map(serde_json::to_string).transpose()?;
    let tx = db.transaction()?;
    let version: Option<(i64, u32)> = tx
        .query_row(
            "SELECT id, frames FROM review_versions WHERE link_id = ?1 AND number = ?2",
            [link, new.version],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((version, frames)) = version else {
        return Ok(Added::Unknown);
    };
    if new.frame >= frames {
        return Ok(Added::Outside);
    }
    let mut frame = new.frame;
    if let Some(parent) = new.parent {
        let sql = "SELECT frame FROM review_comments
                   WHERE id = ?1 AND version_id = ?2 AND parent_id IS NULL";
        let found = tx.query_row(sql, [parent, version], |row| row.get(0));
        let Some(found) = found.optional()? else {
            return Ok(Added::Unknown);
        };
        frame = found;
    }
    let (count, drawn): (i64, i64) = tx.query_row(
        "SELECT count(*), coalesce(sum(length(c.drawing)), 0) FROM review_comments c
         JOIN review_versions v ON v.id = c.version_id WHERE v.link_id = ?1",
        [link],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let more = drawing.as_ref().map_or(0, String::len) as i64;
    if count >= MOST || (more > 0 && drawn + more > DRAWN) {
        return Ok(Added::Full);
    }
    let (session, admin, name) = match author {
        Author::Viewer { session, name } => (Some(session), None, *name),
        Author::Team(admin) => (None, Some(admin.id), admin.name.as_str()),
    };
    tx.execute(
        "INSERT INTO review_comments
           (version_id, parent_id, viewer, team, admin_id, name, text, frame, drawing, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            version,
            new.parent,
            session,
            admin.is_some(),
            admin,
            name,
            new.text,
            frame,
            drawing,
            now
        ],
    )?;
    let id = tx.last_insert_rowid();
    if admin.is_none() {
        told::wrote(&tx, link, now)?;
    }
    tx.commit()?;
    Ok(Added::Comment(id))
}

/// Who reads.
#[derive(Clone, Copy)]
pub enum Reader {
    Viewer([u8; 16]),
    Team,
}

#[derive(Debug, Serialize)]
pub struct Comment {
    pub id: i64,
    /// The number of the version, as in the page.
    pub version: i64,
    pub parent: Option<i64>,
    pub team: bool,
    /// Empty for a viewer when it is someone of the team.
    pub name: String,
    pub text: String,
    pub frame: u32,
    pub drawing: Option<Drawing>,
    pub at: i64,
    pub done: bool,
    /// Whether the reader may take it away.
    pub removable: bool,
}

/// The oldest first.
pub fn of_link(db: &Connection, link: i64, reader: Reader) -> Result<Vec<Comment>> {
    let mut query = db.prepare(
        "SELECT c.id, v.number, c.parent_id, c.team, c.name, c.text, c.frame, c.drawing, c.at,
                c.done_at IS NOT NULL, c.viewer,
                EXISTS (SELECT 1 FROM review_comments a WHERE a.parent_id = c.id)
         FROM review_comments c JOIN review_versions v ON v.id = c.version_id
         WHERE v.link_id = ?1 ORDER BY c.id",
    )?;
    let rows = query.query_map([link], |row| {
        let team: bool = row.get(3)?;
        let writer: Option<[u8; 16]> = row.get(10)?;
        let drawing: Option<String> = row.get(7)?;
        let (name, removable) = match reader {
            Reader::Team => (row.get(4)?, true),
            // The names of the team stay in the team.
            Reader::Viewer(_) if team => (String::new(), false),
            Reader::Viewer(viewer) => {
                let answered: bool = row.get(11)?;
                (row.get(4)?, writer == Some(viewer) && !answered)
            }
        };
        Ok(Comment {
            id: row.get(0)?,
            version: row.get(1)?,
            parent: row.get(2)?,
            team,
            name,
            text: row.get(5)?,
            frame: row.get(6)?,
            // Written by this server. One of a later version is not shown.
            drawing: drawing.and_then(|json| serde_json::from_str(&json).ok()),
            at: row.get(8)?,
            done: row.get(9)?,
            removable,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Only a comment, not an answer. `false`: there is none in this link.
pub fn set_done(
    db: &Connection,
    link: i64,
    comment: i64,
    admin: i64,
    done: bool,
    now: i64,
) -> Result<bool> {
    let changed = db.execute(
        "UPDATE review_comments SET done_at = ?3, done_by = ?4
         WHERE id = ?1 AND parent_id IS NULL
           AND version_id IN (SELECT id FROM review_versions WHERE link_id = ?2)",
        params![comment, link, done.then_some(now), done.then_some(admin)],
    )?;
    Ok(changed > 0)
}

/// With its answers. The team removes any, a viewer what they wrote in this
/// session and nobody answered. `false`: nothing of the kind.
pub fn remove(db: &Connection, link: i64, comment: i64, reader: Reader) -> Result<bool> {
    let writer = match reader {
        Reader::Team => None,
        Reader::Viewer(viewer) => Some(viewer),
    };
    let changed = db.execute(
        "DELETE FROM review_comments WHERE id = ?1 AND (?3 IS NULL OR (viewer = ?3
             AND NOT EXISTS (SELECT 1 FROM review_comments a WHERE a.parent_id = ?1)))
           AND version_id IN (SELECT id FROM review_versions WHERE link_id = ?2)",
        params![comment, link, writer],
    )?;
    Ok(changed > 0)
}

/// The team has them on the screen.
pub fn seen(db: &Connection, link: i64, last: i64) -> Result<()> {
    db.execute(
        "UPDATE review_links SET seen_comment = ?2 WHERE id = ?1 AND seen_comment < ?2",
        [link, last],
    )?;
    Ok(())
}

/// How many comments a link has, and how many the team has not seen.
pub fn counts(db: &Connection, link: i64) -> Result<(i64, i64)> {
    Ok(db.query_row(
        "SELECT count(*), coalesce(sum(c.team = 0 AND c.id > k.seen_comment), 0)
         FROM review_comments c JOIN review_versions v ON v.id = c.version_id
         JOIN review_links k ON k.id = v.link_id WHERE k.id = ?1",
        [link],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

/// What people type: line ends in one form, nothing invisible that would
/// change how the rest reads. `None` when it is too long, or holds that.
pub fn text(typed: &str) -> Option<String> {
    let text = typed.replace("\r\n", "\n");
    let text = text.trim();
    let clean = !text
        .chars()
        .any(|c| (c.is_control() && c != '\n') || turns(c));
    (clean && text.chars().count() <= LONGEST_TEXT).then(|| text.to_owned())
}

pub fn name(typed: &str) -> Option<&str> {
    let name = typed.trim();
    let clean = !name.chars().any(|c| c.is_control() || turns(c));
    (clean && (1..=LONGEST_NAME).contains(&name.chars().count())).then_some(name)
}

/// Characters that turn the reading direction of what follows them.
fn turns(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

const MINUTE: i64 = 60;
/// In a minute, for one address, for one link, and for the server.
const PER_WRITER: usize = 15;
const PER_LINK: usize = 60;
const PER_SERVER: usize = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Writer {
    Address(IpAddr),
    /// The address is not known: behind a proxy that nobody declared.
    Session([u8; 16]),
}

impl Writer {
    pub fn at(address: IpAddr) -> Self {
        match address {
            // One subscriber holds a whole /64.
            IpAddr::V6(ip) => Self::Address(IpAddr::V6((u128::from(ip) >> 64 << 64).into())),
            ip @ IpAddr::V4(_) => Self::Address(ip),
        }
    }
}

/// The comments of the last minute. In memory, and never more than
/// `PER_SERVER`.
#[derive(Default)]
pub struct Pace(Mutex<VecDeque<(i64, i64, Writer)>>);

impl Pace {
    /// Counts one more, or gives the seconds to wait.
    pub fn take(&self, link: i64, writer: Writer, now: i64) -> std::result::Result<(), i64> {
        let mut last = held(&self.0);
        // A clock set back must not hold anyone for longer.
        last.retain(|(at, ..)| (0..MINUTE).contains(&(now - at)));
        let over = |most: usize, same: &dyn Fn(&(i64, i64, Writer)) -> bool| {
            let mut times = last.iter().filter(|one| same(one)).map(|(at, ..)| *at);
            let count = times.clone().count();
            (count >= most).then(|| times.next().map_or(1, |at| at + MINUTE - now))
        };
        let wait = over(PER_WRITER, &|one| one.2 == writer)
            .or_else(|| over(PER_LINK, &|one| one.1 == link))
            .or_else(|| over(PER_SERVER, &|_| true));
        if let Some(wait) = wait {
            return Err(wait.max(1));
        }
        last.push_back((now, link, writer));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_is_kept_as_text() {
        assert_eq!(text(" a\r\nb \n").as_deref(), Some("a\nb"));
        assert_eq!(text("<b>a</b>").as_deref(), Some("<b>a</b>"));
        assert_eq!(text("").as_deref(), Some(""));
        assert!(text(&"é".repeat(LONGEST_TEXT)).is_some());
        for refused in ["a\u{0}", "a\u{1b}[0m", "a\u{202e}b", "a\u{2066}b"] {
            assert!(text(refused).is_none(), "{refused:?}");
            assert!(name(refused).is_none(), "{refused:?}");
        }
        assert!(text(&"é".repeat(LONGEST_TEXT + 1)).is_none());
        assert_eq!(name(" Camille "), Some("Camille"));
        for refused in ["", "  ", "a\nb"] {
            assert!(name(refused).is_none(), "{refused:?}");
        }
        assert!(name(&"é".repeat(LONGEST_NAME + 1)).is_none());
    }

    #[test]
    fn one_writer_slows_down_alone() {
        let pace = Pace::default();
        let writer = |last: u8| Writer::at(IpAddr::from([192, 0, 2, last]));
        for i in 0..PER_WRITER as i64 {
            assert_eq!(pace.take(1, writer(1), 100 + i), Ok(()));
        }
        // On another link too.
        assert_eq!(pace.take(2, writer(1), 120), Err(40));
        assert_eq!(pace.take(1, writer(2), 120), Ok(()));
        // A refusal does not count.
        assert_eq!(pace.take(1, writer(1), 160), Ok(()));
        assert_eq!(pace.take(1, writer(1), 160), Err(1));
        // The clock goes back.
        assert_eq!(pace.take(1, writer(1), 10), Ok(()));
    }

    #[test]
    fn a_link_and_the_server_have_a_pace() {
        let pace = Pace::default();
        let writer = |n: usize| Writer::Session((n as u128).to_be_bytes());
        for n in 0..PER_LINK {
            assert_eq!(pace.take(1, writer(n), 0), Ok(()));
        }
        assert_eq!(pace.take(1, writer(999), 0), Err(60));
        for n in PER_LINK..PER_SERVER {
            assert_eq!(pace.take(n as i64, writer(n), 0), Ok(()));
        }
        assert_eq!(pace.take(9_999, writer(999), 0), Err(60));
        assert_eq!(held(&pace.0).len(), PER_SERVER);
    }

    #[test]
    fn a_network_in_ipv6_is_one_writer() {
        let at = |text: &str| Writer::at(text.parse().unwrap());
        assert_eq!(at("2001:db8::1"), at("2001:db8::ffff:2"));
        assert_ne!(at("2001:db8::1"), at("2001:db8:0:1::1"));
    }
}
