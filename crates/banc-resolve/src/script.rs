//! The real [`Bridge`]: one Python process per call, with the scripts of
//! `resolve-scripts/` embedded in the program.
//!
//! Nothing is written to the disk: Python receives the scripts, then the
//! request, on its standard input. The request can be longer than a Windows
//! command line. See `docs/resolve-bridge.md`.

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use banc_platform::paths::{self, PathError, Scope};
use banc_platform::{machine, process};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::bridge::{
    Bridge, BridgeError, Database, Export, Exported, Import, Imported, Join, Joining, Observation,
    Opening, Order, Replace, Replacing, Settled, Setup, Sourced, Sources, Watch, CLIPS_PER_CALL,
    RENDERS_PER_CALL,
};
use crate::links::{LinkOriginals, Linking};
use crate::media::{Compare, Comparing, Pool};
use crate::notes::{Noting, PlaceNotes};
use crate::renders::{Look, Looked, Quitting, RemoveProject, Removing, RenderStart, StartRender};
use crate::review::{AddReview, Adding, Clearing, RemoveReview, ReviewLook};
use crate::rushes::{
    AttachProxies, Attaching, FollowProxy, Following, ImportRushes, Importing, Listed, Place,
    StartProxy, Starting, SweepProxy, Sweeping,
};

/// Time given to one observation, everything included.
const OBSERVE_LIMIT: Duration = Duration::from_secs(60);
/// Opening a large project takes time, and so does looking for a renamed one,
/// which stops by itself after [`SEARCH_LIMIT`].
const OPEN_LIMIT: Duration = Duration::from_secs(180);
const SEARCH_LIMIT: Duration = Duration::from_secs(90);
/// After this long, no other clip is replaced in the same call.
const REPLACE_LIMIT: Duration = Duration::from_secs(60);
/// After this long, no other rush is imported or compared in the same call.
const RUSHES_LIMIT: Duration = Duration::from_secs(60);
/// The self-test stops by itself before, to clean up.
const CHECK_LIMIT: Duration = Duration::from_secs(480);
/// Time given to one Python to load Resolve's module.
const PROBE_LIMIT: Duration = Duration::from_secs(15);
/// How long the Pythons that did not work are not tried again.
const RETRY_PYTHON: Duration = Duration::from_secs(600);
/// Longest answer accepted.
const MAX_ANSWER: u64 = 64 << 20;
const MAX_ERROR_TEXT: u64 = 64 << 10;

/// A script by its module name. The last one of a list is run.
type Module = (&'static str, &'static str);

const BRIDGE: Module = ("bridge", include_str!("../../../resolve-scripts/bridge.py"));
const RUSHES: Module = ("rushes", include_str!("../../../resolve-scripts/rushes.py"));
const MEDIA: Module = ("media", include_str!("../../../resolve-scripts/media.py"));
const LINKS: Module = ("links", include_str!("../../../resolve-scripts/links.py"));
const NOTES: Module = ("notes", include_str!("../../../resolve-scripts/notes.py"));
const RENDERS: Module = (
    "renders",
    include_str!("../../../resolve-scripts/renders.py"),
);
const REVIEW: Module = ("review", include_str!("../../../resolve-scripts/review.py"));
const BRIDGE_CHECK: Module = (
    "bridge_check",
    include_str!("../../../resolve-scripts/bridge_check.py"),
);

/// Loads the modules of the first line of the input, then runs the last.
const LOADER: &str = "\
import json, sys, types
for name, source in json.loads(sys.stdin.buffer.readline().decode('utf-8')):
    module = types.ModuleType(name)
    sys.modules[name] = module
    exec(compile(source, name + '.py', 'exec'), module.__dict__)
module.main()
";

/// What the bridge takes from the workstation, replaced in tests.
pub struct Settings {
    /// Python interpreters to try, the preferred one first.
    pub pythons: Box<dyn Fn() -> Vec<PathBuf> + Send>,
    pub resolve_running: Box<dyn Fn() -> bool + Send>,
    /// Environment added to the script's.
    pub env: Vec<(OsString, OsString)>,
    /// File locked during a call: one at a time in the whole session.
    pub lock: PathBuf,
    /// Time given to one observation.
    pub limit: Duration,
    /// Time given to open, export or import a project, and to go
    /// through its timelines, which may hold thousands of clips.
    pub open_limit: Duration,
}

