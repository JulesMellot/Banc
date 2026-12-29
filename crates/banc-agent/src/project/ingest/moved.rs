//! Puts a card under another day or another camera, as long as nobody else
//! has any of it.
//!
//! Once a file is published, its path is the one of the team: the folder
//! stays, and nobody finds the same card in two places.

use std::fs;
use std::path::Path;

use anyhow::Context;
use banc_proto::project::{Project, LOCAL_DIR};

use super::super::{lock as lock_project, place, ProjectError, Result};
use super::journal::{self, Ingest, Journal, Line};
use super::{folder_of, folder_of_reports, folders_in, lock_for_copy, now, plan, Team};

/// Returns the new folder of the card.
pub fn move_to(
    volume: &Path,
    project: &Project,
    (folder, day, camera): (&str, u16, &str),
    team: &Team,
) -> Result<String> {
    let root = folder_of(volume, &project.name)?;
    let reports = folder_of_reports(&root);
    let unknown = || ProjectError::new("ingest_unknown", "no card was copied here in this folder");
    if !reports.is_dir() {
        return Err(unknown());
    }
    // Neither a copy nor a synchronization has a file of the card in hand.
    let _copies = lock_for_copy(&reports)?;
    let _project = lock_project(&root.join(LOCAL_DIR))?;
    let every = journal::read_all(&reports);
    let ours: Vec<&Ingest> = every
        .iter()
        .filter(|report| report.started.folder == folder && !report.started.existing)
        .collect();
    let Some(last) = ours.last() else {
        return Err(unknown());
    };
    let layout = project.layout;
    let target = layout.camera(day, camera).ok_or_else(|| {
        ProjectError::new(
            "ingest_place",
            "a day from 1 to 999, and a camera of 1 to 8 letters or digits",
        )
    })?;
    let camera = camera.to_ascii_uppercase();
    if (last.started.day, &last.started.camera) == (day, &camera) {
        return Ok(folder.to_owned());
    }
    let start = format!("{folder}/");
    let is_sent = ours.iter().any(|report| !report.published.is_empty())
        || team.files.keys().any(|path| path.starts_with(&start));
    if is_sent {
        return Err(ProjectError::new(
            "ingest_published",
            "the team already has files of this card",
        ));
    }
    let mut used = folders_in(&root, &target)?;
    used.extend(every.iter().map(|report| report.started.folder.clone()));
    let paths = team.files.keys().chain(&used).map(String::as_str);
    let next = plan::next_card(layout, &target, paths)
        .ok_or_else(|| ProjectError::new("ingest_full", "no number left for this camera"))?;

    let (from, to) = (place(&root, folder)?, place(&root, &next)?);
    if let Some(above) = to.parent() {
        fs::create_dir_all(above).context("creating the folder of the camera")?;
    }
    // The number is free, and the lock keeps other copies out.
    fs::rename(&from, &to).context("moving the card")?;
    for report in ours {
        let line = Line::Moved {
            folder: next.clone(),
            day,
            camera: camera.clone(),
            at: now(),
        };
        Journal::open(&report.file)
            .and_then(|mut journal| {
                journal.add(&line)?;
                journal.sync()
            })
            .context("writing the report")?;
    }
    // Empty folders of a camera or a day that does not exist. Those that hold
    // something stay.
    let mut above = from.parent();
    for _ in 0..2 {
        let Some(empty) = above.filter(|empty| fs::remove_dir(empty).is_ok()) else {
            break;
        };
        above = empty.parent();
    }
    tracing::info!("a card went from {folder} to {next}");
    Ok(next)
}
