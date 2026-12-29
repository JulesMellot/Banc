//! Automatic synchronization of the projects (sections 5 and 10 of the plan):
//! regularly while Resolve is open, and on a notice of the server otherwise.
//!
//! The helper only decides when. The work is `banc-agent project sync`, the
//! program that the window starts too, run as the user. The server's notices
//! are one reason among others to look: they carry a number, nothing to run.

mod plan;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::Context;
use banc_platform::volume::is_present;
use banc_proto::control;
use banc_proto::local::{Position, Request, Response, WAIT_LIMIT};
use banc_proto::project::{self, valid_name, Project, INDEX, LOCAL_DIR};
use serde::Deserialize;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::Instant;

use plan::{Outcome, Plan, Wanted};

/// Resolve takes about as long to open a project. macOS starts a small
/// program each time, so not more often.
const CHECK: Duration = Duration::from_secs(30);
/// After a refused or cut wait for a change. An older agent refuses them
/// all: the synchronization every five minutes remains.
const WAIT_RETRY: Duration = Duration::from_secs(60);
const LIST_LIMIT: Duration = Duration::from_secs(60);
const MAX_CONFLICTS: usize = 50;

/// Whether DaVinci Resolve is running, `None` when the OS cannot tell.
pub type ResolveState = Arc<dyn Fn() -> Option<bool> + Send + Sync>;

pub struct Settings {
    /// Local endpoint of the agent.
    pub socket: PathBuf,
    /// Where the projects are.
    pub volume: PathBuf,
    /// Whether `volume` is another folder than the Banc volume.
    pub other_volume: bool,
    /// `banc-agent`.
    pub program: PathBuf,
    pub resolve: ResolveState,
    /// See [`CHECK`]. Shorter in tests.
    pub check: Duration,
    pub conflicts: Conflicts,
    /// Told whether Resolve is open, for [`crate::presence`].
    pub open: watch::Sender<bool>,
}

impl Settings {
    pub fn new(
        socket: PathBuf,
        volume: Option<PathBuf>,
        program: PathBuf,
        conflicts: Conflicts,
    ) -> Self {
        Self {
            socket,
            other_volume: volume.is_some(),
            volume: volume.unwrap_or_else(|| banc_platform::volume::path().into()),
            program,
            resolve: Arc::new(banc_platform::machine::resolve_state),
            check: CHECK,
            conflicts,
            open: watch::Sender::new(false),
        }
    }
}

/// The files that two people changed, until someone looks at them.
#[derive(Debug, Clone, Default)]
pub struct Conflicts(Arc<Mutex<Vec<String>>>);

impl Conflicts {
    fn lock(&self) -> MutexGuard<'_, Vec<String>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Without a tray icon nobody clears them: only the last ones stay.
    /// The server tells some that this workstation already knows.
    pub(crate) fn add(&self, paths: Vec<String>) {
        let mut waiting = self.lock();
        for path in paths {
            if !waiting.contains(&path) {
                waiting.push(path);
            }
        }
        let extra = waiting.len().saturating_sub(MAX_CONFLICTS);
        waiting.drain(..extra);
    }

    pub fn waiting(&self) -> Vec<String> {
        self.lock().clone()
    }

    pub fn clear(&self) {
        self.lock().clear();
    }
}

/// Never ends. The synchronizations in progress outlive the future: they are
/// other processes.
pub async fn run(settings: Settings) {
    let mut plan = Plan::default();
    let mut names: BTreeMap<i64, String> = BTreeMap::new();
    let mut failing = BTreeSet::new();
    let mut runs = JoinSet::new();
    // One wait at most, only with a project here.
    let mut waits = JoinSet::new();
    let mut position = None;
    let mut here = false;
    let mut check = Instant::now();
    loop {
        while let Some(project) = plan.start() {
            let Some(name) = names.get(&project) else {
                plan.finished(project, Outcome::Complete, now());
                continue;
            };
            let command = command(&settings, name);
            runs.spawn(async move {
                let ended = tokio::task::spawn_blocking(move || synchronize(command)).await;
                (project, ended.unwrap_or_else(|_| Ended::failed("internal")))
            });
        }
        if here && waits.is_empty() {
            waits.spawn(next_change(settings.socket.clone(), position));
        }
        tokio::select! {
            () = tokio::time::sleep_until(check) => {
                check = Instant::now() + settings.check;
                here = has_projects(&settings.volume);
                if let Some(open) = resolve(&settings, here) {
                    plan.resolve(open, now());
                }
                settings.open.send_if_modified(|open| {
                    std::mem::replace(open, plan.is_open()) != plan.is_open()
                });
                if !here {
                    waits.abort_all();
                    position = None;
                }
            }
            Some(changes) = waits.join_next() => {
                if let Ok(Some((seen, projects))) = changes {
                    position = Some(seen);
                    plan.changed(projects, now());
                }
            }
            Some(ended) = runs.join_next() => {
                if let Ok((project, ended)) = ended {
                    report(project, &ended, &mut failing);
                    settings.conflicts.add(ended.conflicts);
                    plan.finished(project, ended.outcome, now());
                }
            }
            () = until(plan.wake()) => {
                if let Some(wanted) = plan.take(now()) {
                    look(&settings, &mut plan, &mut names, wanted).await;
                }
            }
        }
    }
}

