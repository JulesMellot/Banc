//! Deleting the content of an archived project, everywhere.
//!
//! The server does not decide it. The admin key signs the exact list of the
//! contents ([`banc_proto::erase`]), the server forgets them, and each depot
//! asks for the order and checks the signature before it deletes anything.
//! A content that another project uses, or one of its versions, is never in
//! the list, and is looked at again when the depot is about to delete it:
//! someone may have added the same file elsewhere since.
//!
//! The project keeps its row and its name. Workstations are told that it is
//! gone, and their files are theirs.

use std::collections::HashMap;

use banc_proto::erase::{Candidate, Look, Order, Reply, Request, SignedOrder, ORDERS_PAGE, PAGE};
use banc_proto::hash::Hash;
use banc_proto::keys::PublicKey;
use banc_proto::machine::MachineRole;
use banc_proto::services;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::json;

use crate::archive;
use crate::state::AppState;
use crate::store::{self, log_event, parse, Actor, MachineRow, Result};

pub(crate) mod api;

/// A project uses the blob `b`, in one way or another.
const USED: &str = "(EXISTS (SELECT 1 FROM project_files f WHERE f.blob_id = b.id)
    OR EXISTS (SELECT 1 FROM project_file_revisions r WHERE r.blob_id = b.id)
    OR EXISTS (SELECT 1 FROM project_versions v WHERE v.blob_id = b.id)
    OR EXISTS (SELECT 1 FROM review_versions w WHERE w.blob_id = b.id))";

/// The contents of a project.
#[derive(Debug, Default)]
struct Contents {
    /// Those that nothing else uses: they would go.
    own: Vec<(Hash, u64)>,
    /// How many stay for another project.
    shared: u64,
}

fn contents(db: &Connection, project: i64) -> Result<Contents> {
    let mut query = db.prepare(
        "SELECT b.hash, b.size,
             EXISTS (SELECT 1 FROM project_files f
                 WHERE f.blob_id = b.id AND f.project_id <> ?1)
             OR EXISTS (SELECT 1 FROM project_file_revisions r
                 JOIN project_files f ON f.id = r.file_id
                 WHERE r.blob_id = b.id AND f.project_id <> ?1)
             OR EXISTS (SELECT 1 FROM project_versions v
                 WHERE v.blob_id = b.id AND v.project_id <> ?1)
             OR EXISTS (SELECT 1 FROM review_versions w
                 JOIN review_links k ON k.id = w.link_id
                 WHERE w.blob_id = b.id AND k.project_id <> ?1)
         FROM blobs b WHERE b.id IN (
             SELECT blob_id FROM project_files WHERE project_id = ?1
             UNION SELECT r.blob_id FROM project_file_revisions r
                 JOIN project_files f ON f.id = r.file_id WHERE f.project_id = ?1
             UNION SELECT blob_id FROM project_versions WHERE project_id = ?1
             UNION SELECT w.blob_id FROM review_versions w
                 JOIN review_links k ON k.id = w.link_id WHERE k.project_id = ?1)
         ORDER BY b.hash",
    )?;
    let rows = query.query_map([project], |row| {
        let size = row.get::<_, i64>(1)?.unsigned_abs();
        Ok(((parse(row, 0)?, size), row.get::<_, bool>(2)?))
    })?;
    let mut contents = Contents::default();
    for row in rows {
        match row? {
            (_, true) => contents.shared += 1,
            (file, false) => contents.own.push(file),
        }
    }
    Ok(contents)
}

