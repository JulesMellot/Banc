//! Additional streams on a machine's authenticated control connection.
//! Addresses are scoped to a live session. Content and locations persist.

use std::time::Duration;

use banc_platform::logging::capture::Record;
use banc_proto::cache::TRAFFIC_BATCH;
use banc_proto::control::{read_frame, write_frame};
use banc_proto::diagnostics::{Component, BATCH};
use banc_proto::folders::Layout;
use banc_proto::hash::Hash;
use banc_proto::keys::PublicKey;
use banc_proto::machine::MachineRole;
use banc_proto::project;
use banc_proto::services::{Reply, Request, Source, MAX_ADDRS, PAGE};
use iroh::endpoint::Connection;
use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use crate::collaborators::older_resolves;
use crate::state::AppState;
use crate::store::{self, Result, StoreError};

#[derive(Serialize, Debug)]
pub struct Summary {
    pub files: i64,
    pub bytes: u64,
    pub at_depot: i64,
    pub single_copy: i64,
}

pub fn summary(db: &rusqlite::Connection) -> Result<Summary> {
    Ok(db.query_row(
        "SELECT count(*), total(size), coalesce(sum(depot),0), coalesce(sum(copies = 1),0)
         FROM (SELECT b.size, count(m.id) AS copies, max(coalesce(m.role = 'depot',0)) AS depot
               FROM blobs b LEFT JOIN blob_locations l ON l.blob_id = b.id
               LEFT JOIN machines m ON m.id = l.machine_id AND m.revoked_at IS NULL GROUP BY b.id)",
        [],
        |r| {
            Ok(Summary {
                files: r.get(0)?,
                bytes: r.get::<_, f64>(1)? as u64,
                at_depot: r.get(2)?,
                single_copy: r.get(3)?,
            })
        },
    )?)
}

pub async fn serve(state: &AppState, connection: &Connection) {
    // At most one extra frame in memory per machine. A stalled request
    // cannot stall the heartbeat, and a diagnostic storm is throttled.
    let mut next_batch = tokio::time::Instant::now();
    while let Ok((mut send, mut recv)) = connection.accept_bi().await {
        let handle = async {
            let Ok(Some(request)) = read_frame::<_, Request>(&mut recv).await else {
                return;
            };
            let batch = matches!(
                request,
                Request::Diagnostics { .. } | Request::Traffic { .. }
            );
            let reply = if batch && tokio::time::Instant::now() < next_batch {
                Reply::Retry
            } else {
                if batch {
                    next_batch = tokio::time::Instant::now() + Duration::from_millis(250);
                }
                answer(
                    state,
                    connection.remote_id(),
                    connection.stable_id(),
                    request,
                )
                .unwrap_or_else(|error| {
                    tracing::error!(name: "catalog_failed", "service request: {error:#}");
                    Reply::Retry
                })
            };
            let _ = write_frame(&mut send, &reply).await;
            let _ = send.finish();
        };
        let _ = tokio::time::timeout(Duration::from_secs(10), handle).await;
    }
}

/// A rush that a depot may already hold has just been published.
fn arrived(state: &AppState, db: &rusqlite::Connection, hash: &Hash) -> Result<()> {
    let blob = db.query_row(
        "SELECT id FROM blobs WHERE hash = ?1",
        [hash.to_string()],
        |row| row.get(0),
    )?;
    for depot in crate::news::holding_depots(db, blob)? {
        crate::news::rushes_arrived(state, db, depot, blob)?;
    }
    Ok(())
}

/// Whether the server may ask a depot for this file: the depot checks
/// everyone who asks it for something. For a proof, when there is a cache, and
/// for the exports that a link shows. For nothing else.
fn server_may_ask(
    state: &AppState,
    db: &rusqlite::Connection,
    peer: &PublicKey,
    hash: &Hash,
) -> Result<bool> {
    Ok(*peer == state.server_info().endpoint_id
        && (state.cache.is_some() || crate::review::needs(state, db, hash)?))
}