fn now() -> std::time::Instant {
    std::time::Instant::now()
}

async fn until(wake: Option<std::time::Instant>) {
    match wake {
        Some(at) => tokio::time::sleep_until(at.into()).await,
        None => std::future::pending().await,
    }
}

/// A workstation without a project does not even look for Resolve.
///
/// The process list is read on the helper's background thread, where nothing
/// else is in a hurry: another thread would cost more.
fn resolve(settings: &Settings, here: bool) -> Option<bool> {
    if here {
        (settings.resolve)()
    } else {
        Some(false)
    }
}

fn has_projects(volume: &Path) -> bool {
    is_present(volume)
        && std::fs::read_dir(volume)
            .is_ok_and(|entries| entries.flatten().any(|entry| is_project(&entry.path())))
}

fn is_project(folder: &Path) -> bool {
    folder.join(LOCAL_DIR).join(INDEX).is_file()
}

/// Asks for the names and numbers of the projects, and keeps those whose
/// folder is on this workstation.
async fn look(
    settings: &Settings,
    plan: &mut Plan,
    names: &mut BTreeMap<i64, String>,
    wanted: Wanted,
) {
    let listed = tokio::time::timeout(LIST_LIMIT, projects(&settings.socket)).await;
    let Ok(Ok(listed)) = listed else {
        plan.not_found(wanted, now());
        return;
    };
    *names = listed
        .into_iter()
        // Nothing moves any more in one whose content was deleted.
        .filter(|project| !project.erased)
        .map(|project| (project.id, project.name))
        // The name comes from the server.
        .filter(|(_, name)| valid_name(name) && is_project(&settings.volume.join(name)))
        .collect();
    plan.found(names.keys().copied().filter(|id| wanted.includes(*id)));
}

pub(crate) async fn ask(socket: &Path, request: &Request) -> anyhow::Result<Response> {
    let mut stream = banc_platform::local::connect(socket).await?;
    control::write_frame(&mut stream, request).await?;
    control::read_frame(&mut stream)
        .await?
        .context("the agent closed the connection")
}

pub(crate) async fn projects(socket: &Path) -> anyhow::Result<Vec<Project>> {
    let mut found = Vec::new();
    let mut after = 0;
    loop {
        let request = Request::Project {
            request: project::Request::List {
                after,
                numbered: true,
            },
        };
        let Response::Project {
            reply: project::Reply::Projects { projects, .. },
        } = ask(socket, &request).await?
        else {
            anyhow::bail!("no list of projects");
        };
        // Also ends on a server that would repeat itself.
        if projects.first().is_none_or(|project| project.id <= after) {
            return Ok(found);
        }
        for project in projects {
            after = after.max(project.id);
            found.push(project);
        }
    }
}

/// `None` after a failure, and only once it is time to ask again.
async fn next_change(
    socket: PathBuf,
    after: Option<Position>,
) -> Option<(Position, Option<Vec<i64>>)> {
    let request = Request::NextChange { after };
    // The agent answers first, unless the computer slept.
    let answer = tokio::time::timeout(WAIT_LIMIT * 2, ask(&socket, &request)).await;
    if let Ok(Ok(Response::Changes { position, projects })) = answer {
        return Some((position, projects));
    }
    tokio::time::sleep(WAIT_RETRY).await;
    None
}

