//! An export watched straight from a depot.
//!
//! The server opens a connection to the depot with [`ALPN`], and one stream
//! for each viewer. It sends a [`Call`] with what the browser said of itself,
//! gets an [`Answer`] to give back, then says [`Stay`] again and again for as
//! long as the link is open. The depot stops when it hears nothing, or when
//! the stream ends. In return it tells how the view goes ([`Seen`]).
//!
//! The browser then asks for parts of this one content, by their place
//! ([`Ask`]): it has no way to name another.

use std::fmt;
use std::net::SocketAddr;

use serde::{Deserialize, Serialize};

use crate::hash::Hash;

/// iroh protocol identifier. Older depots refuse it.
pub const ALPN: &[u8] = b"banc/viewer/1";

/// How long a viewer stays after a [`Call`] or a [`Stay`], in seconds.
pub const LEASE: u64 = 30;
/// Between two [`Stay`], in seconds.
pub const STAY_EVERY: u64 = 10;
/// Most addresses of each side.
pub const MAX_ADDRESSES: usize = 8;
/// Most groups of 16 KiB in one [`Ask::Read`]: 1 MiB.
pub const MAX_GROUPS: u64 = 64;
/// Most reads of one viewer waiting at the depot.
pub const MAX_READS: usize = 8;

/// One end of the direct connection: how to prove it is the right one, and
/// where it may be. What a browser writes in its session description, and
/// nothing else of it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Side {
    pub ufrag: String,
    pub password: String,
    /// SHA-256 of the certificate, in hexadecimal.
    pub fingerprint: String,
    pub addresses: Vec<SocketAddr>,
}

impl fmt::Debug for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Neither the secret nor where someone is.
        f.debug_struct("Side").finish_non_exhaustive()
    }
}

impl Side {
    /// The forms of the standards (RFC 8839, RFC 8122): these texts go in a
    /// session description on the other side.
    pub fn is_valid(&self) -> bool {
        let token = |text: &str, least: usize| {
            (least..=256).contains(&text.len())
                && text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
        };
        token(&self.ufrag, 4)
            && token(&self.password, 22)
            && self.fingerprint.len() == 64
            && self.fingerprint.bytes().all(|b| b.is_ascii_hexdigit())
            && self.addresses.len() <= MAX_ADDRESSES
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    pub hash: Hash,
    pub size: u64,
    /// Bytes per second of the video as it plays: the depot sends a few times
    /// faster, and no more.
    pub rate: u64,
    pub browser: Side,
    /// The services that tell the depot its public address.
    pub discovery: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    Here {
        depot: Side,
    },
    /// This depot does not hold the content, or only a damaged copy.
    NotFound,
    /// It has enough viewers.
    Busy,
    /// No address to give: UDP does not go out, or changes port.
    #[serde(other)]
    Unreachable,
}

/// The link is still open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stay {}

/// Sent when the direct path opens, then after each [`Stay`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// The browser and the depot reached each other.
    pub connected: bool,
    /// Bytes of the file sent directly so far.
    pub sent: u64,
}

/// What the browser writes in the channel, as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Ask {
    /// Groups of 16 KiB, from `first` to before `end`.
    Read { id: u32, first: u64, end: u64 },
    /// It needs no more of this.
    Stop { id: u32 },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side() -> Side {
        Side {
            ufrag: "ab+/".into(),
            password: "p".repeat(22),
            fingerprint: "0a".repeat(32),
            addresses: vec!["5.6.7.8:40000".parse().unwrap()],
        }
    }

    #[test]
    fn a_side_only_holds_what_a_session_description_takes() {
        assert!(side().is_valid());
        let too_many = vec!["5.6.7.8:40000".parse().unwrap(); MAX_ADDRESSES + 1];
        #[rustfmt::skip]
        let wrong = [
            Side { ufrag: "abc".into(), ..side() },
            Side { ufrag: "abcd\r\na=x".into(), ..side() },
            Side { password: "short".into(), ..side() },
            Side { password: "p".repeat(257), ..side() },
            Side { fingerprint: "0g".repeat(32), ..side() },
            Side { fingerprint: "0a".repeat(31), ..side() },
            Side { addresses: too_many, ..side() },
        ];
        for wrong in wrong {
            assert!(!wrong.is_valid());
        }
    }

    #[test]
    fn nothing_of_a_viewer_in_a_log() {
        let shown = format!("{:?}", side());
        assert!(!shown.contains("pppp") && !shown.contains("5.6.7.8"));
    }

    #[test]
    fn a_browser_cannot_name_a_file() {
        let ask = r#"{"type":"read","id":1,"first":0,"end":4}"#;
        assert!(serde_json::from_str::<Ask>(ask).is_ok());
        let ask = r#"{"type":"read","id":1,"first":0,"end":4,"hash":"00"}"#;
        assert!(serde_json::from_str::<Ask>(ask).is_err());
    }

    #[test]
    fn an_answer_of_a_later_version_is_a_refusal() {
        let answer: Answer = serde_json::from_str(r#"{"type":"later"}"#).unwrap();
        assert_eq!(answer, Answer::Unreachable);
    }
}