/// What a depot does not have, after a place in the catalog. `light`: only
/// what a project holds as a proxy or a media file, for the depot to take it
/// before the rushes.
fn missing(
    db: &rusqlite::Connection,
    depot: i64,
    after: i64,
    light: bool,
) -> Result<Vec<(i64, Hash)>> {
    const MISSING: &str = "b.id > ?1 AND NOT EXISTS
        (SELECT 1 FROM blob_locations l WHERE l.blob_id = b.id AND l.machine_id = ?2)";
    let mut files: Vec<(i64, Hash)> = Vec::new();
    let mut add = |id: i64, hash: String| {
        if let Ok(hash) = hash.parse::<Hash>() {
            if files.last().is_none_or(|(last, _)| *last != id) {
                files.push((id, hash));
            }
        }
        files.len()
    };
    if light {
        let mut query = db.prepare_cached(&format!(
            "SELECT b.id, b.hash, f.path, p.layout FROM blobs b
             JOIN project_files f ON f.blob_id = b.id AND f.retired_at IS NULL
             JOIN projects p ON p.id = f.project_id
             WHERE {MISSING} ORDER BY b.id"
        ))?;
        let mut rows = query.query(params![after, depot])?;
        while let Some(row) = rows.next()? {
            let layout: Layout = store::parse(row, 3)?;
            if layout.class_of(&row.get::<_, String>(2)?).is_automatic()
                && add(row.get(0)?, row.get(1)?) == PAGE
            {
                break;
            }
        }
    } else {
        let mut query = db.prepare_cached(&format!(
            "SELECT b.id, b.hash FROM blobs b WHERE {MISSING} ORDER BY b.id LIMIT ?3"
        ))?;
        let mut rows = query.query(params![after, depot, PAGE as i64])?;
        while let Some(row) = rows.next()? {
            add(row.get(0)?, row.get(1)?);
        }
    }
    Ok(files)
}

