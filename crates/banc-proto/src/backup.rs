//! The server's backups, from the server to the depot.
//!
//! The server says that one waits ([`crate::control::ServerMessage::BackupReady`]).
//! The depot asks which one, fetches it with
//! [`crate::packages::Request::Backup`], and says what became of it. A server
//! that knows all this says so in its welcome: a depot asks nothing of an
//! older one.

use serde::{Deserialize, Serialize};

use crate::hash::Hash;

/// Largest backup a depot accepts.
pub const MAX_SIZE: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// The latest backup, unless this depot already confirmed it.
    Latest,
    /// It is written, synced, and was read again from the disk.
    Stored { hash: Hash },
    /// This depot does not want it.
    Refused { hash: Hash, reason: Refusal },
    /// It was stored, and is damaged now.
    Lost { hash: Hash },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    Latest { offer: Option<Offer> },
    Ok,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub hash: Hash,
    pub size: u64,
}

/// Why a depot keeps its old backups and not the new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// Not sealed the way Banc does it.
    NotABackup,
    TooLarge,
    /// Too many in one day.
    TooMany,
    NoSpace,
    /// From a later version of Banc.
    #[serde(other)]
    Unknown,
}
