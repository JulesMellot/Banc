//! `banc-session library`: joins the team's shared library, once per user of
//! a workstation. The window runs it until it says `joined`, and shows what
//! remains for a person to do. The password never comes through here: the
//! window asks the agent for it.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context;
use banc_platform::logging::capture;
use banc_platform::paths::{self, Scope};
use banc_platform::{fs, volume};
use banc_proto::library;
use banc_proto::local::{AgentStatus, Creation, Request, Response, TunnelState};
use banc_resolve::bridge::{Bridge, BridgeError, Join, Joining};
use banc_resolve::preferences::{Outcome, Preferences};
use banc_resolve::script::ScriptBridge;
use serde::Serialize;
use tokio::runtime::Runtime;

use crate::{ask_agent, preferences};

/// Time given to the agent to take the events before this program ends.
const REPORT_TIME: Duration = Duration::from_secs(2);
const CONNECT_LIMIT: Duration = Duration::from_secs(5);
/// Longer than the agent takes to give up on the server.
const ANSWER_LIMIT: Duration = Duration::from_secs(20);
/// PostgreSQL's `SSLRequest`: answered with one letter, before any password.
const SSL_REQUEST: [u8; 8] = [0, 0, 0, 8, 4, 210, 22, 47];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Join(Join),
    /// A person says the library is declared, where Banc cannot see it.
    Confirm,
}

/// Where this user stands with the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum State {
    /// No library to join here.
    Off,
    /// Done, for good.
    Joined,
    ResolveClosed,
    /// Banc waits for Resolve to close, to set its preferences.
    SettingsPending,
    /// The library cannot be reached.
    Blocked {
        reason: TunnelState,
    },
    NotDeclared,
    ProjectOpen,
    ProjectNotSaved,
    NotSelected,
    /// Scripting waits for the Banc volume, whose disk a person chooses at
    /// the first synchronization.
    VolumeNeeded,
    /// Banc cannot see what Resolve does: the person says when it is done.
    Unverified {
        reason: &'static str,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Answer {
    #[serde(flatten)]
    state: State,
    /// The Banc volume was just created: Resolve's preferences can be set.
    prepared: bool,
}

pub use banc_session::presence::team_library as wanted;

/// What the decision needs from the workstation, replaced in tests.
trait Workstation {
    fn status(&mut self) -> Option<AgentStatus>;
    fn volume_exists(&mut self) -> bool;
    /// Creates the volume, unless there is a disk to choose.
    fn prepare_volume(&mut self) -> bool;
    /// Whether a PostgreSQL answers at the end of the tunnel.
    fn library_answers(&mut self) -> bool;
    /// Whether the preferences wait for Resolve to close.
    fn settings_pending(&mut self) -> bool;
    fn bridge(&mut self) -> &mut dyn Bridge;
}

/// Remembers which team's library this user joined. Resolve's own list also
/// belongs to the user.
struct Joined(PathBuf);

impl Joined {
    fn is(&self, server: &str) -> bool {
        std::fs::read_to_string(&self.0).is_ok_and(|text| text == server)
    }

    fn record(&self, server: &str) -> io::Result<()> {
        if let Some(dir) = self.0.parent() {
            std::fs::create_dir_all(dir)?;
        }
        fs::write_private(&self.0, server.as_bytes())
    }
}

/// `banc-session library`: prints the state as one line of JSON.
pub fn run(step: Step, events: capture::Receiver, socket: PathBuf) -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("starting the runtime")?;
    let joined = Joined(paths::state_dir(Scope::User)?.join("library-joined"));
    let mut here = Here {
        runtime: &runtime,
        socket: &socket,
        bridge: ScriptBridge::new()?,
    };
    let answer = take(&mut here, &joined, step);
    let line = serde_json::to_string(&answer)?;
    writeln!(io::stdout(), "{line}").context("writing the state")?;
    io::stdout().flush().context("writing the state")?;

    // `forward` only returns when the program ends.
    if !events.is_empty() {
        let _ = runtime.block_on(async {
            tokio::time::timeout(REPORT_TIME, capture::forward(events, socket)).await
        });
    }
    Ok(())
}

