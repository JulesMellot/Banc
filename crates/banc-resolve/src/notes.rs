//! What [`Bridge`](crate::bridge::Bridge) does with what the team says of a
//! clip: a green flag for a good take, and the comments of the clip.
//!
//! An order says what Banc put there itself. Any other flag and any other
//! words are those of a person, and stay. See `docs/resolve-bridge.md`.

use serde::{Deserialize, Serialize};

use crate::rushes::Place;

/// The flag of a good take, in the names of Resolve.
pub const FLAG: &str = "Green";
/// The field of the metadata that holds the words.
pub const FIELD: &str = "Comments";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlaceNotes {
    #[serde(flatten)]
    pub place: Place,
    pub clips: Vec<Note>,
    /// After this long, no other clip is started.
    pub seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Note {
    /// Identifier in the Media Pool.
    pub id: String,
    /// The path it has, as Resolve gives it. With another one, nothing is done.
    pub path: String,
    pub good: bool,
    /// Empty for none.
    pub text: String,
    /// What Banc put there before.
    pub our_flag: bool,
    pub our_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Noting {
    Tried {
        /// In the order of the request. Those at its end that have no outcome
        /// were not tried: the time was over.
        outcomes: Vec<Noted>,
    },
    OtherLibrary,
    OtherProject,
}

/// `flag` and `text` are what is Banc's on the clip from now on.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Noted {
    /// Read back, or left as a person wants it.
    Placed { flag: bool, text: String },
    /// This version of Resolve did not do all of it.
    Refused { flag: bool, text: String },
    /// The clip is not there any more, or has another file.
    Changed,
}