fn answer(state: &AppState, key: PublicKey, session: usize, request: Request) -> Result<Reply> {
    let now = state.now();
    let mut db = state.db();
    let Some(machine) = store::active_machine(&db, &key)? else {
        return Ok(Reply::Refused);
    };
    let id = machine.id;
    match request {
        Request::Diagnostics { events } => {
            if events.is_empty()
                || events.len() > BATCH
                || events.iter().any(|e| e.component == Component::Server)
            {
                return Ok(Reply::Refused);
            }
            let records: Vec<_> = events
                .into_iter()
                .map(|event| Record {
                    machine: Some(id),
                    event,
                })
                .collect();
            crate::diagnostics::append(&mut db, id, &records, now)?;
        }
        Request::Ready { addresses, outside } => {
            if addresses.len() > MAX_ADDRS
                || !state.connections.ready(&key, session, addresses, outside)
            {
                return Ok(Reply::Refused);
            }
            state.connections.catalog.send_replace(());
            state.collaborators.moved(id);
        }
        Request::Calling => state.connections.discovery.expect_call(key),
        Request::DepotUpdate { report } => {
            if machine.role != MachineRole::Depot {
                return Ok(Reply::Refused);
            }
            return Ok(Reply::DepotUpdate {
                job: crate::depot_updates::poll(&db, id, report, now)?,
            });
        }
        Request::Collaborators { elsewhere } => {
            let addresses = |key: &PublicKey| state.connections.addresses(key);
            return state
                .collaborators
                .answer(&db, &machine, elsewhere, addresses);
        }
        Request::Announce { hash, size } => {
            if size > banc_proto::services::MAX_SIZE || (size == 0) != (hash == Hash::of(&[])) {
                return Ok(Reply::Refused);
            }
            let size = size as i64;
            let tx = db.transaction()?;
            let held: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM blob_locations l JOIN blobs b ON b.id = l.blob_id
                 WHERE b.hash = ?1 AND l.machine_id = ?2)",
                params![hash.to_string(), id],
                |row| row.get(0),
            )?;
            tx.execute(
                "INSERT INTO blobs(hash,size,published_at) VALUES (?1,?2,?3)
                ON CONFLICT(hash) DO NOTHING",
                params![hash.to_string(), size, now],
            )?;
            // Whoever announces a content for the first time just verified it.
            let changed = tx.execute(
                "INSERT INTO blob_locations(blob_id,machine_id,reported_at,checked_at)
                 SELECT id,?2,?3,?3 FROM blobs WHERE hash = ?1 AND size = ?4
                 ON CONFLICT(blob_id,machine_id) DO UPDATE SET reported_at = excluded.reported_at",
                params![hash.to_string(), id, now, size],
            )?;
            if changed == 0 {
                return Ok(Reply::Refused);
            }
            crate::damage::repaired(&tx, &hash, id)?;
            if machine.role != MachineRole::Depot {
                crate::release::taken_back(&tx, &hash)?;
            }
            tx.commit()?;
            if machine.role != MachineRole::Depot {
                state.connections.catalog.send_replace(());
            } else if !held {
                // Not at each announcement: a depot repeats them all.
                let blob = db.query_row(
                    "SELECT id FROM blobs WHERE hash = ?1",
                    [hash.to_string()],
                    |row| row.get(0),
                )?;
                crate::news::rushes_arrived(state, &db, id, blob)?;
            }
        }
        Request::Withdraw { hash } => {
            db.execute(
                "DELETE FROM blob_locations WHERE machine_id = ?1 AND
                blob_id = (SELECT id FROM blobs WHERE hash = ?2)",
                params![id, hash.to_string()],
            )?;
            state.connections.catalog.send_replace(());
        }
        Request::Authorize { peer, hash } => {
            let ours = server_may_ask(state, &db, &peer, &hash)?;
            let allowed: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM blobs b JOIN blob_locations l ON l.blob_id = b.id
                 WHERE b.hash = ?1 AND l.machine_id = ?2) AND
                 (?4 OR EXISTS(SELECT 1 FROM machines WHERE public_key = ?3 AND revoked_at IS NULL))",
                params![hash.to_string(), id, peer.as_bytes(), ours],
                |r| r.get(0),
            )?;
            let known = state.connections.is_connected(&peer) || ours;
            if !allowed || peer == key || !known {
                return Ok(Reply::Refused);
            }
        }
        Request::Sources { hash } => {
            let Some(size) = db
                .query_row(
                    "SELECT size FROM blobs WHERE hash = ?1",
                    [hash.to_string()],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
            else {
                return Ok(Reply::Refused);
            };
            let mut query = db.prepare(
                "SELECT m.public_key, m.role FROM machines m JOIN blob_locations l ON l.machine_id = m.id
                 JOIN blobs b ON l.blob_id = b.id WHERE b.hash = ?1 AND m.id <> ?2
                 AND m.revoked_at IS NULL ORDER BY l.reported_at DESC, m.id")?;
            let rows = query.query_map(params![hash.to_string(), id], |r| {
                Ok((r.get::<_, [u8; 32]>(0)?, r.get::<_, String>(1)?))
            })?;
            let mut peers = Vec::new();
            for row in rows {
                let (bytes, role) = row?;
                let (Ok(key), Ok(role)) = (PublicKey::from_bytes(&bytes), role.parse()) else {
                    continue;
                };
                if let Some(addresses) = state.connections.addresses(&key) {
                    peers.push(Source {
                        key,
                        role,
                        addresses,
                    });
                    if peers.len() == 32 {
                        break;
                    }
                }
            }
            return Ok(Reply::Sources {
                size: size as u64,
                peers,
                cached: crate::cache::has(state, &db, &hash)?,
            });
        }
        Request::Missing { after, light } if machine.role == MachineRole::Depot => {
            let files = missing(&db, id, after, light)?;
            return Ok(Reply::Missing { files, light });
        }
        Request::Missing { .. } => return Ok(Reply::Refused),
        Request::Project { request } => {
            let uid: [u8; 16] = crate::auth::random_bytes()
                .map_err(|error| StoreError::Random(error.to_string()))?;
            let uid = data_encoding::HEXLOWER.encode(&uid);
            let committed = match &request {
                project::Request::Commit { project, .. }
                | project::Request::Restore { project, .. }
                | project::Request::Retire { project, .. } => Some(*project),
                _ => None,
            };
            let position = |db: &rusqlite::Connection| match committed {
                Some(project) => crate::projects::last_change(db, project),
                None => Ok(None),
            };
            if let project::Request::Present {
                library: Some(version),
                ..
            } = &request
            {
                crate::switchover::seen_open(state, &db, id, version)?;
            }
            let published = match &request {
                project::Request::Commit {
                    project,
                    path,
                    hash,
                    ..
                } => crate::projects::layout(&db, *project)?
                    .map(|layout| (layout.class_of(path), *hash)),
                _ => None,
            };
            let before = position(&db)?;
            let mut reply =
                crate::projects::answer(&mut db, &state.present, &machine, request, &uid, now)?;
            if let project::Reply::Presence { present, older } = &mut reply {
                state.collaborators.mark(present);
                *older = older_resolves(&store::list_machines(&db)?, &state.in_library(now));
            }
            if let project::Reply::Reviews { address, .. } = &mut reply {
                *address = state.public_url();
            }
            // A commit sent twice changes nothing the second time.
            if let Some(project) = committed.filter(|_| position(&db).is_ok_and(|p| p != before)) {
                state
                    .connections
                    .projects
                    .send_modify(|changes| changes.record(project, id));
                // The depot may have copied it before it had a place.
                match published {
                    Some((project::Class::Original, hash)) => arrived(state, &db, &hash)?,
                    // It only is a proxy once it has a place: the depots now
                    // take it before the rushes.
                    Some((class, _)) if class.is_automatic() => {
                        state.connections.catalog.send_replace(());
                    }
                    _ => {}
                }
                crate::news::announce(state, &db)?;
            }
            return Ok(Reply::Project { reply });
        }
        Request::Holders { hash } => {
            let connected = |key: &PublicKey| state.connections.addresses(key);
            return crate::release::holders(&db, &machine, &hash, connected);
        }
        Request::Release {
            project,
            path,
            revision,
            hash,
            witnesses,
        } => {
            let asked = crate::release::Asked {
                project,
                path: &path,
                revision,
                hash: &hash,
                witnesses: &witnesses,
                now,
            };
            if !crate::release::release(&mut db, &machine, &asked)? {
                return Ok(Reply::Refused);
            }
        }
        Request::Backup { request } => {
            return crate::backup::answer(state, &db, &machine, request);
        }
        Request::Erase { request } => {
            return crate::erasure::answer(state, &mut db, &machine, request);
        }
        Request::Checked { files } => {
            return crate::damage::checked(&mut db, &machine, &files, now);
        }
        Request::Damaged { hash } => {
            return crate::damage::damaged(&mut db, &machine, &hash, now);
        }
        Request::Render { request } => {
            let context = crate::renders::Context {
                board: &state.renders,
                manifest: *state.manifest_version.borrow(),
                held: crate::switchover::holds_renders(&db)?,
                connected: &|key| state.connections.is_connected(key),
            };
            let now = crate::renders::Moment {
                date: now,
                steady: tokio::time::Instant::now(),
            };
            let (reply, waiting) =
                crate::renders::answer(&mut db, &context, &machine, request, now)?;
            if waiting {
                state.connections.renders.send_replace(());
            }
            crate::news::announce(state, &db)?;
            return Ok(Reply::Render { reply });
        }
        Request::ToCache { after } => return crate::cache::to_cache(state, &db, &machine, after),
        Request::HandOver => return crate::cache::hand_over(state, &db, &machine),
        Request::Traffic { entries } => {
            if entries.len() > TRAFFIC_BATCH {
                return Ok(Reply::Refused);
            }
            crate::traffic::report(&mut db, &entries, now)?;
        }
        Request::News { after } => return crate::news::after(&db, &machine, after),
        Request::LibraryPassword => {
            // Released first: this reads a file.
            drop(db);
            return Ok(crate::library::password(state, &machine));
        }
    }
    Ok(Reply::Ok)
}
