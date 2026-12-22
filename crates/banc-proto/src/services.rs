//! One request and one reply per additional bidirectional control stream.
//! Independent of the long-lived stream, including its heartbeat and notices.

use std::net::SocketAddr;

use serde::{Deserialize, Serialize};

use crate::diagnostics::Event;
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
    Diagnostics {
        events: Vec<Event>,
    },
    Ready {
        addresses: Vec<SocketAddr>,
    },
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
    Missing {
        after: i64,
    },
    Project {
        request: crate::project::Request,
    },
    /// A person declares the shared library in Resolve. Never for a depot.
    LibraryPassword,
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
    Ok,
    Refused,
    Retry,
    Sources { size: u64, peers: Vec<Source> },
    Missing { files: Vec<(i64, Hash)> },
    Project { reply: crate::project::Reply },
    LibraryPassword { password: crate::library::Password },
}