fn command(settings: &Settings, name: &str) -> Command {
    let mut command = Command::new(&settings.program);
    command
        .arg("--socket")
        .arg(&settings.socket)
        .args(["project", "sync", "--automatic"]);
    if settings.other_volume {
        command.arg("--volume").arg(&settings.volume);
    }
    command
        .args(["--", name])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    banc_platform::process::without_console(&mut command);
    command
}

/// What is left of a synchronization that ended.
#[derive(Debug, PartialEq, Eq)]
struct Ended {
    outcome: Outcome,
    moved: usize,
    freed: usize,
    conflicts: Vec<String>,
    /// Code of the error, when it failed.
    error: Option<String>,
}

impl Ended {
    fn failed(code: &str) -> Self {
        Self {
            outcome: Outcome::Failed,
            moved: 0,
            freed: 0,
            conflicts: Vec::new(),
            error: Some(code.to_owned()),
        }
    }
}

/// The lines of `banc-agent project sync`. Progress is for the window.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    Done {
        report: Report,
    },
    Error {
        code: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Report {
    published: usize,
    received: usize,
    conflicts: Vec<Conflict>,
    issues: Vec<Issue>,
    #[serde(default)]
    offload: Option<Offload>,
}

#[derive(Deserialize)]
struct Offload {
    files: usize,
    waiting: bool,
}

#[derive(Deserialize)]
struct Conflict {
    path: String,
}

#[derive(Deserialize)]
struct Issue {
    kind: String,
}

/// Runs one synchronization to its end.
fn synchronize(mut command: Command) -> Ended {
    let Ok(mut child) = command.spawn() else {
        return Ended::failed("agent_missing");
    };
    let ended = match child.stdout.take() {
        Some(output) => read(BufReader::new(output)),
        None => Ended::failed("internal"),
    };
    let _ = child.wait();
    ended
}

/// How a synchronization ended, from all that it printed. What did not come
/// is for the caller to notice.
pub(crate) fn ended(output: &[u8]) -> Result<(), String> {
    read(output).error.map_or(Ok(()), Err)
}

fn is_put_away(code: &str) -> bool {
    matches!(code, "project_archived" | "project_erased")
}

fn read(output: impl BufRead) -> Ended {
    for line in output.lines().map_while(Result::ok) {
        match serde_json::from_str(&line) {
            Ok(Line::Done { report }) => {
                // The other issues wait for a person, or for Resolve.
                let left = |issue: &Issue| {
                    matches!(issue.kind.as_str(), "busy" | "failed" | "source_renders")
                };
                let waits = report.offload.as_ref().is_some_and(|one| one.waiting);
                return Ended {
                    outcome: if waits {
                        Outcome::Waiting
                    } else if report.issues.iter().any(left) {
                        Outcome::Partial
                    } else {
                        Outcome::Complete
                    },
                    moved: report.published + report.received,
                    freed: report.offload.map_or(0, |one| one.files),
                    conflicts: report.conflicts.into_iter().map(|c| c.path).collect(),
                    error: None,
                };
            }
            // Archived or erased since the list was read: trying again
            // changes nothing.
            Ok(Line::Error { code }) if is_put_away(&code) => {
                return Ended {
                    outcome: Outcome::Complete,
                    ..Ended::failed(&code)
                }
            }
            Ok(Line::Error { code }) => return Ended::failed(&code),
            Ok(Line::Other) | Err(_) => {}
        }
    }
    Ended::failed("internal")
}

/// Only what changed something is written down: this runs every five
/// minutes with Resolve open. A failure that lasts is said once.
fn report(project: i64, ended: &Ended, failing: &mut BTreeSet<i64>) {
    if let Some(code) = &ended.error {
        // A person synchronizes this project from the window, or an admin put
        // it away: not a failure.
        if code != "project_syncing" && !is_put_away(code) && failing.insert(project) {
            tracing::warn!(name: "project_sync_failed", number = project, fault = code.as_str(), "project {project} not synchronized: {code}");
        }
        return;
    }
    failing.remove(&project);
    if ended.moved > 0 {
        tracing::info!(name: "project_synced", number = project, files = ended.moved, "project {project} synchronized");
    }
    if ended.freed > 0 {
        tracing::info!(name: "project_offloaded", number = project, files = ended.freed, "files of project {project} deleted here, as chosen");
    }
    if !ended.conflicts.is_empty() {
        tracing::warn!(name: "project_conflict", number = project, files = ended.conflicts.len(), "files of project {project} changed by two people: both versions are kept");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_line_tells_how_it_went() {
        let progress = r#"{"type":"progress","progress":{"done":1,"total":1,"path":"a"}}"#;
        let done = |issues: &str| {
            let line = format!(
                r#"{{"type":"done","report":{{"folder":"/v","published":1,"received":2,"on_demand":0,"on_demand_bytes":0,"conflicts":[{{"path":"a.png","kept_as":"b.png"}}],"issues":[{issues}]}}}}"#
            );
            read(format!("{progress}\n{line}\n").as_bytes())
        };
        let ended = done("");
        assert_eq!((ended.outcome, ended.moved), (Outcome::Complete, 3));
        assert_eq!(ended.conflicts, ["a.png"]);
        let issue = |kind| format!(r#"{{"path":"a","kind":"{kind}","detail":""}}"#);
        assert_eq!(done(&issue("busy")).outcome, Outcome::Partial);
        assert_eq!(done(&issue("failed")).outcome, Outcome::Partial);
        assert_eq!(done(&issue("source_renders")).outcome, Outcome::Partial);
        assert_eq!(done(&issue("damaged")).outcome, Outcome::Complete);
        assert_eq!(done(&issue("unfinished")).outcome, Outcome::Complete);

        let freed = |waiting: bool, issues: &str| {
            let line = format!(
                r#"{{"type":"done","report":{{"published":0,"received":0,"conflicts":[],"issues":[{issues}],"offload":{{"files":4,"waiting":{waiting}}}}}}}"#
            );
            let ended = read(line.as_bytes());
            (ended.outcome, ended.freed)
        };
        assert_eq!(freed(false, ""), (Outcome::Complete, 4));
        assert_eq!(freed(true, &issue("busy")), (Outcome::Waiting, 4));

        let error = r#"{"type":"error","code":"project_syncing","message":"x"}"#;
        assert_eq!(read(error.as_bytes()), Ended::failed("project_syncing"));
        for code in ["project_archived", "project_erased"] {
            let ended = read(error.replace("project_syncing", code).as_bytes());
            assert_eq!(ended.outcome, Outcome::Complete, "nothing to try again");
            assert_eq!(ended.error.as_deref(), Some(code));
        }
        assert_eq!(done(&issue("archived")).outcome, Outcome::Complete);
        assert_eq!(read(progress.as_bytes()).outcome, Outcome::Failed, "cut");
        assert_eq!(read(&b""[..]).outcome, Outcome::Failed);
    }

    #[test]
    fn conflicts_nobody_looks_at_do_not_pile_up() {
        let conflicts = Conflicts::default();
        for number in 0..200 {
            conflicts.add(vec![number.to_string()]);
        }
        let waiting = conflicts.waiting();
        assert_eq!(waiting.len(), MAX_CONFLICTS);
        assert_eq!(waiting.last().unwrap(), "199");
        conflicts.clear();
        assert!(conflicts.waiting().is_empty());
    }

    #[test]
    fn a_missing_program_is_a_failure() {
        let ended = synchronize(Command::new("/nowhere/banc-agent"));
        assert_eq!(ended, Ended::failed("agent_missing"));
    }

    #[test]
    fn resolve_is_only_looked_for_with_a_project_here() {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = Settings::new(
            "agent".into(),
            Some(dir.path().join("volume")),
            "banc-agent".into(),
            Conflicts::default(),
        );
        settings.resolve = Arc::new(|| panic!("looked for Resolve"));
        let look = |settings: &Settings| resolve(settings, has_projects(&settings.volume));
        assert_eq!(look(&settings), Some(false), "unplugged");
        let private = dir.path().join("volume/Film").join(LOCAL_DIR);
        std::fs::create_dir_all(&private).unwrap();
        assert_eq!(look(&settings), Some(false), "never synchronized");
        std::fs::write(private.join(INDEX), b"{}").unwrap();
        settings.resolve = Arc::new(|| None);
        assert_eq!(look(&settings), None);
        settings.resolve = Arc::new(|| Some(true));
        assert_eq!(look(&settings), Some(true));
    }
}
