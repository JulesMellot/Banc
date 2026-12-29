//! Local messages between the interface (window, tray icon, command line)
//! and the agent, over the agent's local socket (named pipe on Windows).
//!
//! Same framing as the control channel: `control::write_frame` and
//! `control::read_frame`. One request, one response, per connection.
//!
//! Nothing here runs a command on the workstation: the requests are the
//! enrollment, which only works on a machine without a team, reading the
//! status, a person saying a manual package is done, and asking the agent to
//! look for a new version or to install it, which it only does if the
//! release key signed it. Resolve's installer is the one of the signed
//! manifest.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::direct::{Outside, Way};
use crate::keys::{Fingerprint, PublicKey};
use crate::machine::{person, Inventory, MachineRole, PersonRole};
use crate::packages::WorkstationReport;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Status,
    /// Join a team. Refused while the machine belongs to one: it must have
    /// never joined, or have been revoked by the server.
    Enroll {
        invite: InviteInput,
        /// Name shown in the admin. Default: the computer name.
        name: Option<String>,
    },
    /// A person followed the instructions of a manual package.
    ConfirmManual {
        id: String,
    },
    /// Look for a new version now.
    CheckUpdate,
    /// A person agreed to the new version: install the latest one, even if
    /// it failed here before.
    InstallUpdate,
    /// Local helpers only send typed diagnostics. The agent assigns identity.
    Diagnostics {
        events: Vec<crate::diagnostics::Event>,
    },
    /// A file stream follows, for a file outside the Banc volume. No path
    /// crosses the privilege boundary.
    Publish {
        hash: crate::hash::Hash,
        size: u64,
    },
    Fetch {
        hash: crate::hash::Hash,
        /// A proxy or a media file: it does not wait behind the rushes. An
        /// older agent does not know.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        first: bool,
    },
    /// Passed on to the server, as this machine.
    Project {
        request: crate::project::Request,
    },
    /// The Banc volume of this machine, created if it never had one. Answers
    /// with its path. The caller names a disk at most, never a path. A volume
    /// that exists stays where it is, and one whose disk is unplugged is an
    /// error, whatever is asked.
    PrepareVolume {
        /// [`Disk::id`], from [`Request::Disks`]. Without it, the preferred
        /// disk.
        #[serde(default)]
        disk: Option<String>,
        #[serde(default)]
        create: Creation,
    },
    /// Holds a file of the volume in place, without a copy, and announces it
    /// to the team. The service opens it itself, only under the volume, and
    /// checks that it has this content. Giving the hash proves that the
    /// caller could read the file.
    Register {
        file: PlacedFile,
        size: u64,
        /// The content this path had before: the service withdraws it if it
        /// is nowhere else.
        #[serde(default)]
        replaces: Option<crate::hash::Hash>,
    },
    /// How the service holds these contents, [`HELD_PAGE`] at most.
    Held {
        hashes: Vec<crate::hash::Hash>,
    },
    /// A file held in place is about to be replaced by a newer revision:
    /// makes sure that its content stays on the depot or in a copy here.
    KeepRevision {
        hash: crate::hash::Hash,
    },
    /// Asked to the server each time, never kept by the agent. A person needs
    /// it once, to declare the shared library in Resolve.
    LibraryPassword,
    /// Waits for the next change made to a project by another machine.
    /// Answered after [`WAIT_LIMIT`] at the latest, with no project. Without
    /// `after`, answered at once with the present position.
    NextChange {
        #[serde(default)]
        after: Option<Position>,
    },
    /// Waits until this machine should offer itself for a render, with
    /// [`Request::Render`]. Works like [`Request::NextChange`]: the answer
    /// names no project, and an empty list says that nothing happened.
    NextRender {
        #[serde(default)]
        after: Option<Position>,
    },
    /// Waits until this machine may have news. Works like
    /// [`Request::NextRender`].
    NextNews {
        #[serde(default)]
        after: Option<Position>,
    },
    /// The news that the server keeps for this machine, after this one.
    News {
        after: i64,
    },
    /// Whether the depot holds these contents at this very moment. It is
    /// asked for a proof: what the server believes is not enough to format a
    /// card. [`DEPOT_PAGE`] files at most. Answers after `wait_ms`, or
    /// [`DEPOT_WAIT`], with what is known by then.
    AtDepot {
        files: Vec<Content>,
        wait_ms: u64,
    },
    /// The disks where the Banc volume can be created. None once it exists.
    Disks,
    /// Whether this machine could delete these files: a depot is asked for
    /// a proof that it holds each one. [`RELEASE_PAGE`] files at
    /// most. Only looks: [`Request::Release`] asks again.
    CanRelease {
        files: Vec<ReleaseCheck>,
        wait_ms: u64,
    },
    /// The caller is about to delete this file of the volume. If a depot
    /// proves at this moment that it holds the same content, the service stops serving it, drops any private copy of this content, and
    /// has the server withdraw it. It deletes nothing from the volume.
    /// Answered with one [`Standing`]: anything but [`Standing::Safe`] means
    /// that the file must stay.
    Release {
        file: PlacedFile,
        size: u64,
        /// The project's number, and the current revision of the path.
        project: i64,
        revision: u32,
        /// Of the project: whether the file is an original follows from it.
        #[serde(default)]
        layout: crate::folders::Layout,
    },
    /// Resolve renders: this workstation sends no file to the others for
    /// this long, [`BUSY_LIMIT`] at most. Said again as long as it lasts, so
    /// that it ends by itself if the caller does. 0 ends it at once. A depot
    /// does not listen. Any local user may say it, hence nothing more than
    /// that.
    Busy {
        seconds: u32,
    },
    /// The queue of renders, passed on to the server as this machine. The
    /// service checks the owner's permission on the way: a render for someone
    /// else never reaches the caller without it.
    Render {
        request: crate::render::Request,
    },
    /// Whether this machine renders for the others. With `allow`, a person
    /// at this machine just decided it. Kept here, and nothing the server
    /// says can change it.
    RenderConsent {
        #[serde(default)]
        allow: Option<bool>,
    },
    /// A person wants the version of Resolve that the signed manifest asks
    /// for, once Resolve is closed. After a failure, tries again. The caller
    /// says nothing of what is installed.
    InstallResolve,
    /// Checks the installer again and answers with its place, for a person
    /// to open it. Only after the silent installation failed.
    ResolveInstaller,
    /// How the sending of proxies and media to the cache of the server goes.
    /// With `start`, begins it unless it runs: files the depot cannot fetch
    /// from here directly, or everything if this workstation is about to be
    /// turned off.
    FillCache {
        #[serde(default)]
        start: Option<CacheFill>,
    },
    /// What is left to send before this workstation can be turned off.
    HandOver,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheFill {
    /// Only if no depot answers directly.
    IfNeeded,
    /// A person is about to turn this workstation off.
    Everything,
}

