//! What Banc needs in Resolve's preferences, set by the session helper: the
//! files belong to the user. Once after the helper starts, and with
//! `banc-session preferences`, which the window runs.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use banc_platform::logging::capture;
use banc_proto::local::{AgentStatus, Connection, TunnelState};
use banc_proto::machine::MachineRole;
use banc_resolve::preferences::{Outcome, Preferences};

/// Time given to the agent to take the events before this program ends.
const REPORT_TIME: Duration = Duration::from_secs(2);

/// Whether someone edits on this machine for a team.
pub fn wanted(status: &AgentStatus) -> bool {
    status.enrollment.as_ref().is_some_and(|enrollment| {
        enrollment.connection != Connection::Revoked
            && enrollment.machine_role != MachineRole::Depot
    })
}

/// When the running helper checks the preferences: once at first, after a
/// change of the version of Resolve, and when the new one is first opened. It
/// may write another format when it closes, and [`start`] waits for that.
#[derive(Debug, Default)]
pub struct Checks {
    /// The version seen last, `None` before the first look.
    version: Option<Option<String>>,
    first_use: bool,
}

impl Checks {
    pub fn is_due(&mut self, status: &AgentStatus) -> bool {
        let version = status.inventory.resolve.as_ref();
        let version = Some(version.map(|resolve| resolve.version.clone()));
        let open = matches!(
            status.tunnel,
            TunnelState::Open
                | TunnelState::ServerUnreachable
                | TunnelState::DatabaseUnreachable
                | TunnelState::Held
        );
        let before = std::mem::replace(&mut self.version, version.clone());
        if before != version {
            self.first_use = before.is_some() && !open;
            return true;
        }
        let due = self.first_use && open;
        self.first_use &= !open;
        due
    }
}

/// In the running helper, on a thread that ends when there is nothing left
/// to write.
pub fn start() {
    let work = || match Preferences::new() {
        Ok(preferences) => preferences.check_and_wait(log),
        Err(error) => {
            tracing::warn!(name: "resolve_preferences_manual", fault = "io", "Resolve preferences: {error}");
        }
    };
    if let Err(error) = std::thread::Builder::new()
        .name("preferences".into())
        .spawn(work)
    {
        tracing::warn!(name: "resolve_preferences_manual", fault = "io", "Resolve preferences: {error}");
    }
}

/// `banc-session preferences`: prints the state as one line of JSON, at
/// once. If Resolve is open, the program then stays until it closes.
pub fn run(confirm: bool, events: capture::Receiver, socket: PathBuf) -> anyhow::Result<()> {
    let preferences = Preferences::new()?;
    if confirm {
        let outcome = preferences.confirm().context("keeping the confirmation")?;
        return print(&outcome);
    }
    let mut printed = Ok(());
    let mut first = true;
    preferences.check_and_wait(|outcome| {
        log(outcome);
        // Nobody reads what comes after the wait.
        if std::mem::take(&mut first) {
            printed = print(outcome);
        }
    });
    printed?;

    // `forward` only returns when the program ends.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the runtime")?;
    let _ = runtime.block_on(async {
        tokio::time::timeout(REPORT_TIME, capture::forward(events, socket)).await
    });
    Ok(())
}

fn print(outcome: &Outcome) -> anyhow::Result<()> {
    let line = serde_json::to_string(outcome)?;
    let mut stdout = std::io::stdout();
    writeln!(stdout, "{line}").context("writing the state")?;
    stdout.flush().context("writing the state")
}

fn log(outcome: &Outcome) {
    match outcome {
        Outcome::Ready { changed: true } => {
            tracing::info!(name: "resolve_preferences_written", "Banc volume and scripting set in Resolve's preferences");
        }
        Outcome::ResolveOpen => {
            tracing::info!(name: "resolve_preferences_waiting", "Resolve's preferences wait for Resolve to close");
        }
        Outcome::Manual { reason, detail, .. } => {
            tracing::warn!(name: "resolve_preferences_manual", fault = reason.code(), "Resolve's preferences left as they are: {detail}");
        }
        Outcome::Ready { changed: false }
        | Outcome::VolumeMissing
        | Outcome::ResolveMissing
        | Outcome::NeverStarted
        | Outcome::Confirmed => {}
    }
}

#[cfg(test)]
mod tests {
    use banc_proto::keys::{Fingerprint, SecretKey};
    use banc_proto::local::Enrollment;
    use banc_proto::machine::{Inventory, PersonRole, ResolveInstall};

    use super::*;

    #[test]
    fn checked_again_after_a_change_of_version_and_its_first_use() {
        let mut checks = Checks::default();
        let mut status = status();
        let mut look = |version: &str, tunnel| {
            status.tunnel = tunnel;
            status.inventory.resolve = Some(ResolveInstall {
                edition: None,
                version: version.to_owned(),
            });
            checks.is_due(&status)
        };
        assert!(look("21.1", TunnelState::WaitingForResolve), "at the start");
        assert!(!look("21.1", TunnelState::WaitingForResolve));
        assert!(!look("21.1", TunnelState::Open), "the same version");
        assert!(look("21.2", TunnelState::WaitingForResolve), "installed");
        assert!(!look("21.2", TunnelState::WaitingForResolve));
        assert!(look("21.2", TunnelState::Open), "opened for the first time");
        assert!(!look("21.2", TunnelState::Open));
        assert!(!look("21.2", TunnelState::WaitingForResolve));
        assert!(!look("21.2", TunnelState::Open));
        assert!(look("21.3", TunnelState::Open), "waits for it to close");
        assert!(!look("21.3", TunnelState::Open));
    }

    fn status() -> AgentStatus {
        AgentStatus {
            version: "0".to_owned(),
            enrollment: None,
            inventory: Inventory::default(),
            packages: None,
            update: None,
            tunnel: banc_proto::local::TunnelState::default(),
            latency_ms: None,
            ways: None,
            to_depot: None,
            volume: banc_proto::local::VolumeStatus::default(),
        }
    }

    #[test]
    fn only_for_the_workstation_of_a_team() {
        let mut status = status();
        assert!(!wanted(&status));
        for (machine_role, connection, expected) in [
            (MachineRole::Workstation, Connection::Connected, true),
            (MachineRole::Workstation, Connection::Connecting, true),
            (MachineRole::Workstation, Connection::Revoked, false),
            (MachineRole::Depot, Connection::Connected, false),
        ] {
            status.enrollment = Some(Enrollment {
                server: "https://banc.example.com".to_owned(),
                machine_id: 1,
                name: "Station".to_owned(),
                machine_role,
                person_role: PersonRole::Editor,
                admin_fingerprint: Fingerprint::of(&SecretKey::from_bytes(&[1; 32]).public()),
                connection,
            });
            assert_eq!(wanted(&status), expected);
        }
    }
}
