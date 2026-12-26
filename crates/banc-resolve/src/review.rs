//! What people said of an export, in the timeline it came from.
//!
//! A comment is a marker, known by its custom data ([`MARK`]). A drawing is a
//! picture on a video track that Banc adds above the others, known by its
//! file ([`banc_proto::review::is_picture`]). Both are in the project of
//! Resolve, which the team shares, so any workstation knows them. See
//! `docs/resolve-bridge.md`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::rushes::Place;

/// The name of the tracks. `bridge.py` has the same.
pub const TRACK: &str = "Banc review";
/// How the custom data of a marker starts. The number of the comment follows,
/// then what tells whether a person changed the marker since.
pub const MARK: &str = "banc-review:";
/// Drawings at the same moment go one above the other, up to so many tracks.
pub const MOST_TRACKS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ReviewLook {
    Found(Box<Shown>),
    NoTimeline,
    OtherLibrary,
    OtherProject,
}

/// The open timeline. The frames count from its start.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Shown {
    pub id: String,
    pub name: String,
    /// Its start time code, counted in frames.
    pub start: i64,
    pub frames: i64,
    /// As Resolve writes them: empty if it does not say.
    pub rate: String,
    pub drop_frame: bool,
    pub width: String,
    pub height: String,
    /// All of them, since a frame holds one marker.
    pub markers: Vec<Marker>,
    /// Those of Banc.
    pub tracks: Vec<Track>,
    pub pictures: Vec<Picture>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Marker {
    pub frame: i64,
    pub color: String,
    pub name: String,
    pub note: String,
    /// Only what starts with [`MARK`]: the others are of someone else.
    pub custom: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Track {
    pub enabled: bool,
    /// Clips that someone put beside the drawings.
    pub others: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Picture {
    /// Of its file, in lower case.
    pub name: String,
    pub start: i64,
    pub end: i64,
    /// `false`: someone moved it to a track of theirs.
    pub ours: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AddReview {
    #[serde(flatten)]
    pub place: Place,
    /// The timeline that was looked at. With another one open, nothing is
    /// done.
    pub timeline: String,
    /// For the clips, from the first level of the Media Pool.
    pub bins: Vec<String>,
    pub pictures: Vec<NewPicture>,
    pub markers: Vec<NewMarker>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NewPicture {
    pub path: PathBuf,
    pub start: i64,
    /// At least one frame, and inside the timeline.
    pub length: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NewMarker {
    pub frame: i64,
    pub color: String,
    pub name: String,
    pub note: String,
    pub custom: String,
    /// The custom data of the marker of Banc that this one replaces.
    pub instead: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Adding {
    /// In the order of the request, whether each one is there, read back.
    Added {
        pictures: Vec<bool>,
        markers: Vec<bool>,
    },
    /// Something else had moved. What was added is gone again, and all is as
    /// before.
    Undone,
    /// The same, and something is still not as before.
    NotUndone,
    NoTimeline,
    OtherTimeline,
    OtherLibrary,
    OtherProject,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemoveReview {
    #[serde(flatten)]
    pub place: Place,
    pub timeline: String,
    /// See [`AddReview::bins`]. Deleted once it is empty.
    pub bins: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Clearing {
    Removed {
        /// Tracks with a clip of someone, and pictures that someone put
        /// elsewhere: they stay.
        kept: usize,
        /// What Resolve did not take away.
        left: usize,
    },
    NotUndone,
    NoTimeline,
    OtherTimeline,
    OtherLibrary,
    OtherProject,
}
