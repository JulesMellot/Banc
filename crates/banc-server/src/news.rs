//! What the workstations tell their person, and what goes to the webhook.
//!
//! Each event is written in the transaction that makes it happen, so that it
//! exists once whatever stops. A connected workstation is then told that
//! something waits, and nothing more: it asks, with the last number it saw.

use std::collections::BTreeMap;

use banc_proto::folders::Layout;
use banc_proto::news::{fitting, Event, News, NEWS_KEPT};
use banc_proto::project::Class;
use banc_proto::render::{Failure, Job, State};
use banc_proto::services::Reply;
use rusqlite::{params, Connection, OptionalExtension};
use tokio::sync::watch;

use crate::state::AppState;
use crate::store::{parse, MachineRow, Result};
use crate::webhook;

/// Older news are forgotten, in seconds: 30 days.
const FORGOTTEN: i64 = 30 * 24 * 3600;

/// The machines to wake up, with the number of their last call.
#[derive(Debug, Default)]
pub(crate) struct Calls {
    count: u64,
    machines: BTreeMap<i64, u64>,
    /// The last of the news that led to a call.
    told: i64,
}

impl Calls {
    pub fn count(&self) -> u64 {
        self.count
    }

    /// Whether `machine` was called after `seen`.
    pub fn is_called(&self, machine: i64, seen: u64) -> bool {
        self.machines.get(&machine).is_some_and(|call| *call > seen)
    }

    fn call(&mut self, machine: i64) {
        self.count += 1;
        self.machines.insert(machine, self.count);
    }
}

/// Waits until `machine` is called after `seen`, and gives the count then.
/// `None` when the server stops.
pub(crate) async fn called(
    calls: &mut watch::Receiver<Calls>,
    machine: i64,
    seen: u64,
) -> Option<u64> {
    let called = calls.wait_for(|calls| calls.is_called(machine, seen)).await;
    called.ok().map(|calls| calls.count())
}

/// Wakes up those that have something to do, after a change of the database.
pub(crate) fn announce(state: &AppState, db: &Connection) -> Result<()> {
    let calls = &state.connections.news;
    let told = calls.borrow().told;
    let mut query = db.prepare_cached(
        "SELECT machine_id, max(id) FROM news WHERE id > ?1 GROUP BY machine_id ORDER BY 1",
    )?;
    let rows = query.query_map([told], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let new: Vec<(i64, i64)> = rows.collect::<rusqlite::Result<_>>()?;
    if !new.is_empty() {
        calls.send_modify(|calls| {
            for (machine, last) in new {
                calls.call(machine);
                calls.told = calls.told.max(last);
            }
        });
    }
    if webhook::has_events(db)? {
        state.webhook.wake();
    }
    Ok(())
}

/// The news of a machine after the last one it saw.
pub(crate) fn after(db: &Connection, machine: &MachineRow, after: i64) -> Result<Reply> {
    let mut query = db.prepare_cached(
        "SELECT id, at, event FROM news WHERE machine_id = ?1 AND id > ?2 ORDER BY id LIMIT ?3",
    )?;
    let rows = query.query_map(params![machine.id, after, NEWS_KEPT as i64], |row| {
        let event: String = row.get(2)?;
        Ok(News {
            id: row.get(0)?,
            at: row.get(1)?,
            event: serde_json::from_str(&event).unwrap_or(Event::Unknown),
        })
    })?;
    let news = rows.collect::<rusqlite::Result<_>>()?;
    // Of every machine, and of those already forgotten.
    let latest = db.query_row(
        "SELECT coalesce(max(seq), 0) FROM sqlite_sequence WHERE name = 'news'",
        [],
        |row| row.get(0),
    )?;
    Ok(Reply::News {
        latest,
        news: fitting(news),
    })
}

/// A restored server starts its numbers after those that the workstations
/// may have seen: `now`, since there is never one per second.
pub(crate) fn renumber(db: &Connection, now: i64) -> Result<()> {
    db.execute("DELETE FROM sqlite_sequence WHERE name = 'news'", [])?;
    db.execute(
        "INSERT INTO sqlite_sequence (name, seq) VALUES ('news', ?1)",
        [now],
    )?;
    Ok(())
}

fn tell(db: &Connection, machine: i64, event: &Event, now: i64) -> Result<()> {
    db.execute(
        "INSERT INTO news (machine_id, at, event) VALUES (?1, ?2, ?3)",
        params![machine, now, serde_json::to_string(event)?],
    )?;
    db.execute(
        "DELETE FROM news WHERE machine_id = ?1 AND (at < ?2 OR id NOT IN
         (SELECT id FROM news WHERE machine_id = ?1 ORDER BY id DESC LIMIT ?3))",
        params![machine, now - FORGOTTEN, NEWS_KEPT as i64],
    )?;
    Ok(())
}

