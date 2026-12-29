//! The queue of renders.
//!
//! The jobs are in the database, one row each. What only holds for a moment
//! is in memory ([`Board`]): who offers itself, and until when a machine may
//! keep its job. It is timed with a clock that nobody sets, and starts again
//! with the server, which gives every job in progress a whole new lease.
//!
//! The server never sends a job. It says that some wait, and gives one to the
//! machine that asks, if [`rules::choose`] picks that machine. Everything
//! happens under the lock of the database, in one transaction per request:
//! two machines cannot take the same job.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use banc_proto::keys::PublicKey;
use banc_proto::machine::{MachineRole, PersonRole};
use banc_proto::render::{
    missing_names, Failure, Job, Lease, Machine, Offer, Order, Outcome, Refusal, Renderer, Reply,
    Request, State, HISTORY, JOBS_PAGE, LEASE, MAX_AHEAD, MAX_MACHINES, MAX_OPEN, MAX_OPEN_EACH,
    OFFER_KEPT,
};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use tokio::time::Instant;

use crate::archive;
use crate::state::AppState;
use crate::store::{self, parse, MachineRow, Result};

mod rules;

use rules::{choose, obstacle, Candidate, Step, Wanted};

/// How long the machines have to show up before a job goes to one that is
/// not dedicated.
const SETTLE: Duration = Duration::from_secs(10);
/// How often the machines are told again that jobs still wait.
const ROUND: Duration = Duration::from_secs(300);
/// The same, when someone wants to know which machine is free: the offers
/// that count are not older than that.
const ASKED: Duration = OFFER_KEPT;
/// How often the server looks at the times of the jobs.
const LOOK: Duration = Duration::from_secs(30);
/// A job given back this many times fails: something is wrong with it.
const MAX_ATTEMPTS: u32 = 5;

#[derive(Debug, Default)]
pub struct Board(Mutex<Memory>);

#[derive(Debug, Default)]
struct Memory {
    offers: HashMap<i64, (Offer, Instant)>,
    /// Until when each job in progress is its machine's.
    leases: HashMap<i64, Instant>,
    /// The jobs that a machine may take, and since when.
    open: HashMap<i64, Instant>,
    /// The last notice to the machines.
    noticed: Option<Instant>,
}

/// Now: the date, for the times that people choose, and a clock that only
/// goes forward, for everything else.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Moment {
    pub date: i64,
    pub steady: Instant,
}

/// What the server knows besides the database.
pub(crate) struct Context<'a> {
    pub board: &'a Board,
    /// The latest manifest, 0 before the first one.
    pub manifest: u64,
    /// The team changes its version of Resolve: nothing is handed out.
    pub held: bool,
    pub connected: &'a dyn Fn(&PublicKey) -> bool,
}

/// The reply, and whether the machines are to be told that jobs wait.
pub(crate) fn answer(
    db: &mut Connection,
    context: &Context<'_>,
    machine: &MachineRow,
    request: Request,
    now: Moment,
) -> Result<(Reply, bool)> {
    if machine.role == MachineRole::Depot {
        return Ok((refused(Refusal::NotAllowed), false));
    }
    // A job already taken or asked for goes to its end, whatever the role now.
    if machine.is_camera() && matches!(request, Request::Ask { .. } | Request::Next { .. }) {
        return Ok((refused(Refusal::NotAllowed), false));
    }
    let mut memory = context.board.lock();
    let tx = db.transaction()?;
    let round = match request {
        Request::Machines { .. } => ASKED,
        _ => ROUND,
    };
    let before = review(&tx, &mut memory, now, round)?;
    let reply = match request {
        Request::Ask { order } => ask(&tx, machine, &order, now)?,
        Request::List { before } => list(&tx, before)?,
        Request::Machines { job } => machines(&tx, &memory, context, job)?,
        Request::Cancel { job } => cancel(&tx, machine, job, now)?,
        Request::Next { offer } => next(&tx, &mut memory, context, machine, offer, now)?,
        Request::Report { lease, outcome } => {
            report(&tx, &mut memory, machine, lease, outcome, now)?
        }
    };
    let after = review(&tx, &mut memory, now, ROUND)?;
    tx.commit()?;
    Ok((reply, before || after))
}