fn take(here: &mut impl Workstation, joined: &Joined, step: Step) -> Answer {
    let mut prepared = false;
    let state = next(here, joined, step, &mut prepared);
    Answer { state, prepared }
}

fn next(here: &mut impl Workstation, joined: &Joined, step: Step, prepared: &mut bool) -> State {
    let Some(status) = here.status().filter(preferences::wanted) else {
        return State::Off;
    };
    let Some(server) = status.enrollment.map(|enrollment| enrollment.server) else {
        return State::Off;
    };
    match status.tunnel {
        TunnelState::Off | TunnelState::Unknown => return State::Off,
        TunnelState::WaitingForResolve if status.inventory.resolve.is_none() => return State::Off,
        _ => {}
    }
    if joined.is(&server) {
        return State::Joined;
    }
    let Step::Join(how) = step else {
        return finish(joined, &server);
    };
    // Banc turns scripting on once the volume exists, which the shared
    // projects need too. Before Resolve starts, it saves a restart.
    if !here.volume_exists() {
        *prepared = here.prepare_volume();
    }
    match status.tunnel {
        TunnelState::WaitingForResolve => return State::ResolveClosed,
        reason @ (TunnelState::PortTaken | TunnelState::PortFailed) => {
            return State::Blocked { reason }
        }
        // The other failures are those of the last connection: try again.
        _ => {}
    }
    // Resolve would freeze on a library that does not answer.
    if !here.library_answers() {
        return match here.status().map(|status| status.tunnel) {
            Some(TunnelState::WaitingForResolve) => State::ResolveClosed,
            Some(TunnelState::Off) | None => State::Off,
            Some(TunnelState::Open | TunnelState::Unknown) => State::Blocked {
                reason: TunnelState::DatabaseUnreachable,
            },
            Some(reason) => State::Blocked { reason },
        };
    }
    match here.bridge().join(&wanted(), how) {
        Ok(Joining::Joined) => finish(joined, &server),
        Ok(Joining::NotDeclared) => State::NotDeclared,
        Ok(Joining::Unrecognized) => State::Unverified {
            reason: "unrecognized",
        },
        Ok(Joining::ProjectOpen) => State::ProjectOpen,
        Ok(Joining::ProjectNotSaved) => State::ProjectNotSaved,
        Ok(Joining::NotSelected) => {
            if how != Join::Look {
                tracing::warn!(name: "library_not_selected", "Resolve did not open the shared library");
            }
            State::NotSelected
        }
        Err(BridgeError::ResolveClosed) => State::ResolveClosed,
        Err(BridgeError::ScriptingDisabled) if here.settings_pending() => State::SettingsPending,
        Err(BridgeError::ScriptingDisabled) if !here.volume_exists() => State::VolumeNeeded,
        Err(error) => State::Unverified {
            reason: error.code(),
        },
    }
}

fn finish(joined: &Joined, server: &str) -> State {
    match joined.record(server) {
        Ok(()) => {
            tracing::info!(name: "library_joined", "this user joined the shared library");
        }
        // Found again, without a question, the next time the window opens.
        Err(error) => {
            tracing::warn!(name: "storage_failed", fault = "io", "remembering the library: {error}");
        }
    }
    State::Joined
}

/// This workstation.
struct Here<'a> {
    runtime: &'a Runtime,
    socket: &'a Path,
    bridge: ScriptBridge,
}

