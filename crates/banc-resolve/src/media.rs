//! What a project uses, all of it: for a project that is brought into Banc.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::rushes::Place;

/// The name of the bin that [`crate::bridge::Bridge::compare`] makes and
/// deletes.
pub const TAG: &str = "Banc comparaison";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Pool {
    Listed(Media),
    OtherLibrary,
    OtherProject,
}

/// The Media Pool, whatever the timelines do with it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Media {
    pub clips: Vec<Used>,
    /// Names of the clips made in Resolve, without a file: compound, multicam
    /// and Fusion clips, generators. What they hold cannot be read, except
    /// that their clips are in the Media Pool too.
    pub made: Vec<String>,
    pub timelines: usize,
}

/// A clip with a file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Used {
    pub id: String,
    pub name: String,
    /// As Resolve gives it: in the form of any system, whether the file is
    /// there or not, and `name.[0001-0240].dpx` for an image sequence.
    pub path: String,
    pub proxy: Option<String>,
    /// Sound recorded apart and synchronized with it.
    pub sounds: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Compare {
    #[serde(flatten)]
    pub place: Place,
    pub tag: String,
    pub files: Vec<Candidate>,
}

/// A file that may be the media of a clip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    pub clip: String,
    /// The path that the clip has. With another one, nothing is compared.
    pub path: String,
    pub file: PathBuf,
    /// Also the same size in pixels, which a proxy does not have.
    pub exact: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Comparing {
    /// In the order of the request. Those at its end that have no outcome
    /// were not compared: the time was over.
    Compared {
        outcomes: Vec<Likeness>,
    },
    OtherLibrary,
    OtherProject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Likeness {
    /// Same length, frame rate and start.
    Same,
    /// One of them differs.
    Different,
    /// None that Resolve gives differs, and it does not give them all, as for
    /// a still or a sound.
    Unknown,
    /// Resolve does not read the file.
    Unreadable,
    /// The clip is gone, or has another file.
    Changed,
    /// The Media Pool takes nothing now.
    Refused,
}
