//! `banc doctor`: what must work on this machine, one line per check, with
//! what to do when it does not.

use std::path::{Path, PathBuf};

use banc_platform::paths;
use banc_platform::{command, machine};
use banc_proto::direct::{Outside, Why};
use banc_proto::local::{AgentStatus, Connection, UpdatePhase, VolumeState, Ways};
use banc_proto::machine::MachineRole;
use banc_proto::packages::{PackageReport, PackageState};
use serde::Serialize;
use serde_json::json;

use crate::args::Options;
use crate::child::{self, Program};
use crate::out::{self, size, Exit};
use crate::{logs, service, status};

/// Below this, proxies and media soon do not fit.
const LOW_SPACE: u64 = 20_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mark {
    Ok,
    /// Nothing to check here.
    Skip,
    /// It works, but someone should look.
    Warn,
    Fail,
}

impl Mark {
    fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Skip => "-",
            Self::Warn => "warn",
            Self::Fail => "FAIL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub name: &'static str,
    pub mark: Mark,
    pub text: String,
    /// What to do about it.
    #[serde(rename = "do", skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl Check {
    fn new(name: &'static str, mark: Mark, text: impl Into<String>) -> Self {
        Self {
            name,
            mark,
            text: text.into(),
            hint: None,
        }
    }

    fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

/// What was found on this machine, before any judgment.
#[derive(Debug, Clone)]
pub struct Facts {
    /// This program.
    own: PathBuf,
    /// What `banc` starts in a terminal like this one.
    found: Option<PathBuf>,
    /// `None` with another endpoint than the one of the system.
    installed: Option<bool>,
    status: Option<AgentStatus>,
    /// The version that each companion says it is.
    programs: [(Program, Option<String>); 2],
    python: Option<PathBuf>,
    /// `None` when nobody can tell.
    helper: Option<bool>,
    logs: Result<(), String>,
}

impl Facts {
    pub fn gather(options: &Options, log_dir: Option<&Path>) -> anyhow::Result<Self> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let real = |path: PathBuf| path.canonicalize().unwrap_or(path);
        let system = options.socket.is_none();
        Ok(Self {
            own: real(child::own_path()?),
            found: command::found_in(&path).map(real),
            installed: system.then(banc_platform::service::is_installed),
            status: service::status(options),
            programs: [Program::Agent, Program::Session]
                .map(|program| (program, child::version_of(program))),
            python: machine::python_interpreters().into_iter().next(),
            helper: helper_runs(),
            logs: logs::can_read(log_dir),
        })
    }
}