fn number(db: &Connection, uid: &str) -> Result<Option<(i64, String)>> {
    Ok(db
        .query_row(
            "SELECT id, name FROM projects WHERE uid = ?1",
            [uid],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

/// What the window shows before anything is signed.
fn look(db: &Connection, project: Option<&str>) -> Result<Look> {
    let mut query = db.prepare(
        "SELECT id, uid, name, title, archived_at FROM projects
         WHERE archived_at IS NOT NULL AND erased_at IS NULL AND (?1 IS NULL OR uid = ?1)
         ORDER BY archived_at",
    )?;
    let rows = query.query_map([project], |row| {
        let candidate = Candidate {
            project: row.get(1)?,
            name: row.get(2)?,
            title: row.get(3)?,
            archived_at: row.get(4)?,
            files: 0,
            bytes: 0,
            shared: 0,
        };
        Ok((row.get::<_, i64>(0)?, candidate))
    })?;
    let mut found = Look::default();
    for row in rows {
        let (id, candidate) = row?;
        let contents = contents(db, id)?;
        found.projects.push(Candidate {
            files: contents.own.len() as u64,
            bytes: contents.own.iter().map(|(_, size)| size).sum(),
            shared: contents.shared,
            ..candidate
        });
        if project.is_some() {
            found.files = contents.own;
        }
    }
    Ok(found)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failed {
    Unknown,
    NotArchived,
    /// The list is not the one that was signed.
    Changed,
}

/// Carries out a signed order here. The caller checked the signature.
fn erase(
    tx: &Transaction<'_>,
    signed: &SignedOrder,
    order: &Order,
    actor: Actor,
    now: i64,
) -> Result<Result<i64, Failed>> {
    let Some((project, name)) = number(tx, &order.project)? else {
        return Ok(Err(Failed::Unknown));
    };
    let own = contents(tx, project)?.own;
    if name != order.name || !order.lists(&own) {
        return Ok(Err(Failed::Changed));
    }
    let id: i64 = tx.query_row(
        "INSERT INTO erasures (project_id, payload, signature, received_at)
         VALUES (?1, ?2, ?3, ?4) RETURNING id",
        params![
            project,
            signed.payload,
            serde_json::to_string(&signed.signature)?,
            now
        ],
        |row| row.get(0),
    )?;
    for table in [
        "project_versions",
        "project_files",
        "resolve_projects",
        "render_jobs",
        // With what was said of them.
        "review_links",
    ] {
        tx.execute(
            &format!("DELETE FROM {table} WHERE project_id = ?1"),
            [project],
        )?;
    }
    for (hash, size) in &own {
        tx.execute(
            "INSERT INTO erasure_files (erasure_id, hash, size) VALUES (?1, ?2, ?3)",
            params![id, hash.to_string(), *size as i64],
        )?;
        tx.execute("DELETE FROM blobs WHERE hash = ?1", [hash.to_string()])?;
    }
    tx.execute(
        "UPDATE projects SET erased_at = ?2, archived_at = coalesce(archived_at, ?2),
         final_version = NULL WHERE id = ?1",
        params![project, now],
    )?;
    let detail = json!({
        "project": project, "name": name, "files": order.files, "bytes": order.bytes,
    });
    let machine = match actor {
        Actor::Machine(machine) => Some(machine),
        _ => None,
    };
    log_event(tx, now, actor, "project_erased", machine, &detail)?;
    tracing::warn!(name: "project_erased", number = project, size = order.bytes, "the content of project {project} is being deleted");
    Ok(Ok(project))
}

/// An order just signed in the window.
fn receive(
    db: &mut Connection,
    signed: &SignedOrder,
    order: &Order,
    now: i64,
) -> Result<Result<i64, Failed>> {
    let tx = db.transaction()?;
    let known: Option<i64> = tx
        .query_row(
            "SELECT project_id FROM erasures WHERE payload = ?1",
            [&signed.payload],
            |row| row.get(0),
        )
        .optional()?;
    // The same order again, its answer lost on the way.
    if let Some(project) = known {
        return Ok(Ok(project));
    }
    match number(&tx, &order.project)? {
        None => return Ok(Err(Failed::Unknown)),
        Some((id, _)) if archive::state(&tx, id)? != Some(archive::State::Archived) => {
            return Ok(Err(Failed::NotArchived));
        }
        Some(_) => {}
    }
    let done = erase(&tx, signed, order, Actor::Server, now)?;
    if done.is_ok() {
        tx.commit()?;
    }
    Ok(done)
}

/// What follows an erasure outside of the database.
fn announce(state: &AppState, project: i64, files: &[Hash]) {
    if let Some(cache) = &state.cache {
        cache.forget(files);
    }
    state.connections.erasures.send_replace(());
    state.connections.project_changed(project);
}

fn files_of(db: &Connection, project: i64) -> Result<Vec<Hash>> {
    let mut query = db.prepare(
        "SELECT f.hash FROM erasure_files f JOIN erasures e ON e.id = f.erasure_id
         WHERE e.project_id = ?1",
    )?;
    let rows = query.query_map([project], |row| parse(row, 0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The depots that have not carried out their orders yet, by project.
pub fn waiting(db: &Connection) -> Result<HashMap<i64, Vec<String>>> {
    let mut query = db.prepare(
        "SELECT e.project_id, m.name FROM erasures e JOIN machines m
         WHERE m.role = 'depot' AND m.revoked_at IS NULL AND NOT EXISTS (
             SELECT 1 FROM erasure_depots d WHERE d.erasure_id = e.id AND d.machine_id = m.id)
         ORDER BY m.name",
    )?;
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let mut waiting: HashMap<i64, Vec<String>> = HashMap::new();
    for row in rows {
        let (project, name) = row?;
        waiting.entry(project).or_default().push(name);
    }
    Ok(waiting)
}

/// What a depot asks. See [`banc_proto::erase::Request`].
pub(crate) fn answer(
    state: &AppState,
    db: &mut Connection,
    machine: &MachineRow,
    request: Request,
) -> Result<services::Reply> {
    if machine.role != MachineRole::Depot {
        return Ok(services::Reply::Refused);
    }
    let reply = match request {
        Request::Next => next(db, machine)?,
        Request::Files { order, after } => files(db, &order, after)?,
        Request::Release { order, files } => release(db, machine, &order, &files)?,
        Request::Done { orders } => {
            let key = store::admin_key(db)?;
            let (reply, erased) = done(db, machine, &orders, key.as_ref(), state.now())?;
            for project in erased {
                announce(state, project, &files_of(db, project)?);
            }
            reply
        }
        Request::Gone { files } => {
            if files.len() > PAGE {
                return Ok(services::Reply::Refused);
            }
            let tx = db.transaction()?;
            for hash in files {
                withdraw(&tx, machine, &hash)?;
            }
            tx.commit()?;
            Reply::Noted {
                unknown: Vec::new(),
            }
        }
    };
    Ok(services::Reply::Erase { reply })
}

fn next(db: &Connection, machine: &MachineRow) -> Result<Reply> {
    let order: Option<(String, String)> = db
        .query_row(
            "SELECT e.payload, e.signature FROM erasures e WHERE NOT EXISTS (
                 SELECT 1 FROM erasure_depots d WHERE d.erasure_id = e.id AND d.machine_id = ?1)
             ORDER BY e.id LIMIT 1",
            [machine.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(match order {
        Some((payload, signature)) => Reply::Order {
            order: SignedOrder {
                payload,
                signature: serde_json::from_str(&signature)?,
            },
        },
        None => Reply::Nothing,
    })
}

/// The number of an order, by [`SignedOrder::id`].
fn find(db: &Connection, order: &Hash) -> Result<Option<i64>> {
    let mut query = db.prepare("SELECT id, payload FROM erasures")?;
    let rows = query.query_map([], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (id, payload) = row?;
        if Hash::of(payload.as_bytes()) == *order {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

fn files(db: &Connection, order: &Hash, after: Option<Hash>) -> Result<Reply> {
    let Some(id) = find(db, order)? else {
        return Ok(Reply::Refused);
    };
    let mut query = db.prepare(
        "SELECT hash, size FROM erasure_files WHERE erasure_id = ?1 AND hash > ?2
         ORDER BY hash LIMIT ?3",
    )?;
    let after = after.map_or(String::new(), |hash| hash.to_string());
    let rows = query.query_map(params![id, after, PAGE as i64], |row| {
        Ok((parse(row, 0)?, row.get::<_, i64>(1)?.unsigned_abs()))
    })?;
    Ok(Reply::Files {
        files: rows.collect::<rusqlite::Result<_>>()?,
    })
}

fn withdraw(tx: &Transaction<'_>, machine: &MachineRow, hash: &Hash) -> Result<()> {
    tx.execute(
        "DELETE FROM blob_locations WHERE machine_id = ?1
         AND blob_id = (SELECT id FROM blobs WHERE hash = ?2)",
        params![machine.id, hash.to_string()],
    )?;
    Ok(())
}

/// A content that a project uses again stays, and the depot with it. The
/// others stop counting before the depot deletes them.
fn release(
    db: &mut Connection,
    machine: &MachineRow,
    order: &Hash,
    files: &[Hash],
) -> Result<Reply> {
    let Some(id) = find(db, order)?.filter(|_| files.len() <= PAGE) else {
        return Ok(Reply::Refused);
    };
    let tx = db.transaction()?;
    let mut released = Vec::new();
    for hash in files {
        let text = hash.to_string();
        let ordered: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM erasure_files WHERE erasure_id = ?1 AND hash = ?2)",
            params![id, text],
            |row| row.get(0),
        )?;
        let used: bool = tx.query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM blobs b WHERE b.hash = ?1 AND {USED})"),
            [&text],
            |row| row.get(0),
        )?;
        if !ordered || used {
            continue;
        }
        withdraw(&tx, machine, hash)?;
        // Announced by a depot that was still receiving it, for example.
        tx.execute(
            "DELETE FROM blobs WHERE hash = ?1 AND NOT EXISTS
             (SELECT 1 FROM blob_locations l WHERE l.blob_id = blobs.id)",
            [&text],
        )?;
        released.push(*hash);
    }
    tx.commit()?;
    Ok(Reply::Released { files: released })
}

/// Also gives the projects erased again: this server was restored from a
/// backup older than their order. It only believes the admin's signature, and
/// only while the project is what it was then. Otherwise the depot says what
/// it no longer has, and the project goes on.
fn done(
    db: &mut Connection,
    machine: &MachineRow,
    orders: &[SignedOrder],
    key: Option<&PublicKey>,
    now: i64,
) -> Result<(Reply, Vec<i64>)> {
    if orders.len() > ORDERS_PAGE {
        return Ok((Reply::Refused, Vec::new()));
    }
    let tx = db.transaction()?;
    let (mut unknown, mut erased) = (Vec::new(), Vec::new());
    for signed in orders {
        let id = signed.id();
        let mut known = find(&tx, &id)?;
        if known.is_none() {
            let order = key.and_then(|key| signed.open(key).ok());
            let project = match &order {
                Some(order) => number(&tx, &order.project)?,
                None => None,
            };
            if let (Some(order), Some((project, _))) = (&order, project) {
                let is_erased = archive::state(&tx, project)? == Some(archive::State::Erased);
                let actor = Actor::Machine(machine.id);
                if !is_erased && erase(&tx, signed, order, actor, now)?.is_ok() {
                    erased.push(project);
                    known = find(&tx, &id)?;
                }
            }
        }
        match known {
            Some(known) => {
                let new = tx.execute(
                    "INSERT INTO erasure_depots (erasure_id, machine_id, done_at)
                     VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
                    params![known, machine.id, now],
                )?;
                if new > 0 {
                    tracing::info!(name: "erasure_finished", machine = machine.id, number = known, "a depot deleted the content of a project");
                }
            }
            None => unknown.push(id),
        }
    }
    tx.commit()?;
    Ok((Reply::Noted { unknown }, erased))
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
