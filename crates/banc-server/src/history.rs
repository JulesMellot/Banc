//! What became of the files of a project: their revisions, the return to one
//! of them, the files that are retired, and the title of the project.
//!
//! Nothing here removes a revision or a content. Restoring adds a revision,
//! through the same arbitration as any publication.

use banc_proto::machine::{MachineRole, PersonRole};
use banc_proto::project::{
    valid_name, FileRevision, FileSummary, Refusal, Reply, HISTORY_PAGE, MAX_PATH,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;

use crate::projects::{commit, current, last_change, next_change, refused, Commit};
use crate::store::{log_event, parse, Actor, MachineRow, Result};

/// The files of a project, last changed first.
pub(crate) fn browse(
    db: &Connection,
    project: i64,
    search: &str,
    retired: bool,
    before: Option<i64>,
) -> Result<Reply> {
    if search.len() > MAX_PATH {
        return Ok(refused(Refusal::BadName));
    }
    if last_change(db, project)?.is_none() {
        return Ok(refused(Refusal::UnknownProject));
    }
    let mut query = db.prepare(
        "SELECT f.path, b.size, f.revision, coalesce(m.user_name, ''), coalesce(m.name, ''),
                r.published_at, f.retired_at, f.change, r.timeline, r.on_proxies
         FROM project_files f JOIN blobs b ON b.id = f.blob_id
         JOIN project_file_revisions r ON r.file_id = f.id AND r.revision = f.revision
         LEFT JOIN machines m ON m.id = r.machine_id
         WHERE f.project_id = ?1 AND f.change < ?2 AND (f.retired_at IS NOT NULL) = ?3
         AND instr(f.path_key, ?4) > 0 ORDER BY f.change DESC LIMIT ?5",
    )?;
    let before = before.unwrap_or(i64::MAX);
    let search = search.to_lowercase();
    let page = HISTORY_PAGE as i64;
    let rows = query.query_map(params![project, before, retired, search, page], |row| {
        Ok(FileSummary {
            path: row.get(0)?,
            size: row.get::<_, i64>(1)?.unsigned_abs(),
            revision: row.get(2)?,
            user: row.get(3)?,
            machine: row.get(4)?,
            published_at: row.get(5)?,
            retired_at: row.get(6)?,
            change: row.get(7)?,
            timeline: row.get(8)?,
            on_proxies: row.get(9)?,
        })
    })?;
    Ok(Reply::Browsed {
        files: rows.collect::<rusqlite::Result<_>>()?,
    })
}

/// The revisions of a path, newest first.
pub(crate) fn list(
    db: &Connection,
    project: i64,
    path: &str,
    before: Option<u32>,
) -> Result<Reply> {
    let Some(file) = current(db, project, path)? else {
        return Ok(refused(Refusal::UnknownFile));
    };
    let mut query = db.prepare(
        "SELECT r.revision, b.hash, b.size, coalesce(u.user_name, ''), coalesce(u.name, ''),
                r.published_at, r.restored_from, count(m.id),
                count(m.id) FILTER (WHERE m.role = 'depot') > 0
         FROM project_file_revisions r JOIN blobs b ON b.id = r.blob_id
         LEFT JOIN machines u ON u.id = r.machine_id
         LEFT JOIN blob_locations l ON l.blob_id = r.blob_id
         LEFT JOIN machines m ON m.id = l.machine_id AND m.revoked_at IS NULL
         WHERE r.file_id = ?1 AND r.revision < ?2
         GROUP BY r.revision ORDER BY r.revision DESC LIMIT ?3",
    )?;
    let before = before.map_or(i64::MAX, i64::from);
    let rows = query.query_map(params![file.id, before, HISTORY_PAGE as i64], |row| {
        Ok(FileRevision {
            revision: row.get(0)?,
            hash: parse(row, 1)?,
            size: row.get::<_, i64>(2)?.unsigned_abs(),
            user: row.get(3)?,
            machine: row.get(4)?,
            published_at: row.get(5)?,
            restored_from: row.get(6)?,
            copies: row.get(7)?,
            at_depot: row.get(8)?,
        })
    })?;
    Ok(Reply::History {
        revisions: rows.collect::<rusqlite::Result<_>>()?,
    })
}

/// Publishes the content of an old revision again. The machine must hold it:
/// it has just fetched it, so somebody still had it.
pub(crate) fn restore(
    db: &mut Connection,
    machine: &MachineRow,
    project: i64,
    path: &str,
    revision: u32,
    base: u32,
    now: i64,
) -> Result<Reply> {
    let Some(file) = current(db, project, path)? else {
        return Ok(refused(Refusal::UnknownFile));
    };
    let wanted: Option<(i64, bool)> = db
        .query_row(
            "SELECT r.blob_id, EXISTS (SELECT 1 FROM blob_locations l
                 WHERE l.blob_id = r.blob_id AND l.machine_id = ?3)
             FROM project_file_revisions r WHERE r.file_id = ?1 AND r.revision = ?2",
            params![file.id, revision, machine.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((blob, held)) = wanted else {
        return Ok(refused(Refusal::UnknownFile));
    };
    if !held {
        return Ok(refused(Refusal::NotAnnounced));
    }
    if file.retired && file.blob == blob {
        return retire(db, machine, project, path, base, false, now);
    }
    let asked = Commit {
        project,
        path: &file.path,
        blob,
        base,
        restored_from: Some(revision),
        // An export has a single revision.
        timeline: None,
        on_proxies: None,
        by_hand: true,
        in_resolve: false,
    };
    commit(db, machine, &asked, now)
}

/// Editors and admins decide what the team no longer needs. A colorist
/// publishes and restores, which never takes a file away from anyone.
fn may_retire(machine: &MachineRow) -> bool {
    machine.role == MachineRole::Workstation
        && matches!(machine.person_role, PersonRole::Admin | PersonRole::Editor)
}

/// Retires a file or brings it back. Its revision stays the same.
pub(crate) fn retire(
    db: &mut Connection,
    machine: &MachineRow,
    project: i64,
    path: &str,
    revision: u32,
    retired: bool,
    now: i64,
) -> Result<Reply> {
    if !may_retire(machine) {
        return Ok(refused(Refusal::NotAllowed));
    }
    let tx = db.transaction()?;
    let Some(file) = current(&tx, project, path)? else {
        return Ok(refused(Refusal::UnknownFile));
    };
    if file.revision != revision {
        return Ok(refused(Refusal::Changed));
    }
    let done = Reply::Committed {
        path: file.path.clone(),
        revision,
    };
    // The same request again, its answer lost on the way.
    if file.retired == retired {
        return Ok(done);
    }
    let Some(change) = next_change(&tx, project)? else {
        return Ok(refused(Refusal::UnknownProject));
    };
    tx.execute(
        "UPDATE project_files SET retired_at = ?2, change = ?3 WHERE id = ?1",
        params![file.id, retired.then_some(now), change],
    )?;
    let kind = if retired {
        "project_file_retired"
    } else {
        "project_file_returned"
    };
    let detail = json!({ "project": project, "path": file.path, "revision": revision });
    let actor = Actor::Machine(machine.id);
    log_event(&tx, now, actor, kind, Some(machine.id), &detail)?;
    tx.commit()?;
    if retired {
        tracing::info!(name: "project_file_retired", machine = machine.id, number = project, "a file of project {project} is retired");
    } else {
        tracing::info!(name: "project_file_returned", machine = machine.id, number = project, "a retired file of project {project} is used again");
    }
    Ok(done)
}

/// Whether another project than `except` has this title.
pub(crate) fn title_taken(db: &Connection, title: &str, except: Option<i64>) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM projects WHERE title_key = ?1 AND id IS NOT ?2)",
        params![title.to_lowercase(), except],
        |row| row.get(0),
    )?)
}

