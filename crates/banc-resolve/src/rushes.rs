//! What [`Bridge`](crate::bridge::Bridge) does with rushes: brings them into
//! bins, and has Resolve render their proxies one at a time.
//!
//! Resolve's scripting interface makes no proxy. The documented route is a
//! render, which needs a timeline: Banc makes one that holds a single clip,
//! adds one job, starts that job only, and deletes both. Everything it makes
//! has one name, the `tag`. See `docs/resolve-bridge.md`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::bridge::Database;
use crate::metadata::Metadata;

/// How a tag starts. The rest is different each time.
pub const TAG: &str = "Banc proxy ";

/// The open project, the only one that a call may touch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    pub library: Database,
    /// Resolve's identifier.
    pub project: String,
}

/// Files of the project that no clip ever had: cards, or folders of rushes,
/// sounds, images and videos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportRushes {
    #[serde(flatten)]
    pub place: Place,
    /// The project's folder, as each system writes it, this workstation
    /// first: a colleague may have imported the same files.
    pub roots: Vec<String>,
    pub folders: Vec<Folder>,
    /// Nobody asked for it: nothing is done if it disturbs the person.
    pub quiet: bool,
    /// For how long to give files to Resolve, which answers nobody meanwhile.
    pub seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Folder {
    /// On this workstation.
    pub folder: PathBuf,
    /// A card: what is below is of the same bin. Otherwise the folders below
    /// have their own.
    pub deep: bool,
    /// From the first level of the Media Pool. Made if they are not there.
    pub bins: Vec<String>,
    /// The verified files, by their path in the project. Nothing else is
    /// imported.
    pub files: Vec<String>,
    /// Among them, those to import. The others are only there for the image
    /// sequences: one of which an image had a clip once does not come back.
    pub fresh: Vec<String>,
    /// What the cameras wrote, by path among the fresh ones. It only goes in
    /// the empty fields of the clips that this call makes. A clip that does
    /// not get it is as good: no answer tells of it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, Metadata>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Importing {
    Done(RushesImported),
    /// Several clips are selected, which nothing could put back. Only for a
    /// quiet import.
    Selecting,
    OtherLibrary,
    OtherProject,
}

/// Read back from the Media Pool. Each fresh file of the folders that were
/// looked at is in one of the lists, unless its bin comes later.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct RushesImported {
    /// Clips, as Resolve groups files.
    pub imported: usize,
    /// There before the call, in any bin.
    pub already: usize,
    /// The files of all these clips.
    pub there: Vec<String>,
    /// Given to Resolve, and not in the Media Pool.
    pub refused: Vec<String>,
    /// Files that Resolve does not list as media.
    pub unread: Vec<String>,
    /// Images that go with others whose clip a person deleted.
    pub apart: Vec<String>,
    /// Originals whose clip is on its proxy, which is in `there`: the team was
    /// not told. They go into that clip ([`crate::links`]).
    #[serde(default)]
    pub proxied: Vec<String>,
    /// Bins that Resolve did not make or open: a colleague may hold them.
    pub later: Vec<Vec<String>>,
    /// The time was over, or the person went to another bin: ask again.
    pub more: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Names {
    pub count: usize,
    /// The first ones.
    pub names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Listed {
    Clips { clips: Vec<Rush> },
    OtherLibrary,
    OtherProject,
}

/// A clip whose file is in a folder of rushes, of this project or not.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Rush {
    pub id: String,
    pub name: String,
    pub path: String,
    /// It has one, wherever it is.
    pub proxy: bool,
    pub frames: Option<u64>,
    pub fps: Option<f64>,
    /// `None` for a sound.
    pub size: Option<(u32, u32)>,
    /// A person gave it an input LUT, which a render would write into the
    /// proxy.
    pub lut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StartProxy {
    #[serde(flatten)]
    pub place: Place,
    pub tag: String,
    pub clip: String,
    /// The path it has. With another one, nothing is done.
    pub path: String,
    /// An empty folder.
    pub output: PathBuf,
    /// `DNXHRLB` or `PRORES422LT`, in capitals and without spaces.
    pub codec: &'static str,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Starting {
    Started {
        job: String,
        /// Where the person was: Resolve goes to its Deliver page.
        page: Option<String>,
    },
    /// Resolve is as it was, unless the reason says otherwise.
    NotStarted {
        reason: NotStarted,
    },
    OtherLibrary,
    OtherProject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotStarted {
    /// Resolve renders something else.
    Rendering,
    /// The project has no target folder, or Resolve does not tell it: it
    /// could not be put back.
    NoTarget,
    /// The render settings are not as they were after Banc put them back.
    SettingsLost,
    /// This Resolve does not write the format.
    NoCodec,
    /// No bin or timeline can be made, as when a colleague holds the bins.
    Held,
    /// The clip is gone, has another file or a proxy.
    Changed,
    /// The project manages colors, and the timeline would too.
    Color,
    /// Resolve did not take a setting or the job.
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FollowProxy {
    #[serde(flatten)]
    pub place: Place,
    pub job: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Following {
    Job(Progress),
    /// Someone removed it from the queue.
    Gone,
    OtherLibrary,
    OtherProject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Progress {
    /// Resolve renders.
    pub running: bool,
    pub percent: u8,
    pub failed: bool,
}

/// Asks to delete everything that has a tag, and nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SweepProxy {
    #[serde(flatten)]
    pub place: Place,
    pub tag: String,
    pub output: PathBuf,
    pub page: Option<String>,
    /// Stop the render, if it can only be this one.
    pub stop: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Sweeping {
    Clean,
    /// The bin holds something else, and stays.
    Left,
    /// As [`NotStarted::SettingsLost`].
    SettingsLost,
    /// Resolve renders. Nothing was done.
    Rendering,
    OtherLibrary,
    OtherProject,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AttachProxies {
    #[serde(flatten)]
    pub place: Place,
    pub tag: String,
    pub output: PathBuf,
    pub proxies: Vec<Proxy>,
    /// Link those that are the same. Otherwise only compare.
    pub link: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Proxy {
    pub clip: String,
    pub path: String,
    pub file: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Attaching {
    /// In the order of the request. Those at its end that have no outcome
    /// were not tried: the time was over.
    Tried {
        outcomes: Vec<Attached>,
    },
    OtherLibrary,
    OtherProject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attached {
    /// Same length, frame rate and start. Not linked, as asked.
    Same,
    /// Read back.
    Linked,
    /// The clip had a proxy.
    Already,
    Different,
    /// Resolve does not read the file.
    Unreadable,
    /// The clip is gone, or has another file.
    Changed,
    Refused,
}