pub struct ScriptBridge {
    settings: Settings,
    /// The Python that loaded Resolve's module.
    python: Option<PathBuf>,
    rejected: Option<Rejected>,
}

/// Interpreters that did not work, so as not to try them at every call.
struct Rejected {
    pythons: Vec<PathBuf>,
    at: Instant,
    reason: String,
}

/// The script's answer, `{"ok": ...}` or `{"error": ...}`.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Answer {
    Ok(Value),
    Error { kind: String, detail: String },
}

enum Failure {
    /// This interpreter cannot be used. Another one may.
    Python(String),
    /// It ended without an answer, and may have done something before.
    Crashed(String),
    Bridge(BridgeError),
}

impl From<BridgeError> for Failure {
    fn from(error: BridgeError) -> Self {
        Self::Bridge(error)
    }
}

impl ScriptBridge {
    /// The bridge to this workstation's Resolve. Only in the user session.
    pub fn new() -> Result<Self, PathError> {
        let scripting = paths::resolve_scripting()?;
        // A person's own settings win, as Resolve documents them.
        let env = [
            ("RESOLVE_SCRIPT_API", scripting.api),
            ("RESOLVE_SCRIPT_LIB", scripting.library),
        ]
        .into_iter()
        .filter(|(name, _)| std::env::var_os(name).is_none())
        .map(|(name, path)| (name.into(), path.into()))
        .collect();
        Ok(Self::with(Settings {
            pythons: Box::new(machine::python_interpreters),
            resolve_running: Box::new(machine::resolve_running),
            env,
            lock: paths::state_dir(Scope::User)?.join("resolve-bridge.lock"),
            limit: OBSERVE_LIMIT,
            open_limit: OPEN_LIMIT,
        }))
    }

    pub fn with(settings: Settings) -> Self {
        Self {
            settings,
            python: None,
            rejected: None,
        }
    }

    /// The self-test: tries in a temporary project what Banc assumes about
    /// Resolve, and returns a report. It closes the open project, after
    /// saving it, and opens it again: only when a person asks for it.
    pub fn check(&mut self) -> Result<Value, BridgeError> {
        self.call(
            &[
                BRIDGE,
                RUSHES,
                REVIEW,
                RENDERS,
                MEDIA,
                LINKS,
                NOTES,
                BRIDGE_CHECK,
            ],
            &json!({}),
            CHECK_LIMIT,
        )
    }

    /// One command of `bridge.py`.
    fn ask<T: serde::de::DeserializeOwned>(&mut self, request: &Value) -> Result<T, BridgeError> {
        self.ask_within(request, self.settings.limit)
    }

    fn ask_within<T: serde::de::DeserializeOwned>(
        &mut self,
        request: &Value,
        limit: Duration,
    ) -> Result<T, BridgeError> {
        read(self.call(&[BRIDGE], request, limit)?)
    }

    /// One command of `rushes.py`.
    fn ask_rushes<T: serde::de::DeserializeOwned>(
        &mut self,
        command: &str,
        order: &impl serde::Serialize,
        limit: Duration,
    ) -> Result<T, BridgeError> {
        let mut request = json!(order);
        request["command"] = json!(command);
        if request["seconds"].is_null() {
            request["seconds"] = json!(RUSHES_LIMIT.as_secs());
        }
        read(self.call(&[BRIDGE, RUSHES], &request, limit)?)
    }

    /// One command of `media.py`.
    fn ask_media<T: serde::de::DeserializeOwned>(
        &mut self,
        command: &str,
        order: &impl serde::Serialize,
    ) -> Result<T, BridgeError> {
        let mut request = json!(order);
        request["command"] = json!(command);
        request["seconds"] = json!(RUSHES_LIMIT.as_secs());
        let limit = self.settings.open_limit;
        read(self.call(&[BRIDGE, RUSHES, MEDIA], &request, limit)?)
    }

    /// One command of `renders.py`.
    fn ask_renders<T: serde::de::DeserializeOwned>(
        &mut self,
        command: &str,
        order: &impl serde::Serialize,
    ) -> Result<T, BridgeError> {
        let mut request = json!(order);
        request["command"] = json!(command);
        let limit = self.settings.open_limit;
        read(self.call(&[BRIDGE, RUSHES, REVIEW, RENDERS], &request, limit)?)
    }