/// Longest time for which one [`Request::Busy`] counts.
pub const BUSY_LIMIT: Duration = Duration::from_secs(180);

/// Most files in a [`Request::CanRelease`].
pub const RELEASE_PAGE: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseCheck {
    pub content: Content,
    /// Kept for older agents, which wanted another copy besides that of a
    /// depot. The depot alone is enough now.
    pub original: bool,
}

/// What the other copies of a file are worth at this moment.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Standing {
    /// A depot proved that it holds it.
    Safe {
        /// No other machine proved that it has it, or none was asked: once
        /// this copy is gone, that of the depot may be the only one.
        #[serde(default)]
        alone: bool,
    },
    /// No depot has it.
    NoDepot,
    /// This depot should have it, and does not answer.
    DepotSilent { machine: String },
    /// The proofs were good, but the server refused: another machine gave up
    /// its copy, or the file changed for the team.
    Contested,
    /// Nobody could tell: no connection, not enough time, or an older
    /// server. Never a reason to delete.
    #[default]
    #[serde(other)]
    Unknown,
}

/// When a [`Request::PrepareVolume`] without a disk may create the volume.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Creation {
    /// On the preferred disk. What an older caller asks.
    #[default]
    Preferred,
    /// Only if there is a single disk, so nothing for a person to choose.
    OnlyDisk,
    /// Nobody is there to choose.
    Never,
}

/// A disk that can hold the Banc volume.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disk {
    /// The same after a restart or on another port. Means nothing outside
    /// the agent.
    pub id: String,
    /// As a person knows it.
    pub name: String,
    pub free: u64,
    pub total: u64,
    pub internal: bool,
}

/// Where the Banc volume of this machine stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VolumeState {
    /// Never created.
    Absent,
    Ready,
    /// Its disk is not connected.
    Missing,
    /// From an older or a newer agent.
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeStatus {
    pub state: VolumeState,
    /// The name of its disk, when Banc knows it.
    #[serde(default)]
    pub disk: Option<String>,
}

/// Most files in a [`Request::AtDepot`]. They fit in one frame.
pub const DEPOT_PAGE: usize = 256;

