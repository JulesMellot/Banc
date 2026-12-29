//! Durable orders for the supervisor. Only the authenticated depot can report
//! on its own job, even when the last reply was lost across a restart.
use crate::api::{AdminSession, ApiError, AppResult, Body};
use crate::state::AppState;
use axum::{extract::State, http::StatusCode, Json};
use banc_proto::services::{DepotJob, DepotPhase, DepotReport};
use banc_proto::update::{should_install, Version};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Serialize)]
pub(crate) struct Depot {
    machine: i64,
    installed: String,
    managed: bool,
    available: bool,
    history: Vec<Event>,
}

#[derive(Serialize)]
struct Event {
    id: i64,
    target: String,
    requested_at: i64,
    phase: String,
    finished_at: Option<i64>,
}

#[derive(Serialize)]
pub(crate) struct Overview {
    target: Version,
    depots: Vec<Depot>,
}

fn target() -> AppResult<Version> {
    banc_proto::VERSION
        .parse()
        .map_err(|e| ApiError::internal(&e))
}

fn read(db: &Connection, target: Version) -> rusqlite::Result<Vec<Depot>> {
    let mut machines = db.prepare(
        "SELECT m.id,m.agent_version,s.machine_id IS NOT NULL
        FROM machines m LEFT JOIN depot_supervisors s ON m.id=s.machine_id
        WHERE m.role='depot' AND m.revoked_at IS NULL ORDER BY m.id",
    )?;
    let mut events = db.prepare(
        "SELECT target,requested_at,phase,finished_at,id FROM depot_updates
        WHERE machine_id=?1 ORDER BY id DESC LIMIT 10",
    )?;
    let rows = machines.query_map([], |row| {
        let machine = row.get(0)?;
        let installed: String = row.get(1)?;
        let managed = row.get::<_, bool>(2)?;
        let history = events
            .query_map([machine], |r| {
                Ok(Event {
                    id: r.get(4)?,
                    target: r.get(0)?,
                    requested_at: r.get(1)?,
                    phase: r.get(2)?,
                    finished_at: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let available = managed
            && installed
                .parse()
                .is_ok_and(|v| should_install(v, target, None))
            && history.first().is_none_or(|e| e.finished_at.is_some());
        Ok(Depot {
            machine,
            installed,
            managed,
            available,
            history,
        })
    })?;
    rows.collect()
}

pub(crate) async fn list(
    State(state): State<Arc<AppState>>,
    _: AdminSession,
) -> AppResult<Json<Overview>> {
    let target = target()?;
    let depots = read(&state.db(), target).map_err(|e| ApiError::internal(&e))?;
    Ok(Json(Overview { target, depots }))
}

#[derive(Deserialize)]
pub(crate) struct Selection {
    machines: Vec<i64>,
    target: Version,
}

pub(crate) async fn queue(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(selection): Body<Selection>,
) -> AppResult<StatusCode> {
    if selection.target != target()? || selection.machines.is_empty() {
        return Err(ApiError::bad_request(
            "bad_request",
            "invalid update selection",
        ));
    }
    let count = enqueue(&mut state.db(), &selection, admin.id, state.now())
        .map_err(|e| ApiError::internal(&e))?;
    if count == 0 {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "update_unavailable",
            "no eligible depot",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

fn enqueue(
    db: &mut Connection,
    selection: &Selection,
    admin: i64,
    now: i64,
) -> rusqlite::Result<usize> {
    let tx = db.transaction()?;
    let mut count = 0;
    for depot in read(&tx, selection.target)? {
        if depot.available && selection.machines.contains(&depot.machine) {
            count += tx.execute(
                "INSERT INTO depot_updates(machine_id,admin_id,requested_at,target)
                VALUES (?1,?2,?3,?4)",
                params![depot.machine, admin, now, selection.target.to_string()],
            )?;
        }
    }
    tx.commit()?;
    Ok(count)
}

pub(crate) fn poll(
    db: &Connection,
    machine: i64,
    report: Option<DepotReport>,
    now: i64,
) -> rusqlite::Result<Option<DepotJob>> {
    db.execute(
        "INSERT OR IGNORE INTO depot_supervisors(machine_id) VALUES (?1)",
        [machine],
    )?;
    if let Some(DepotReport { job, phase }) = report {
        use DepotPhase::*;
        let (name, done) = match phase {
            Downloading => ("downloading", false),
            Waiting => ("waiting", false),
            Restarting => ("restarting", false),
            Installed => ("installed", true),
            Failed => ("failed", true),
            RolledBack => ("rolled_back", true),
        };
        db.execute("UPDATE depot_updates SET phase=?1,finished_at=?2
            WHERE machine_id=?3 AND id=?4 AND target=?5 AND finished_at IS NULL
            AND phase<>?1 AND (?1<>'installed' OR target=(SELECT agent_version FROM machines WHERE id=?3))",
            params![name,done.then_some(now),machine,job.id,job.target.to_string()])?;
    }
    db.query_row(
        "SELECT id,target FROM depot_updates WHERE machine_id=?1 AND finished_at IS NULL",
        [machine],
        |r| {
            Ok(DepotJob {
                id: r.get(0)?,
                target: r
                    .get::<_, String>(1)?
                    .parse()
                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
            })
        },
    )
    .optional()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_managed_older_depots_get_one_order_and_only_they_can_finish_it() {
        let mut db = crate::db::open_in_memory().unwrap();
        for (i, role, version) in [
            (1, "depot", "1.0.0"),
            (2, "depot", "1.0.0"),
            (3, "render", "1.0.0"),
            (4, "depot", "2.0.0"),
            (5, "depot", "1.0.0"),
        ] {
            db.execute("INSERT INTO machines(id,name,public_key,os,arch,role,user_name,person_role,enrolled_at,agent_version)
              VALUES (?1,'NAS',randomblob(32),'linux','x86_64',?2,'NAS','editor',1,?3)",params![i,role,version]).unwrap();
            if i != 2 {
                poll(&db, i, None, 1).unwrap();
            }
        }
        db.execute("UPDATE machines SET revoked_at=2 WHERE id=5", [])
            .unwrap();
        let selection = Selection {
            machines: vec![1, 2, 3, 4, 5],
            target: "2.0.0".parse().unwrap(),
        };
        assert_eq!(enqueue(&mut db, &selection, 1, 3).unwrap(), 1);
        assert_eq!(enqueue(&mut db, &selection, 1, 4).unwrap(), 0);
        let job = poll(&db, 1, None, 5).unwrap().unwrap();
        let failed = Some(DepotReport {
            job,
            phase: DepotPhase::RolledBack,
        });
        assert_eq!(poll(&db, 4, failed, 6).unwrap(), None);
        assert_eq!(poll(&db, 1, None, 7).unwrap(), Some(job));
        assert_eq!(poll(&db, 1, failed, 8).unwrap(), None);
        assert_eq!(enqueue(&mut db, &selection, 1, 9).unwrap(), 1);
        let retry = poll(&db, 1, failed, 10).unwrap().unwrap();
        assert_ne!(retry, job);
        let installed = Some(DepotReport {
            job: retry,
            phase: DepotPhase::Installed,
        });
        // The control hello must independently show the requested version.
        assert_eq!(poll(&db, 1, installed, 11).unwrap(), Some(retry));
        db.execute("UPDATE machines SET agent_version='2.0.0' WHERE id=1", [])
            .unwrap();
        assert_eq!(poll(&db, 1, installed, 12).unwrap(), None);
        let depots = read(&db, selection.target).unwrap();
        assert!(!depots[0].available);
        assert_eq!(depots[0].history[0].phase, "installed");
        assert_eq!(depots[0].history[1].phase, "rolled_back");
    }
}
