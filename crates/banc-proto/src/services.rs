//! One request and one reply per additional bidirectional control stream.
//! Independent of the long-lived stream, including its heartbeat and notices.

use std::net::SocketAddr;

use serde::{Deserialize, Serialize};

use crate::diagnostics::Event;
use crate::direct::Outside;
use crate::hash::Hash;
use crate::keys::PublicKey;
use crate::machine::MachineRole;

/// Defensive bound before constructing a range tree or reserving disk space.
pub const MAX_SIZE: u64 = 16 * 1024 * 1024 * 1024 * 1024;
pub const MAX_ADDRS: usize = 8;
pub const PAGE: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    DepotUpdate {
        report: Option<DepotReport>,
    },
    Diagnostics {
        events: Vec<Event>,
    },
    /// Where the other machines may call this one, first at the connection,
    /// then each time it changes.
    Ready {
        addresses: Vec<SocketAddr>,
        #[serde(default)]
        outside: Outside,
    },
    /// This machine just said where it is, for a direct link: the server may
    /// show its own address for a moment. An older one refuses, and the link
    /// stays as it is.
    Calling,
    Announce {
        hash: Hash,
        size: u64,
    },
    Withdraw {
        hash: Hash,
    },
    Sources {
        hash: Hash,
    },
    Authorize {
        peer: PublicKey,
        hash: Hash,
    },
    /// For a depot: what it does not have yet, in the order of the catalog.
    Missing {
        after: i64,
        /// Only the proxies and the media files of a project. An older server
        /// answers with everything, and does not say
        /// [`Reply::Missing::light`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        light: bool,
    },
    Project {
        request: crate::project::Request,
    },
    /// A person declares the shared library in Resolve. Never for a depot.
    LibraryPassword,
    /// Every other machine that says it holds a content, connected or not:
    /// to ask them for a proof, or tell a person which one to switch on.
    Holders {
        hash: Hash,
    },
    /// This machine is about to delete its file, at this path and revision.
    /// `witnesses` just proved to it that they hold the content. The server
    /// withdraws this machine's copy in the same transaction as it checks
    /// that theirs still count, so that two machines never rely on each
    /// other. Answered with [`Reply::Ok`], or [`Reply::Refused`] if nothing
    /// changed.
    Release {
        project: i64,
        path: String,
        revision: u32,
        hash: Hash,
        witnesses: Vec<PublicKey>,
    },
    /// The queue of renders. An older server closes the stream without a
    /// reply.
    Render {
        request: crate::render::Request,
    },
    /// The backups of the server. For a depot only.
    Backup {
        request: crate::backup::Request,
    },
    /// Files read again whole and found intact, with the date, at most
    /// [`PAGE`] of them. For a depot only.
    Checked {
        files: Vec<(Hash, i64)>,
    },
    /// The copy this machine has just withdrawn is damaged. For a depot only.
    Damaged {
        hash: Hash,
    },
    /// The files of this machine that the cache of the server would take,
    /// after this position. An older server closes the stream without a
    /// reply, here and below.
    ToCache {
        after: i64,
    },
    /// What is left to send before this machine can be turned off.
    HandOver,
    /// Bytes received from other machines, [`crate::cache::TRAFFIC_BATCH`]
    /// files at most.
    Traffic {
        entries: Vec<crate::cache::Traffic>,
    },
    /// The deletions that the admin signed. For a depot only.
    Erase {
        request: crate::erase::Request,
    },
    /// The news of this machine after this one, the oldest first. An older
    /// server closes the stream without a reply.
    News {
        after: i64,
    },
    /// The machines whose Resolve this one may have to reach. Never for a
    /// depot. An older server closes the stream without a reply.
    Collaborators {
        /// The Resolve of this machine listens, but not on the ports where
        /// the others look for it.
        elsewhere: bool,
    },
}

/// Most machines in a [`Reply::Holders`] and in a [`Request::Release`].
pub const MAX_HOLDERS: usize = 32;

/// A machine that says it holds a content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    pub key: PublicKey,
    pub role: MachineRole,
    /// As a person knows it.
    pub name: String,
    /// `None`: not connected.
    pub addresses: Option<Vec<SocketAddr>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    pub key: PublicKey,
    pub role: MachineRole,
    pub addresses: Vec<SocketAddr>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    DepotUpdate {
        job: Option<DepotJob>,
    },
    Ok,
    Refused,
    Retry,
    Sources {
        size: u64,
        peers: Vec<Source>,
        /// The server gives this file too, from its cache. Not a machine of
        /// the team, hence never among the `peers`: nothing may take it for
        /// a copy.
        #[serde(default)]
        cached: bool,
    },
    Missing {
        files: Vec<(i64, Hash)>,
        /// Only light files were asked, and only those are there.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        light: bool,
    },
    Project {
        reply: crate::project::Reply,
    },
    LibraryPassword {
        password: crate::library::Password,
    },
    Holders {
        size: u64,
        holders: Vec<Holder>,
    },
    Render {
        reply: crate::render::Reply,
    },
    ToCache {
        /// Whether the server has a cache.
        open: bool,
        files: Vec<(i64, Hash, u64)>,
        /// Where to go on, `None` at the end.
        next: Option<i64>,
        /// The connected depots: one that answers directly needs no cache.
        depots: Vec<Source>,
    },
    HandOver {
        standing: crate::cache::HandOver,
    },
    Backup {
        reply: crate::backup::Reply,
    },
    Erase {
        reply: crate::erase::Reply,
    },
    News {
        /// Up to where the server looked, even if nothing is left to tell.
        latest: i64,
        news: Vec<crate::news::News>,
    },
    Collaborators {
        team: crate::collaborators::Team,
    },
}

/// A server can select a version, never a URL, executable or command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DepotJob {
    pub id: i64,
    pub target: crate::update::Version,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct DepotReport {
    pub job: DepotJob,
    pub phase: DepotPhase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DepotPhase {
    Downloading,
    Waiting,
    Restarting,
    Installed,
    Failed,
    RolledBack,
}