/// Looks at the times of the jobs until the server stops. A short look at a
/// small table rather than a wait until the next time, which would be wrong
/// after a change of the clock.
pub(crate) async fn watch(state: Arc<AppState>) {
    let mut look = tokio::time::interval(LOOK);
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        look.tick().await;
        let now = Moment {
            date: state.now(),
            steady: Instant::now(),
        };
        let mut db = state.db();
        // The comments of a review wait for a time of their own.
        if let Err(error) = crate::review::told::tell(&mut db, now.date) {
            tracing::error!(name: "database_failed", "telling the comments of a review: {error:#}");
        }
        let looked = tick(&mut db, &state.renders, now);
        let looked =
            looked.and_then(|waiting| crate::news::announce(&state, &db).map(|()| waiting));
        drop(db);
        match looked {
            Ok(true) => state.connections.renders.send_replace(()),
            Ok(false) => {}
            Err(error) => {
                tracing::error!(name: "render_queue_failed", "looking at the render queue: {error:#}");
            }
        }
    }
}

fn tick(db: &mut Connection, board: &Board, now: Moment) -> Result<bool> {
    let mut memory = board.lock();
    let tx = db.transaction()?;
    let news = review(&tx, &mut memory, now, ROUND)?;
    tx.commit()?;
    Ok(news)
}

impl Board {
    fn lock(&self) -> std::sync::MutexGuard<'_, Memory> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn refused(reason: Refusal) -> Reply {
    Reply::Refused { reason }
}

// ------------------------------------------------------------------- jobs

const JOB: &str = "SELECT j.id, j.project_id, j.version, j.timeline, j.preset, j.not_before,
    j.own_only, b.hash, j.asked_by, a.user_name, a.name, j.asked_at, j.state, m.id, m.name,
    j.attempt, j.failure, j.ended_at, j.missing
    FROM render_jobs j JOIN machines a ON a.id = j.asked_by
    LEFT JOIN machines m ON m.id = j.machine_id
    LEFT JOIN project_versions v ON v.project_id = j.project_id AND v.number = j.version
    LEFT JOIN blobs b ON b.id = v.blob_id";

fn job_row(row: &Row<'_>) -> rusqlite::Result<Job> {
    let hash: Option<String> = row.get(7)?;
    let renderer: Option<i64> = row.get(13)?;
    let failure: Option<String> = row.get(16)?;
    let missing: Option<String> = row.get(18)?;
    Ok(Job {
        id: row.get(0)?,
        order: Order {
            project: row.get(1)?,
            version: row.get(2)?,
            timeline: row.get(3)?,
            preset: row.get(4)?,
            not_before: row.get(5)?,
            own_only: row.get(6)?,
        },
        hash: hash.and_then(|hash| hash.parse().ok()),
        asked_by: row.get(8)?,
        user: row.get(9)?,
        machine: row.get(10)?,
        asked_at: row.get(11)?,
        state: parse(row, 12)?,
        renderer: match renderer {
            Some(id) => Some(Renderer {
                id,
                name: row.get(14)?,
            }),
            None => None,
        },
        attempt: row.get(15)?,
        failure: failure.map(|reason| reason.parse().unwrap_or(Failure::Unknown)),
        ended_at: row.get(17)?,
        missing: missing
            .and_then(|names| serde_json::from_str(&names).ok())
            .unwrap_or_default(),
    })
}

fn job(tx: &Transaction<'_>, id: i64) -> Result<Option<Job>> {
    let sql = format!("{JOB} WHERE j.id = ?1");
    Ok(tx.query_row(&sql, [id], job_row).optional()?)
}

