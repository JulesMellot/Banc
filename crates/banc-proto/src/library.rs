//! The team's shared Resolve library, as a workstation declares it.
//!
//! Three of the four values are the same for every team: the Compose setups
//! create the database and its account under these names
//! (`packaging/server/postgres/create-library.sh`), and the address is the
//! workstation's own end of the tunnel. Only the password is asked.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Name of the library in Resolve, which is the name of the database.
pub const NAME: &str = "banc";
pub const USER: &str = "banc";
/// Where the agent listens for Resolve.
pub const ADDRESS: &str = "127.0.0.2";
/// Resolve does not ask for it: PostgreSQL's own.
pub const PORT: u16 = 5432;

/// The password of the shared library. It has no `Display`, and `Debug` hides
/// it: it only leaves through a message, or [`Password::reveal`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Password(String);

impl Password {
    /// Longest password accepted.
    pub const MAX: usize = 256;

    /// `None` for what cannot be a password on one line. The reason is not
    /// given: it could quote the text.
    pub fn new(text: &str) -> Option<Self> {
        let valid = !text.is_empty() && text.len() <= Self::MAX && !text.contains(char::is_control);
        valid.then(|| Self(text.to_owned()))
    }

    /// For the person who pastes it into Resolve, and nothing else.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(hidden)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{local, services};

    #[test]
    fn never_shown_by_debug() {
        let password = Password::new("0123456789abcdef").unwrap();
        let reply = services::Reply::LibraryPassword {
            password: password.clone(),
        };
        let response = local::Response::LibraryPassword {
            password: password.clone(),
        };
        for text in [
            format!("{password:?}"),
            format!("{reply:?}"),
            format!("{response:#?}"),
        ] {
            assert!(!text.contains("0123"), "{text}");
        }
        let json = serde_json::to_value(&response).unwrap();
        assert_eq!(json["password"], password.reveal());
    }

    #[test]
    fn one_line_of_text() {
        for bad in ["", "two\nlines", "end\n", "\0", &"x".repeat(257)] {
            assert_eq!(Password::new(bad), None);
        }
        assert!(Password::new("pass word").is_some());
    }
}
