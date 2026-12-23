//! What the web admin shows of the backups and of the depot's files.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use banc_backup::Library;
use banc_proto::backup::Refusal;
use banc_proto::keys::Fingerprint;
use serde::Serialize;

use super::{last_good, lock, make, ready, rows, Good, NowError, LATE};
use crate::api::{AdminSession, ApiError, AppResult};
use crate::damage::{self, Damaged, Verified};
use crate::state::AppState;
use crate::store;

pub(crate) fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/v1/admin/backups", get(status).post(back_up))
}

/// Why the team is not covered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Alert {
    NoAdminKey,
    NoDepot,
    /// No good backup yet.
    Never,
    /// The last good one is more than 48 hours old.
    Late,
}

#[derive(Serialize)]
struct Depot {
    name: String,
    connected: bool,
    /// Why it did not take the latest one.
    refusal: Option<Refusal>,
}

#[derive(Serialize)]
struct Last {
    made_at: i64,
    library: Library,
}

#[derive(Serialize)]
struct KeyUse {
    fingerprint: Fingerprint,
    current: bool,
    last_made_at: i64,
}

#[derive(Serialize)]
struct Status {
    alert: Option<Alert>,
    last_good: Option<Last>,
    /// One is being made, or on its way to a depot.
    busy: bool,
    /// The last try to make one failed, at this time.
    failed_at: Option<i64>,
    depots: Vec<Depot>,
    /// The keys that open the good backups, the most recent first.
    keys: Vec<KeyUse>,
    checks: Verified,
    damaged: Vec<Damaged>,
}

fn alert(now: i64, has_key: bool, depots: usize, good: Option<&Good>) -> Option<Alert> {
    match good {
        _ if !has_key => Some(Alert::NoAdminKey),
        _ if depots == 0 => Some(Alert::NoDepot),
        None => Some(Alert::Never),
        Some(good) if now - good.made_at > LATE => Some(Alert::Late),
        Some(_) => None,
    }
}

async fn status(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<Status>> {
    Ok(Json(read(&state)?))
}

fn read(state: &AppState) -> store::Result<Status> {
    let db = state.db();
    let backups = &state.backups;
    let key = store::admin_key(&db)?;
    let good = last_good(&db)?;
    let latest = rows::latest(&db)?;
    let depots: Vec<Depot> = rows::depots(&db)?
        .into_iter()
        .map(|depot| Depot {
            connected: state.connections.is_connected(&depot.key),
            refusal: latest
                .as_ref()
                .and_then(|latest| backups.refusal(depot.id, &latest.hash)),
            name: depot.name,
        })
        .collect();
    let on_its_way = latest.as_ref().is_some_and(|latest| {
        good.as_ref().is_none_or(|good| good.id < latest.id)
            && backups.waiting(&latest.hash).is_some()
            && depots
                .iter()
                .any(|depot| depot.connected && depot.refusal.is_none())
    });
    Ok(Status {
        alert: alert(state.now(), key.is_some(), depots.len(), good.as_ref()),
        busy: backups.making.try_lock().is_err() || on_its_way,
        failed_at: *lock(&backups.failed_at),
        keys: rows::keys(&db)?
            .into_iter()
            .map(|(used, last_made_at)| KeyUse {
                fingerprint: Fingerprint::of(&used),
                current: key == Some(used),
                last_made_at,
            })
            .collect(),
        last_good: good.map(|good| Last {
            made_at: good.made_at,
            library: good.library,
        }),
        depots,
        checks: damage::verified(&db)?,
        damaged: damage::list(&db)?,
    })
}

/// Starts a backup. The page then follows it with [`status`].
async fn back_up(
    State(state): State<Arc<AppState>>,
    _admin: AdminSession,
) -> AppResult<Json<Status>> {
    let conflict =
        |code, error: NowError| Err(ApiError::new(StatusCode::CONFLICT, code, error.to_string()));
    match ready(&state) {
        Ok(()) => {}
        Err(error @ NowError::NoAdminKey) => return conflict("admin_key_missing", error),
        Err(error @ NowError::NoDepot) => return conflict("no_depot", error),
        Err(error @ NowError::DepotOffline) => return conflict("depot_offline", error),
        Err(error) => return Err(ApiError::internal(&error)),
    }
    let mut status = read(&state)?;
    if !status.busy {
        let state = state.clone();
        // It logs its own failure.
        tokio::spawn(async move { drop(make(&state).await) });
        status.busy = true;
    }
    Ok(Json(status))
}

#[cfg(test)]
mod tests {
    use banc_proto::keys::SecretKey;

    use super::*;

    #[test]
    fn the_alert_says_what_is_missing_first() {
        let good = |made_at| Good {
            id: 1,
            made_at,
            admin_key: SecretKey::from_bytes(&[1; 32]).public(),
            library: Library::Off,
        };
        let now = 10 * LATE;
        assert_eq!(alert(now, false, 0, None), Some(Alert::NoAdminKey));
        assert_eq!(alert(now, true, 0, Some(&good(now))), Some(Alert::NoDepot));
        assert_eq!(alert(now, true, 1, None), Some(Alert::Never));
        assert_eq!(alert(now, true, 1, Some(&good(now - LATE))), None);
        assert_eq!(
            alert(now, true, 1, Some(&good(now - LATE - 1))),
            Some(Alert::Late)
        );
    }
}