/// The jobs that are not over, the first asked first.
fn unfinished(tx: &Transaction<'_>) -> Result<Vec<Job>> {
    let mut query = tx.prepare(&format!(
        "{JOB} WHERE j.state IN ('waiting', 'running') ORDER BY j.id"
    ))?;
    let rows = query.query_map([], job_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Makes a step, except [`Step::Take`]. `false` if the job cannot make it.
fn make(
    tx: &Transaction<'_>,
    job: &Job,
    step: Step,
    failure: Option<Failure>,
    now: Moment,
) -> Result<bool> {
    let Some(state) = step.from(job.state) else {
        return Ok(false);
    };
    let changed = tx.execute(
        "UPDATE render_jobs SET state = ?3, failure = ?4, ended_at = ?5,
         machine_id = CASE WHEN ?3 = 'waiting' THEN NULL ELSE machine_id END
         WHERE id = ?1 AND state = ?2",
        params![
            job.id,
            job.state.as_str(),
            state.as_str(),
            failure.map(Failure::as_str),
            state.is_over().then_some(now.date),
        ],
    )?;
    if state.is_over() {
        tx.execute(
            "DELETE FROM render_jobs WHERE state NOT IN ('waiting', 'running') AND id NOT IN
             (SELECT id FROM render_jobs WHERE state NOT IN ('waiting', 'running')
              ORDER BY ended_at DESC, id DESC LIMIT ?1)",
            [HISTORY as i64],
        )?;
    }
    let (id, machine) = (job.id, job.renderer.as_ref().map(|r| r.id));
    match state {
        State::Waiting => {
            tracing::warn!(name: "render_job_returned", number = id, machine, "render {id} is back in the queue");
        }
        State::Failed => {
            let reason = failure.unwrap_or(Failure::Unknown);
            tracing::warn!(name: "render_job_failed", number = id, machine, "render {id} failed: {reason}");
        }
        State::Done => {
            tracing::info!(name: "render_job_finished", number = id, machine, "render {id} is done");
        }
        State::Cancelled => {
            tracing::info!(name: "render_job_cancelled", number = id, machine, "render {id} is cancelled");
        }
        State::Running => {}
    }
    if changed == 1 && state.is_over() {
        // Read again, with what this step wrote.
        if let Some(job) = self::job(tx, id)? {
            crate::news::render_over(tx, &job, now.date)?;
        }
    }
    Ok(changed == 1)
}

/// How many jobs of a project wait, and how many are in progress.
pub(crate) fn of_project(db: &Connection, project: i64) -> Result<(u64, u64)> {
    Ok(db.query_row(
        "SELECT count(*) FILTER (WHERE state = 'waiting'),
             count(*) FILTER (WHERE state = 'running')
         FROM render_jobs WHERE project_id = ?1",
        [project],
        |row| {
            let count = |index| Ok::<_, rusqlite::Error>(row.get::<_, i64>(index)?.unsigned_abs());
            Ok((count(0)?, count(1)?))
        },
    )?)
}

/// The project is being archived: its jobs that wait say why they never
/// start. The board forgets them at its next look.
pub(crate) fn cancel_of_project(tx: &Transaction<'_>, project: i64, date: i64) -> Result<u64> {
    let now = Moment {
        date,
        steady: Instant::now(),
    };
    let mut cancelled = 0;
    for job in unfinished(tx)? {
        let waits = job.order.project == project && job.state == State::Waiting;
        if waits && make(tx, &job, Step::Cancel, Some(Failure::ProjectArchived), now)? {
            cancelled += 1;
        }
    }
    Ok(cancelled)
}

/// What time and the other changes of the team do to the jobs. `true` if the
/// machines are to be told that some wait: after news, or `round` after the
/// last notice.
fn review(tx: &Transaction<'_>, memory: &mut Memory, now: Moment, round: Duration) -> Result<bool> {
    memory
        .offers
        .retain(|_, (_, at)| now.steady.saturating_duration_since(*at) < OFFER_KEPT);
    let active: HashSet<i64> = tx
        .prepare_cached("SELECT id FROM machines WHERE revoked_at IS NULL")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let (mut open, mut leases) = (HashMap::new(), HashMap::new());
    let mut news = false;
    for job in unfinished(tx)? {
        let mut waits = job.state == State::Waiting;
        if job.state == State::Running {
            let renderer = job.renderer.as_ref().map(|renderer| renderer.id);
            let lease = memory.leases.get(&job.id).copied();
            // None: the server has just started.
            let lease = lease.unwrap_or(now.steady + LEASE);
            if lease > now.steady && renderer.is_some_and(|id| active.contains(&id)) {
                leases.insert(job.id, lease);
                continue;
            }
            if let Some(id) = renderer {
                memory.offers.remove(&id);
            }
            waits = lose(tx, &job, now)?;
        }
        if !waits {
            continue;
        }
        let job = Job {
            state: State::Waiting,
            ..job
        };
        if !active.contains(&job.asked_by) {
            make(tx, &job, Step::Fail, Some(Failure::AskerRevoked), now)?;
        } else if job.hash.is_none() {
            make(tx, &job, Step::Fail, Some(Failure::VersionMissing), now)?;
        } else if job.order.not_before.is_none_or(|time| time <= now.date) {
            let since = memory.open.get(&job.id).copied();
            news |= since.is_none();
            open.insert(job.id, since.unwrap_or(now.steady));
        }
    }
    let quiet = memory
        .noticed
        .is_none_or(|at| now.steady.saturating_duration_since(at) >= round);
    if !open.is_empty() && quiet {
        // Everyone is asked again, and has the time to answer.
        open.values_mut().for_each(|since| *since = now.steady);
        news = true;
    }
    if news {
        memory.noticed = Some(now.steady);
    }
    (memory.open, memory.leases) = (open, leases);
    Ok(news)
}

/// The machine of this job disappeared. The first time, the job goes back to
/// the queue: `true`.
fn lose(tx: &Transaction<'_>, job: &Job, now: Moment) -> Result<bool> {
    let losses: u32 = tx.query_row(
        "UPDATE render_jobs SET losses = losses + 1 WHERE id = ?1 RETURNING losses",
        [job.id],
        |row| row.get(0),
    )?;
    if losses > 1 {
        make(tx, job, Step::Fail, Some(Failure::MachineLost), now)?;
        return Ok(false);
    }
    make(tx, job, Step::Return, None, now)
}

// --------------------------------------------------------------- requests

fn ask(tx: &Transaction<'_>, machine: &MachineRow, order: &Order, now: Moment) -> Result<Reply> {
    let latest = now.date.saturating_add(MAX_AHEAD.as_secs() as i64);
    if !order.is_valid() || order.not_before.is_some_and(|time| time > latest) {
        return Ok(refused(Refusal::BadOrder));
    }
    match archive::state(tx, order.project)? {
        None => return Ok(refused(Refusal::UnknownProject)),
        Some(archive::State::Active) => {}
        Some(_) => return Ok(refused(Refusal::ProjectArchived)),
    }
    let version: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM project_versions WHERE project_id = ?1 AND number = ?2)",
        params![order.project, order.version],
        |row| row.get(0),
    )?;
    if !version {
        return Ok(refused(Refusal::UnknownVersion));
    }
    let open = unfinished(tx)?;
    let own = open.iter().filter(|job| job.asked_by == machine.id);
    // The same request again, its answer lost on the way.
    if let Some(job) = own.clone().find(|job| job.order == *order) {
        return Ok(Reply::Job {
            job: Box::new(job.clone()),
        });
    }
    if open.len() >= MAX_OPEN || own.count() >= MAX_OPEN_EACH {
        return Ok(refused(Refusal::QueueFull));
    }
    tx.execute(
        "INSERT INTO render_jobs
         (project_id, version, timeline, preset, not_before, own_only, asked_by, asked_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            order.project,
            order.version,
            order.timeline,
            order.preset,
            order.not_before,
            order.own_only,
            machine.id,
            now.date,
        ],
    )?;
    let id = tx.last_insert_rowid();
    tracing::info!(name: "render_job_asked", number = id, machine = machine.id, "render {id} asked");
    reply_with(tx, id)
}