/// Changes what people read. The name, which is the folder of the project
/// and is in the paths that Resolve keeps, stays as it is.
pub fn rename(
    db: &mut Connection,
    admin: i64,
    project: i64,
    title: &str,
    now: i64,
) -> Result<Result<(), Refusal>> {
    if !valid_name(title) {
        return Ok(Err(Refusal::BadName));
    }
    let tx = db.transaction()?;
    let known: Option<(String, Option<String>)> = tx
        .query_row(
            "SELECT name, title FROM projects WHERE id = ?1",
            [project],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((name, before)) = known else {
        return Ok(Err(Refusal::UnknownProject));
    };
    let taken: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM projects WHERE name_key = ?1 AND id <> ?2)",
        params![title.to_lowercase(), project],
        |row| row.get(0),
    )?;
    if taken || title_taken(&tx, title, Some(project))? {
        return Ok(Err(Refusal::NameTaken));
    }
    let title = (title != name).then_some(title);
    if title == before.as_deref() {
        return Ok(Ok(()));
    }
    tx.execute(
        "UPDATE projects SET title = ?2, title_key = ?3 WHERE id = ?1",
        params![project, title, title.map(str::to_lowercase)],
    )?;
    let detail = json!({
        "project": project, "from": before.as_ref().unwrap_or(&name),
        "to": title.unwrap_or(&name),
    });
    log_event(
        &tx,
        now,
        Actor::Admin(admin),
        "project_renamed",
        None,
        &detail,
    )?;
    tx.commit()?;
    tracing::info!(name: "project_renamed", admin, number = project, "project {project} has another title");
    Ok(Ok(()))
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
