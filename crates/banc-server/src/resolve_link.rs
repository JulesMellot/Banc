//! Which project of Resolve goes with each project of Banc.
//!
//! Resolve cannot promise that two people do not create it at the same time.
//! The server lets one machine at a time do it, for a few minutes, and keeps
//! the first identifier it receives. A machine that comes second learns which
//! project won; its own stays in the library, untouched.

use banc_proto::project::{Refusal, Reply, ResolveLink, ResolveProject, Version};
use banc_proto::template::Template;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;

use crate::projects::refused;
use crate::store::{log_event, Actor, MachineRow, Result};
use crate::{clip_notes, in_resolve, versions};

/// How long a machine may take to create the project. Longer than
/// `banc-session` waits for Resolve to do it.
const CREATION: i64 = 5 * 60;

struct Link {
    resolve: Option<ResolveProject>,
    machine: Option<i64>,
    user: Option<String>,
    at: i64,
}

fn link(db: &Connection, project: i64) -> Result<Option<Link>> {
    Ok(db
        .query_row(
            "SELECT r.resolve_id, r.name, r.machine_id, m.user_name, r.at
             FROM resolve_projects r LEFT JOIN machines m ON m.id = r.machine_id
             WHERE r.project_id = ?1",
            [project],
            |row| {
                let id: Option<String> = row.get(0)?;
                let name: Option<String> = row.get(1)?;
                Ok(Link {
                    resolve: id.map(|id| ResolveProject {
                        id,
                        name: name.unwrap_or_default(),
                    }),
                    machine: row.get(2)?,
                    user: row.get(3)?,
                    at: row.get(4)?,
                })
            },
        )
        .optional()?)
}

/// `None` for an unknown project.
fn template(db: &Connection, project: i64) -> Result<Option<Option<Template>>> {
    let settings: Option<Option<String>> = db
        .query_row(
            "SELECT template FROM projects WHERE id = ?1",
            [project],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match settings {
        Some(Some(settings)) => Some(Some(serde_json::from_str(&settings)?)),
        Some(None) => Some(None),
        None => None,
    })
}

/// The version to start from, for a project that was archived once: its
/// project of Resolve may have been deleted meanwhile. The newest one, since
/// people may have worked after it was reopened.
fn last_version(db: &Connection, project: i64) -> Result<Option<Version>> {
    let archived: Option<u32> = db.query_row(
        "SELECT final_version FROM projects WHERE id = ?1",
        [project],
        |row| row.get(0),
    )?;
    if archived.is_none() {
        return Ok(None);
    }
    let Reply::Versions { versions } = versions::list(db, project, None)? else {
        return Ok(None);
    };
    Ok(versions.into_iter().next())
}

/// What the machine has to do, and its turn to create the project if nobody
/// did.
pub(crate) fn open(
    db: &mut Connection,
    machine: &MachineRow,
    project: i64,
    now: i64,
) -> Result<Reply> {
    let tx = db.transaction()?;
    let Some(template) = template(&tx, project)? else {
        return Ok(refused(Refusal::UnknownProject));
    };
    let link = match link(&tx, project)? {
        Some(Link {
            resolve: Some(project),
            ..
        }) => ResolveLink::Linked { project },
        Some(Link {
            machine: Some(other),
            user,
            at,
            ..
        }) if other != machine.id && (at..at + CREATION).contains(&now) => ResolveLink::Creating {
            by: user.unwrap_or_default(),
        },
        _ => {
            tx.execute(
                "INSERT INTO resolve_projects (project_id, machine_id, at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (project_id) DO UPDATE SET machine_id = ?2, at = ?3",
                params![project, machine.id, now],
            )?;
            match last_version(&tx, project)? {
                Some(version) => ResolveLink::Restore { version },
                None => ResolveLink::Create,
            }
        }
    };
    tx.commit()?;
    Ok(Reply::Resolve { link, template })
}

/// Records the project of Resolve, or its new name.
pub(crate) fn record(
    db: &mut Connection,
    machine: &MachineRow,
    project: i64,
    resolve: ResolveProject,
    now: i64,
) -> Result<Reply> {
    if !resolve.is_valid() {
        return Ok(refused(Refusal::BadName));
    }
    let tx = db.transaction()?;
    let Some(template) = template(&tx, project)? else {
        return Ok(refused(Refusal::UnknownProject));
    };
    let known = link(&tx, project)?.and_then(|link| link.resolve);
    let kept = match known {
        Some(known) if known.id != resolve.id => {
            let detail = json!({ "project": project, "kept": known.name, "other": resolve.name });
            let kind = "resolve_project_duplicate";
            log_event(
                &tx,
                now,
                Actor::Machine(machine.id),
                kind,
                Some(machine.id),
                &detail,
            )?;
            known
        }
        Some(known) if known.name == resolve.name => known,
        known => {
            // One project of Resolve never serves two projects of Banc.
            let taken: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM resolve_projects
                 WHERE resolve_id = ?1 AND project_id <> ?2)",
                params![resolve.id, project],
                |row| row.get(0),
            )?;
            if taken {
                return Ok(refused(Refusal::NameTaken));
            }
            tx.execute(
                "INSERT INTO resolve_projects (project_id, resolve_id, name, machine_id, at)
                 VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (project_id) DO UPDATE SET
                 resolve_id = ?2, name = ?3, machine_id = ?4, at = ?5",
                params![project, resolve.id, resolve.name, machine.id, now],
            )?;
            let kind = if known.is_none() {
                "resolve_project_linked"
            } else {
                "resolve_project_renamed"
            };
            let detail = json!({ "project": project, "name": resolve.name });
            log_event(
                &tx,
                now,
                Actor::Machine(machine.id),
                kind,
                Some(machine.id),
                &detail,
            )?;
            resolve
        }
    };
    tx.commit()?;
    Ok(Reply::Resolve {
        link: ResolveLink::Linked { project: kept },
        template,
    })
}

/// The names of the linked projects of Resolve, by project.
pub fn names(db: &Connection) -> Result<Vec<(i64, String)>> {
    let mut query =
        db.prepare("SELECT project_id, name FROM resolve_projects WHERE resolve_id IS NOT NULL")?;
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The admin says that the project of Resolve no longer exists: the next
/// opening creates another one. Nothing changes in Resolve.
pub fn forget(db: &mut Connection, admin: i64, project: i64, now: i64) -> Result<bool> {
    let tx = db.transaction()?;
    let forgotten = tx.execute(
        "DELETE FROM resolve_projects WHERE project_id = ?1 AND resolve_id IS NOT NULL",
        [project],
    )? > 0;
    if forgotten {
        // The next project of Resolve starts empty, or from this version:
        // what came in later has to come in again.
        let kept = last_version(&tx, project)?.map_or(0, |version| version.published_at);
        in_resolve::clear(&tx, project, kept)?;
        clip_notes::clear(&tx, project)?;
        let detail = json!({ "project": project });
        let kind = "resolve_project_forgotten";
        log_event(&tx, now, Actor::Admin(admin), kind, None, &detail)?;
    }
    tx.commit()?;
    Ok(forgotten)
}

#[cfg(test)]
#[path = "resolve_link_tests.rs"]
mod tests;