    /// One command of `review.py`.
    fn ask_review<T: serde::de::DeserializeOwned>(
        &mut self,
        command: &str,
        order: &impl serde::Serialize,
    ) -> Result<T, BridgeError> {
        let mut request = json!(order);
        request["command"] = json!(command);
        let limit = self.settings.open_limit;
        read(self.call(&[BRIDGE, RUSHES, REVIEW], &request, limit)?)
    }

    fn call(
        &mut self,
        modules: &[Module],
        request: &Value,
        limit: Duration,
    ) -> Result<Value, BridgeError> {
        let deadline = Instant::now() + limit;
        if !(self.settings.resolve_running)() {
            return Err(BridgeError::ResolveClosed);
        }
        let _lock = self.lock(deadline, limit)?;
        let result = self.call_with_python(modules, request, deadline, limit);
        // Resolve may have been closed during the call, which looks like
        // any other error.
        if result.is_err() && !(self.settings.resolve_running)() {
            return Err(BridgeError::ResolveClosed);
        }
        result
    }

    fn call_with_python(
        &mut self,
        modules: &[Module],
        request: &Value,
        deadline: Instant,
        limit: Duration,
    ) -> Result<Value, BridgeError> {
        let mut reason = String::new();
        // Twice: the Python found earlier may have been updated or removed.
        for _ in 0..2 {
            let python = self.python(deadline, limit)?;
            match self.run(&python, modules, request, deadline, limit) {
                Ok(value) => return Ok(value),
                Err(Failure::Bridge(error)) => return Err(error),
                Err(Failure::Crashed(why)) => return Err(BridgeError::Failed(why)),
                // Nothing was asked of Resolve yet.
                Err(Failure::Python(why)) => {
                    self.python = None;
                    reason = why;
                }
            }
        }
        Err(BridgeError::PythonMissing(reason))
    }

    /// The first interpreter that loads Resolve's module.
    fn python(&mut self, deadline: Instant, limit: Duration) -> Result<PathBuf, BridgeError> {
        if let Some(python) = &self.python {
            return Ok(python.clone());
        }
        let pythons = (self.settings.pythons)();
        if let Some(rejected) = &self.rejected {
            if rejected.pythons == pythons && rejected.at.elapsed() < RETRY_PYTHON {
                return Err(BridgeError::PythonMissing(rejected.reason.clone()));
            }
        }
        let mut reasons = Vec::new();
        for python in &pythons {
            let until = deadline.min(Instant::now() + PROBE_LIMIT);
            let probe = json!({ "command": "probe" });
            let reason = match self.run(python, &[BRIDGE], &probe, until, PROBE_LIMIT) {
                Ok(_) => {
                    self.rejected = None;
                    self.python = Some(python.clone());
                    return Ok(python.clone());
                }
                Err(Failure::Python(reason) | Failure::Crashed(reason)) => reason,
                Err(Failure::Bridge(BridgeError::TimedOut(_))) if Instant::now() >= deadline => {
                    return Err(BridgeError::TimedOut(limit));
                }
                // Resolve's own files are missing: no Python will do.
                Err(Failure::Bridge(error @ BridgeError::Failed(_))) => return Err(error),
                Err(Failure::Bridge(error)) => error.to_string(),
            };
            reasons.push(format!("{}: {reason}", python.display()));
        }
        let reason = if reasons.is_empty() {
            "none found".to_owned()
        } else {
            reasons.join("; ")
        };
        self.rejected = Some(Rejected {
            pythons,
            at: Instant::now(),
            reason: reason.clone(),
        });
        Err(BridgeError::PythonMissing(reason))
    }

