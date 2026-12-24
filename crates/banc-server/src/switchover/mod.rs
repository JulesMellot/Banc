//! The day the team changes its version of Resolve.
//!
//! A newer Resolve upgrades the shared library when it opens it, and nothing
//! brings the library back but a backup. So the server closes the library at
//! the date of the signed manifest, waits for a backup made after the last
//! connection and confirmed by a depot, and only then lets the new version
//! in, one workstation first.
//!
//! The library is closed at the tunnel, the only way to it ([`enter`]). What
//! the server says to the workstations ([`notice`]) only holds them back:
//! the version, its installers and its date are signed.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use banc_backup::Library;
use banc_proto::manifest::Manifest;
use banc_proto::switchover::{Notice, Step};
use rusqlite::{Connection, OptionalExtension};
use tokio::sync::Notify;

use crate::backup::{self, NowError};
use crate::state::AppState;
use crate::store::{self, Actor, MachineRow, Result};

pub mod api;
mod rows;
pub mod rules;

use rules::{Caller, Change, Failure, Gate, Move, World, GRACE, TURN};

/// How often the server looks while a change is planned or under way.
const LOOK: Duration = Duration::from_secs(10);
/// A backup that failed is tried again after this time.
const RETRY: Duration = Duration::from_secs(60);
/// The time a depot has to confirm one.
const CONFIRM: Duration = Duration::from_secs(rules::PATIENCE.unsigned_abs());

#[derive(Debug, Clone, Copy)]
struct Visits {
    open: usize,
    /// When the last one ended.
    ended: i64,
}

/// Who is in the library, and what the workstations were told.
#[derive(Debug)]
pub struct Switchover {
    /// Before that, nobody knows who was in the library.
    started: i64,
    visits: Mutex<HashMap<i64, Visits>>,
    wake: Notify,
}

impl Switchover {
    pub fn new(started: i64) -> Self {
        Self {
            started,
            visits: Mutex::default(),
            wake: Notify::new(),
        }
    }

    /// Looks at the change again now.
    pub fn look(&self) {
        self.wake.notify_one();
    }

    fn visits(&self) -> MutexGuard<'_, HashMap<i64, Visits>> {
        self.visits
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// In the library, or less than `ago` seconds since. After a restart,
    /// everyone may have been.
    fn is_inside(&self, machine: i64, now: i64, ago: i64) -> bool {
        let recent = |at: i64| (0..ago).contains(&(now - at));
        let visits = self.visits().get(&machine).copied();
        recent(self.started) || visits.is_some_and(|visits| visits.open > 0 || recent(visits.ended))
    }

    /// The machines in the library, or that were a moment ago.
    fn inside(&self, now: i64) -> Vec<i64> {
        let mut visits = self.visits();
        visits.retain(|_, visits| visits.open > 0 || (0..GRACE).contains(&(now - visits.ended)));
        let mut machines: Vec<_> = visits.keys().copied().collect();
        machines.sort_unstable();
        machines
    }

    fn is_used(&self, now: i64) -> bool {
        (0..GRACE).contains(&(now - self.started)) || !self.inside(now).is_empty()
    }
}

/// Held for as long as a connection to the library lasts.
pub struct Visit {
    state: Arc<AppState>,
    machine: i64,
}

impl Visit {
    fn begin(state: &Arc<AppState>, machine: i64) -> Self {
        let mut visits = state.switchover.visits();
        let ended = state.now();
        visits
            .entry(machine)
            .or_insert(Visits { open: 0, ended })
            .open += 1;
        Self {
            state: state.clone(),
            machine,
        }
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        let now = self.state.now();
        if let Some(visits) = self.state.switchover.visits().get_mut(&self.machine) {
            visits.open = visits.open.saturating_sub(1);
            visits.ended = now;
        }
    }
}

fn manifest(db: &Connection) -> Result<Option<Manifest>> {
    store::latest_manifest(db)?
        .map(|latest| Ok(serde_json::from_str(&latest.signed.payload)?))
        .transpose()
}