/// As people know the project.
fn title(db: &Connection, project: i64) -> Result<String> {
    let title = db.query_row(
        "SELECT coalesce(title, name) FROM projects WHERE id = ?1",
        [project],
        |row| row.get(0),
    );
    Ok(title.optional()?.unwrap_or_default())
}

/// A render of the queue is over: for the machine that asked, unless a person
/// cancelled it. One that the archive of its project cancelled never comes.
pub(crate) fn render_over(db: &Connection, job: &Job, now: i64) -> Result<()> {
    let project = title(db, job.order.project)?;
    let timeline = job.order.timeline.clone();
    let event = match job.state {
        State::Done => Event::RenderDone { project, timeline },
        State::Cancelled if job.failure.is_none() => return Ok(()),
        State::Failed | State::Cancelled => Event::RenderFailed {
            project,
            timeline,
            reason: job.failure.unwrap_or(Failure::Unknown),
            missing: job.missing.clone(),
        },
        State::Waiting | State::Running => return Ok(()),
    };
    tell(db, job.asked_by, &event, now)?;
    webhook::add(db, &event, now)
}

/// A render made in Resolve is in the exports. Its own workstation tells the
/// person; this is for the team. The renders of the queue end by themselves,
/// just after.
pub(crate) fn export_published(
    db: &Connection,
    machine: i64,
    project: i64,
    timeline: &str,
    now: i64,
) -> Result<()> {
    let from_queue: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM render_jobs
         WHERE machine_id = ?1 AND project_id = ?2 AND state = 'running')",
        params![machine, project],
        |row| row.get(0),
    )?;
    if from_queue {
        return Ok(());
    }
    let event = Event::RenderDone {
        project: title(db, project)?,
        timeline: timeline.to_owned(),
    };
    webhook::add(db, &event, now)
}

/// Two people changed a file.
pub(crate) struct Conflict<'a> {
    pub project: i64,
    pub path: &'a str,
    /// Whose version was put aside, and whether they see it at this moment.
    pub author: &'a MachineRow,
    pub sees_it: bool,
    /// The file whose version kept the name, and its revision.
    pub file: i64,
    pub revision: u32,
}

