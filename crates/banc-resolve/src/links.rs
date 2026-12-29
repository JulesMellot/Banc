//! What [`Bridge`](crate::bridge::Bridge) does with the clips that were made
//! from their proxies: it gives them the originals of the camera.
//!
//! The two files show the same pictures in another size. So a clip is changed
//! only if both have the same frames, rate and start, and is given its proxy
//! back if anything moved. See `docs/resolve-bridge.md`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::rushes::Place;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkOriginals {
    #[serde(flatten)]
    pub place: Place,
    pub clips: Vec<OnProxy>,
    /// Nobody asked for it: nothing is done if it disturbs the person.
    pub quiet: bool,
    /// A person accepts what [`Linked::Doubt`] says.
    pub agreed: bool,
    /// After this long, no other group of clips is started.
    pub seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OnProxy {
    /// Identifier in the Media Pool.
    pub id: String,
    /// The path it has, as Resolve gives it. With another one, nothing is done.
    pub from: String,
    /// Both on this workstation.
    pub original: PathBuf,
    pub proxy: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Linking {
    Tried {
        /// In the order of the request. Those at its end that have no outcome
        /// were not tried: the time was over, or one of them stops the rest.
        outcomes: Vec<Linked>,
        /// Clips that got their original, and have a grade that was made on
        /// the picture of the proxy.
        graded: Vec<String>,
    },
    /// Several clips are selected, which nothing could put back. Only for a
    /// quiet request.
    Selecting,
    OtherLibrary,
    OtherProject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Linked {
    /// Read back: it is on its original, with its proxy.
    Linked,
    /// It was.
    Already,
    /// The clip is gone, or has another file.
    Changed,
    /// It has a proxy or a synchronized sound of its own.
    Attached,
    /// Not the same length, frame rate or start.
    Different,
    /// The framing or the sound of the timelines may change: only with the
    /// agreement of a person.
    Doubt,
    /// Resolve does not read the original.
    Unreadable,
    FileMissing,
    /// Resolve did nothing.
    Refused,
    /// Something changed, and the clip is on its proxy again as before.
    Undone,
    /// Something changed, and did not come back.
    NotUndone,
    /// Another project was opened, or a render started, during the change.
    Unchecked,
}

impl Linked {
    /// Nothing else is to be changed on this version of Resolve until a
    /// person looked.
    pub fn stops(self) -> bool {
        matches!(self, Self::Undone | Self::NotUndone)
    }
}