/// Longest wait of a [`Request::AtDepot`].
pub const DEPOT_WAIT: Duration = Duration::from_secs(30);

/// A content, by its hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Content {
    pub hash: crate::hash::Hash,
    pub size: u64,
}

/// Longest wait of a [`Request::NextChange`].
pub const WAIT_LIMIT: Duration = Duration::from_secs(300);

/// Up to where a caller of [`Request::NextChange`] knows the changes, so
/// that none is lost between two requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    /// Tells apart two runs of the agent.
    pub run: u64,
    pub change: u64,
}

/// Most hashes in a [`Request::Held`].
pub const HELD_PAGE: usize = 512;

/// A file of the Banc volume. Never an absolute path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedFile {
    pub project: String,
    /// See [`crate::project::valid_path`].
    pub path: String,
    pub hash: crate::hash::Hash,
}

/// How the service answered a [`Request::Register`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Registration {
    InPlace,
    /// The file has another content than the one given.
    Different,
    /// Not a file the service opens: a link, another volume. The content
    /// can still be handed over with [`Request::Publish`].
    Refused {
        reason: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Holding {
    /// In a file of the volume only.
    InPlace,
    /// In a private copy of the service.
    Copy,
    Missing,
}

/// What the user gave: a clicked link, or the server address and the key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InviteInput {
    Link { link: String },
    Key { server: String, key: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Status(AgentStatus),
    Error {
        code: String,
        message: String,
    },
    Project {
        reply: crate::project::Reply,
    },
    Volume {
        path: std::path::PathBuf,
    },
    Registered {
        registration: Registration,
    },
    /// In the order of the request.
    Held {
        holdings: Vec<Holding>,
    },
    RevisionKept,
    Changes {
        position: Position,
        /// `None`: any project may have changed, the agent was not connected
        /// all the time.
        projects: Option<Vec<i64>>,
    },
    LibraryPassword {
        password: crate::library::Password,
    },
    /// In the order of the request. `None`: nobody could tell in time.
    AtDepot {
        held: Vec<Option<bool>>,
    },
    Disks {
        volume: VolumeState,
        disks: Vec<Disk>,
        /// [`Disk::id`] of the one Banc would take.
        preferred: Option<String>,
    },
    /// In the order of the request.
    Standings {
        standings: Vec<Standing>,
    },
    BusyNoted,
    Render {
        reply: crate::render::Reply,
    },
    RenderConsent {
        allowed: bool,
    },
    ResolveInstaller {
        path: std::path::PathBuf,
    },
    FillCache {
        fill: crate::cache::Fill,
    },
    HandOver {
        standing: crate::cache::HandOver,
    },
    News {
        latest: i64,
        news: Vec<crate::news::News>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStatus {
    pub version: String,
    /// `None`: the machine has not joined a team yet.
    pub enrollment: Option<Enrollment>,
    pub inventory: Inventory,
    /// Where the workstation stands against the team's manifest.
    #[serde(default)]
    pub packages: Option<Box<WorkstationReport>>,
    /// Where the automatic update stands. `None`: this build does not update
    /// itself.
    #[serde(default)]
    pub update: Option<UpdateStatus>,
    /// Where the way to the shared library stands.
    #[serde(default)]
    pub tunnel: TunnelState,
    /// Round trip to the server, in milliseconds, as the open connection
    /// measures it. `None`: not connected, or an older agent.
    #[serde(default)]
    pub latency_ms: Option<u32>,
    /// How the open links travel now. `None`: an older agent.
    #[serde(default)]
    pub ways: Option<Box<Ways>>,
    /// What the depots take from this machine now, in bytes per second.
    /// `None`: not in a team, or an older agent.
    #[serde(default)]
    pub to_depot: Option<u64>,
    #[serde(default)]
    pub volume: VolumeStatus,
}

/// The open links of a machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ways {
    /// `None`: not connected.
    pub server: Option<Way>,
    pub peers: Vec<PeerWay>,
    /// The tries for a direct path, while a link is relayed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tries: Option<Tries>,
    /// What the server knows of its own way out.
    #[serde(default)]
    pub server_outside: Outside,
}

/// The tries for a direct path since the last thing that gave hope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tries {
    pub made: usize,
    pub next_secs: u64,
}

/// An open link to another machine of the team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerWay {
    pub key: PublicKey,
    /// Its name in the team. `None`: this machine was not told.
    pub name: Option<String>,
    pub purpose: Purpose,
    #[serde(flatten)]
    pub way: Way,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// Between the Resolves of two workstations.
    Collaboration,
    Files,
    #[serde(other)]
    Unknown,
}

