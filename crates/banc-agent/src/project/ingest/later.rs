//! The rushes that a person chose to send later, when the line of a shoot
//! only carries the proxies.
//!
//! The choice is written in the report of the card, so that nothing else has
//! to remember it, and a restart changes nothing. Every synchronization
//! leaves these rushes out and counts them, until a person sends them.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Context;

use super::super::{folder_of, Result};
use super::journal::{self, Ingest, Journal, Line};
use super::{folder_of_reports, now};

/// The folders of the cards copied here, and whether their rushes wait.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct HeldBack(BTreeMap<String, bool>);

impl HeldBack {
    pub fn read(root: &Path) -> Self {
        Self::of(&journal::read_all(&folder_of_reports(root)))
    }

    /// `ingests`: the oldest first. The last copy into a folder decides.
    fn of(ingests: &[Ingest]) -> Self {
        let cards = ingests.iter();
        Self(
            cards
                .map(|one| (one.started.folder.clone(), one.is_held()))
                .collect(),
        )
    }

    /// Whether this rush waits. The folder of the card counts, and not the
    /// list of its files: one that was copied just before a power cut may be
    /// missing there.
    pub fn has(&self, path: &str) -> bool {
        let mut above = path.rmatch_indices('/').map(|(at, _)| &path[..at]);
        above
            .find_map(|folder| self.0.get(folder))
            .is_some_and(|held| *held)
    }
}

/// Lets the rushes held back go, for every card of a project. Returns how
/// many cards had some. They leave at the next synchronization.
pub fn send(volume: &Path, name: &str) -> Result<usize> {
    let reports = folder_of_reports(&folder_of(volume, name)?);
    let mut cards = 0;
    for ingest in journal::read_all(&reports) {
        if !ingest.is_held() {
            continue;
        }
        let mut journal = Journal::open(&ingest.file).context("writing the report")?;
        journal
            .add(&Line::Released { at: now() })
            .and_then(|()| journal.sync())
            .context("writing the report")?;
        cards += 1;
    }
    Ok(cards)
}