impl Workstation for Here<'_> {
    fn status(&mut self) -> Option<AgentStatus> {
        match self
            .runtime
            .block_on(ask_agent(self.socket, &Request::Status))
        {
            Some(Response::Status(status)) => Some(status),
            _ => None,
        }
    }

    fn volume_exists(&mut self) -> bool {
        volume::is_present(volume::path())
    }

    fn prepare_volume(&mut self) -> bool {
        let request = Request::PrepareVolume {
            disk: None,
            create: Creation::OnlyDisk,
        };
        let answer = self.runtime.block_on(ask_agent(self.socket, &request));
        matches!(answer, Some(Response::Volume { .. }))
    }

    fn library_answers(&mut self) -> bool {
        answers()
    }

    fn settings_pending(&mut self) -> bool {
        Preferences::new().is_ok_and(|preferences| preferences.check() == Outcome::ResolveOpen)
    }

    fn bridge(&mut self) -> &mut dyn Bridge {
        &mut self.bridge
    }
}

/// Whether a PostgreSQL answers at the end of the tunnel.
pub fn answers() -> bool {
    let address = library::ADDRESS
        .parse::<Ipv4Addr>()
        .map(|ip| SocketAddr::from((ip, library::PORT)));
    address.is_ok_and(|address| postgres_answers(address, ANSWER_LIMIT).unwrap_or(false))
}

/// Opens a connection and leaves before giving a name or a password.
fn postgres_answers(address: SocketAddr, limit: Duration) -> io::Result<bool> {
    let mut tcp = TcpStream::connect_timeout(&address, CONNECT_LIMIT)?;
    tcp.set_read_timeout(Some(limit))?;
    tcp.write_all(&SSL_REQUEST)?;
    let mut answer = [0];
    tcp.read_exact(&mut answer)?;
    Ok(matches!(&answer, b"S" | b"N"))
}

#[cfg(test)]
mod tests {
    use banc_proto::keys::{Fingerprint, SecretKey};
    use banc_proto::local::{Connection, Enrollment};
    use banc_proto::machine::{Inventory, MachineRole, PersonRole, ResolveInstall};
    use banc_resolve::bridge::{Database, DatabaseKind};
    use banc_resolve::fake::{FakeBridge, Fault};

    use super::*;

    const SERVER: &str = "https://banc.example.com";

    struct Fake {
        status: AgentStatus,
        /// The state once the library did not answer.
        after_probe: Option<TunnelState>,
        volume: bool,
        /// Several disks: a person has to choose.
        disks_to_choose: bool,
        settings_pending: bool,
        bridge: FakeBridge,
        joined: Joined,
        _dir: tempfile::TempDir,
    }

    impl Workstation for Fake {
        fn status(&mut self) -> Option<AgentStatus> {
            Some(self.status.clone())
        }
        fn volume_exists(&mut self) -> bool {
            self.volume
        }
        fn prepare_volume(&mut self) -> bool {
            self.volume = !self.disks_to_choose;
            self.volume
        }
        fn library_answers(&mut self) -> bool {
            if let Some(state) = self.after_probe {
                self.status.tunnel = state;
            }
            self.after_probe.is_none()
        }
        fn settings_pending(&mut self) -> bool {
            self.settings_pending
        }
        fn bridge(&mut self) -> &mut dyn Bridge {
            &mut self.bridge
        }
    }

    /// Resolve is open on a local library, and has never heard of ours.
    fn workstation() -> Fake {
        let dir = tempfile::tempdir().unwrap();
        let mut bridge = FakeBridge::default();
        bridge.world.database = Database {
            kind: DatabaseKind::Disk,
            name: "Local Database".to_owned(),
            address: None,
        };
        Fake {
            status: AgentStatus {
                version: "0".to_owned(),
                enrollment: Some(Enrollment {
                    server: SERVER.to_owned(),
                    machine_id: 1,
                    name: "Station".to_owned(),
                    machine_role: MachineRole::Workstation,
                    person_role: PersonRole::Editor,
                    admin_fingerprint: Fingerprint::of(&SecretKey::from_bytes(&[1; 32]).public()),
                    connection: Connection::Connected,
                }),
                inventory: Inventory {
                    resolve: Some(ResolveInstall {
                        edition: None,
                        version: "21.1".to_owned(),
                    }),
                    ..Inventory::default()
                },
                packages: None,
                update: None,
                tunnel: TunnelState::Open,
                latency_ms: None,
                ways: None,
                to_depot: None,
                volume: banc_proto::local::VolumeStatus::default(),
            },
            after_probe: None,
            volume: true,
            disks_to_choose: false,
            settings_pending: false,
            bridge,
            joined: Joined(dir.path().join("state/library-joined")),
            _dir: dir,
        }
    }

