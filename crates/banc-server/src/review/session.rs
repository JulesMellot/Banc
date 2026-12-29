//! What a viewer holds once a link has opened: a sealed cookie, for this link
//! and nothing else.
//!
//! Nothing is kept on the server. The seal covers the address and the password
//! of the link: another address, and every session of the old one ends.

use super::links::Link;

/// A viewer comes back within the day without typing the password again.
pub const LIFETIME: i64 = 12 * 3600;
const LENGTH: usize = 8 + 16 + 8 + 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    pub link: i64,
    /// Random: the same person on another device is another viewer.
    pub viewer: [u8; 16],
    pub expires_at: i64,
}

pub struct Seal([u8; 32]);

impl Seal {
    pub fn new(secret: &[u8; 32]) -> Self {
        Self(blake3::derive_key("banc 2026-12 review session", secret))
    }

    fn mark(&self, session: &Session, view: &str, link: &Link) -> blake3::Hash {
        let mut hasher = blake3::Hasher::new_keyed(&self.0);
        hasher.update(&session.link.to_be_bytes());
        hasher.update(&session.viewer);
        hasher.update(&session.expires_at.to_be_bytes());
        hasher.update(&link.token_hash);
        // Each of another length: they cannot be taken for one another.
        for text in [view, link.password_hash.as_deref().unwrap_or("")] {
            hasher.update(&(text.len() as u64).to_be_bytes());
            hasher.update(text.as_bytes());
        }
        hasher.finalize()
    }

    /// The value of the cookie of `view`.
    pub fn close(&self, session: &Session, view: &str, link: &Link) -> String {
        let mut bytes = Vec::with_capacity(LENGTH);
        bytes.extend(session.link.to_be_bytes());
        bytes.extend(session.viewer);
        bytes.extend(session.expires_at.to_be_bytes());
        bytes.extend(self.mark(session, view, link).as_bytes());
        data_encoding::BASE64URL_NOPAD.encode(&bytes)
    }

    pub fn is_ours(&self, claim: &Claim, view: &str, link: &Link, now: i64) -> bool {
        claim.session.link == link.id
            && now < claim.session.expires_at
            // Compared in constant time.
            && self.mark(&claim.session, view, link) == claim.mark
    }
}

/// What a cookie says, before anything is checked.
pub struct Claim {
    pub session: Session,
    mark: blake3::Hash,
}

impl Claim {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; LENGTH] = bytes.try_into().ok()?;
        let (link, rest) = bytes.split_first_chunk::<8>()?;
        let (viewer, rest) = rest.split_first_chunk::<16>()?;
        let (expires_at, mark) = rest.split_first_chunk::<8>()?;
        Some(Self {
            session: Session {
                link: i64::from_be_bytes(*link),
                viewer: *viewer,
                expires_at: i64::from_be_bytes(*expires_at),
            },
            mark: blake3::Hash::from_bytes(mark.try_into().ok()?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link() -> Link {
        Link {
            id: 4,
            title: "Film".into(),
            token_hash: [1; 32],
            password_hash: Some("hash".into()),
            expires_at: 1000,
            cut_at: None,
        }
    }

    #[test]
    fn a_session_opens_its_own_link_alone() {
        let seal = Seal::new(&[9; 32]);
        let session = Session {
            link: 4,
            viewer: [2; 16],
            expires_at: 100,
        };
        let cookie = seal.close(&session, "view", &link());
        let bytes = data_encoding::BASE64URL_NOPAD
            .decode(cookie.as_bytes())
            .unwrap();
        let claim = Claim::read(&bytes).unwrap();
        assert_eq!(claim.session, session);
        assert!(seal.is_ours(&claim, "view", &link(), 99));

        assert!(!seal.is_ours(&claim, "view", &link(), 100), "too late");
        assert!(!seal.is_ours(&claim, "other", &link(), 99), "another view");
        assert!(!Seal::new(&[8; 32]).is_ours(&claim, "view", &link(), 99));
        for changed in [
            Link { id: 5, ..link() },
            Link {
                token_hash: [3; 32],
                ..link()
            },
            Link {
                password_hash: Some("another".into()),
                ..link()
            },
            Link {
                password_hash: None,
                ..link()
            },
        ] {
            assert!(!seal.is_ours(&claim, "view", &changed, 99), "{changed:?}");
        }
        for at in 0..bytes.len() {
            let mut forged = bytes.clone();
            forged[at] ^= 1;
            let claim = Claim::read(&forged).unwrap();
            let claimed = Link {
                id: claim.session.link,
                ..link()
            };
            assert!(!seal.is_ours(&claim, "view", &claimed, 99), "byte {at}");
        }
        assert!(Claim::read(&bytes[1..]).is_none());
        assert!(Claim::read(&[]).is_none());
    }
}
