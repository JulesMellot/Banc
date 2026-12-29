//! The team's shared Resolve library, as this server knows it: where its
//! PostgreSQL is, and the password the database's container generated.
//!
//! The server may be running long before someone turns the library on. It
//! waits for the password file, tells the connected workstations, and stops
//! looking. The password itself is read each time a workstation asks for it:
//! it is never kept, and one that was generated again is the one given.

use std::io::{ErrorKind, Read};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use banc_proto::library::Password;
use banc_proto::machine::MachineRole;
use banc_proto::services::Reply;
use banc_tunnel::exit::{self, Database};
use tokio::sync::watch;

use crate::config::CollaborationConfig;
use crate::state::AppState;
use crate::store::MachineRow;

/// How often a server without a library looks for one: one file lookup.
const LOOK: Duration = Duration::from_secs(10);
/// For a relay that has just stopped to start again, as its container does.
const RELAY_BACK: Duration = Duration::from_secs(2);

pub struct Library {
    postgres: String,
    relay: Option<PathBuf>,
    password_file: Option<PathBuf>,
    /// Goes from false to true, never back: a file deleted to get another
    /// password comes back, and the tunnels need not close meanwhile.
    offered: watch::Sender<bool>,
}

#[derive(Debug, thiserror::Error)]
enum PasswordError {
    #[error("the configuration names no password file")]
    NotConfigured,
    #[error("reading the password file: {0}")]
    Read(#[from] std::io::Error),
    // Without the content, on purpose.
    #[error("the password file does not hold a password")]
    Malformed,
}

impl Library {
    pub fn new(config: &CollaborationConfig) -> Option<Self> {
        Some(Self {
            postgres: config.postgres.clone()?,
            relay: config.relay.clone(),
            offered: watch::Sender::new(config.password_file.is_none()),
            password_file: config.password_file.clone(),
        })
    }

    /// Connects to the database, from the address of a machine, and says
    /// whether it was possible: without a relay, or with one that is gone,
    /// the library is still there for one person at a time.
    pub(crate) async fn connect(
        &self,
        address: Ipv4Addr,
    ) -> std::io::Result<(Box<dyn Database>, bool)> {
        if let Some(socket) = &self.relay {
            let mut waited = false;
            loop {
                match banc_tunnel::relay::connect(socket, address).await {
                    Ok(stream) => return Ok((Box::new(stream), true)),
                    Err(error) if error.kind() == ErrorKind::ConnectionRefused && !waited => {
                        waited = true;
                        tokio::time::sleep(RELAY_BACK).await;
                    }
                    Err(error) if is_absent(error.kind()) => break,
                    Err(error) => return Err(error),
                }
            }
        }
        Ok((self.connect_shared().await?, false))
    }

    /// Connects to the database from the address of this server, the same
    /// for every machine.
    pub(crate) async fn connect_shared(&self) -> std::io::Result<Box<dyn Database>> {
        Ok(Box::new(exit::direct(&self.postgres).await?))
    }

    /// Looks again if there was no library so far.
    pub fn is_offered(&self) -> bool {
        let exists = |file: &PathBuf| file.exists();
        if !*self.offered.borrow() && self.password_file.as_ref().is_some_and(exists) {
            let announced = self.offered.send_if_modified(|offered| {
                let first = !*offered;
                *offered = true;
                first
            });
            if announced {
                tracing::info!(name: "library_available", "the shared library is turned on");
            }
        }
        *self.offered.borrow()
    }

    pub fn subscribe(&self) -> watch::Receiver<bool> {
        self.offered.subscribe()
    }

    fn password(&self) -> Result<Password, PasswordError> {
        let file = self
            .password_file
            .as_deref()
            .ok_or(PasswordError::NotConfigured)?;
        read(file)
    }
}

/// No relay in this image of the database, or one that no longer runs. What
/// PostgreSQL does is another matter.
fn is_absent(error: ErrorKind) -> bool {
    matches!(
        error,
        ErrorKind::NotFound | ErrorKind::ConnectionRefused | ErrorKind::PermissionDenied
    )
}

fn read(file: &Path) -> Result<Password, PasswordError> {
    let mut text = String::new();
    // Longer than any password: refused below rather than cut.
    let limit = Password::MAX as u64 + 2;
    std::fs::File::open(file)?
        .take(limit)
        .read_to_string(&mut text)?;
    Password::new(text.trim_end_matches(['\r', '\n'])).ok_or(PasswordError::Malformed)
}

/// Returns once the library is there, or at once if it never will be.
pub async fn wait(state: Arc<AppState>) {
    let Some(library) = &state.library else {
        return;
    };
    while !library.is_offered() {
        tokio::time::sleep(LOOK).await;
    }
}

/// Returns when a library that was not there appears. Never without one.
pub async fn became_available(library: &mut Option<watch::Receiver<bool>>) {
    if let Some(library) = library {
        if library.changed().await.is_ok() {
            return;
        }
    }
    std::future::pending().await
}

/// The answer to a machine that is still in the team. A depot and a
/// camera assistant do not run Resolve: they have no use for the password.
pub(crate) fn password(state: &AppState, machine: &MachineRow) -> Reply {
    let Some(library) = &state.library else {
        return Reply::Refused;
    };
    if machine.role == MachineRole::Depot || machine.is_camera() || !library.is_offered() {
        return Reply::Refused;
    }
    match library.password() {
        Ok(password) => {
            tracing::info!(name: "library_password_sent", machine = machine.id, "library password given to a workstation");
            Reply::LibraryPassword { password }
        }
        Err(error) => {
            tracing::error!(name: "library_password_failed", machine = machine.id, "library password: {error}");
            Reply::Retry
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(file: Option<PathBuf>) -> Library {
        Library::new(&CollaborationConfig {
            postgres: Some("banc-postgres:5432".to_owned()),
            relay: None,
            password_file: file,
            backups_dir: None,
            dump_request: None,
        })
        .unwrap()
    }

    #[test]
    fn offered_from_the_moment_the_password_exists() {
        assert!(Library::new(&CollaborationConfig::default()).is_none());
        assert!(library(None).is_offered());

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("password");
        let library = library(Some(file.clone()));
        let mut changes = library.subscribe();
        assert!(!library.is_offered());
        assert!(!changes.has_changed().unwrap());
        std::fs::write(&file, "one\n").unwrap();
        assert!(library.is_offered());
        assert!(*changes.borrow_and_update());
        // Being generated again.
        std::fs::remove_file(&file).unwrap();
        assert!(library.is_offered());
        assert!(!changes.has_changed().unwrap());
    }

    #[test]
    fn a_password_generated_again_is_the_one_given() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("password");
        let library = library(Some(file.clone()));
        for text in ["first", "second"] {
            std::fs::write(&file, format!("{text}\n")).unwrap();
            assert_eq!(library.password().unwrap().reveal(), text);
        }
    }

    #[test]
    fn an_unusable_file_is_not_quoted() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("password");
        let library = library(Some(file.clone()));
        assert!(matches!(library.password(), Err(PasswordError::Read(_))));
        for text in ["", "\n", "secret\nsecret", &"secret".repeat(100)] {
            std::fs::write(&file, text).unwrap();
            let error = library.password().unwrap_err();
            assert!(matches!(error, PasswordError::Malformed));
            assert!(!format!("{error} {error:?}").contains("secret"));
        }
    }
}