    impl Fake {
        fn step(&mut self, step: Step) -> State {
            let joined = Joined(self.joined.0.clone());
            take(self, &joined, step).state
        }
        fn look(&mut self) -> State {
            self.step(Step::Join(Join::WhenIdle))
        }
    }

    #[test]
    fn joins_once_and_never_asks_again() {
        let mut here = workstation();
        assert_eq!(here.look(), State::NotDeclared);
        here.bridge.world.other_databases.push(wanted());
        assert_eq!(here.look(), State::Joined);
        assert_eq!(here.bridge.world.database, wanted());

        // The person goes back to their own library, restarts Resolve, or
        // the network is down: Banc neither asks nor switches again.
        let calls = here.bridge.calls;
        here.bridge.world = workstation().bridge.world;
        for tunnel in [
            TunnelState::Open,
            TunnelState::WaitingForResolve,
            TunnelState::PortTaken,
            TunnelState::DatabaseUnreachable,
        ] {
            here.status.tunnel = tunnel;
            assert_eq!(here.look(), State::Joined);
        }
        assert_eq!(here.bridge.calls, calls);

        // Another team has another library.
        here.status.tunnel = TunnelState::Open;
        here.status.enrollment.as_mut().unwrap().server = "https://other.example.com".to_owned();
        assert_eq!(here.look(), State::NotDeclared);
    }

    #[test]
    fn nothing_to_join() {
        for tunnel in [TunnelState::Off, TunnelState::Unknown] {
            let mut here = workstation();
            here.status.tunnel = tunnel;
            assert_eq!(here.look(), State::Off);
            assert_eq!(here.step(Step::Confirm), State::Off);
        }
        let mut here = workstation();
        here.status.enrollment.as_mut().unwrap().machine_role = MachineRole::Depot;
        assert_eq!(here.look(), State::Off);
        let mut here = workstation();
        here.status.enrollment.as_mut().unwrap().connection = Connection::Revoked;
        assert_eq!(here.look(), State::Off);
        let mut here = workstation();
        here.status.tunnel = TunnelState::WaitingForResolve;
        here.status.inventory.resolve = None;
        assert_eq!(here.look(), State::Off);
        assert_eq!(here.bridge.calls, 0);
    }

    #[test]
    fn an_open_project_waits_for_the_person() {
        let mut here = workstation();
        here.bridge.world.other_databases.push(wanted());
        here.bridge.world.open_new("p1", "Film");
        assert_eq!(here.look(), State::ProjectOpen);
        here.bridge.world.unsaved = true;
        let agreed = Step::Join(Join::CloseProject);
        assert_eq!(here.step(agreed), State::ProjectNotSaved);
        assert_eq!(
            here.bridge.world.current_project.as_deref(),
            Some("p1"),
            "still open"
        );
        here.bridge.world.unsaved = false;
        assert_eq!(here.step(agreed), State::Joined);
    }

    #[test]
    fn what_blocks_the_way_is_said_before_resolve_is_asked() {
        for reason in [TunnelState::PortTaken, TunnelState::PortFailed] {
            let mut here = workstation();
            here.status.tunnel = reason;
            assert_eq!(here.look(), State::Blocked { reason });
            assert_eq!(here.bridge.calls, 0);
        }
        for (after, expected) in [
            (
                TunnelState::ServerUnreachable,
                State::Blocked {
                    reason: TunnelState::ServerUnreachable,
                },
            ),
            (
                TunnelState::Open,
                State::Blocked {
                    reason: TunnelState::DatabaseUnreachable,
                },
            ),
            (TunnelState::WaitingForResolve, State::ResolveClosed),
        ] {
            let mut here = workstation();
            here.after_probe = Some(after);
            assert_eq!(here.look(), expected);
            assert_eq!(here.bridge.calls, 0);
        }
        // A failure of the past does not count once the library answers.
        let mut here = workstation();
        here.status.tunnel = TunnelState::DatabaseUnreachable;
        assert_eq!(here.look(), State::NotDeclared);
    }