    /// One process, one answer. The process does not outlive the deadline.
    fn run(
        &self,
        python: &Path,
        modules: &[Module],
        request: &Value,
        deadline: Instant,
        limit: Duration,
    ) -> Result<Value, Failure> {
        let mut command = Command::new(python);
        // Isolated from the user's Python settings, and no `__pycache__`
        // in Resolve's folders.
        command
            .args(["-I", "-B", "-c", LOADER])
            .envs(self.settings.env.iter().cloned())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        process::without_console(&mut command);
        let mut child = command
            .spawn()
            .map_err(|error| Failure::Python(error.to_string()))?;

        let input = format!("{}\n{request}\n", json!(modules));
        if let Some(mut stdin) = child.stdin.take() {
            // In a thread: a process that does not read must not block the
            // time limit. A process that ended early shows in its answer.
            std::thread::spawn(move || {
                let _ = stdin.write_all(input.as_bytes());
            });
        }
        let answer = read_in_thread(child.stdout.take(), MAX_ANSWER);
        let errors = read_in_thread(child.stderr.take(), MAX_ERROR_TEXT);
        let left = deadline.saturating_duration_since(Instant::now());
        let answer = answer.recv_timeout(left);
        // The answer is complete, or will not come: nothing left to wait for.
        let _ = child.kill();
        let _ = child.wait();
        let Ok(answer) = answer else {
            return Err(BridgeError::TimedOut(limit).into());
        };
        match serde_json::from_slice(&answer) {
            Ok(Answer::Ok(value)) => Ok(value),
            Ok(Answer::Error { kind, detail }) => Err(failure(&kind, detail)),
            Err(_) => {
                let errors = errors
                    .recv_timeout(Duration::from_secs(1))
                    .unwrap_or_default();
                Err(Failure::Crashed(last_line(&errors)))
            }
        }
    }

    /// Waits for the call of another process of the session, `bridge-check`
    /// or the session helper.
    fn lock(&self, deadline: Instant, limit: Duration) -> Result<File, BridgeError> {
        let failed = |error: std::io::Error| BridgeError::Failed(format!("lock: {error}"));
        if let Some(dir) = self.settings.lock.parent() {
            std::fs::create_dir_all(dir).map_err(failed)?;
        }
        let file = File::create(&self.settings.lock).map_err(failed)?;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(TryLockError::WouldBlock) => return Err(BridgeError::TimedOut(limit)),
                Err(TryLockError::Error(error)) => return Err(failed(error)),
            }
        }
    }
}

impl Bridge for ScriptBridge {
    fn observe(&mut self, watch: &Watch<'_>) -> Result<Observation, BridgeError> {
        let mut request = json!({
            "command": "observe",
            "timeline": watch.timeline,
            "local_projects": watch.local_projects,
            "team_project": watch.team_project,
        });
        if let Some(index) = watch.clips {
            request["clips"] = json!(index);
            request["clips"]["limit"] = json!(CLIPS_PER_CALL);
        }
        if let Some(finished) = watch.renders {
            request["renders"] = json!({
                "finished": finished,
                "limit": RENDERS_PER_CALL,
                "counted": watch.counted,
            });
        }
        self.ask(&request)
    }

    fn join(&mut self, wanted: &Database, how: Join) -> Result<Joining, BridgeError> {
        self.ask(&json!({ "command": "join", "library": wanted, "how": how }))
    }

    fn open(&mut self, order: &Order) -> Result<Opening, BridgeError> {
        let request = json!({
            "command": "open",
            "library": order.library,
            "target": order.target,
            "leave": order.leave,
            "search_seconds": SEARCH_LIMIT.as_secs(),
        });
        self.ask_within(&request, self.settings.open_limit)
    }

    fn set_up(&mut self, setup: &Setup) -> Result<Settled, BridgeError> {
        let mut request = json!(setup);
        request["command"] = json!("set_up");
        self.ask(&request)
    }

    fn export(&mut self, export: &Export) -> Result<Exported, BridgeError> {
        let mut request = json!(export);
        request["command"] = json!("export");
        self.ask_within(&request, self.settings.open_limit)
    }

    fn import(&mut self, import: &Import) -> Result<Imported, BridgeError> {
        let mut request = json!(import);
        request["command"] = json!("import");
        self.ask_within(&request, self.settings.open_limit)
    }

    fn sources(&mut self, wanted: &Sources) -> Result<Sourced, BridgeError> {
        let mut request = json!(wanted);
        request["command"] = json!("sources");
        self.ask_within(&request, self.settings.open_limit)
    }

    fn replace(&mut self, order: &Replace) -> Result<Replacing, BridgeError> {
        let mut request = json!(order);
        request["command"] = json!("replace");
        request["seconds"] = json!(REPLACE_LIMIT.as_secs());
        self.ask_within(&request, self.settings.open_limit)
    }

    fn import_rushes(&mut self, order: &ImportRushes) -> Result<Importing, BridgeError> {
        self.ask_rushes("import_rushes", order, self.settings.open_limit)
    }