/// Whether the session helper of this user holds its lock.
fn helper_runs() -> Option<bool> {
    let lock = paths::session_lock().ok()?;
    match std::fs::File::open(lock) {
        Ok(file) => match file.try_lock() {
            Ok(()) => Some(false),
            Err(std::fs::TryLockError::WouldBlock) => Some(true),
            Err(std::fs::TryLockError::Error(_)) => None,
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

pub fn run(options: &Options) -> anyhow::Result<Exit> {
    let checks = checks(&Facts::gather(options, None)?);
    let good = checks.iter().all(|check| check.mark != Mark::Fail);
    if options.json {
        out::json(&json!({ "good": good, "checks": checks }))?;
    } else {
        out::line(&text(&checks))?;
    }
    Ok(Exit::good_if(good))
}

pub fn text(checks: &[Check]) -> String {
    let mut lines = Vec::new();
    for check in checks {
        let (label, name) = (check.mark.label(), check.name);
        lines.push(format!("{label:<5} {name:<11} {}", check.text));
        if let Some(hint) = &check.hint {
            lines.push(format!("{:18}-> {hint}", ""));
        }
    }
    let number = |mark| checks.iter().filter(|check| check.mark == mark).count();
    lines.push(match (number(Mark::Fail), number(Mark::Warn)) {
        (0, 0) => "All is well.".to_owned(),
        (0, warnings) => format!(
            "It works, with {} to look at.",
            out::count(warnings, "thing")
        ),
        (failures, _) => format!("{} to solve.", out::count(failures, "problem")),
    });
    lines.join("\n")
}

pub fn checks(facts: &Facts) -> Vec<Check> {
    let mut checks = vec![in_terminal(facts), running(facts)];
    let depot = facts
        .status
        .as_ref()
        .and_then(|status| status.enrollment.as_ref())
        .is_some_and(|enrollment| enrollment.machine_role == MachineRole::Depot);
    let camera = facts.status.as_ref().is_some_and(status::is_camera);
    checks.extend(versions(facts, depot));
    let Some(status) = &facts.status else {
        checks.push(log_files(facts));
        return checks;
    };
    checks.push(team(status));
    checks.extend(direct(status));
    if !depot {
        checks.push(helper(facts));
        checks.push(disk(status));
        if !camera {
            checks.push(resolve(status));
        }
        checks.extend(packages(status));
        // Python is only there to talk to Resolve.
        if !camera {
            checks.push(library(status));
            checks.push(python(facts));
        }
    }
    checks.push(update(status));
    checks.push(log_files(facts));
    checks
}

/// Without the prefix that Windows gives to a complete path.
fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    text.strip_prefix(r"\\?\")
        .map_or(text.clone(), str::to_owned)
}

fn in_terminal(facts: &Facts) -> Check {
    let name = "Command";
    let own = shown(&facts.own);
    match &facts.found {
        Some(found) if *found == facts.own => {
            Check::new(name, Mark::Ok, format!("`banc` is {own}"))
        }
        Some(found) => Check::new(
            name,
            Mark::Warn,
            format!("`banc` starts another program, {}", shown(found)),
        )
        .hint(format!("run {own}, or rename the other one")),
        None => Check::new(name, Mark::Warn, "`banc` is not found without its path")
            .hint(format!("open a new terminal, or run {own}")),
    }
}

fn running(facts: &Facts) -> Check {
    let name = "Service";
    match (&facts.status, facts.installed) {
        (Some(_), _) => Check::new(name, Mark::Ok, "it runs and answers"),
        (None, Some(false)) => Check::new(name, Mark::Fail, "it is not installed")
            .hint("open the Banc application once: it installs it"),
        (None, _) => Check::new(name, Mark::Fail, "it does not answer")
            .hint("wait for a minute, then restart the machine; `banc logs` says more"),
    }
}

/// A depot in a container comes without the session helper.
fn versions(facts: &Facts, depot: bool) -> Vec<Check> {
    let name = "Version";
    let own = banc_proto::VERSION;
    let mut checks = Vec::new();
    for (program, version) in &facts.programs {
        if depot && *program == Program::Session {
            continue;
        }
        let program = program.name();
        match version {
            Some(version) if version == own => {}
            Some(version) => checks.push(
                Check::new(
                    name,
                    Mark::Fail,
                    format!("{program} is {version}, not {own}"),
                )
                .hint("install Banc again: its programs are not of one version"),
            ),
            None => checks.push(
                Check::new(
                    name,
                    Mark::Fail,
                    format!("{program} is missing or does not start"),
                )
                .hint("install Banc again"),
            ),
        }
    }
    if let Some(status) = facts.status.as_ref().filter(|status| status.version != own) {
        checks.push(
            Check::new(
                name,
                Mark::Warn,
                format!("the service still runs {}, not {own}", status.version),
            )
            .hint("it restarts by itself within a minute; if not, restart the machine"),
        );
    }
    if checks.is_empty() {
        checks.push(Check::new(name, Mark::Ok, own));
    }
    checks
}

fn team(status: &AgentStatus) -> Check {
    let name = "Team";
    let Some(enrollment) = &status.enrollment else {
        return Check::new(name, Mark::Fail, "this machine is not in a team")
            .hint("ask the admin for an invitation, then `banc enroll <link>`");
    };
    let text = status::team(enrollment, status);
    match enrollment.connection {
        Connection::Connected => Check::new(name, Mark::Ok, text),
        Connection::Connecting => Check::new(name, Mark::Fail, text).hint(format!(
            "check the Internet, then open {} in a browser: Banc connects again by itself",
            enrollment.server
        )),
        Connection::Revoked => Check::new(name, Mark::Fail, text)
            .hint("ask the admin for a new invitation, then `banc enroll <link>`"),
    }
}

/// Whether the link to the server is direct, and why not. Banc works through
/// the relay too: never a failure. Nothing to say to an older service.
fn direct(status: &AgentStatus) -> Option<Check> {
    let name = "Link";
    let ways = status.ways.as_ref()?;
    let way = ways.server.as_ref()?;
    if !way.relayed {
        return Some(Check::new(name, Mark::Ok, "direct to the server"));
    }
    let why = way.why.unwrap_or(Why::Unknown);
    let check = |mark| {
        let text = format!("through the relay: {}", status::reason(why));
        Check::new(name, mark, text)
    };
    Some(match why {
        Why::Off | Why::Searching => check(Mark::Skip),
        Why::BlockedHere => check(Mark::Warn)
            .hint("a firewall stops outgoing UDP; nothing has to be opened for calls from outside"),
        Why::BlockedThere => {
            check(Mark::Warn).hint("tell the admin: `banc-check-udp` on the server says more")
        }
        Why::ChangingHere | Why::ChangingThere => check(Mark::Warn).hint(SLOWER),
        Why::Unknown => {
            let mut found = check(Mark::Warn).hint(SLOWER);
            found.text.push_str(&more(ways));
            found
        }
    })
}

const SLOWER: &str = "Banc works, only slower; nothing to do on this machine";

/// What is known when both sides look fine and no direct path was found.
fn more(ways: &Ways) -> String {
    let mut text = match ways.server_outside {
        Outside::Open => {
            ". Both sides can send over UDP, but neither gets the packets of the other"
        }
        _ => ". The server does not know its own public address",
    }
    .to_owned();
    if let Some(tries) = &ways.tries {
        text.push_str(&format!(
            "; {} so far, the next one in {}",
            out::count(tries.made, "attempt"),
            status::lasting(tries.next_secs)
        ));
    }
    text
}

fn helper(facts: &Facts) -> Check {
    let name = "Icon";
    match facts.helper {
        Some(true) => Check::new(name, Mark::Ok, "the helper runs in the session of this user"),
        Some(false) => Check::new(
            name,
            Mark::Warn,
            "the helper does not run for this user: no icon, nothing automatic with Resolve",
        )
        .hint("open the Banc application, or close the session and open it again; normal for a user without a screen"),
        None => Check::new(name, Mark::Skip, "nobody can tell whether the helper runs"),
    }
}

fn disk(status: &AgentStatus) -> Check {
    let name = "Projects";
    let storage = status.inventory.storage.as_ref();
    match status.volume.state {
        VolumeState::Absent => Check::new(
            name,
            Mark::Skip,
            "no volume yet: the first synchronization creates it",
        ),
        VolumeState::Missing => {
            let disk = status.volume.disk.as_deref().unwrap_or("of the projects");
            Check::new(name, Mark::Fail, "the disk of the projects is not there")
                .hint(format!("plug in the disk \"{disk}\""))
        }
        VolumeState::Ready => match storage {
            Some(storage) if storage.available < LOW_SPACE => Check::new(
                name,
                Mark::Warn,
                format!("only {} free", size(storage.available)),
            )
            .hint("`banc free <project>` deletes here what the depot has"),
            Some(storage) => {
                Check::new(name, Mark::Ok, format!("{} free", size(storage.available)))
            }
            None => Check::new(name, Mark::Ok, "the volume is there"),
        },
        VolumeState::Unknown => Check::new(name, Mark::Skip, "the service does not say"),
    }
}

fn resolve(status: &AgentStatus) -> Check {
    let name = "Resolve";
    let report = status.packages.as_deref();
    let required = report.and_then(|report| report.resolve_required.as_deref());
    match (&status.inventory.resolve, required) {
        (None, None) => Check::new(name, Mark::Warn, "DaVinci Resolve was not found")
            .hint("install DaVinci Resolve Studio"),
        (None, Some(required)) => Check::new(name, Mark::Fail, "DaVinci Resolve was not found")
            .hint(format!("the team uses {required}: see the Banc window")),
        (Some(found), Some(required)) if report.is_some_and(|report| report.resolve_mismatch) => {
            Check::new(
                name,
                Mark::Fail,
                format!("{} is installed, the team uses {required}", found.version),
            )
            .hint("the Banc window installs the right one; projects stay closed until then")
        }
        (Some(found), _) => Check::new(name, Mark::Ok, format!("{} is installed", found.version)),
    }
}

fn packages(status: &AgentStatus) -> Vec<Check> {
    let name = "Packages";
    let Some(report) = &status.packages else {
        return vec![Check::new(
            name,
            Mark::Skip,
            "nothing received from the server yet",
        )];
    };
    if let Some(refused) = &report.refused {
        return vec![Check::new(
            name,
            Mark::Fail,
            format!("the list of the team was refused: {refused}"),
        )
        .hint("tell the admin")];
    }
    let check = |package: &PackageReport| {
        let hint = match package.state {
            PackageState::Pending => "quit Resolve: Banc installs it then",
            PackageState::Manual => "follow the steps in the Banc window",
            _ => "tell the admin; Banc tries again by itself",
        };
        let mark = match (package.required, package.state) {
            (true, PackageState::Failed) => Mark::Fail,
            _ => Mark::Warn,
        };
        Check::new(name, mark, status::package(package)).hint(hint)
    };
    let unsettled = report.packages.iter().filter(|package| {
        !matches!(
            package.state,
            PackageState::Installed | PackageState::Unavailable
        )
    });
    let checks: Vec<_> = unsettled.map(check).collect();
    if checks.is_empty() {
        return vec![Check::new(name, Mark::Ok, "nothing is missing")];
    }
    checks
}

fn library(status: &AgentStatus) -> Check {
    let (good, text) = status::library(status.tunnel);
    let name = "Library";
    match good {
        Some(true) => Check::new(name, Mark::Ok, text),
        Some(false) => Check::new(name, Mark::Fail, text)
            .hint("close a local PostgreSQL if there is one; otherwise tell the admin"),
        None => Check::new(name, Mark::Skip, text),
    }
}

fn python(facts: &Facts) -> Check {
    match &facts.python {
        Some(path) => Check::new("Python", Mark::Ok, path.display().to_string()),
        None => Check::new(
            "Python",
            Mark::Fail,
            "no Python 3: Banc cannot talk to Resolve",
        )
        .hint("install Python 3 from python.org, for every user"),
    }
}

fn update(status: &AgentStatus) -> Check {
    let text = status::update(status.update.as_ref());
    let name = "Update";
    match status.update.as_ref().map(|update| update.phase) {
        Some(UpdatePhase::Failed) => Check::new(name, Mark::Warn, text)
            .hint("`banc update` tries again; `banc logs` says more"),
        Some(UpdatePhase::Available) => {
            Check::new(name, Mark::Warn, text).hint("machines of one team should have one version")
        }
        Some(UpdatePhase::UpToDate) => Check::new(name, Mark::Ok, text),
        _ => Check::new(name, Mark::Skip, text),
    }
}

fn log_files(facts: &Facts) -> Check {
    match &facts.logs {
        Ok(()) => Check::new("Logs", Mark::Ok, "`banc logs` can read them"),
        Err(hint) => {
            Check::new("Logs", Mark::Warn, "those of the service cannot be read").hint(hint.clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use banc_proto::local::TunnelState;
    use banc_proto::machine::PersonRole;

    use super::*;
    use crate::status::tests::healthy;

    fn facts() -> Facts {
        let version = Some(banc_proto::VERSION.to_owned());
        Facts {
            own: "/opt/banc/bin/banc".into(),
            found: Some("/opt/banc/bin/banc".into()),
            installed: Some(true),
            status: Some(healthy()),
            programs: [
                (Program::Agent, version.clone()),
                (Program::Session, version),
            ],
            python: Some("/usr/bin/python3".into()),
            helper: Some(true),
            logs: Ok(()),
        }
    }

    fn mark_of(facts: &Facts, name: &str) -> Mark {
        let checks = checks(facts);
        let found = checks.iter().find(|check| check.name == name);
        found.unwrap_or_else(|| panic!("no {name}")).mark
    }

    #[test]
    fn a_healthy_machine() {
        let checks = checks(&facts());
        assert!(
            checks.iter().all(|check| check.mark == Mark::Ok),
            "{checks:#?}"
        );
        assert!(text(&checks).ends_with("All is well."));
        assert!(text(&checks).is_ascii());
    }

    type Change = fn(&mut Facts);

    #[test]
    fn each_problem_has_its_line_and_something_to_do() {
        let cases: [(&str, Mark, Change); 17] = [
            ("Command", Mark::Warn, |f| f.found = None),
            ("Command", Mark::Warn, |f| {
                f.found = Some("/usr/bin/banc".into())
            }),
            ("Service", Mark::Fail, |f| f.status = None),
            ("Service", Mark::Fail, |f| {
                f.status = None;
                f.installed = Some(false);
            }),
            ("Version", Mark::Fail, |f| f.programs[1].1 = None),
            ("Version", Mark::Fail, |f| {
                f.programs[0].1 = Some("0.0.1".to_owned())
            }),
            ("Version", Mark::Warn, |f| {
                f.status.as_mut().unwrap().version = "0.0.1".to_owned();
            }),
            ("Team", Mark::Fail, |f| {
                f.status.as_mut().unwrap().enrollment = None
            }),
            ("Team", Mark::Fail, |f| {
                let status = f.status.as_mut().unwrap();
                status.enrollment.as_mut().unwrap().connection = Connection::Connecting;
            }),
            ("Icon", Mark::Warn, |f| f.helper = Some(false)),
            ("Projects", Mark::Fail, |f| {
                f.status.as_mut().unwrap().volume.state = VolumeState::Missing;
            }),
            ("Projects", Mark::Warn, |f| {
                let status = f.status.as_mut().unwrap();
                status.inventory.storage.as_mut().unwrap().available = 1_000_000;
            }),
            ("Resolve", Mark::Fail, |f| {
                let status = f.status.as_mut().unwrap();
                status.packages.as_mut().unwrap().resolve_mismatch = true;
            }),
            ("Packages", Mark::Fail, |f| {
                let status = f.status.as_mut().unwrap();
                status.packages.as_mut().unwrap().packages[0].state = PackageState::Failed;
            }),
            ("Library", Mark::Fail, |f| {
                f.status.as_mut().unwrap().tunnel = TunnelState::PortTaken;
            }),
            ("Python", Mark::Fail, |f| f.python = None),
            ("Logs", Mark::Warn, |f| {
                f.logs = Err("sudo banc logs".to_owned())
            }),
        ];
        for (name, mark, change) in cases {
            let mut facts = facts();
            change(&mut facts);
            assert_eq!(mark_of(&facts, name), mark, "{name}");
            let checks = checks(&facts);
            let bad = checks.iter().filter(|check| check.mark != Mark::Ok);
            for check in bad {
                assert!(check.hint.is_some(), "{check:?}");
            }
        }
    }

    #[test]
    fn nothing_of_resolve_is_asked_of_a_camera_assistant() {
        let mut facts = facts();
        facts.python = None;
        let status = facts.status.as_mut().unwrap();
        status.inventory.resolve = None;
        status.tunnel = TunnelState::PortTaken;
        status.enrollment.as_mut().unwrap().person_role = PersonRole::Camera;
        let checks = checks(&facts);
        assert!(
            checks.iter().all(|check| check.mark == Mark::Ok),
            "{checks:#?}"
        );
        for name in ["Resolve", "Library", "Python"] {
            assert!(checks.iter().all(|check| check.name != name), "{name}");
        }
    }

    #[test]
    fn a_relayed_link_says_why_and_is_no_failure() {
        let link = |relayed, why| {
            let mut facts = facts();
            let way = banc_proto::direct::Way {
                relayed,
                since_secs: 60,
                latency_ms: Some(12),
                why,
            };
            facts.status.as_mut().unwrap().ways = Some(Box::new(banc_proto::local::Ways {
                server: Some(way),
                peers: Vec::new(),
                tries: Some(banc_proto::local::Tries {
                    made: 13,
                    next_secs: 600,
                }),
                server_outside: Outside::Open,
            }));
            let found = checks(&facts).into_iter().find(|c| c.name == "Link");
            found.unwrap()
        };
        assert_eq!(link(false, None).mark, Mark::Ok);
        for (why, mark) in [
            (Why::Off, Mark::Skip),
            (Why::Searching, Mark::Skip),
            (Why::BlockedHere, Mark::Warn),
            (Why::BlockedThere, Mark::Warn),
            (Why::ChangingHere, Mark::Warn),
            (Why::ChangingThere, Mark::Warn),
            (Why::Unknown, Mark::Warn),
        ] {
            let check = link(true, Some(why));
            assert_eq!(check.mark, mark, "{why:?}");
            assert!(check.text.contains(status::reason(why)), "{check:?}");
            assert_eq!(check.hint.is_some(), mark == Mark::Warn, "{check:?}");
        }

        let unknown = link(true, Some(Why::Unknown)).text;
        assert!(unknown.contains("neither gets the packets"), "{unknown}");
        assert!(
            unknown.contains("13 attempts so far, the next one in 10 min"),
            "{unknown}"
        );

        // An older service says nothing about it.
        let mut facts = facts();
        facts.status.as_mut().unwrap().ways = None;
        assert!(checks(&facts).iter().all(|check| check.name != "Link"));
    }

    #[test]
    fn a_path_is_shown_as_a_person_types_it() {
        let path = r"C:\Program Files\Banc\bin\banc.exe";
        assert_eq!(shown(Path::new(&format!(r"\\?\{path}"))), path);
        assert_eq!(shown(Path::new(path)), path);
    }

    #[test]
    fn a_depot_has_neither_resolve_nor_icon() {
        let mut facts = facts();
        facts.helper = Some(false);
        facts.python = None;
        facts.programs[1].1 = None;
        let status = facts.status.as_mut().unwrap();
        status.enrollment.as_mut().unwrap().machine_role = MachineRole::Depot;
        let checks = checks(&facts);
        assert!(
            checks.iter().all(|check| check.mark == Mark::Ok),
            "{checks:#?}"
        );
    }
}
