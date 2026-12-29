//! What the rest of Banc can ask of an open Resolve.
//!
//! The interface and its rules are described in `docs/resolve-bridge.md`.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::links::{LinkOriginals, Linking};
use crate::media::{Compare, Comparing, Pool};
use crate::notes::{Noting, PlaceNotes};
use crate::renders::{Look, Looked, Quitting, RemoveProject, Removing, RenderStart, StartRender};
use crate::review::{AddReview, Adding, Clearing, RemoveReview, ReviewLook};
use crate::rushes::{
    AttachProxies, Attaching, FollowProxy, Following, ImportRushes, Importing, Listed, Place,
    StartProxy, Starting, SweepProxy, Sweeping,
};
use crate::settings::{Key, Setting};

/// Clips returned by one [`Bridge::observe`]. The next call gives the rest.
pub const CLIPS_PER_CALL: usize = 1000;

/// Jobs of the render queue whose state is asked in one [`Bridge::observe`],
/// the last ones added first.
pub const RENDERS_PER_CALL: usize = 200;

/// A conversation with the Resolve of the user session.
///
/// Every call blocks, for a limited time: from async code, use
/// `spawn_blocking`. `&mut self` keeps the calls one at a time. Only a
/// program of the user session may hold a bridge, never the service.
pub trait Bridge: Send {
    /// The state of Resolve, its database, the open project, and what
    /// `watch` adds, in one process. Changes nothing in Resolve.
    fn observe(&mut self, watch: &Watch<'_>) -> Result<Observation, BridgeError>;

    /// Connects Resolve to the library `wanted` if it is declared there.
    /// Selecting a library closes the open project, whichever library it
    /// belongs to: `how` says what is allowed. The answer never tells which
    /// other libraries this workstation has.
    fn join(&mut self, wanted: &Database, how: Join) -> Result<Joining, BridgeError>;

    /// Opens a project of the library in `order`, or creates it. Does
    /// nothing if Resolve is on another library. The project is recognized
    /// by its identifier, never by its name alone.
    fn open(&mut self, order: &Order) -> Result<Opening, BridgeError>;

    /// Gives the open project its settings and, if it was just created, its
    /// name. Each setting is read back. A project that holds media or a
    /// timeline only gets those of [`Setup::always`].
    fn set_up(&mut self, setup: &Setup) -> Result<Settled, BridgeError>;

    /// Writes a project of the library to a `.drp` file. Never opens, closes
    /// or switches a project.
    fn export(&mut self, export: &Export) -> Result<Exported, BridgeError>;

    /// Adds the project of a `.drp` file to the library, under a name that
    /// no project has. Never replaces one, and does not open it.
    fn import(&mut self, import: &Import) -> Result<Imported, BridgeError>;

    /// The files that the current timeline uses, those of the timelines
    /// nested in it included. Changes nothing in Resolve, and reads nothing
    /// of another project or library than the one in `wanted`.
    fn sources(&mut self, wanted: &Sources) -> Result<Sourced, BridgeError>;

    /// Points clips at other files with the same content, in the open
    /// project. Compares, before and after, what every timeline does with
    /// the clips and what a person gave to each: after the first clip, then
    /// after groups that grow. On a difference the group goes back to its
    /// files and its clips are tried one by one. The one that moves something
    /// goes back, and the clips after it are not tried. Does not save the
    /// project.
    fn replace(&mut self, order: &Replace) -> Result<Replacing, BridgeError>;

    /// Adds verified rushes to their bin, as Resolve groups them. What the
    /// Media Pool holds already, wherever it is, is not added again. Stops
    /// after some seconds, so that Resolve is never held for long. The
    /// person's page, timeline, bin and selected clip come back. Does not
    /// save the project.
    fn import_rushes(&mut self, order: &ImportRushes) -> Result<Importing, BridgeError>;

    /// The clips that use rushes, with what their proxies must be like.
    /// Changes nothing.
    fn rushes(&mut self, place: &Place) -> Result<Listed, BridgeError>;

    /// Starts the render of one clip in a timeline of its own, and returns.
    /// The jobs of the queue are not touched, and the render settings are
    /// back, compared, before the render starts. Does nothing during another
    /// render.
    fn start_proxy(&mut self, order: &StartProxy) -> Result<Starting, BridgeError>;

    /// Where the job of [`Bridge::start_proxy`], or of
    /// [`Bridge::start_render`], stands.
    fn follow_proxy(&mut self, job: &FollowProxy) -> Result<Following, BridgeError>;

    /// Deletes what a tag left in Resolve, even after a call that was cut,
    /// and puts the render settings back if that call did not.
    fn sweep_proxy(&mut self, order: &SweepProxy) -> Result<Sweeping, BridgeError>;

    /// Compares files with the clips they are the proxies of, and links them.
    fn attach_proxies(&mut self, order: &AttachProxies) -> Result<Attaching, BridgeError>;

    /// Gives clips that were made from their proxies the originals of the
    /// camera, with the proxies linked. Every timeline is compared before and
    /// after, and a clip that would not be the same goes back. Saves nothing.
    fn link_originals(&mut self, order: &LinkOriginals) -> Result<Linking, BridgeError>;

    /// Puts what the team says of clips on these clips. What a person put
    /// there stays. Saves nothing.
    fn place_notes(&mut self, order: &PlaceNotes) -> Result<Noting, BridgeError>;

    /// Everything in the Media Pool, with what Resolve knows of each file,
    /// even of one that is gone. Changes nothing.
    fn media(&mut self, place: &Place) -> Result<Pool, BridgeError>;

    /// Whether files are the media that clips use, by what Resolve reads in
    /// them. Each file is in the Media Pool for as long as it takes.
    fn compare(&mut self, order: &Compare) -> Result<Comparing, BridgeError>;

    /// The names of the timelines and of the render presets of the open
    /// project, and the files of one of the timelines. Changes nothing.
    fn look_at_renders(&mut self, look: &Look) -> Result<Looked, BridgeError>;

    /// Starts the render of a timeline in one file, in a temporary project
    /// that Banc made, and returns. The other jobs of its queue stay there.
    fn start_render(&mut self, order: &StartRender) -> Result<RenderStart, BridgeError>;

    /// Deletes a temporary project that Banc made, and no other project.
    fn remove_project(&mut self, order: &RemoveProject) -> Result<Removing, BridgeError>;

    /// Closes Resolve if no project is open. Says the same if it was closed.
    fn quit(&mut self) -> Result<Quitting, BridgeError>;

    /// What the open timeline is, and what Banc added to it from a review.
    /// Changes nothing.
    fn look_at_review(&mut self, place: &Place) -> Result<ReviewLook, BridgeError>;

    /// Adds markers and pictures to the open timeline. Everything else of it
    /// is compared before and after: with a difference, what was just added
    /// goes away again.
    fn add_review(&mut self, order: &AddReview) -> Result<Adding, BridgeError>;

    /// Takes away from the open timeline what [`Bridge::add_review`] added,
    /// whoever added it, and nothing else.
    fn remove_review(&mut self, order: &RemoveReview) -> Result<Clearing, BridgeError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Replace {
    pub library: Database,
    /// Identifier of the project, which must be the open one.
    pub project: String,
    pub clips: Vec<Replacement>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Replacement {
    /// [`Clip::id`].
    pub id: String,
    /// The path it has, as Resolve gave it. With another one, it is not
    /// touched.
    pub from: String,
    pub to: String,
    /// The proxy that the clip has. Without this, a clip with a proxy is left
    /// alone.
    pub proxy: Option<ProxySwap>,
    /// Its file is not on this workstation, and a person agreed to this one.
    /// The clip could not go back.
    pub offline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProxySwap {
    /// As Resolve gave it. With another one, the clip is not touched.
    pub from: String,
    /// The copy to link, compared with the clip before. `None`: the clip may
    /// lose its proxy.
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Replacing {
    /// In the order of the request. The clips at its end that have no
    /// outcome were not tried: a clip before them moved something, or the
    /// time was over.
    Tried {
        outcomes: Vec<Swap>,
    },
    OtherLibrary,
    /// Another project is open, or none.
    OtherProject,
}

/// What became of one clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Swap {
    /// It has the new path, and nothing moved.
    Replaced,
    /// It had the new path before the call. Nothing was compared.
    Already,
    /// It is not in the project any more, or has another path.
    Changed,
    /// It has synchronized sound, or a proxy that nobody spoke of. It could
    /// lose them.
    Attached,
    /// One of the files is not on this workstation: the clip could not go
    /// back.
    FileMissing,
    /// Resolve did not do it, as in a bin that a colleague holds.
    Refused,
    /// Something moved. The clip is back on its file, and all is as before.
    Undone,
    /// Something moved, and is not as before.
    NotUndone,
    /// The project closed before the comparison.
    Unchecked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Sources {
    pub library: Database,
    /// Identifier of the project, which must be the open one.
    pub project: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Sourced {
    Timeline(TimelineSources),
    /// The project shows no timeline.
    NoTimeline,
    OtherLibrary,
    /// Another project is open, or none.
    OtherProject,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TimelineSources {
    pub name: String,
    /// Each one once, as Resolve gives it: in the form of any system, and
    /// `name.[0001-0240].dpx` for an image sequence. The sound files
    /// synchronized with a clip are there too.
    pub paths: Vec<String>,
    /// Items without a clip: titles, generators, adjustment clips.
    pub generated: usize,
    /// Names of the clips without a file that Resolve's interface does not
    /// open: compound and multicam clips.
    pub unopened: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Export {
    pub library: Database,
    /// Identifier of the project. Resolve only tells that of the open one: a
    /// closed project goes by its name, which must be there once.
    pub project: String,
    /// Its name when it was last seen open.
    pub name: String,
    /// If it is the open one, save it first: a person asked for a version.
    pub save: bool,
    /// Where to write it. Resolve replaces a file that is there.
    pub file: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Exported {
    /// The file is there, and holds something.
    Exported {
        name: String,
    },
    OtherLibrary,
    /// No project has this name, or several do.
    NotFound,
    NotSaved,
    NotExported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Import {
    pub library: Database,
    pub file: PathBuf,
    /// The names to try, the preferred one first.
    pub names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Imported {
    /// The library has it, under this name. Read back.
    Imported {
        name: String,
    },
    OtherLibrary,
    /// Every name is taken. Nothing was done.
    NoName,
    NotImported,
}

/// The project [`Bridge::open`] has to open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Order {
    pub library: Database,
    pub target: Target,
    pub leave: Leave,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    /// It exists. `name` is only where to look first: it may have been
    /// renamed, and another project may have taken the name.
    Known { id: String, name: String },
    /// Opens the project with this name, or creates it. Only for a name that
    /// Banc alone gives ([`banc_proto::project::provisional_name`]).
    New { name: String },
}

/// What to do with the project that is open. Whatever this says, a project
/// that cannot be saved stays open, and one that was never saved and holds
/// nothing, as Resolve opens when it starts, counts as none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum Leave {
    Never,
    /// Only this one, which Banc has just created.
    Only {
        id: String,
    },
    /// The person agreed: save it, then leave it.
    Agreed,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Opening {
    /// `created` is false if it was there already.
    Opened {
        project: Project,
        created: bool,
    },
    /// Resolve is not on the library asked for. Nothing was done.
    OtherLibrary,
    ProjectOpen,
    ProjectNotSaved,
    /// No project has this identifier, or the search took too long.
    NotFound,
    /// Resolve did not open it, or did not create it.
    NotLoaded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Setup {
    pub library: Database,
    /// Identifier of the project, which must be the open one.
    pub project: String,
    /// The name it was created under.
    pub provisional: String,
    /// The name it gets, if no project of the library has it.
    pub name: String,
    /// Also when it holds something: it was just imported from a version.
    pub imported: bool,
    /// For a project that has its provisional name and holds nothing.
    pub first: Vec<Setting>,
    /// For any project.
    pub always: Vec<Setting>,
    /// Among `always`, the folders to leave alone when the project holds one
    /// of another system: a colleague's Mac may need what a PC cannot reach.
    pub keep: Vec<Key>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Settled {
    Done {
        /// The project's name now.
        name: String,
        /// Those that were given to it.
        settings: Vec<SettingResult>,
    },
    /// Another project or library was opened meanwhile.
    OtherProject,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SettingResult {
    pub key: Key,
    pub outcome: SettingOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingOutcome {
    /// Resolve gave the wanted value back.
    Applied,
    /// Resolve accepted it, and has no function to read it.
    Accepted,
    /// The folder of another system was left in place ([`Setup::keep`]).
    Kept,
    Refused,
}

/// What [`Bridge::join`] may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Join {
    /// Only look.
    Look,
    /// Select the library if no project is open.
    WhenIdle,
    /// The person agreed: save the open project, then select the library.
    /// A project that cannot be saved stays open.
    CloseProject,
}

/// Where the workstation stands with the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Joining {
    /// Resolve is connected to it. Read back, not assumed.
    Joined,
    /// Resolve does not know it: a person must declare it.
    NotDeclared,
    /// A PostgreSQL library has this name, but Resolve does not say where it
    /// is. It was left alone.
    Unrecognized,
    /// Declared. A project is open, so nothing was done.
    ProjectOpen,
    /// Declared. The open project could not be saved, so it stays open.
    ProjectNotSaved,
    /// Declared, and Resolve is on another library: only looked, or Resolve
    /// did not select it.
    NotSelected,
}

/// What [`Bridge::observe`] reads besides the state and the open project.
#[derive(Debug, Clone, Copy, Default)]
pub struct Watch<'a> {
    /// The clips of the Media Pool that this index does not hold.
    pub clips: Option<&'a ClipIndex>,
    /// The items of the current timeline.
    pub timeline: bool,
    /// The render queue. The jobs given here are known to be finished, and
    /// are not described again.
    pub renders: Option<&'a BTreeSet<String>>,
    /// With the renders: the jobs whose timeline was read already, to know how
    /// many of its clips are on their proxies. `None`: do not look.
    pub counted: Option<&'a BTreeSet<String>>,
    /// Also describe a project of a local database. Banc only looks at the
    /// projects of the shared one: leave this off outside a self-test.
    pub local_projects: bool,
    /// Identifier of a project that the caller saw in the team's library,
    /// from an observation that named the library. During a render, it is the
    /// only project that is described.
    pub team_project: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Observation {
    pub resolve: ResolveInfo,
    /// `None` during a render, and only then: Resolve does not say which
    /// library is open. Nothing may be changed in it meanwhile.
    pub database: Option<Database>,
    /// `None` if no project is open, or if it is withheld.
    pub project: Option<Project>,
    /// A project of a local database is open, or one that nobody can place
    /// during a render. Nothing about it was read.
    pub project_withheld: bool,
    /// The clips [`Watch::clips`] does not hold, in no particular order.
    pub clips: Vec<Clip>,
    /// There are more: record these ones and ask again.
    pub more_clips: bool,
    /// `None` if it was not asked for, or if no timeline is open.
    pub timeline: Option<Timeline>,
    /// `None` if it was not asked for, or if this Resolve does not tell:
    /// never to be taken for an empty queue.
    pub renders: Option<Renders>,
    /// With the renders: the name of the open timeline, if the drawings of a
    /// review show in it ([`crate::review`]).
    #[serde(default)]
    pub review_shown: Option<String>,
}

impl Observation {
    /// Resolve renders, whatever it renders.
    pub fn is_rendering(&self) -> bool {
        self.database.is_none() || self.renders.as_ref().is_some_and(|queue| queue.rendering)
    }

    /// Resolve says that this library is open. During a render, it does not.
    pub fn is_on(&self, library: &Database) -> bool {
        self.database.as_ref().is_some_and(|open| open.is(library))
    }
}

/// The render queue of the open project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Renders {
    /// Resolve renders at this moment, a job of this queue or another.
    pub rendering: bool,
    /// Identifiers of all the jobs, in the order of the queue.
    pub queue: Vec<String>,
    /// Those that [`Watch::renders`] does not hold, in the same order.
    pub jobs: Vec<RenderJob>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RenderJob {
    pub id: String,
    pub timeline: String,
    /// The file it writes, or the first one, as Resolve names it.
    pub path: Option<String>,
    /// `None` if Resolve does not say.
    pub percent: Option<u8>,
    /// Resolve gave an error with its state.
    pub failed: bool,
    /// How long the render lasted, in milliseconds, once it is over.
    pub took_ms: Option<u64>,
    /// How many clips of its timeline are on their proxies, read once it
    /// renders. `None`: not asked for ([`Watch::counted`]), or unknown.
    #[serde(default)]
    pub on_proxies: Option<u32>,
}

impl RenderJob {
    /// Resolve says that all of it is written. Its status has a text too,
    /// which is translated: nothing depends on it.
    pub fn is_finished(&self) -> bool {
        self.percent == Some(100) && !self.failed
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ResolveInfo {
    /// `DaVinci Resolve Studio`, `DaVinci Resolve`.
    pub product: String,
    /// `21.1.0.14`.
    pub version: String,
}

/// The database (project library) Resolve is connected to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Database {
    #[serde(rename = "type")]
    pub kind: DatabaseKind,
    pub name: String,
    /// Host of a PostgreSQL server. `None` if Resolve gives none.
    pub address: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DatabaseKind {
    /// Files on this workstation.
    Disk,
    #[serde(rename = "PostgreSQL")]
    PostgreSql,
    /// A type this version of Banc does not know.
    #[serde(other)]
    Other,
}

impl Database {
    /// The same library. Resolve may add PostgreSQL's port to the address.
    pub fn is(&self, wanted: &Self) -> bool {
        self.is_named_like(wanted) && self.host().is_some() && self.host() == wanted.host()
    }

    /// Perhaps the same library: Resolve gave no address to compare.
    pub(crate) fn may_be(&self, wanted: &Self) -> bool {
        self.is_named_like(wanted) && self.host().is_none()
    }

    fn is_named_like(&self, wanted: &Self) -> bool {
        self.kind == wanted.kind && self.name == wanted.name
    }

    fn host(&self) -> Option<&str> {
        let address = self.address.as_deref()?.trim();
        let host = address.strip_suffix(":5432").unwrap_or(address);
        (!host.is_empty()).then_some(host)
    }

    /// A PostgreSQL server that is not at this workstation's own address.
    /// `127.0.0.2` is Banc's tunnel to the team's server. In doubt, the
    /// database counts as local. It does not say that the server is the
    /// team's: compare the name and the address for that.
    pub fn is_shared(&self) -> bool {
        self.kind == DatabaseKind::PostgreSql
            && !matches!(
                self.address.as_deref(),
                None | Some("" | "127.0.0.1" | "localhost" | "::1")
            )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Project {
    /// Resolve's own identifier. Two projects can have the same name.
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Clip {
    /// Identifier in the Media Pool, stable from one call to the next.
    pub id: String,
    pub name: String,
    /// Path on this workstation, as Resolve gives it. `None` for what is
    /// not a file: timeline, compound clip, generator. An image sequence
    /// has a path that names no file.
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Timeline {
    pub id: String,
    pub name: String,
    /// Video tracks then audio tracks, each from left to right.
    pub items: Vec<TimelineItem>,
}

/// Where a piece of media sits in a timeline. All positions are frames.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TimelineItem {
    pub track: TrackKind,
    /// From 1.
    pub track_index: u32,
    pub start: i64,
    pub end: i64,
    /// Part of the source used. `None` if this Resolve does not say.
    pub source_start: Option<i64>,
    pub source_end: Option<i64>,
    /// [`Clip::id`], `None` for a title or a generator.
    pub clip: Option<String>,
    /// [`Clip::path`].
    pub path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Video,
    Audio,
}

/// Why a call gave nothing. None of these comes from a text that Resolve
/// translates.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BridgeError {
    #[error("DaVinci Resolve is not running")]
    ResolveClosed,
    /// Resolve runs and does not answer. It gives the same silence while it
    /// starts, while only its project manager is on the screen, after the
    /// computer slept, and in the free edition: say so to the user only if it
    /// lasts, and never as if the setting were the only cause.
    #[error("DaVinci Resolve does not accept external scripting")]
    ScriptingDisabled,
    #[error("no usable Python 3: {0}")]
    PythonMissing(String),
    /// Resolve renders. It does not say which library is open, and saves and
    /// imports nothing: ask again once the render is over. Nothing was done.
    #[error("DaVinci Resolve is rendering")]
    Rendering,
    /// Resolve hides its library as in a render, and renders nothing: most
    /// likely a dialog waits for a person. That is deduced, so say it with
    /// caution. Banc never answers a dialog. It says nothing of what was
    /// asked for: ask again later.
    #[error("DaVinci Resolve seems to wait for an answer to a dialog")]
    DialogOpen,
    /// Resolve answered no, or nothing.
    #[error("refused by DaVinci Resolve: {0}")]
    Refused(String),
    /// The script was stopped. What it had started may have been done.
    #[error("DaVinci Resolve did not answer in {} seconds", .0.as_secs())]
    TimedOut(Duration),
    /// Not a known state of Resolve: a bug, or a broken installation.
    #[error("the Resolve script failed: {0}")]
    Failed(String),
}

impl BridgeError {
    /// Stable name, for JSON and for the interface text.
    pub fn code(&self) -> &'static str {
        match self {
            Self::ResolveClosed => "resolve_closed",
            Self::ScriptingDisabled => "scripting_disabled",
            Self::PythonMissing(_) => "python_missing",
            Self::Rendering => "rendering",
            Self::DialogOpen => "dialog_open",
            Self::Refused(_) => "refused",
            Self::TimedOut(_) => "timed_out",
            Self::Failed(_) => "failed",
        }
    }
}

/// The clips already dealt with in the open project. The caller keeps it
/// and decides when a clip is recorded, so that a clip received just before
/// a crash or an error is given again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ClipIndex {
    project: Option<String>,
    known: BTreeSet<String>,
}

impl ClipIndex {
    /// The clip will not be given again. Record also a clip kept for later:
    /// the index is not a list of what is left to do. Recording a clip of
    /// another project forgets those of the previous one.
    pub fn record(&mut self, project: &Project, clip: &Clip) {
        if self.project.as_deref() != Some(project.id.as_str()) {
            self.project = Some(project.id.clone());
            self.known.clear();
        }
        self.known.insert(clip.id.clone());
    }

    pub fn holds(&self, project: &str, clip: &str) -> bool {
        self.project.as_deref() == Some(project) && self.known.contains(clip)
    }
}

/// Limits the background observation to one a minute. What the user asks
/// for does not wait. One `Pace` for the whole session helper: everything it
/// follows goes in the same [`Watch`].
#[derive(Debug, Default)]
pub struct Pace {
    last: Option<Instant>,
}

impl Pace {
    pub const INTERVAL: Duration = Duration::from_secs(60);

    /// Whether to observe now. A yes counts as an observation.
    pub fn due(&mut self, now: Instant) -> bool {
        let due = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= Self::INTERVAL);
        if due {
            self.last = Some(now);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_observation_a_minute() {
        let start = Instant::now();
        let mut pace = Pace::default();
        assert!(pace.due(start));
        assert!(!pace.due(start));
        assert!(!pace.due(start + Duration::from_secs(59)));
        assert!(pace.due(start + Duration::from_secs(60)));
        assert!(!pace.due(start + Duration::from_secs(119)));
    }

    #[test]
    fn index_of_one_project_at_a_time() {
        let project = |id: &str| Project {
            id: id.to_owned(),
            name: "Film".to_owned(),
        };
        let clip = Clip {
            id: "c1".to_owned(),
            name: "A001.mov".to_owned(),
            path: None,
        };
        let mut index = ClipIndex::default();
        assert!(!index.holds("p1", "c1"));
        index.record(&project("p1"), &clip);
        assert!(index.holds("p1", "c1"));
        // The copy of a project may keep the identifiers of its clips.
        assert!(!index.holds("p2", "c1"));
        index.record(&project("p2"), &clip);
        assert!(index.holds("p2", "c1"));
        assert!(!index.holds("p1", "c1"));
    }

    #[test]
    fn shared_databases() {
        let shared = |kind, address: Option<&str>| {
            Database {
                kind,
                name: "banc".to_owned(),
                address: address.map(str::to_owned),
            }
            .is_shared()
        };
        assert!(shared(DatabaseKind::PostgreSql, Some("127.0.0.2")));
        assert!(shared(DatabaseKind::PostgreSql, Some("192.168.1.10")));
        for local in [None, Some(""), Some("127.0.0.1"), Some("localhost")] {
            assert!(!shared(DatabaseKind::PostgreSql, local), "{local:?}");
        }
        assert!(!shared(DatabaseKind::Disk, None));
        assert!(!shared(DatabaseKind::Disk, Some("192.168.1.10")));
        assert!(!shared(DatabaseKind::Other, Some("192.168.1.10")));
    }

    #[test]
    fn the_same_library() {
        let library = |name: &str, address: Option<&str>| Database {
            kind: DatabaseKind::PostgreSql,
            name: name.to_owned(),
            address: address.map(str::to_owned),
        };
        let ours = library("banc", Some("127.0.0.2"));
        assert!(library("banc", Some("127.0.0.2")).is(&ours));
        assert!(library("banc", Some("127.0.0.2:5432")).is(&ours));
        for other in [
            library("banc", Some("127.0.0.1")),
            library("banc", Some("127.0.0.2:5433")),
            library("Banc", Some("127.0.0.2")),
            library("banc", None),
            Database {
                kind: DatabaseKind::Disk,
                ..ours.clone()
            },
        ] {
            assert!(!other.is(&ours), "{other:?}");
        }
        assert!(library("banc", None).may_be(&ours));
        assert!(library("banc", Some("")).may_be(&ours));
        assert!(!library("films", None).may_be(&ours));
        assert!(!library("banc", Some("127.0.0.1")).may_be(&ours));
    }

    #[test]
    fn unknown_database_type() {
        let json = r#"{"type":"Cloud","name":"x","address":null}"#;
        let database: Database = serde_json::from_str(json).unwrap();
        assert_eq!(database.kind, DatabaseKind::Other);
    }
}
