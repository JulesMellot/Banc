//! The report of an ingest, kept in `.banc/ingest/`.
//!
//! One JSON object per line, only ever added to: a power cut costs the last
//! line at most, and a card of 100,000 images does not rewrite its report at
//! each file. Each line starts with the line break, so that one cut in the
//! middle does not take the next with it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use banc_blobs::Hash;
use serde::{Deserialize, Serialize};

use super::super::Stamp;

const EXTENSION: &str = "jsonl";
/// See `error.<code>` in the interface.
const FOLDER_TAKEN: &str = "ingest_folder_taken";

/// What an ingest was asked, and what it is about to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Started {
    /// Unix time.
    pub at: i64,
    pub source: PathBuf,
    pub day: u16,
    pub camera: String,
    /// In the project: `01_RUSHES/D03/CAM_A/CARD_01`.
    pub folder: String,
    pub files: usize,
    pub bytes: u64,
    /// On the card, but not copied: hidden files, links.
    pub left_out: Vec<String>,
    /// [`Card::mark`](super::plan::Card::mark). Older reports have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<Hash>,
    /// Rushes that are no whole card: nobody is told to format anything.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub loose: bool,
    /// Of a project that was begun without Banc: neither in the list of the
    /// cards, nor imported into Resolve.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub existing: bool,
    /// Among the files, those that the camera made as proxies. Older reports
    /// do not say it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub proxies: usize,
    /// The person sends the rushes later, see [`super::later`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rushes_later: bool,
    /// See [`cameras::Places::unsure`](super::super::cameras::Places::unsure).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unlinked: Vec<String>,
    /// [`Camera::id`](super::super::cameras::Camera::id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
}

fn is_zero(number: &usize) -> bool {
    *number == 0
}

/// A file of the card, present and verified in the project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Copied {
    /// In the project.
    pub path: String,
    /// Of what was read from the card.
    pub hash: Hash,
    /// Of the file in the project, once verified.
    pub stamp: Stamp,
    /// Its path on the card, when it is not the one it has in the folder: a
    /// proxy that Banc put beside its original.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Why an ingest stopped before its end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stopped {
    /// See `error.<code>` in the interface.
    pub code: String,
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Line {
    Started(Started),
    File(Copied),
    /// Every file of the card is here.
    Complete {
        at: i64,
    },
    Stopped(Stopped),
    /// The depot proved that it holds this content.
    AtDepot {
        hash: Hash,
        at: i64,
    },
    /// The person knows that this card is safe, or does not need to.
    Told {
        at: i64,
    },
    /// The team has this file of the project, before the synchronization
    /// that follows the copy.
    Published {
        path: String,
        at: i64,
    },
    /// A person put the card elsewhere before anyone had it: every path above
    /// this line changes with it.
    Moved {
        folder: String,
        day: u16,
        camera: String,
        at: i64,
    },
    /// The rushes held back may leave.
    Released {
        at: i64,
    },
}

/// A report being written.
pub struct Journal(File);

