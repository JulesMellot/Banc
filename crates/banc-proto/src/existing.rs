//! What `banc-agent project existing` and `banc-session existing` say to each
//! other about the files of a Resolve project that was begun without Banc.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::hash::Hash;

/// A file that the Media Pool uses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    /// As Resolve gives it.
    pub path: String,
    /// Where it was found, if it is not there any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// Of a proxy: the path of its original, as Resolve gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_of: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub files: Vec<Wanted>,
    /// The folders whose videos are rushes, among [`Plan::videos`]. `None`:
    /// as their name tells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rushes: Option<BTreeSet<String>>,
    /// Where to look for the missing files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// In the order of [`Request::files`].
    pub files: Vec<Planned>,
    /// Copied to the rushes, most often with more than the project uses.
    pub cards: Vec<Source>,
    /// Folders of videos that no camera signed: a person knows whether they
    /// are rushes, which stay on demand, or go to everyone.
    pub videos: Vec<Source>,
    /// Files to copy, and their size. Those already copied do not count.
    pub count: usize,
    pub bytes: u64,
    /// Free on the volume.
    pub available: u64,
    pub fits: bool,
    /// Of the missing files, what [`Request::search`] holds.
    pub matches: Vec<Match>,
    /// The folder was too large, or could not be read whole.
    pub search_cut: bool,
}

/// A folder of the disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub folder: String,
    /// Files to copy from it.
    pub files: usize,
    pub bytes: u64,
    pub rushes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Planned {
    pub path: String,
    #[serde(flatten)]
    pub place: Place,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Place {
    Copy {
        to: Kind,
        bytes: u64,
    },
    /// Already a file of the project.
    Inside,
    /// Not on this workstation.
    Missing,
    Left {
        reason: Why,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Rushes,
    Proxy,
    Audio,
    Graphics,
    Video,
}

/// Why a file is not in the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Neither a sound, an image, a video nor a rush.
    UnknownType,
    /// A folder, a device.
    NotAFile,
    /// A name that does not exist on the three systems.
    BadName,
    /// A rush of another project of Banc.
    OtherProject,
    /// An image sequence with a hole.
    PartOfSequence,
    /// A proxy whose original is not taken.
    NoOriginal,
    Unreadable,
    /// The last ones are met during the copy, and may not last.
    Busy,
    NoSpace,
    Disk,
    NotPublished,
}

impl Why {
    /// Whether asking again may be enough.
    pub fn may_pass(self) -> bool {
        use Why::{Busy, Disk, NoSpace, NotPublished, Unreadable};
        matches!(self, Busy | Disk | NoSpace | NotPublished | Unreadable)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copied {
    /// [`Wanted::path`].
    pub path: String,
    #[serde(flatten)]
    pub result: End,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum End {
    /// In the project, verified and published.
    Ready {
        /// Path in the project.
        target: String,
        /// The same on this workstation, as Resolve writes it.
        file: String,
    },
    Inside,
    Missing,
    Left {
        reason: Why,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    /// A file, or the folder being published.
    pub path: String,
}

/// A file that has the name of a missing one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Match {
    /// The missing one, as Resolve gives it.
    pub path: String,
    pub at: String,
    pub size: u64,
    /// Two files with the same size and the same ends have the same mark:
    /// copies of one another, as far as a quick look can tell.
    pub mark: Hash,
}
