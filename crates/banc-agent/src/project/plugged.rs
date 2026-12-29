//! The camera cards that are plugged in, for the button that copies them: no
//! folder to look for. Only looks.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use banc_proto::project::Project;
use serde::Serialize;

use super::ingest::{self, Team};
use super::shoot::Decision;
use super::{bring, cameras, folder_of, Result};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plugged {
    pub source: PathBuf,
    /// Of the disk, as the system shows it.
    pub name: String,
    /// This very card, with these files, was copied here to its end.
    pub copied: bool,
}

/// Among the disks at `tops`, those that are only a card. A whole disk, or a
/// camera that Banc does not know, is for a person to choose.
pub fn cards(
    volume: &Path,
    project: &Project,
    team: &Team,
    tops: &[PathBuf],
) -> Result<Vec<Plugged>> {
    let root = folder_of(volume, &project.name)?;
    let mut found = Vec::new();
    for top in tops.iter().filter(|top| looks_like_one(top)) {
        // A card pulled out meanwhile, or that nothing can read: the copy
        // says why, once someone chooses it.
        let Ok((source, decision)) = bring::card(volume, project, top, team) else {
            continue;
        };
        let is_card = match decision {
            Decision::Copy { .. } => true,
            Decision::Ask { question, .. } => question.is_card,
            Decision::Choose => false,
        };
        if is_card {
            found.push(Plugged {
                name: top.file_name().map_or_else(
                    || top.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                ),
                copied: ingest::is_copied(&root, &source)?,
                source,
            });
        }
    }
    Ok(found)
}

/// By its first two levels only: a disk of someone may hold a million files.
fn looks_like_one(top: &Path) -> bool {
    let (mut folders, mut files) = (BTreeMap::new(), Vec::new());
    for (name, is_folder) in names(top) {
        if is_folder {
            let inside = names(&top.join(&name)).into_iter().map(|(name, _)| name);
            folders.insert(name, inside.collect());
        } else {
            files.push(name);
        }
    }
    cameras::may_be_a_card(&folders, &files)
}

fn names(folder: &Path) -> Vec<(String, bool)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let kind = entry.file_type().ok()?;
            Some((entry.file_name().into_string().ok()?, kind.is_dir()))
        })
        .collect()
}