    fn rushes(&mut self, place: &Place) -> Result<Listed, BridgeError> {
        self.ask_rushes("list_rushes", place, self.settings.open_limit)
    }

    fn start_proxy(&mut self, order: &StartProxy) -> Result<Starting, BridgeError> {
        self.ask_rushes("start_proxy", order, self.settings.open_limit)
    }

    fn follow_proxy(&mut self, job: &FollowProxy) -> Result<Following, BridgeError> {
        self.ask_rushes("follow_proxy", job, self.settings.limit)
    }

    fn sweep_proxy(&mut self, order: &SweepProxy) -> Result<Sweeping, BridgeError> {
        self.ask_rushes("sweep_proxy", order, self.settings.open_limit)
    }

    fn attach_proxies(&mut self, order: &AttachProxies) -> Result<Attaching, BridgeError> {
        self.ask_rushes("attach_proxies", order, self.settings.open_limit)
    }

    fn link_originals(&mut self, order: &LinkOriginals) -> Result<Linking, BridgeError> {
        let mut request = json!(order);
        request["command"] = json!("link_originals");
        let limit = self.settings.open_limit;
        read(self.call(&[BRIDGE, RUSHES, MEDIA, LINKS], &request, limit)?)
    }

    fn place_notes(&mut self, order: &PlaceNotes) -> Result<Noting, BridgeError> {
        let mut request = json!(order);
        request["command"] = json!("place_notes");
        let limit = self.settings.open_limit;
        read(self.call(&[BRIDGE, RUSHES, NOTES], &request, limit)?)
    }

    fn media(&mut self, place: &Place) -> Result<Pool, BridgeError> {
        self.ask_media("list_media", place)
    }

    fn compare(&mut self, order: &Compare) -> Result<Comparing, BridgeError> {
        self.ask_media("compare_media", order)
    }

    fn look_at_renders(&mut self, look: &Look) -> Result<Looked, BridgeError> {
        self.ask_renders("look_at_renders", look)
    }

    fn start_render(&mut self, order: &StartRender) -> Result<RenderStart, BridgeError> {
        self.ask_renders("start_render", order)
    }

    fn remove_project(&mut self, order: &RemoveProject) -> Result<Removing, BridgeError> {
        self.ask_renders("remove_project", order)
    }

    fn quit(&mut self) -> Result<Quitting, BridgeError> {
        match self.ask_renders("quit", &json!({})) {
            // Closed before the script could answer.
            Err(BridgeError::ResolveClosed) => Ok(Quitting::Quitting),
            answer => answer,
        }
    }

    fn look_at_review(&mut self, place: &Place) -> Result<ReviewLook, BridgeError> {
        self.ask_review("look_at_review", place)
    }

    fn add_review(&mut self, order: &AddReview) -> Result<Adding, BridgeError> {
        self.ask_review("add_review", order)
    }

    fn remove_review(&mut self, order: &RemoveReview) -> Result<Clearing, BridgeError> {
        self.ask_review("remove_review", order)
    }
}

fn read<T: serde::de::DeserializeOwned>(answer: Value) -> Result<T, BridgeError> {
    serde_json::from_value(answer)
        .map_err(|error| BridgeError::Failed(format!("unexpected answer: {error}")))
}

fn failure(kind: &str, detail: String) -> Failure {
    match kind {
        "module_not_loaded" => Failure::Python(detail),
        "no_answer" => BridgeError::ScriptingDisabled.into(),
        "refused" => BridgeError::Refused(detail).into(),
        "rendering" => BridgeError::Rendering.into(),
        "dialog" => BridgeError::DialogOpen.into(),
        _ => BridgeError::Failed(detail).into(),
    }
}

/// Reads a pipe to its end, keeping at most `limit` bytes.
fn read_in_thread(pipe: Option<impl Read + Send + 'static>, limit: u64) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.by_ref().take(limit).read_to_end(&mut bytes);
            let _ = std::io::copy(&mut pipe, &mut std::io::sink());
        }
        let _ = tx.send(bytes);
    });
    rx
}

/// Where Python writes what went wrong.
fn last_line(errors: &[u8]) -> String {
    let text = String::from_utf8_lossy(errors);
    let line = text.lines().rev().find(|line| !line.trim().is_empty());
    line.unwrap_or("ended without an answer").trim().to_owned()
}