    #[test]
    fn a_workstation_that_never_synchronized_gets_its_volume() {
        let mut here = workstation();
        here.volume = false;
        here.status.tunnel = TunnelState::WaitingForResolve;
        let joined = Joined(here.joined.0.clone());
        let how = Step::Join(Join::WhenIdle);
        let answer = take(&mut here, &joined, how);
        assert_eq!(
            (answer.state, answer.prepared),
            (State::ResolveClosed, true)
        );
        assert!(!take(&mut here, &joined, how).prepared);

        here.status.tunnel = TunnelState::Open;
        here.bridge.world.fault = Some(Fault::ScriptingDisabled);
        here.settings_pending = true;
        assert_eq!(here.look(), State::SettingsPending);
    }

    #[test]
    fn joining_the_library_chooses_no_disk() {
        let mut here = workstation();
        here.volume = false;
        here.disks_to_choose = true;
        here.bridge.world.fault = Some(Fault::ScriptingDisabled);
        let joined = Joined(here.joined.0.clone());
        let answer = take(&mut here, &joined, Step::Join(Join::WhenIdle));
        assert_eq!(
            (answer.state, answer.prepared),
            (State::VolumeNeeded, false)
        );
        // Scripting may be on already: then nothing waits for the disk.
        here.bridge.world.fault = None;
        assert_eq!(here.look(), State::NotDeclared);
    }

    #[test]
    fn the_person_answers_where_banc_cannot_see() {
        for (fault, reason) in [
            (Fault::ScriptingDisabled, "scripting_disabled"),
            (Fault::PythonMissing, "python_missing"),
            (Fault::Hangs, "timed_out"),
        ] {
            let mut here = workstation();
            here.bridge.world.fault = Some(fault);
            assert_eq!(here.look(), State::Unverified { reason });
            assert_eq!(here.step(Step::Confirm), State::Joined);
            assert_eq!(here.look(), State::Joined);
        }
        let mut here = workstation();
        here.bridge.world.dialog = true;
        let reason = "dialog_open";
        assert_eq!(here.look(), State::Unverified { reason });
        let mut here = workstation();
        here.bridge.world.other_databases.push(Database {
            address: None,
            ..wanted()
        });
        let reason = "unrecognized";
        assert_eq!(here.look(), State::Unverified { reason });
    }

    #[test]
    fn json_for_the_window() {
        let answer = Answer {
            state: State::Blocked {
                reason: TunnelState::PortTaken,
            },
            prepared: false,
        };
        assert_eq!(
            serde_json::to_string(&answer).unwrap(),
            r#"{"state":"blocked","reason":"port_taken","prepared":false}"#
        );
    }

    #[test]
    fn only_a_postgresql_answers() {
        let limit = Duration::from_millis(500);
        for (reply, expected) in [
            (Some(&b"N"[..]), Some(true)),
            (Some(b"S"), Some(true)),
            (Some(b"HTTP/1.1 400"), Some(false)),
            (None, None),
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (mut tcp, _) = listener.accept().unwrap();
                let mut request = [0; 8];
                tcp.read_exact(&mut request).unwrap();
                if let Some(reply) = reply {
                    tcp.write_all(reply).unwrap();
                }
                request
            });
            assert_eq!(postgres_answers(address, limit).ok(), expected);
            assert_eq!(server.join().unwrap(), SSL_REQUEST);
        }
    }
}