impl Journal {
    pub fn create(folder: &Path, started: &Started) -> io::Result<(Self, PathBuf)> {
        let (day, name) = (started.day, &started.camera);
        for number in 0.. {
            // In order of time once sorted by name.
            let file = format!("{:012}-{number:03}-D{day:02}-Cam{name}", started.at);
            let path = folder.join(file).with_extension(EXTENSION);
            match File::options().append(true).create_new(true).open(&path) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                file => {
                    let mut journal = Self(file?);
                    journal.add(&Line::Started(started.clone()))?;
                    return Ok((journal, path));
                }
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    pub fn open(path: &Path) -> io::Result<Self> {
        Ok(Self(File::options().append(true).open(path)?))
    }

    pub fn add(&mut self, line: &Line) -> io::Result<()> {
        let mut text = b"\n".to_vec();
        serde_json::to_writer(&mut text, line)?;
        self.0.write_all(&text)
    }

    pub fn sync(&self) -> io::Result<()> {
        self.0.sync_all()
    }
}

/// A report read again.
#[derive(Debug, Clone, PartialEq)]
pub struct Ingest {
    pub file: PathBuf,
    pub started: Started,
    pub files: Vec<Copied>,
    pub complete: Option<i64>,
    pub stopped: Option<Stopped>,
    pub at_depot: BTreeSet<Hash>,
    /// When the depot last confirmed a file.
    pub confirmed: Option<i64>,
    pub told: bool,
    /// The files that left during the copy.
    pub published: BTreeSet<String>,
    pub released: bool,
}

impl Ingest {
    /// Whether its rushes wait for a person to send them.
    pub fn is_held(&self) -> bool {
        self.started.rushes_later && !self.released
    }

    fn read(file: &Path) -> Option<Self> {
        let text = fs::read(file).ok()?;
        let mut lines = text
            .split(|byte| *byte == b'\n')
            .filter_map(|line| serde_json::from_slice::<Line>(line).ok());
        let Some(Line::Started(started)) = lines.next() else {
            return None;
        };
        let mut ingest = Self {
            file: file.to_owned(),
            started,
            files: Vec::new(),
            complete: None,
            stopped: None,
            at_depot: BTreeSet::new(),
            confirmed: None,
            told: false,
            published: BTreeSet::new(),
            released: false,
        };
        for line in lines {
            match line {
                Line::Started(_) => {}
                Line::File(copied) => ingest.files.push(copied),
                Line::Complete { at } => ingest.complete = Some(at),
                Line::Stopped(stopped) => ingest.stopped = Some(stopped),
                Line::AtDepot { hash, at } => {
                    ingest.at_depot.insert(hash);
                    ingest.confirmed = ingest.confirmed.max(Some(at));
                }
                Line::Told { .. } => ingest.told = true,
                Line::Published { path, .. } => {
                    ingest.published.insert(path);
                }
                Line::Moved {
                    folder,
                    day,
                    camera,
                    ..
                } => ingest.move_to(folder, day, camera),
                Line::Released { .. } => ingest.released = true,
            }
        }
        // A damaged line in the middle must not make a card look complete.
        if ingest.files.len() != ingest.started.files {
            ingest.complete = None;
        }
        Some(ingest)
    }

    fn move_to(&mut self, folder: String, day: u16, camera: String) {
        let before = std::mem::replace(&mut self.started.folder, folder);
        for file in &mut self.files {
            if let Some(rest) = file.path.strip_prefix(&before) {
                file.path = format!("{}{rest}", self.started.folder);
            }
        }
        (self.started.day, self.started.camera) = (day, camera);
    }

    /// Stops a copy whose folder another workstation filled with another card
    /// at the same time: the team has another content at one of its places.
    pub fn find_dispute(&mut self, team: impl Fn(&str) -> Option<Hash>) {
        let lost = |file: &&Copied| team(&file.path).is_some_and(|hash| hash != file.hash);
        if let Some(file) = self.files.iter().find(lost) {
            self.stopped = Some(Stopped {
                code: FOLDER_TAKEN.to_owned(),
                path: file.path.clone(),
                message: "another workstation gave this folder to another card".to_owned(),
            });
        }
    }

    pub fn is_disputed(&self) -> bool {
        let stopped = self.stopped.as_ref();
        stopped.is_some_and(|stopped| stopped.code == FOLDER_TAKEN)
    }

    /// Whether `later` is the same card, copied whole. Cards are often
    /// plugged in at the same place and have small files in common: one that
    /// was not copied whole must stay in sight. After a dispute, the card
    /// goes to another folder.
    pub fn is_covered_by(&self, later: &Self) -> bool {
        let (this, then) = (&self.started, &later.started);
        if later.complete.is_none()
            // What is said of loose files is not said of a card.
            || (then.loose && !this.loose)
            || this.source != then.source
            || (this.folder != then.folder && !self.is_disputed())
            || this.files > then.files
            || this.bytes > then.bytes
        {
            return false;
        }
        let there: BTreeSet<_> = later.on_card().collect();
        self.on_card().all(|file| there.contains(&file))
    }
}

impl Ingest {
    /// The files copied, by their path on the card.
    pub fn on_card(&self) -> impl Iterator<Item = (&str, Hash)> {
        let start = self.started.folder.len() + 1;
        let files = self.files.iter();
        files.filter_map(move |file| {
            let path = file.source.as_deref().or(file.path.get(start..))?;
            Some((path, file.hash))
        })
    }
}

/// Every report of a folder, the oldest first.
pub fn read_all(folder: &Path) -> Vec<Ingest> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|found| found == EXTENSION))
        .collect();
    files.sort();
    files.iter().filter_map(|file| Ingest::read(file)).collect()
}

/// What each file had in it when it was copied, the latest report first.
pub fn contents(folder: &Path) -> BTreeMap<String, (Stamp, Hash)> {
    read_all(folder)
        .into_iter()
        .flat_map(|ingest| ingest.files)
        .map(|file| (file.path, (file.stamp, file.hash)))
        .collect()
}
