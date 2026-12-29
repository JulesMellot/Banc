//! The files the VPS keeps until the depot has them.
//!
//! A workstation offers a file on a connection of its own ([`ALPN`]), one
//! per stream: an [`Offer`], then the server's [`Verdict`]. When accepted,
//! the server asks for the ranges it lacks as any receiver does
//! (`banc_blobs::transfer`), and ends with [`Verdict::Stored`]. The server
//! decides alone what may enter. The files leave the cache like those of any
//! machine, over the protocol of the file transfers.
//!
//! The cache is not a copy: nothing here may count as a proof that a file is
//! safe.

use serde::{Deserialize, Serialize};

use crate::hash::Hash;

/// iroh protocol identifier of the offers.
pub const ALPN: &[u8] = b"banc/cache/1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub hash: Hash,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Verdict {
    /// The server asks for the content next.
    Accepted,
    /// The cache holds the whole file, verified.
    Stored,
    /// The admin gave the cache no space.
    Off,
    /// A rush, an export, a file of no project, or one this machine did not
    /// announce.
    NotAllowed,
    /// A depot has it already.
    AtDepot,
    /// Too many files arrive at once, or this one from another machine.
    Busy,
    /// The quota or the disk of the server is full of files that the depot
    /// has not confirmed.
    Full,
    /// From a newer server.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Amount {
    pub files: u64,
    pub bytes: u64,
}

impl Amount {
    pub fn add(&mut self, bytes: u64) {
        self.files += 1;
        self.bytes = self.bytes.saturating_add(bytes);
    }
}

/// What would be missing for the others if this workstation were turned off
/// now, among the files it announced that no depot has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandOver {
    /// Whether the server has a cache.
    pub cache: bool,
    /// Whether a depot is connected to the server.
    pub depot: bool,
    /// Rushes, exports and versions: they never enter the cache, and wait
    /// for the depot here.
    pub for_depot: Amount,
    /// Proxies and media that the cache does not hold either.
    pub waiting: Amount,
    /// Proxies and media that the cache holds until the depot has them.
    pub cached: Amount,
}

/// What a transfer received from the other machines. The server counts the
/// files of its cache itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Traffic {
    pub hash: Hash,
    #[serde(default)]
    pub direct: u64,
    #[serde(default)]
    pub relayed: u64,
}

/// Most entries in one report of [`Traffic`].
pub const TRAFFIC_BATCH: usize = 64;

/// Why the agent stopped sending files to the cache before the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    Off,
    Full,
    Busy,
    /// A depot answers directly: it takes the files itself.
    DepotReachable,
    /// Resolve renders on this workstation.
    Rendering,
    Unreachable,
    #[serde(other)]
    Unknown,
}

/// Where the sending of files to the cache stands on this workstation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fill {
    pub running: bool,
    /// Sent since it started.
    pub sent: Amount,
    #[serde(default)]
    pub stopped: Option<Stop>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_verdict_or_reason_is_not_an_error() {
        let verdict: Verdict = serde_json::from_str(r#"{"type":"tomorrow"}"#).unwrap();
        assert_eq!(verdict, Verdict::Unknown);
        let stop: Stop = serde_json::from_str(r#""tomorrow""#).unwrap();
        assert_eq!(stop, Stop::Unknown);
    }
}
