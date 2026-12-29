//! Projects put away once they are over (section 5 of the plan).
//!
//! Archiving changes a date and nothing else: every file, revision and
//! version stays, and so do the copies of the workstations, which are only
//! offered to free them. It takes everything to be at the depot
//! ([`rules`]), so that the project can be reopened, complete, on a
//! workstation that never had it.
//!
//! Deleting the content is another act, in [`crate::erasure`].

use std::collections::HashSet;

use banc_proto::keys::PublicKey;
use banc_proto::project::{Refusal, Request};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;

use crate::projects::{next_change, refused};
use crate::store::{log_event, Actor, MachineRow, Result};
use crate::{in_resolve, presence, renders};

pub(crate) mod api;
pub mod rules;

use rules::{may_archive, sort, Agreed, Content, Final, Last, Refused, Standing};

/// What the server knows besides the database.
pub(crate) struct Context<'a> {
    pub present: &'a presence::Present,
    pub connected: &'a dyn Fn(&PublicKey) -> bool,
}

/// The project that a request is about, and whether it changes something in it.
pub(crate) fn target(request: &Request) -> Option<(i64, bool)> {
    match request {
        Request::Commit { project, .. }
        | Request::Restore { project, .. }
        | Request::Retire { project, .. }
        | Request::PublishVersion { project, .. }
        | Request::VersionMatches { project, .. }
        | Request::OpenInResolve { project }
        | Request::ImportTurn { project, .. }
        | Request::InResolve { project, .. }
        | Request::ProxiesReplaced { project, .. }
        | Request::ReadClips { project, .. }
        | Request::NoteClip { project, .. }
        | Request::NotesPlaced { project, .. }
        | Request::LinkResolve { project, .. } => Some((*project, true)),
        Request::Files { project, .. }
        | Request::NotInResolve { project, .. }
        | Request::ProxyClips { project, .. }
        | Request::Reviews { project, .. }
        | Request::ClipFacts { project, .. }
        | Request::ClipNotes { project, .. }
        | Request::ReviewComments { project, .. }
        | Request::Browse { project, .. }
        | Request::History { project, .. }
        | Request::Versions { project, .. } => Some((*project, false)),
        Request::List { .. }
        | Request::Create { .. }
        | Request::Templates
        | Request::Present { .. }
        | Request::Presence => None,
    }
}

