//! What [`Bridge`](crate::bridge::Bridge) does for a render that someone
//! asked: looks at the timelines and the presets, renders one timeline of a
//! temporary project, and removes that project.
//!
//! The temporary project has a name that nobody else uses: [`TAG`], then what
//! is different each time. Only a project with such a name is ever rendered,
//! closed without being saved, or deleted. See `docs/resolve-bridge.md`.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::bridge::Database;
use crate::rushes::Place;

/// How the name of a temporary project starts. `renders.py` has the same.
pub const TAG: &str = "Banc render ";

/// Whether Banc made this project to render it, here or on the workstation
/// of a colleague: nothing else of Banc looks at it.
pub fn is_temporary(name: &str) -> bool {
    name.starts_with(TAG)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Look {
    #[serde(flatten)]
    pub place: Place,
    /// Also give the files of this timeline.
    pub timeline: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Looked {
    Found(Contents),
    OtherLibrary,
    OtherProject,
}

/// What can be rendered in the open project, with the names of Resolve.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Contents {
    pub timelines: Vec<String>,
    /// The timeline that is open.
    pub current: Option<String>,
    pub presets: Vec<String>,
    /// The files of the timeline asked for, as
    /// [`TimelineSources::paths`](crate::bridge::TimelineSources::paths).
    /// Those of the whole project if it holds a clip that Resolve does not
    /// open. `None` if no timeline has this name, or if several do.
    pub sources: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StartRender {
    /// A temporary project. Another one is refused.
    #[serde(flatten)]
    pub place: Place,
    pub timeline: String,
    pub preset: String,
    pub folder: PathBuf,
    /// Without its extension, which comes from the preset.
    pub file: String,
    /// Close the project and open it again first: files came since, and
    /// Resolve looks for them when it opens a project.
    pub reload: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RenderStart {
    Started { job: String },
    NotStarted { reason: NotRendered },
    OtherLibrary,
    OtherProject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotRendered {
    /// No timeline has this name, or several do.
    Timeline,
    Preset,
    /// Resolve renders something else.
    Rendering,
    /// Resolve did not open the project again.
    NotReloaded,
    /// The drawings of a review would show in it.
    Review,
    /// Resolve did not take a setting or the job.
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemoveProject {
    pub library: Database,
    /// The name Banc gave to it. Without [`TAG`], refused.
    pub name: String,
    /// Its identifier, once known. An open project with another one stays.
    pub id: Option<String>,
    /// If it is open, stop its render and close it without saving it.
    pub close: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Removing {
    /// Read back.
    Removed {
        was_open: bool,
    },
    /// The library has no such project.
    Absent,
    /// It is open, and was not to be closed.
    Open,
    /// Resolve did not close it, or did not delete it.
    Kept,
    OtherLibrary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Quitting {
    /// Resolve accepted. It takes a moment to close.
    Quitting,
    /// Somebody works there.
    ProjectOpen,
}