fn reply_with(tx: &Transaction<'_>, id: i64) -> Result<Reply> {
    Ok(match job(tx, id)? {
        Some(job) => Reply::Job { job: Box::new(job) },
        None => refused(Refusal::UnknownJob),
    })
}

fn list(tx: &Transaction<'_>, before: Option<i64>) -> Result<Reply> {
    let mut query = tx.prepare(&format!(
        "{JOB} WHERE j.id < ?1 ORDER BY j.id DESC LIMIT ?2"
    ))?;
    let before = before.unwrap_or(i64::MAX);
    let rows = query.query_map(params![before, JOBS_PAGE as i64], job_row)?;
    Ok(Reply::Jobs {
        jobs: rows.collect::<rusqlite::Result<_>>()?,
    })
}

fn cancel(tx: &Transaction<'_>, machine: &MachineRow, id: i64, now: Moment) -> Result<Reply> {
    let Some(job) = job(tx, id)? else {
        return Ok(refused(Refusal::UnknownJob));
    };
    if job.asked_by != machine.id && machine.person_role != PersonRole::Admin {
        return Ok(refused(Refusal::NotAllowed));
    }
    if job.state != State::Cancelled && !make(tx, &job, Step::Cancel, None, now)? {
        return Ok(refused(Refusal::Over));
    }
    reply_with(tx, id)
}