/// Why this request is refused, if the project is archived or erased.
pub(crate) fn refusal(db: &Connection, request: &Request) -> Result<Option<Refusal>> {
    let Some((project, writes)) = target(request) else {
        return Ok(None);
    };
    Ok(match state(db, project)? {
        Some(State::Erased) => Some(Refusal::Erased),
        Some(State::Archived) if writes => Some(Refusal::Archived),
        _ => None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Active,
    Archived,
    Erased,
}

/// `None` for an unknown project.
pub(crate) fn state(db: &Connection, project: i64) -> Result<Option<State>> {
    let dates: Option<(Option<i64>, Option<i64>)> = db
        .query_row(
            "SELECT archived_at, erased_at FROM projects WHERE id = ?1",
            [project],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(dates.map(|dates| match dates {
        (_, Some(_)) => State::Erased,
        (Some(_), None) => State::Archived,
        (None, None) => State::Active,
    }))
}

/// Every content of a project, once, under the most recent name it has.
fn contents(db: &Connection, project: i64) -> Result<Vec<Content>> {
    let mut query = db.prepare(
        "WITH uses AS (
             SELECT f.blob_id AS blob, f.path AS name, 2 AS rank FROM project_files f
             WHERE f.project_id = ?1 AND f.retired_at IS NULL
             UNION ALL
             SELECT r.blob_id, f.path || ' (' || r.revision || ')', 1
             FROM project_file_revisions r JOIN project_files f ON f.id = r.file_id
             WHERE f.project_id = ?1
             UNION ALL
             SELECT v.blob_id, 'version ' || v.number, 0
             FROM project_versions v WHERE v.project_id = ?1)
         SELECT u.name, b.size, max(u.rank) = 2,
             EXISTS (SELECT 1 FROM blob_locations l JOIN machines m ON m.id = l.machine_id
                 WHERE l.blob_id = b.id AND m.revoked_at IS NULL AND m.role = 'depot'),
             EXISTS (SELECT 1 FROM blob_locations l JOIN machines m ON m.id = l.machine_id
                 WHERE l.blob_id = b.id AND m.revoked_at IS NULL AND m.role <> 'depot')
         FROM uses u JOIN blobs b ON b.id = u.blob GROUP BY b.id ORDER BY u.name",
    )?;
    let rows = query.query_map([project], |row| {
        Ok(Content {
            name: row.get(0)?,
            size: row.get::<_, i64>(1)?.unsigned_abs(),
            current: row.get(2)?,
            at_depot: row.get(3)?,
            elsewhere: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The last version that can be had, whether or not it matches.
fn last_version(db: &Connection, project: i64) -> Result<Option<Last>> {
    Ok(db
        .query_row(
            "SELECT v.number, v.published_at FROM project_versions v
             WHERE v.project_id = ?1 AND EXISTS (SELECT 1 FROM blob_locations l
                 JOIN machines m ON m.id = l.machine_id
                 WHERE l.blob_id = v.blob_id AND m.revoked_at IS NULL)
             ORDER BY v.number DESC LIMIT 1",
            [project],
            |row| {
                Ok(Last {
                    number: row.get(0)?,
                    published_at: row.get(1)?,
                })
            },
        )
        .optional()?)
}

fn final_version(db: &Connection, project: i64) -> Result<Final> {
    let (in_resolve, newest, matched): (bool, Option<u32>, Option<u32>) = db.query_row(
        "SELECT p.opened_at IS NOT NULL OR EXISTS (SELECT 1 FROM resolve_projects r
                 WHERE r.project_id = p.id AND r.resolve_id IS NOT NULL),
             (SELECT max(number) FROM project_versions v WHERE v.project_id = p.id),
             CASE WHEN p.matched_at > coalesce(p.opened_at, 0) THEN p.matched_version END
         FROM projects p WHERE p.id = ?1",
        [project],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let last = last_version(db, project)?;
    Ok(match last {
        None if !in_resolve && newest.is_none() => Final::NotNeeded,
        Some(last) if newest == Some(last.number) && matched == newest => Final::Matches {
            number: last.number,
            published_at: last.published_at,
        },
        last => Final::Unsure { last },
    })
}

/// `None` for an unknown project.
pub(crate) fn standing(
    db: &Connection,
    context: &Context<'_>,
    project: i64,
    now: i64,
) -> Result<Option<Standing>> {
    if state(db, project)?.is_none() {
        return Ok(None);
    }
    let (waiting, missing, lost) = sort(&contents(db, project)?);
    let open: HashSet<i64> = context.present.inside(project, now).into_iter().collect();
    let mut holders = db.prepare(
        "SELECT m.id, m.name, m.user_name, m.public_key, EXISTS (
             SELECT 1 FROM blob_locations l WHERE l.machine_id = m.id AND l.blob_id IN (
                 SELECT r.blob_id FROM project_file_revisions r
                 JOIN project_files f ON f.id = r.file_id WHERE f.project_id = ?1
                 UNION SELECT blob_id FROM project_versions WHERE project_id = ?1))
         FROM machines m WHERE m.revoked_at IS NULL AND m.role <> 'depot' ORDER BY m.name",
    )?;
    let rows = holders.query_map([project], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, [u8; 32]>(3)?,
            row.get::<_, bool>(4)?,
        ))
    })?;
    let (mut inside, mut away) = (Vec::new(), Vec::new());
    for row in rows {
        let (id, name, user, key, holds) = row?;
        if open.contains(&id) {
            inside.push(user);
        }
        let connected = PublicKey::from_bytes(&key).is_ok_and(|key| (context.connected)(&key));
        if holds && !connected {
            away.push(name);
        }
    }
    let (queued, rendering) = renders::of_project(db, project)?;
    let on_proxies = in_resolve::on_proxies(db, project)?;
    Ok(Some(Standing {
        waiting,
        missing,
        lost,
        rendering,
        open: inside,
        version: final_version(db, project)?,
        on_proxies,
        queued,
        away,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failed {
    Unknown,
    /// It is already in that state, or erased.
    Moved,
    Refused(Refused),
}

/// Puts a project away. Its waiting renders are cancelled: the machine that
/// took one would find a project where nothing can be published.
pub(crate) fn archive(
    db: &mut Connection,
    context: &Context<'_>,
    admin: i64,
    project: i64,
    agreed: Agreed,
    now: i64,
) -> Result<Result<(), Failed>> {
    let tx = db.transaction()?;
    match state(&tx, project)? {
        None => return Ok(Err(Failed::Unknown)),
        Some(State::Active) => {}
        Some(_) => return Ok(Err(Failed::Moved)),
    }
    let Some(standing) = standing(&tx, context, project, now)? else {
        return Ok(Err(Failed::Unknown));
    };
    if let Err(refused) = may_archive(&standing, agreed) {
        return Ok(Err(Failed::Refused(refused)));
    }
    let version = match &standing.version {
        Final::NotNeeded => None,
        Final::Matches { number, .. } => Some(*number),
        Final::Unsure { last } => last.as_ref().map(|last| last.number),
    };
    let cancelled = renders::cancel_of_project(&tx, project, now)?;
    next_change(&tx, project)?;
    tx.execute(
        "UPDATE projects SET archived_at = ?2, final_version = ?3 WHERE id = ?1",
        params![project, now, version],
    )?;
    let detail = json!({
        "project": project, "version": version, "renders_cancelled": cancelled,
        "lost": standing.lost.files,
        "sure": !matches!(standing.version, Final::Unsure { .. }),
    });
    let actor = Actor::Admin(admin);
    log_event(&tx, now, actor, "project_archived", None, &detail)?;
    tx.commit()?;
    tracing::info!(name: "project_archived", admin, number = project, "project {project} is archived");
    Ok(Ok(()))
}

/// Everything works again, as before.
pub(crate) fn reopen(
    db: &mut Connection,
    admin: i64,
    project: i64,
    now: i64,
) -> Result<Result<(), Failed>> {
    let tx = db.transaction()?;
    match state(&tx, project)? {
        None => return Ok(Err(Failed::Unknown)),
        Some(State::Archived) => {}
        Some(_) => return Ok(Err(Failed::Moved)),
    }
    next_change(&tx, project)?;
    tx.execute(
        "UPDATE projects SET archived_at = NULL WHERE id = ?1",
        [project],
    )?;
    let detail = json!({ "project": project });
    let actor = Actor::Admin(admin);
    log_event(&tx, now, actor, "project_reopened", None, &detail)?;
    tx.commit()?;
    tracing::info!(name: "project_reopened", admin, number = project, "project {project} is no longer archived");
    Ok(Ok(()))
}

/// See [`Request::VersionMatches`]. Only the newest version can be the last
/// one, and a word about an older one says nothing.
pub(crate) fn matches(
    db: &Connection,
    machine: &MachineRow,
    project: i64,
    version: u32,
    ago: u32,
    now: i64,
) -> Result<banc_proto::project::Reply> {
    let known = db.execute(
        "UPDATE projects SET matched_version = ?2, matched_at = ?3
         WHERE id = ?1 AND ?2 = (SELECT max(number) FROM project_versions WHERE project_id = ?1)
         AND ?3 >= coalesce(matched_at, 0)",
        params![project, version, now - i64::from(ago)],
    )?;
    if known == 0 && state(db, project)?.is_none() {
        return Ok(refused(Refusal::UnknownProject));
    }
    tracing::debug!(machine = machine.id, project, version, "version compared");
    Ok(banc_proto::project::Reply::Noted)
}

/// A workstation has the project open: what it was compared with counts no
/// more.
pub(crate) fn opened(db: &Connection, project: i64, now: i64) -> Result<()> {
    db.execute(
        "UPDATE projects SET opened_at = ?2 WHERE id = ?1",
        params![project, now],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
