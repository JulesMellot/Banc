//! The local addresses added for the colleagues. Only macOS needs them, and
//! keeps them until it restarts: each one is written down before it is
//! added, so that Banc takes back all of its own and nothing else.

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use banc_platform::loopback;

const FILE: &str = "addresses.json";

/// One change at a time: an address must not be added after the look that
/// decided there was nothing to take back.
static CHANGES: Mutex<()> = Mutex::new(());

pub(super) struct Aliases {
    file: PathBuf,
    added: BTreeSet<IpAddr>,
}

impl Aliases {
    pub(super) fn load(state_dir: &Path) -> Self {
        let file = state_dir.join(FILE);
        let added = std::fs::read(&file)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        Self { file, added }
    }

    /// Whether this machine has the address, added if needed.
    pub(super) async fn ensure(&mut self, ip: IpAddr) -> bool {
        if loopback::is_present(ip) {
            return true;
        }
        self.added.insert(ip);
        if let Err(error) = self.save() {
            // It would stay for ever after a crash.
            tracing::warn!(name: "collaborator_address_failed", "writing {}: {error}", self.file.display());
            self.added.remove(&ip);
            return false;
        }
        match system(move || loopback::ensure(ip).map(|_| ())).await {
            Ok(()) => {
                tracing::info!(name: "loopback_added", address = %ip, "local address added to this machine");
                true
            }
            Err(error) => {
                tracing::debug!("adding {ip}: {error}");
                false
            }
        }
    }

    /// Takes back every address. One that stays is kept for the next time.
    pub(super) async fn clear(&mut self) {
        if self.added.is_empty() {
            return;
        }
        let mut left = BTreeSet::new();
        for ip in std::mem::take(&mut self.added) {
            let remove = move || {
                // Otherwise gone with a restart of the machine.
                if loopback::is_present(ip) {
                    loopback::remove(ip)?;
                }
                Ok(())
            };
            if let Err(error) = system(remove).await {
                tracing::warn!(name: "collaborator_address_failed", "removing {ip}: {error}");
                left.insert(ip);
            }
        }
        self.added = left;
        if let Err(error) = self.save() {
            tracing::warn!(name: "collaborator_address_failed", "writing {}: {error}", self.file.display());
        }
    }

    fn save(&self) -> std::io::Result<()> {
        if self.added.is_empty() {
            return match std::fs::remove_file(&self.file) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        let text = serde_json::to_vec(&self.added)?;
        banc_platform::fs::write_private(&self.file, &text)
    }
}

async fn system(
    command: impl FnOnce() -> std::io::Result<()> + Send + 'static,
) -> std::io::Result<()> {
    tokio::task::spawn_blocking(move || {
        let _one = crate::lock(&CHANGES);
        command()
    })
    .await
    .map_err(std::io::Error::other)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_address_already_there_is_not_ours() {
        let dir = tempfile::tempdir().unwrap();
        let mut aliases = Aliases::load(dir.path());
        assert!(aliases.ensure([127, 0, 0, 1].into()).await);
        assert!(aliases.added.is_empty());
        assert!(!dir.path().join(FILE).exists());
    }

    #[tokio::test]
    async fn what_a_stopped_agent_left_is_found_again() {
        let dir = tempfile::tempdir().unwrap();
        // Not on this machine: as after a restart.
        let ip = IpAddr::from([192, 0, 2, 1]);
        let mut aliases = Aliases::load(dir.path());
        aliases.added.insert(ip);
        aliases.save().unwrap();

        let mut found = Aliases::load(dir.path());
        assert_eq!(found.added, BTreeSet::from([ip]));
        found.clear().await;
        assert!(!dir.path().join(FILE).exists());
        assert!(Aliases::load(dir.path()).added.is_empty());
    }

    #[test]
    fn an_unreadable_record_is_no_record() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), "{").unwrap();
        assert!(Aliases::load(dir.path()).added.is_empty());
    }
}