/// The workstations of the team with their owner, and what each job needs to
/// choose among them.
struct Team {
    rows: Vec<MachineRow>,
    candidates: Vec<Candidate>,
    manifest: u64,
    held: bool,
    /// The projects with the numbered folders.
    numbered: HashSet<i64>,
}

impl Team {
    fn load(tx: &Transaction<'_>, memory: &Memory, context: &Context<'_>) -> Result<Self> {
        let mut rows = store::list_machines(tx)?;
        rows.retain(|row| row.revoked_at.is_none() && row.role != MachineRole::Depot);
        let mut reports: HashMap<_, _> = store::machine_packages(tx)?
            .into_iter()
            .map(|packages| (packages.machine_id, packages.report))
            .collect();
        let rendering: HashSet<_> = unfinished(tx)?
            .into_iter()
            .filter(|job| job.state == State::Running)
            .filter_map(|job| Some(job.renderer?.id))
            .collect();
        let candidates = rows
            .iter()
            .map(|row| Candidate {
                id: row.id,
                dedicated: row.role == MachineRole::Render,
                connected: row
                    .public_key
                    .parse()
                    .is_ok_and(|key| (context.connected)(&key)),
                offer: memory.offers.get(&row.id).map(|(offer, _)| *offer),
                rendering: rendering.contains(&row.id),
                resolve: row.resolve.as_ref().map(|resolve| resolve.version.clone()),
                report: reports.remove(&row.id),
                numbered: row.numbered_folders,
            })
            .collect();
        let numbered = tx
            .prepare("SELECT id FROM projects WHERE layout = 'numbered'")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Self {
            rows,
            candidates,
            manifest: context.manifest,
            held: context.held,
            numbered,
        })
    }

    fn wanted(&self, job: &Job) -> Wanted<'_> {
        let asker = self.rows.iter().find(|row| row.id == job.asked_by);
        Wanted {
            asker: job.asked_by,
            own_only: job.order.own_only,
            resolve: asker
                .and_then(|row| row.resolve.as_ref())
                .map(|resolve| resolve.version.as_str()),
            manifest: self.manifest,
            held: self.held,
            numbered: self.numbered.contains(&job.order.project),
        }
    }

    fn is_dedicated(&self, id: i64) -> bool {
        self.candidates.iter().any(|m| m.id == id && m.dedicated)
    }

    /// Not to be chosen for a second job.
    fn occupy(&mut self, id: i64) {
        if let Some(machine) = self.candidates.iter_mut().find(|m| m.id == id) {
            machine.rendering = true;
        }
    }
}

fn machines(
    tx: &Transaction<'_>,
    memory: &Memory,
    context: &Context<'_>,
    id: i64,
) -> Result<Reply> {
    let Some(job) = job(tx, id)? else {
        return Ok(refused(Refusal::UnknownJob));
    };
    if job.state != State::Waiting {
        return Ok(refused(Refusal::Over));
    }
    let team = Team::load(tx, memory, context)?;
    let wanted = team.wanted(&job);
    let chosen = choose(&wanted, &team.candidates);
    let mut machines: Vec<_> = team
        .rows
        .iter()
        .zip(&team.candidates)
        .filter(|(row, _)| !wanted.own_only || row.id == wanted.asker)
        .map(|(row, candidate)| Machine {
            id: row.id,
            name: row.name.clone(),
            user: row.user_name.clone(),
            obstacle: obstacle(&wanted, candidate),
        })
        .collect();
    machines.sort_by_key(|machine| (Some(machine.id) != chosen, machine.obstacle.is_some()));
    machines.truncate(MAX_MACHINES);
    Ok(Reply::Machines { chosen, machines })
}