/// The tunnel to the team's PostgreSQL.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelState {
    /// The server has no database, or this machine does not run Resolve.
    #[default]
    Off,
    /// Closed because Resolve is.
    WaitingForResolve,
    /// The local port is open. Nothing failed since.
    Open,
    /// Another program holds the local port.
    PortTaken,
    /// The local port could not be opened, for another reason.
    PortFailed,
    /// The port is open, but the server does not answer.
    ServerUnreachable,
    /// The port is open, but the server cannot reach its database.
    DatabaseUnreachable,
    /// The library is kept closed while the team changes its version of
    /// Resolve, or this one is not the version of the library.
    Held,
    /// From a newer agent.
    #[serde(other)]
    Unknown,
}

/// What the automatic update is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePhase {
    /// No check has finished since the agent started.
    #[default]
    Pending,
    Checking,
    UpToDate,
    /// A new version waits for a person to agree.
    Available,
    Downloading,
    WaitingForResolve,
    Installing,
    Failed,
    /// From a newer agent. Without it, a window left open during an update
    /// could not read the status at all.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateStatus {
    pub phase: UpdatePhase,
    /// The version available, being installed, or the one that failed.
    pub version: Option<String>,
    /// Why the last attempt failed.
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enrollment {
    pub server: String,
    pub machine_id: i64,
    pub name: String,
    pub machine_role: MachineRole,
    #[serde(flatten, with = "person")]
    pub person_role: PersonRole,
    pub admin_fingerprint: Fingerprint,
    pub connection: Connection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Connection {
    Connecting,
    Connected,
    /// The server no longer knows this machine: the admin revoked it.
    Revoked,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shape() {
        let request = Request::Enroll {
            invite: InviteInput::Key {
                server: "https://banc.example.com".to_owned(),
                key: "abc-def".to_owned(),
            },
            name: None,
        };
        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["type"], "enroll");
        assert_eq!(json["invite"]["kind"], "key");
        assert_eq!(serde_json::from_value::<Request>(json).unwrap(), request);

        assert_eq!(
            serde_json::to_value(Request::CheckUpdate).unwrap()["type"],
            "check_update"
        );
        assert_eq!(
            serde_json::to_value(UpdatePhase::WaitingForResolve).unwrap(),
            "waiting_for_resolve"
        );
        assert_eq!(
            serde_json::to_value(Request::InstallUpdate).unwrap()["type"],
            "install_update"
        );
        assert_eq!(
            serde_json::from_value::<UpdatePhase>("invented_later".into()).unwrap(),
            UpdatePhase::Unknown
        );
        assert_eq!(
            serde_json::to_value(TunnelState::WaitingForResolve).unwrap(),
            "waiting_for_resolve"
        );
        assert_eq!(
            serde_json::from_value::<TunnelState>("invented_later".into()).unwrap(),
            TunnelState::Unknown
        );

        let register = Request::Register {
            file: PlacedFile {
                project: "Film".to_owned(),
                path: "Audio/a.wav".to_owned(),
                hash: crate::hash::Hash::of(b"a"),
            },
            size: 1,
            replaces: None,
        };
        let json = serde_json::to_value(&register).unwrap();
        assert_eq!(json["type"], "register");
        assert_eq!(json["file"]["project"], "Film");
        assert_eq!(serde_json::from_value::<Request>(json).unwrap(), register);

        let error = Response::Error {
            code: "already_enrolled".to_owned(),
            message: "x".to_owned(),
        };
        let json = serde_json::to_value(&error).unwrap();
        assert_eq!(json["type"], "error");
    }

    #[test]
    fn an_older_window_asks_for_the_volume_without_a_disk() {
        let old = serde_json::json!({ "type": "prepare_volume" });
        assert_eq!(
            serde_json::from_value::<Request>(old).unwrap(),
            Request::PrepareVolume {
                disk: None,
                create: Creation::Preferred,
            }
        );
        assert_eq!(
            serde_json::from_value::<VolumeState>("invented_later".into()).unwrap(),
            VolumeState::Unknown
        );
    }

    #[test]
    fn a_full_page_of_hashes_fits_in_a_frame() {
        let request = Request::Held {
            hashes: vec![crate::hash::Hash::of(b"x"); HELD_PAGE],
        };
        assert!(serde_json::to_vec(&request).unwrap().len() < 60 * 1024);
    }
}
