//! What the web admin shows of the change of version, and what the admin
//! decides: later, not at all, again. Sooner takes a signature.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use banc_proto::machine::MachineRole;
use banc_proto::switchover::Step;
use serde::{Deserialize, Serialize};

use super::rules::Failure;
use super::{finish, has_library, log, manifest, missing, rows, turn_lost};
use crate::api::{AdminSession, ApiError, AppResult, Body};
use crate::backup;
use crate::state::AppState;
use crate::store::{self, Actor};

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/v1/admin/switchover", get(status).post(act))
}

#[derive(Serialize)]
struct Machine {
    id: i64,
    name: String,
    user: String,
    connected: bool,
    resolve: Option<String>,
    /// It has the version the team changes to.
    updated: bool,
    /// The installer waits there, or is done.
    ready: bool,
    /// It holds the shared library open, or did a moment ago.
    in_library: bool,
}

#[derive(Serialize)]
struct Current {
    version: String,
    /// The version until then.
    from: Option<String>,
    at: i64,
    starts_at: i64,
    step: Step,
    /// Why there is no backup so far, or why the last try was given up.
    failure: Option<Failure>,
    /// What keeps the change from beginning, at this moment.
    missing: Option<Failure>,
    closed_at: Option<i64>,
    /// The file to restore to go back, once the change is open.
    dump: Option<String>,
    opened_at: Option<i64>,
    upgrader: Option<String>,
    /// It has been away for too long: another one may take its turn.
    turn_lost: bool,
    upgraded_at: Option<i64>,
    can_be_undone: bool,
}

#[derive(Serialize)]
struct Status {
    /// Without a shared library, nothing is closed nor saved.
    library: bool,
    change: Option<Current>,
    machines: Vec<Machine>,
}

async fn status(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<Status>> {
    Ok(Json(read(&state)?))
}

fn read(state: &AppState) -> store::Result<Status> {
    let library = has_library(state);
    let missing = missing(state).filter(|_| library);
    let now = state.now();
    let db = state.db();
    let Some(change) = rows::latest(&db)? else {
        return Ok(Status {
            library,
            change: None,
            machines: Vec::new(),
        });
    };
    let reports = store::machine_packages(&db)?;
    let inside = state.switchover.inside(now);
    let machines: Vec<Machine> = store::list_machines(&db)?
        .into_iter()
        .filter(|machine| {
            let concerned = machine.role != MachineRole::Depot && !machine.is_camera();
            machine.revoked_at.is_none() && concerned
        })
        .map(|machine| {
            let resolve = machine.resolve.map(|resolve| resolve.version);
            let updated = resolve
                .as_deref()
                .is_some_and(|found| change.accepts(found));
            let report = reports.iter().find(|line| line.machine_id == machine.id);
            let standing = report.and_then(|line| line.report.switchover.as_ref());
            Machine {
                id: machine.id,
                connected: machine
                    .public_key
                    .parse()
                    .is_ok_and(|key| state.connections.is_connected(&key)),
                updated,
                ready: updated
                    || standing.is_some_and(|told| told.version == change.version && told.ready),
                in_library: inside.contains(&machine.id),
                name: machine.name,
                user: machine.user_name,
                resolve,
            }
        })
        .collect();
    let name = |id| machines.iter().find(|machine| machine.id == id);
    let current = Current {
        from: manifest(&db)?
            .and_then(|manifest| manifest.resolve)
            .map(|resolve| resolve.version)
            .filter(|from| *from != change.version),
        at: change.at,
        starts_at: change.starts_at(),
        step: change.step(),
        failure: change.failure,
        missing,
        closed_at: change.closed_at,
        opened_at: change.opened_at,
        upgrader: change
            .upgrader
            .and_then(name)
            .map(|machine| machine.name.clone()),
        turn_lost: turn_lost(state, &change, now),
        upgraded_at: change.upgraded_at,
        can_be_undone: change.can_be_undone(),
        dump: change
            .dump
            .as_deref()
            .map(|dump| backup::kept_name(state, dump)),
        version: change.version,
    };
    Ok(Status {
        library,
        change: Some(current),
        machines,
    })
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    /// Not before this moment. The library opens again meanwhile.
    Postpone {
        to: i64,
    },
    Cancel,
    /// Begins again after a backup that failed.
    Retry,
    /// The library was upgraded, and nobody told the server: the bridge to a
    /// new Resolve may be the first thing to break.
    Confirm,
}

async fn act(
    State(state): State<Arc<AppState>>,
    AdminSession(admin): AdminSession,
    Body(action): Body<Action>,
) -> AppResult<Json<Status>> {
    let actor = Actor::Admin(admin.id);
    {
        let db = state.db();
        let now = state.now();
        let Some(change) = rows::latest(&db)? else {
            return Err(ApiError::not_found());
        };
        let undone = change.can_be_undone();
        match action {
            Action::Postpone { to } if to <= now || to < change.at => {
                return Err(ApiError::bad_request(
                    "switchover_date",
                    "the new date must be later than now and than the signed one",
                ));
            }
            Action::Postpone { to } if undone => {
                rows::step_back(&db, change.id, Some(to), None)?;
                log(&db, now, actor, "switchover_postponed", &change)?;
            }
            Action::Cancel if undone => {
                rows::cancel(&db, change.id, now)?;
                log(&db, now, actor, "switchover_cancelled", &change)?;
            }
            Action::Retry if change.step() == Step::Planned => {
                rows::step_back(&db, change.id, None, None)?;
            }
            Action::Confirm if change.step() == Step::Upgrading => {
                finish(&state, &db, &change, actor)?;
            }
            _ => {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "switchover_moved",
                    "the change of version is at another step by now",
                ));
            }
        }
    }
    state.switchover.look();
    Ok(Json(read(&state)?))
}