/// Lets a workstation open a connection to the library, or not. A database
/// that does not answer lets nobody in.
pub(crate) fn enter(state: &Arc<AppState>, machine: i64) -> Option<Visit> {
    let look = || -> Result<Option<Visit>> {
        let db = state.db();
        let Some(change) = rows::latest(&db)? else {
            return Ok(Some(Visit::begin(state, machine)));
        };
        let now = state.now();
        let installed: Option<String> = db
            .query_row(
                "SELECT resolve_version FROM machines WHERE id = ?1",
                [machine],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        let caller = Caller {
            machine,
            installed: installed.as_deref(),
            inside: state.switchover.is_inside(machine, now, GRACE),
        };
        let gate = rules::admit(
            &change,
            manifest(&db)?.as_ref(),
            caller,
            turn_lost(state, &change, now),
        );
        match gate {
            Gate::In => {}
            Gate::InToUpgrade => {
                rows::give_turn(&db, change.id, machine, now)?;
                log(
                    &db,
                    now,
                    Actor::Machine(machine),
                    "switchover_upgrading",
                    &change,
                )?;
                tracing::warn!(name: "switchover_upgrading", machine, version = %change.version, "this workstation upgrades the shared library");
                state.switchover.look();
            }
            refused => {
                tracing::info!(name: "library_held", machine, ?refused, "the shared library stays closed for this workstation");
                return Ok(None);
            }
        }
        Ok(Some(Visit::begin(state, machine)))
    };
    look().unwrap_or_else(|error| {
        tracing::error!(name: "database_failed", "change of version: {error:#}");
        None
    })
}

/// The workstation that upgrades the library has been away for too long.
fn turn_lost(state: &AppState, change: &Change, now: i64) -> bool {
    change.upgrader.is_some_and(|machine| {
        let since = change.upgrading_at.unwrap_or(now);
        !(0..TURN).contains(&(now - since)) && !state.switchover.is_inside(machine, now, TURN)
    })
}

fn log(db: &Connection, now: i64, actor: Actor, kind: &str, change: &Change) -> Result<()> {
    let detail = serde_json::json!({ "version": change.version, "at": change.at });
    store::log_event(db, now, actor, kind, None, &detail)
}

/// Follows the latest manifest: a new date is a new change, and one that
/// the admin took away is cancelled.
fn adopt(db: &Connection, now: i64) -> Result<()> {
    let Some(manifest) = manifest(db)? else {
        return Ok(());
    };
    let latest = rows::latest(db)?;
    let known = |next| latest.as_ref().is_some_and(|change| change.is_about(next));
    if manifest.resolve_next.as_ref().is_some_and(known) {
        return Ok(());
    }
    if let Some(change) = latest.as_ref().filter(|change| change.can_be_undone()) {
        rows::cancel(db, change.id, now)?;
    }
    if let Some(next) = &manifest.resolve_next {
        rows::insert(db, &next.resolve.version, next.at, now)?;
    }
    Ok(())
}

fn has_library(state: &AppState) -> bool {
    state
        .library
        .as_ref()
        .is_some_and(|library| library.is_offered())
}

fn missing(state: &AppState) -> Option<Failure> {
    backup::ready(state).err().map(|error| why(&error))
}

fn why(error: &NowError) -> Failure {
    match error {
        NowError::NoAdminKey => Failure::NoAdminKey,
        NowError::NoDepot => Failure::NoDepot,
        NowError::DepotOffline => Failure::DepotOffline,
        NowError::Failed(_) => Failure::BackupFailed,
        NowError::Refused(_) => Failure::Refused,
        NowError::TimedOut => Failure::TimedOut,
    }
}

/// Makes every move that is due, and gives the change as it stands.
fn advance(state: &AppState) -> Result<Option<Change>> {
    adopt(&state.db(), state.now())?;
    loop {
        let Some(change) = rows::latest(&state.db())? else {
            return Ok(None);
        };
        let now = state.now();
        let world = World {
            now,
            library: has_library(state),
            missing: missing(state),
            in_use: state.switchover.is_used(now),
        };
        let Some(step) = rules::next(&change, world) else {
            return Ok(Some(change));
        };
        let db = state.db();
        // An admin may have decided something meanwhile.
        if rows::latest(&db)?.as_ref() != Some(&change) {
            continue;
        }
        let kind = match step {
            Move::Close => {
                rows::close(&db, change.id, now)?;
                "switchover_closing"
            }
            Move::StepBack => {
                rows::step_back(&db, change.id, None, None)?;
                "switchover_waiting"
            }
            Move::Shut | Move::ShutAgain => {
                // Somebody came in since the look above.
                if state.switchover.is_used(now) {
                    return Ok(Some(change));
                }
                rows::shut(&db, change.id, now)?;
                "switchover_closed"
            }
            Move::GiveUp => {
                let failure = change.failure.unwrap_or(Failure::TimedOut);
                rows::step_back(&db, change.id, None, Some(failure))?;
                "switchover_failed"
            }
            Move::OpenAtOnce => {
                rows::open_at_once(&db, change.id, now)?;
                "switchover_done"
            }
        };
        log(&db, now, Actor::Server, kind, &change)?;
        tracing::warn!(name: "switchover_moved", step = kind, version = %change.version, "change of the version of Resolve");
    }
}

/// Follows the change until the server stops.
pub async fn run(state: Arc<AppState>) {
    let mut manifests = state.manifest_version.subscribe();
    let mut told = None;
    loop {
        manifests.borrow_and_update();
        let change = advance(&state).unwrap_or_else(|error| {
            tracing::error!(name: "database_failed", "change of version: {error:#}");
            None
        });
        let news = change.as_ref().map(|change| {
            let lost = turn_lost(&state, change, state.now());
            (
                change.id,
                change.step(),
                change.starts_at(),
                change.upgrader,
                lost,
            )
        });
        if news != told {
            told = news;
            state.connections.switchover.send_replace(());
        }
        let idle = change
            .as_ref()
            .is_none_or(|change| matches!(change.step(), Step::Done | Step::Cancelled));
        let saving = change.filter(|change| change.step() == Step::BackingUp);
        let again = async {
            match &saving {
                Some(change) => {
                    save(&state, change).await;
                }
                None if idle => std::future::pending().await,
                None => tokio::time::sleep(LOOK).await,
            }
        };
        tokio::select! {
            () = again => {}
            () = overtaken(&state, saving.as_ref()), if saving.is_some() => {}
            () = state.switchover.wake.notified(), if saving.is_none() => {}
            _ = manifests.changed() => {}
        }
    }
}

/// Returns when the backup has no reason to go on: cancelled, postponed, or
/// too long.
async fn overtaken(state: &AppState, change: Option<&Change>) {
    loop {
        tokio::select! {
            () = state.switchover.wake.notified() => {}
            () = tokio::time::sleep(LOOK) => {}
        }
        let now = advance(state).ok().flatten();
        let same = |now: &Change| Some(now.id) == change.map(|change| change.id);
        let goes_on = now.is_some_and(|now| {
            same(&now)
                && now.step() == Step::BackingUp
                && now.closed_at == change.and_then(|c| c.closed_at)
        });
        if !goes_on {
            return;
        }
    }
}

/// The backup of the closed library, up to the depot's word. Then the change
/// is open.
async fn save(state: &Arc<AppState>, change: &Change) {
    let Some(closed_at) = change.closed_at else {
        return;
    };
    let failure = match backed_up(state, closed_at, change).await {
        Ok((backup, dump)) => {
            let opened = {
                let db = state.db();
                let now = state.now();
                rows::open(&db, change.id, now, backup, &dump)
                    .and_then(|()| log(&db, now, Actor::Server, "switchover_open", change))
            };
            match opened {
                Ok(()) => {
                    tracing::warn!(name: "switchover_moved", step = "switchover_open", version = %change.version, "the library is saved: the new version of Resolve can be installed");
                    return;
                }
                Err(error) => {
                    tracing::error!(name: "database_failed", "change of version: {error:#}");
                    Failure::BackupFailed
                }
            }
        }
        Err(failure) => failure,
    };
    tracing::error!(name: "switchover_backup_failed", ?failure, "no backup of the closed library yet");
    if let Err(error) = rows::failed(&state.db(), change.id, failure) {
        tracing::error!(name: "database_failed", "change of version: {error:#}");
    }
    tokio::time::sleep(RETRY).await;
}

/// A good backup whose library was read after `closed_at`: its number, and
/// the name of PostgreSQL's file inside.
async fn backed_up(
    state: &Arc<AppState>,
    closed_at: i64,
    change: &Change,
) -> std::result::Result<(i64, String), Failure> {
    // In the same second, nobody could tell which came first.
    while (0..=1).contains(&(state.now() - closed_at)) {
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let mut asked = false;
    let dump = loop {
        if let Some(dump) = backup::dump_after(state, closed_at) {
            break dump;
        }
        if !asked {
            asked = true;
            if let Err(error) = backup::ask_for_dump(state) {
                tracing::error!(name: "backup_failed", "asking for a backup of the library: {error}");
            }
            // Shown while it lasts. The hourly one comes anyway.
            if change.failure.is_none() {
                let _ = rows::failed(&state.db(), change.id, Failure::NoDump);
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    };
    let holds = |library: Library| matches!(library, Library::Included { made_at } if made_at >= dump.finished_at);
    // Confirmed just before the server restarted, for example.
    let good = backup::last_good(&state.db()).map_err(|_| Failure::BackupFailed)?;
    if let Some(good) = good.filter(|good| holds(good.library)) {
        return Ok((good.id, dump.name));
    }
    let good = backup::now(state, CONFIRM).await.map_err(|error| {
        tracing::error!(name: "backup_failed", "backup before the change of version: {error}");
        why(&error)
    })?;
    if holds(good.library) {
        Ok((good.id, dump.name))
    } else {
        Err(Failure::NoDump)
    }
}

/// What this workstation has to know. `None` without a change.
pub(crate) fn notice(state: &AppState, machine: &MachineRow) -> Result<Option<Notice>> {
    let db = state.db();
    let Some(change) = rows::latest(&db)? else {
        return Ok(None);
    };
    let now = state.now();
    let other = change
        .upgrader
        .filter(|upgrader| change.step() == Step::Upgrading && *upgrader != machine.id)
        .filter(|_| !turn_lost(state, &change, now));
    let waits_for = match other {
        Some(id) => db
            .query_row("SELECT name FROM machines WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()?,
        None => None,
    };
    Ok(Some(Notice {
        step: change.step(),
        starts_at: change.starts_at(),
        version: change.version,
        at: change.at,
        now,
        waits_for,
    }))
}

/// A workstation says that this version of Resolve has the library open. If
/// it had the turn, the library is upgraded.
pub(crate) fn seen_open(
    state: &AppState,
    db: &Connection,
    machine: i64,
    version: &str,
) -> Result<()> {
    let Some(change) = rows::latest(db)? else {
        return Ok(());
    };
    let upgraded = change.step() == Step::Upgrading
        && change.upgrader == Some(machine)
        && change.accepts(version);
    if upgraded {
        finish(state, db, &change, Actor::Machine(machine))?;
    }
    Ok(())
}

fn finish(state: &AppState, db: &Connection, change: &Change, actor: Actor) -> Result<()> {
    let now = state.now();
    rows::upgraded(db, change.id, now)?;
    log(db, now, actor, "switchover_done", change)?;
    tracing::warn!(name: "switchover_moved", step = "switchover_done", version = %change.version, "the shared library is upgraded");
    state.switchover.look();
    Ok(())
}

/// The last change, whatever became of it.
pub fn latest(state: &AppState) -> Result<Option<Change>> {
    rows::latest(&state.db())
}

/// Between the moment people are asked to quit Resolve and the end of the
/// upgrade, no workstation starts Resolve by itself.
pub(crate) fn holds_renders(db: &Connection) -> Result<bool> {
    let step = rows::latest(db)?.map(|change| change.step());
    Ok(matches!(
        step,
        Some(Step::Closing | Step::BackingUp | Step::Open | Step::Upgrading)
    ))
}

/// See [`rules::may_publish`].
pub(crate) fn may_publish(
    state: &AppState,
    new: &Manifest,
) -> Result<std::result::Result<(), rules::Refused>> {
    let library = has_library(state);
    let db = state.db();
    let change = rows::latest(&db)?;
    let published = manifest(&db)?;
    Ok(rules::may_publish(
        library,
        change.as_ref(),
        published.as_ref(),
        new,
    ))
}

/// See [`rules::settle`].
pub(crate) fn settle(state: &AppState, manifest: &mut Manifest) -> Result<()> {
    rules::settle(rows::latest(&state.db())?.as_ref(), manifest);
    Ok(())
}
