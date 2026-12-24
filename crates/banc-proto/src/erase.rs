//! Deleting the content of an archived project for good.
//!
//! Nothing brings it back, so the server cannot order it: the admin key signs
//! the exact list of the contents to delete, and a depot deletes nothing
//! without that signature. The order holds a digest of the list rather than
//! the list, which can be long. The depot asks for it with
//! [`crate::services::Request::Erase`], and checks it against the digest
//! before it deletes the first file.

use serde::{Deserialize, Serialize};

use crate::hash::Hash;
use crate::keys::{self, PublicKey, SecretKey, Sig};

const ORDER_DOMAIN: &str = "banc/erase/1";
const LOOK_DOMAIN: &str = "banc/erase-look/1";

/// Read by the window that holds the admin key.
pub const LOOK_PATH: &str = "/api/v1/erase/look";
/// Where it sends the signed order.
pub const ORDER_PATH: &str = "/api/v1/erase/order";
/// How far the clocks of the window and of the server may be apart.
pub const SKEW: u64 = 300;
/// Contents per page: a full one fits in a control frame.
pub const PAGE: usize = 512;
/// Orders in a [`Request::Done`].
pub const ORDERS_PAGE: usize = 32;

/// What the admin agreed to delete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    /// Its `uid`, which no other project of any server has.
    pub project: String,
    /// The name that the admin typed.
    pub name: String,
    pub files: u64,
    pub bytes: u64,
    /// See [`digest`].
    pub list: Hash,
    /// Unix time of the signature.
    pub at: i64,
}

impl Order {
    /// `files` in any order, each content once.
    pub fn new(project: String, name: String, files: &[(Hash, u64)], at: i64) -> Self {
        Self {
            project,
            name,
            files: files.len() as u64,
            bytes: files
                .iter()
                .fold(0, |sum, (_, size)| sum.saturating_add(*size)),
            list: digest(files),
            at,
        }
    }

    /// Whether this is the list that was signed.
    pub fn lists(&self, files: &[(Hash, u64)]) -> bool {
        self.files == files.len() as u64 && self.list == digest(files)
    }
}

/// One hash for a list of contents, whatever its order.
pub fn digest(files: &[(Hash, u64)]) -> Hash {
    let mut lines: Vec<_> = files
        .iter()
        .map(|(hash, size)| format!("{hash} {size}\n"))
        .collect();
    lines.sort_unstable();
    Hash::of(lines.concat().as_bytes())
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum OrderError {
    #[error("the order is not signed by the admin key")]
    BadSignature,
    #[error("malformed order")]
    Malformed,
}

/// An order as it travels: the exact bytes that were signed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedOrder {
    pub payload: String,
    pub signature: Sig,
}

impl SignedOrder {
    pub fn sign(admin_key: &SecretKey, order: &Order) -> Result<Self, OrderError> {
        let payload = serde_json::to_string(order).map_err(|_| OrderError::Malformed)?;
        let signature = keys::sign(admin_key, ORDER_DOMAIN, payload.as_bytes());
        Ok(Self { payload, signature })
    }

    pub fn open(&self, admin_key: &PublicKey) -> Result<Order, OrderError> {
        let payload = self.payload.as_bytes();
        if !keys::verify(admin_key, ORDER_DOMAIN, payload, &self.signature) {
            return Err(OrderError::BadSignature);
        }
        serde_json::from_slice(payload).map_err(|_| OrderError::Malformed)
    }

    /// What tells it from any other order.
    pub fn id(&self) -> Hash {
        Hash::of(self.payload.as_bytes())
    }
}

/// The window asks what can be deleted: the archived projects, or everything
/// about one of them. The admin key proves who is asking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookRequest {
    pub at: i64,
    /// The `uid` of a project.
    #[serde(default)]
    pub project: Option<String>,
    pub signature: Sig,
}

impl LookRequest {
    fn payload(at: i64, project: Option<&str>) -> String {
        format!("{at} {}", project.unwrap_or_default())
    }

    pub fn signed(admin_key: &SecretKey, project: Option<String>, at: i64) -> Self {
        let payload = Self::payload(at, project.as_deref());
        Self {
            at,
            signature: keys::sign(admin_key, LOOK_DOMAIN, payload.as_bytes()),
            project,
        }
    }

    /// Signed by this key, and recent.
    pub fn is_valid(&self, admin_key: &PublicKey, now: i64) -> bool {
        let payload = Self::payload(self.at, self.project.as_deref());
        self.at.abs_diff(now) <= SKEW
            && keys::verify(admin_key, LOOK_DOMAIN, payload.as_bytes(), &self.signature)
    }
}

/// An archived project whose content can be deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    /// Its `uid`.
    pub project: String,
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    pub archived_at: i64,
    /// What would be deleted.
    pub files: u64,
    pub bytes: u64,
    /// Contents that stay because another project uses them.
    pub shared: u64,
}