/// For both of them.
pub(crate) fn conflict(db: &Connection, asked: &Conflict<'_>, now: i64) -> Result<()> {
    let author = asked.author;
    let other: Option<(i64, String, String)> = db
        .query_row(
            "SELECT m.id, m.user_name, m.name FROM project_file_revisions r
             JOIN machines m ON m.id = r.machine_id WHERE r.file_id = ?1 AND r.revision = ?2",
            params![asked.file, asked.revision],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    // The same workstation, which had lost its index: nobody else is
    // concerned.
    let Some((other, other_user, other_name)) = other.filter(|(id, ..)| *id != author.id) else {
        return Ok(());
    };
    let (user, other_user) = if author.user_name == other_user {
        // One person at two machines.
        let named = |machine: &str| format!("{other_user} ({machine})");
        (named(&author.name), named(&other_name))
    } else {
        (author.user_name.clone(), other_user)
    };
    let event = Event::Conflict {
        project: title(db, asked.project)?,
        path: asked.path.to_owned(),
        user,
        other: other_user,
    };
    if !asked.sees_it {
        tell(db, author.id, &event, now)?;
    }
    tell(db, other, &event, now)?;
    webhook::add(db, &event, now)
}

/// People outside of the team commented on an export: for the workstations
/// that have something of the project. Each one checks that the project is
/// really there, since two projects can share a file.
pub(crate) fn commented(
    db: &Connection,
    project: i64,
    link: &str,
    count: usize,
    now: i64,
) -> Result<()> {
    let folder = db.query_row(
        "SELECT name FROM projects WHERE id = ?1",
        [project],
        |row| row.get(0),
    )?;
    let event = Event::Comments {
        project: title(db, project)?,
        folder,
        link: link.to_owned(),
        count,
    };
    let mut query = db.prepare_cached(
        "SELECT m.id FROM machines m WHERE m.role != 'depot' AND m.revoked_at IS NULL
         AND EXISTS (SELECT 1 FROM project_files f
           JOIN blob_locations l ON l.blob_id = f.blob_id AND l.machine_id = m.id
           WHERE f.project_id = ?1 AND f.retired_at IS NULL) ORDER BY m.id",
    )?;
    let machines = query.query_map([project], |row| row.get(0))?;
    for machine in machines.collect::<rusqlite::Result<Vec<i64>>>()? {
        tell(db, machine, &event, now)?;
    }
    webhook::add(db, &event, now)
}

/// Calls the workstations whose rushes `depot` now holds entirely, in the
/// projects of this content: a card may be safe. The answer is not here, but
/// in the proof that they ask the depot for.
pub(crate) fn rushes_arrived(
    state: &AppState,
    db: &Connection,
    depot: i64,
    blob: i64,
) -> Result<()> {
    let mut query = db.prepare_cached(
        "SELECT DISTINCT f.project_id, r.machine_id, f.path, p.layout FROM project_files f
         JOIN projects p ON p.id = f.project_id
         JOIN project_file_revisions r ON r.file_id = f.id AND r.revision = f.revision
         WHERE f.blob_id = ?1 AND f.retired_at IS NULL",
    )?;
    let rows = query.query_map([blob], |row| {
        let layout: Layout = parse(row, 3)?;
        let class = layout.class_of(&row.get::<_, String>(2)?);
        Ok((row.get(0)?, row.get(1)?, class))
    })?;
    let rows: Vec<(i64, i64, Class)> = rows.collect::<rusqlite::Result<_>>()?;
    for (project, machine, class) in rows {
        if class == Class::Original && !waits(db, depot, project, machine)? {
            state
                .connections
                .news
                .send_modify(|calls| calls.call(machine));
        }
    }
    Ok(())
}

/// Whether this machine published rushes that the depot does not have. The
/// newest first: the depot fetches the oldest first, so that a card on its
/// way is answered at the first row.
fn waits(db: &Connection, depot: i64, project: i64, machine: i64) -> Result<bool> {
    let mut query = db.prepare_cached(
        "SELECT f.path, p.layout FROM project_files f
         JOIN projects p ON p.id = f.project_id
         JOIN project_file_revisions r ON r.file_id = f.id AND r.revision = f.revision
         WHERE f.project_id = ?1 AND r.machine_id = ?2 AND f.retired_at IS NULL
         AND f.path_key LIKE '%rush%/%' AND NOT EXISTS
         (SELECT 1 FROM blob_locations l WHERE l.blob_id = f.blob_id AND l.machine_id = ?3)
         ORDER BY f.change DESC",
    )?;
    let mut rows = query.query(params![project, machine, depot])?;
    while let Some(row) = rows.next()? {
        let layout: Layout = parse(row, 1)?;
        if layout.class_of(&row.get::<_, String>(0)?) == Class::Original {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The depots that hold a content, for a rush published after its copy.
pub(crate) fn holding_depots(db: &Connection, blob: i64) -> Result<Vec<i64>> {
    let mut query = db.prepare_cached(
        "SELECT m.id FROM blob_locations l JOIN machines m ON m.id = l.machine_id
         WHERE l.blob_id = ?1 AND m.role = 'depot' AND m.revoked_at IS NULL",
    )?;
    let rows = query.query_map([blob], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
#[path = "news_tests.rs"]
mod tests;