/// Records the offer, then gives this machine the first job that goes to it.
fn next(
    tx: &Transaction<'_>,
    memory: &mut Memory,
    context: &Context<'_>,
    machine: &MachineRow,
    offer: Offer,
    now: Moment,
) -> Result<Reply> {
    memory.offers.insert(machine.id, (offer, now.steady));
    let mut waiting = unfinished(tx)?;
    waiting.retain(|job| memory.open.contains_key(&job.id));
    let nothing = |again_secs| Ok(Reply::Nothing { again_secs });
    if waiting.is_empty() {
        return nothing(None);
    }
    let mut team = Team::load(tx, memory, context)?;
    for job in waiting {
        let Some(chosen) = choose(&team.wanted(&job), &team.candidates) else {
            continue;
        };
        if chosen != machine.id {
            // That machine takes this one, and the next one may be ours.
            team.occupy(chosen);
            continue;
        }
        let since = memory.open.get(&job.id).copied().unwrap_or(now.steady);
        let left = (since + SETTLE).saturating_duration_since(now.steady);
        if !team.is_dedicated(chosen) && !left.is_zero() {
            return nothing(Some(left.as_secs_f64().ceil() as u32));
        }
        return take(tx, memory, machine, &job, now);
    }
    nothing(None)
}

fn take(
    tx: &Transaction<'_>,
    memory: &mut Memory,
    machine: &MachineRow,
    job: &Job,
    now: Moment,
) -> Result<Reply> {
    let changed = match Step::Take.from(job.state) {
        Some(state) => tx.execute(
            "UPDATE render_jobs SET state = ?3, machine_id = ?4, attempt = attempt + 1
             WHERE id = ?1 AND state = ?2",
            params![job.id, job.state.as_str(), state.as_str(), machine.id],
        )?,
        None => 0,
    };
    if changed == 0 {
        return Ok(Reply::Nothing { again_secs: None });
    }
    memory.open.remove(&job.id);
    memory.leases.insert(job.id, now.steady + LEASE);
    let id = job.id;
    tracing::info!(name: "render_job_taken", number = id, machine = machine.id, "render {id} taken by a machine");
    reply_with(tx, id)
}

fn report(
    tx: &Transaction<'_>,
    memory: &mut Memory,
    machine: &MachineRow,
    lease: Lease,
    outcome: Outcome,
    now: Moment,
) -> Result<Reply> {
    let lost = Ok(refused(Refusal::LeaseLost));
    let Some(job) = job(tx, lease.job)? else {
        return lost;
    };
    if job.lease() != lease || job.renderer.as_ref().map(|r| r.id) != Some(machine.id) {
        return lost;
    }
    // The same word again, its answer lost on the way.
    let said = match outcome {
        Outcome::Done => job.state == State::Done,
        Outcome::Failed { reason, .. } => job.state == State::Failed && job.failure == Some(reason),
        Outcome::Running | Outcome::GivenBack => false,
    };
    if said {
        return Ok(Reply::Noted);
    }
    let done = match outcome {
        Outcome::Running if job.state == State::Running => {
            memory.leases.insert(job.id, now.steady + LEASE);
            true
        }
        Outcome::Running => false,
        Outcome::GivenBack => {
            memory.offers.remove(&machine.id);
            if job.attempt >= MAX_ATTEMPTS {
                let reason = Some(Failure::GivenBackTooOften);
                make(tx, &job, Step::Fail, reason, now)?
            } else {
                make(tx, &job, Step::Return, None, now)?
            }
        }
        Outcome::Done => make(tx, &job, Step::Finish, None, now)?,
        Outcome::Failed { reason, missing } => {
            let missing = missing_names(missing);
            if !missing.is_empty() {
                tx.execute(
                    "UPDATE render_jobs SET missing = ?2 WHERE id = ?1 AND state = 'running'",
                    params![job.id, serde_json::to_string(&missing).unwrap_or_default()],
                )?;
            }
            let reason = if reason.is_from_machine() {
                reason
            } else {
                Failure::Unknown
            };
            make(tx, &job, Step::Fail, Some(reason), now)?
        }
    };
    if done {
        Ok(Reply::Noted)
    } else {
        lost
    }
}

#[cfg(test)]
#[path = "renders_tests.rs"]
mod tests;