/// The answer to a [`LookRequest`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    pub projects: Vec<Candidate>,
    /// What would be deleted of the project that was asked.
    #[serde(default)]
    pub files: Vec<(Hash, u64)>,
}

/// What a depot asks the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// An order that this depot has not carried out.
    Next,
    /// The list of an order ([`SignedOrder::id`]), after this content.
    Files { order: Hash, after: Option<Hash> },
    /// This depot is about to delete these contents. The server withdraws
    /// its copies in the same transaction as it checks that no project uses
    /// them, and answers with those that may go.
    Release { order: Hash, files: Vec<Hash> },
    /// Carried out, now or some day before. A server restored from a backup
    /// may have forgotten it: the signature tells it that it is true.
    Done { orders: Vec<SignedOrder> },
    /// Deleted for an order that the server does not know: this depot does
    /// not hold them, whatever the catalog says.
    Gone { files: Vec<Hash> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    Order {
        order: SignedOrder,
    },
    Nothing,
    Files {
        files: Vec<(Hash, u64)>,
    },
    Released {
        files: Vec<Hash>,
    },
    /// The orders ([`SignedOrder::id`]) that mean nothing to this server.
    Noted {
        unknown: Vec<Hash>,
    },
    /// No such order.
    Refused,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(seed: u8) -> SecretKey {
        SecretKey::from_bytes(&[seed; 32])
    }

    fn files() -> Vec<(Hash, u64)> {
        vec![(Hash::of(b"a"), 1), (Hash::of(b"b"), 20)]
    }

    fn order() -> Order {
        Order::new("uid-1".to_owned(), "Film".to_owned(), &files(), 1_000)
    }

    #[test]
    fn only_the_admin_key_makes_an_order() {
        let signed = SignedOrder::sign(&key(1), &order()).unwrap();
        assert_eq!(signed.open(&key(1).public()), Ok(order()));
        assert_eq!(signed.open(&key(2).public()), Err(OrderError::BadSignature));
        let forged = SignedOrder {
            payload: signed.payload.replace("uid-1", "uid-2"),
            ..signed.clone()
        };
        assert_eq!(forged.open(&key(1).public()), Err(OrderError::BadSignature));
        // A signature made for something else.
        let other = SignedOrder {
            signature: keys::sign(&key(1), "banc/manifest/1", signed.payload.as_bytes()),
            ..signed
        };
        assert_eq!(other.open(&key(1).public()), Err(OrderError::BadSignature));
    }

    #[test]
    fn an_order_is_tied_to_its_exact_list() {
        let order = order();
        assert_eq!((order.files, order.bytes), (2, 21));
        let mut turned = files();
        turned.reverse();
        assert!(order.lists(&turned), "whatever the order");
        assert!(!order.lists(&files()[..1]));
        let mut more = files();
        more.push((Hash::of(b"c"), 1));
        assert!(!order.lists(&more));
        let mut other = files();
        other[1].0 = Hash::of(b"of another project");
        assert!(!order.lists(&other));
    }

    #[test]
    fn a_look_is_tied_to_the_key_the_time_and_the_project() {
        let admin = key(3).public();
        let look = LookRequest::signed(&key(3), Some("uid-1".to_owned()), 1_000);
        assert!(look.is_valid(&admin, 1_300));
        assert!(!look.is_valid(&admin, 1_301), "too old");
        assert!(!look.is_valid(&key(4).public(), 1_000));
        let other = LookRequest {
            project: Some("uid-2".to_owned()),
            ..look
        };
        assert!(!other.is_valid(&admin, 1_000));
    }

    #[test]
    fn full_pages_fit_in_a_frame() {
        let order = SignedOrder::sign(
            &key(1),
            &Order::new(
                "f".repeat(32),
                "é".repeat(crate::project::MAX_NAME / 2),
                &[],
                i64::MAX,
            ),
        )
        .unwrap();
        let hash = Hash::of(b"x");
        let fits = |json: Vec<u8>| assert!(json.len() < 60 * 1024, "{}", json.len());
        let reply = |reply| serde_json::to_vec(&crate::services::Reply::Erase { reply }).unwrap();
        fits(reply(Reply::Files {
            files: vec![(hash, crate::services::MAX_SIZE); PAGE],
        }));
        fits(reply(Reply::Released {
            files: vec![hash; PAGE],
        }));
        let request =
            |request| serde_json::to_vec(&crate::services::Request::Erase { request }).unwrap();
        fits(request(Request::Done {
            orders: vec![order; ORDERS_PAGE],
        }));
        fits(request(Request::Release {
            order: hash,
            files: vec![hash; PAGE],
        }));
    }
}
