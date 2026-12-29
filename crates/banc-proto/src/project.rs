//! Shared projects: a list of files every machine of the team sees at the
//! same relative path.
//!
//! These are data, never commands. A path received from the server is checked
//! with [`valid_path`] before it touches the disk.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::clip::ReadClip;
use crate::collaborators::OlderResolve;
use crate::folders::Layout;
use crate::hash::Hash;
use crate::note::{ClipNote, Placed, TeamNote};
use crate::review::{Comment, Reviewed};
use crate::template::{NamedTemplate, Template};

/// Longest relative path, in bytes: a full page fits in a control frame.
pub const MAX_PATH: usize = 512;
/// Longest project name or path segment, in bytes.
pub const MAX_NAME: usize = 200;
/// Local metadata of a project, never published.
pub const LOCAL_DIR: &str = ".banc";
/// In [`LOCAL_DIR`], how the last synchronization went, for the window.
pub const LAST_SYNC: &str = "last.json";
/// In [`LOCAL_DIR`], what the cameras wrote in the clips of the project.
pub const CLIPS: &str = "clips.json";
/// In [`LOCAL_DIR`], what the team says of them.
pub const NOTES: &str = "notes.json";
/// In [`LOCAL_DIR`], the notes written here that the server does not have.
pub const NOTES_TO_SEND: &str = "notes";
/// In [`LOCAL_DIR`], what the workstation knows of the project. A project
/// folder without it was never synchronized here.
pub const INDEX: &str = "index.json";
/// In [`LOCAL_DIR`], a file whose date is the last time the project was seen
/// open in Resolve here, to the day. The first synchronization creates it.
pub const OPENED: &str = "opened";
/// In [`LOCAL_DIR`], the [`Choice`] made for this project on this
/// workstation. Without it, [`Keep::Proxies`].
pub const KEEP: &str = "keep.json";
/// In [`LOCAL_DIR`], the reports of the cards copied here, and the files
/// being copied.
pub const INGESTS: &str = "ingest";
/// How the last line of a report starts once a person was told that the card
/// is safe: the session helper reads nothing else of it.
pub const INGEST_TOLD: &str = r#"{"type":"told""#;
/// In [`LOCAL_DIR`], the project of Resolve that goes with this one.
pub const RESOLVE_PROJECT: &str = "resolve.json";
/// In [`LOCAL_DIR`], the files brought in by consolidation, and what is left
/// to do.
pub const CONSOLIDATION: &str = "consolidation";
/// In [`LOCAL_DIR`], the proxies being rendered, before they are verified.
pub const PROXIES: &str = "proxies";
/// In [`LOCAL_DIR`], the renders of Resolve that the session helper follows,
/// and in it the files that are not finished: the synchronization leaves
/// them alone.
pub const RENDERS: &str = "renders";
pub const UNFINISHED: &str = "unfinished.json";
/// In [`LOCAL_DIR`], the exported versions that wait to be published.
pub const VERSIONS: &str = "versions";
/// Longest identifier and name of a project of Resolve, in bytes.
pub const MAX_RESOLVE_ID: usize = 64;
pub const MAX_RESOLVE_NAME: usize = 512;
/// Longest comment of a version, in characters.
pub const MAX_COMMENT: usize = 500;
/// Versions per page: with the longest comments, a page still fits in a
/// control frame.
pub const VERSIONS_PAGE: usize = 16;
/// Files or revisions per page, for the same reason.
pub const HISTORY_PAGE: usize = 32;

/// How often a workstation says again which project it has open.
pub const PRESENCE_EVERY: Duration = Duration::from_secs(60);
/// After this long without a word, a workstation no longer counts. Two
/// words may be lost.
pub const PRESENCE_KEPT: Duration = Duration::from_secs(180);
/// How long a machine may add files to a Media Pool without asking again.
/// Longer than one call to Resolve may last.
pub const IMPORT_TURN: Duration = Duration::from_secs(10 * 60);
/// Most workstations named in [`Reply::Projects::behind`].
pub const MAX_BEHIND: usize = 16;
/// Most workstations in a [`Reply::Presence`].
pub const MAX_PRESENT: usize = 64;

/// How a file is distributed and whether it may change (section 5 of the
/// plan). It follows from the path, so that nobody has to choose it: see
/// [`Layout::class_of`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// Camera rushes: on demand, never modified.
    Original,
    /// Proxies: automatic, never modified.
    Proxy,
    /// Sound, graphics, added videos: automatic, with revisions.
    Media,
    /// Renders: on demand, never modified.
    Export,
}

impl Class {
    /// Fetched by every workstation, without anyone asking.
    pub fn is_automatic(self) -> bool {
        matches!(self, Self::Proxy | Self::Media)
    }

    /// A new content under the same path is a new revision. For the other
    /// classes it is damage.
    pub fn is_mutable(self) -> bool {
        self == Self::Media
    }
}

/// What a workstation keeps of a project. A person chooses it once, and Banc
/// follows it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    /// Also the rushes and the exports, those to come included.
    Everything,
    /// The automatic files: what editing takes.
    #[default]
    Proxies,
    /// Nothing is fetched, and what is here goes once a depot proves that it
    /// has it.
    Nothing,
}

impl Keep {
    /// Whether a file of this class comes by itself, and stays.
    pub fn wants(self, class: Class) -> bool {
        match self {
            Self::Everything => true,
            Self::Proxies => class.is_automatic(),
            Self::Nothing => false,
        }
    }
}

/// The content of [`KEEP`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub keep: Keep,
    /// Another one for each choice, even of the same thing: this tells one
    /// that was already followed.
    pub number: u64,
}

/// Whether a file or folder name exists as is on the three systems.
pub fn valid_name(name: &str) -> bool {
    const RESERVED: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let numbered = |prefix: &str| {
        stem.get(..3)
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
            && matches!(stem.as_bytes().get(3..), Some([b'1'..=b'9']))
    };
    (1..=MAX_NAME).contains(&name.len())
        && !name.starts_with(['.', ' '])
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        && !RESERVED.iter().any(|word| stem.eq_ignore_ascii_case(word))
        && !numbered("COM")
        && !numbered("LPT")
}

/// Whether this is a path inside a project, with `/` between names. Refuses
/// absolute paths, `..` and anything hidden, `.banc` included.
pub fn valid_path(path: &str) -> bool {
    path.len() <= MAX_PATH && path.split('/').all(valid_name)
}

/// Whether this can be the comment of a version. Empty is fine.
pub fn valid_comment(comment: &str) -> bool {
    comment.chars().count() <= MAX_COMMENT
        && !comment
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

/// Whether this can be the timeline that an export comes from.
pub fn valid_timeline(name: &str) -> bool {
    (1..=MAX_RESOLVE_NAME).contains(&name.len()) && !name.chars().any(char::is_control)
}

/// The project of Resolve that goes with a project of Banc.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolveProject {
    /// Resolve's own identifier: the only thing that tells it apart.
    pub id: String,
    /// Its name when it was last opened from Banc. People may rename it.
    pub name: String,
}

/// Whether this can be an identifier given by Resolve.
pub fn valid_resolve_id(id: &str) -> bool {
    (1..=MAX_RESOLVE_ID).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl ResolveProject {
    pub fn is_valid(&self) -> bool {
        valid_resolve_id(&self.id)
            && (1..=MAX_RESOLVE_NAME).contains(&self.name.len())
            && !self.name.chars().any(char::is_control)
    }
}

/// What a machine that opens a project in Resolve has to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ResolveLink {
    /// It exists: open this one, and no other.
    Linked { project: ResolveProject },
    /// It does not exist, and this machine alone may create it for now.
    Create,
    /// Someone else is creating it.
    Creating { by: String },
    /// Like [`Self::Create`], from this version: the project was archived,
    /// and is no longer in the library. An older workstation does not
    /// understand it, and creates nothing.
    Restore { version: Version },
}

/// A workstation that has a project open in Resolve, for the others to know.
/// It locks nothing: Resolve does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    pub project: i64,
    pub machine_id: i64,
    pub user: String,
    pub machine: String,
    /// Why this workstation and the others cannot have a project open
    /// together. `None`: nothing known against it, or an older server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apart: Option<crate::collaborators::Apart>,
}

/// The name a project of Resolve has until it is set up. Two machines that
/// would create it all the same give it the same name, which Resolve does
/// not allow twice. It also serves when another project has the wanted name.
pub fn provisional_name(name: &str, uid: &str) -> String {
    let short: String = uid.chars().take(8).collect();
    format!("{name} ({short})")
}

/// The name in Resolve of a version brought back beside the project.
pub fn restored_name(name: &str, number: u32) -> String {
    format!("{name} (version {number})")
}

/// Whether a project of Resolve is, by its name, a version of this one that
/// was brought back. It is a copy, and none of its versions are ours.
pub fn is_restored(name: &str, candidate: &str) -> bool {
    candidate
        .strip_prefix(name)
        .and_then(|rest| rest.strip_prefix(" (version "))
        .and_then(|rest| rest.split_once(')'))
        .is_some_and(|(number, _)| number.parse::<u32>().is_ok())
}

/// A published `.drp`. It never changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub number: u32,
    pub hash: Hash,
    pub size: u64,
    /// Who published it, and from which machine.
    pub user: String,
    pub machine: String,
    pub published_at: i64,
    pub comment: String,
    /// The version it started from, when there is one.
    #[serde(default)]
    pub base: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: i64,
    /// Tells apart two projects of the same number on two servers.
    pub uid: String,
    /// Also its folder on every workstation. It never changes: the paths
    /// that Resolve keeps contain it.
    pub name: String,
    /// What to show instead of the name, once an admin renamed the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Without those that are retired.
    pub files: u64,
    pub bytes: u64,
    /// Files the depot holds.
    pub at_depot: u64,
    pub created_at: i64,
    /// Since when nothing can be published in it any more. An older
    /// workstation does not read it, and learns it from a refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<i64>,
    /// Its content was deleted: only its name is left.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub erased: bool,
    /// The names of its folders, for good. An older server only has the
    /// first ones.
    #[serde(default, skip_serializing_if = "Layout::is_classic")]
    pub layout: Layout,
    /// Clips of Resolve that still use their proxy as if it was the original.
    /// 0 from an older server, which makes none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub on_proxies: u64,
}

fn is_zero(count: &u64) -> bool {
    *count == 0
}

/// A workstation whose Banc does not know [`Layout::Numbered`]: the server
/// does not show it the projects that have it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Behind {
    pub user: String,
    pub machine: String,
}

/// The current state of a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectFile {
    pub path: String,
    pub hash: Hash,
    pub size: u64,
    pub revision: u32,
    /// Position in the project's history, to ask only for what is new.
    pub change: i64,
    /// No longer given to those who do not have it. An older workstation
    /// does not read this, and treats the file as before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retired: bool,
}

/// A file of the project and its last revision, for a person to read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSummary {
    pub path: String,
    pub size: u64,
    pub revision: u32,
    /// Who published it, and from which machine. Empty if it is forgotten.
    pub user: String,
    pub machine: String,
    pub published_at: i64,
    pub retired_at: Option<i64>,
    /// The timeline it was rendered from, for an export that Banc saw being
    /// rendered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<String>,
    /// How many clips of that timeline were on their proxies when it was
    /// rendered: a draft, whatever its name says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_proxies: Option<u32>,
    /// The cursor of the next page.
    pub change: i64,
}

/// A content that a path has had. It never changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRevision {
    pub revision: u32,
    pub hash: Hash,
    pub size: u64,
    pub user: String,
    pub machine: String,
    pub published_at: i64,
    /// The revision whose content it brought back.
    pub restored_from: Option<u32>,
    /// Machines that say they hold this content, the depot included.
    pub copies: u32,
    pub at_depot: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// The projects after this identifier, one page.
    ///
    /// Without `numbered`, those of [`Layout::Numbered`] are left out. Each
    /// program says it for itself: one that is older than the service it goes
    /// through says nothing, and an older service forgets it on the way.
    List {
        after: i64,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        numbered: bool,
    },
    Create {
        name: String,
        /// Its settings are copied: the template may change later.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        template: Option<i64>,
        /// An older server does not read it, and makes a classic project.
        #[serde(default, skip_serializing_if = "Layout::is_classic")]
        layout: Layout,
    },
    /// The files changed after this position, one page.
    Files {
        project: i64,
        after: i64,
    },
    /// Gives a path the content of a file this machine has announced.
    /// `base` is the revision the machine had, 0 for a path new to it.
    Commit {
        project: i64,
        path: String,
        hash: Hash,
        base: u32,
        /// Of an export, see [`FileSummary::timeline`]. An older server does
        /// not read it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeline: Option<String>,
        /// Of an export, see [`FileSummary::on_proxies`]. An older server
        /// does not read it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on_proxies: Option<u32>,
        /// A person synchronizes from the window, which shows what became of
        /// the file: no need to tell them again.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        by_hand: bool,
        /// A clip of the project of Resolve already has this file: nobody
        /// imports it again. An older server does not read it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        in_resolve: bool,
    },
    /// Keeps a `.drp` this machine has announced, under the next number.
    /// `base` is the version it started from, when there is one. The exact
    /// same request again answers with the version it already made.
    PublishVersion {
        project: i64,
        hash: Hash,
        #[serde(default)]
        base: Option<u32>,
        #[serde(default)]
        comment: String,
    },
    /// The versions before this number, newest first, one page. Without a
    /// number, from the newest.
    Versions {
        project: i64,
        #[serde(default)]
        before: Option<u32>,
    },
    Templates,
    /// This machine is about to open the project in Resolve.
    OpenInResolve {
        project: i64,
    },
    /// The project of Resolve this machine created, or its new name. The
    /// first one recorded stays: the answer says which one it is.
    LinkResolve {
        project: i64,
        resolve: ResolveProject,
    },
    /// The project this machine has open in Resolve, by Resolve's
    /// identifier. Said again every [`PRESENCE_EVERY`], and forgotten after
    /// [`PRESENCE_KEPT`]. Answered like [`Request::Presence`].
    Present {
        resolve: Option<String>,
        /// The version of Resolve that has the team's library open, with or
        /// without a project. An older server does not read it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        library: Option<String>,
    },
    /// Who has a project open, this machine included.
    Presence,
    /// The files whose path contains `search`, last changed first, one page:
    /// those changed before the position `before`. Either the retired ones
    /// or the others.
    Browse {
        project: i64,
        search: String,
        retired: bool,
        before: Option<i64>,
    },
    /// The revisions of a path before this number, newest first, one page.
    History {
        project: i64,
        path: String,
        before: Option<u32>,
    },
    /// Makes a new revision with the content of an old one, which this
    /// machine has announced. `base` is the current revision, as in
    /// [`Request::Commit`], and the answer is the same.
    Restore {
        project: i64,
        path: String,
        revision: u32,
        base: u32,
    },
    /// Retires a file, or brings it back. `revision` is the current one:
    /// nobody retires a change they have not seen. Answered with
    /// [`Reply::Committed`].
    Retire {
        project: i64,
        path: String,
        revision: u32,
        retired: bool,
    },
    /// This machine exported the project from Resolve, this many seconds
    /// ago, and this version holds the same thing. Answered with
    /// [`Reply::Noted`].
    VersionMatches {
        project: i64,
        version: u32,
        ago: u32,
    },
    /// This machine wants to add files to the Media Pool, which one machine
    /// at a time may do, or it has finished. Said again before each batch,
    /// since a turn ends after [`IMPORT_TURN`]. Answered with
    /// [`Reply::ImportTurn`].
    ImportTurn {
        project: i64,
        hold: bool,
    },
    /// The files that were never in the Media Pool, one page, after this
    /// position. Neither the exports, nor the proxies, nor what is retired.
    NotInResolve {
        project: i64,
        after: i64,
    },
    /// These files are in the Media Pool, at most a page of them. It stays
    /// true when a person deletes their clip. Answered with [`Reply::Noted`].
    InResolve {
        project: i64,
        paths: Vec<String>,
    },
    /// The proxies that matter to the Media Pool, one page, after this
    /// position: those that may become a clip, since neither they nor their
    /// original ever had one, and those whose clip waits for its original.
    /// An older server does not know it: no proxy becomes a clip then, for
    /// nothing would keep its original from becoming a second one.
    ProxyClips {
        project: i64,
        after: i64,
    },
    /// The clips made from these proxies have their original now, or are
    /// gone, at most a page of them. The originals count as imported.
    /// Answered with [`Reply::Noted`].
    ProxiesReplaced {
        project: i64,
        paths: Vec<String>,
    },
    /// The exports of the project that were commented on, after this one, as
    /// many as fit.
    Reviews {
        project: i64,
        after: i64,
    },
    /// What was said of one of them ([`Reviewed::id`]), after this comment,
    /// the oldest first, as many as fit.
    ReviewComments {
        project: i64,
        review: i64,
        after: i64,
    },
    /// What the cameras wrote in the clips of the project, after this
    /// position, as many as fit. An older server does not know it.
    ClipFacts {
        project: i64,
        after: i64,
    },
    /// What this machine read in clips of the project that it holds, at most
    /// a page of them, as many as fit in a frame. Those that the server
    /// cannot take are left out. Answered with [`Reply::Noted`].
    ReadClips {
        project: i64,
        clips: Vec<ReadClip>,
    },
    /// What the team says of the clips of the project, after this position, as
    /// many as fit. An older server does not know it, nor the next two.
    ClipNotes {
        project: i64,
        after: i64,
    },
    /// Someone says something of the clip of this rush or of this proxy, which
    /// the team may not have yet. `before` is what they saw when they wrote
    /// it: words that came meanwhile stay beside theirs. Answered with
    /// [`Reply::Noted`].
    NoteClip {
        project: i64,
        path: String,
        note: ClipNote,
        before: ClipNote,
    },
    /// What became of these notes in Resolve, at most a page of them. Answered
    /// with [`Reply::Noted`].
    NotesPlaced {
        project: i64,
        notes: Vec<Placed>,
    },
}

/// A file that no clip of the project of Resolve ever had.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unimported {
    pub path: String,
    /// Seconds since its current content was published, by the clock of the
    /// server.
    pub age: u32,
    /// The cursor of the next page.
    pub position: i64,
}

/// A proxy that is a clip of the project of Resolve, or may become one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyClip {
    pub path: String,
    /// Its clip waits for the original. Otherwise it has none.
    pub clip: bool,
    /// Seconds since that clip was made, or since the proxy was published.
    pub age: u32,
    /// The cursor of the next page.
    pub position: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    UnknownProject,
    BadName,
    NameTaken,
    /// The machine has not announced this content.
    NotAnnounced,
    /// The path belongs to a class that never changes, and holds another
    /// content.
    Immutable,
    NotAllowed,
    BadComment,
    UnknownTemplate,
    /// No such path, or no such revision of it.
    UnknownFile,
    /// Someone published another revision meanwhile.
    Changed,
    /// Nothing changes in an archived project until an admin reopens it.
    Archived,
    /// The content of the project was deleted.
    Erased,
    /// From a later version of Banc.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Reply {
    Projects {
        projects: Vec<Project>,
        /// Who has to update before they see the projects of
        /// [`Layout::Numbered`]. Only for a program that asked for these.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        behind: Vec<Behind>,
    },
    Created {
        project: Project,
    },
    /// `latest` is the last position of the project's history.
    Files {
        files: Vec<ProjectFile>,
        latest: i64,
        /// Changes when the server is restored from a backup: the positions
        /// before and after are not of the same history.
        #[serde(default)]
        restored: i64,
    },
    /// Where the content went. Another path than the one asked means that
    /// someone else published first: both versions are kept.
    Committed {
        path: String,
        revision: u32,
    },
    Refused {
        reason: Refusal,
    },
    Published {
        version: Version,
    },
    Versions {
        versions: Vec<Version>,
    },
    Templates {
        templates: Vec<NamedTemplate>,
    },
    Resolve {
        link: ResolveLink,
        /// The settings the project was created with.
        template: Option<Template>,
    },
    /// Those of the project just reported come first.
    Presence {
        present: Vec<Presence>,
        /// Those in the shared library with an older Resolve than another
        /// one there, at most [`crate::collaborators::MAX_OLDER`].
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        older: Vec<OlderResolve>,
    },
    Browsed {
        files: Vec<FileSummary>,
    },
    History {
        revisions: Vec<FileRevision>,
    },
    Noted,
    /// Who else imports at the moment. `None`: it is the turn of the machine
    /// that asked, or it gave its turn back.
    ImportTurn {
        by: Option<String>,
    },
    NotInResolve {
        files: Vec<Unimported>,
    },
    ProxyClips {
        proxies: Vec<ProxyClip>,
    },
    Reviews {
        reviews: Vec<Reviewed>,
        more: bool,
        /// Where the pages of the server are, for the address of a comment.
        address: Option<String>,
    },
    ReviewComments {
        comments: Vec<Comment>,
        more: bool,
    },
    /// An empty page is the last one.
    ClipFacts {
        clips: Vec<ReadClip>,
        /// [`crate::clip::READER`] of the server. It keeps nothing better.
        reader: u32,
        /// As in [`Reply::Files`].
        restored: i64,
    },
    /// An empty page is the last one.
    ClipNotes {
        notes: Vec<TeamNote>,
        /// As in [`Reply::Files`].
        restored: i64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_does_not_know_the_numbered_folders_does_not_ask_for_them() {
        let old: Request = serde_json::from_str(r#"{"type":"list","after":3}"#).unwrap();
        assert_eq!(
            old,
            Request::List {
                after: 3,
                numbered: false
            }
        );
        // An older service reads the request, and passes on what it knows.
        #[derive(Serialize, Deserialize)]
        #[serde(tag = "type", rename_all = "snake_case")]
        enum OldRequest {
            List { after: i64 },
        }
        let asked = Request::List {
            after: 3,
            numbered: true,
        };
        let json = serde_json::to_string(&asked).unwrap();
        let passed_on: OldRequest = serde_json::from_str(&json).unwrap();
        let json = serde_json::to_string(&passed_on).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), old);
    }

    #[test]
    fn an_older_server_only_has_classic_projects() {
        let json =
            r#"{"id":1,"uid":"a","name":"Film","files":0,"bytes":0,"at_depot":0,"created_at":1}"#;
        let project: Project = serde_json::from_str(json).unwrap();
        assert_eq!(project.layout, Layout::Classic);
        assert_eq!(serde_json::to_string(&project).unwrap(), json);
        // A later layout is an error, never taken for one of these.
        let later = json.replace("}", r#","layout":"other"}"#);
        assert!(serde_json::from_str::<Project>(&later).is_err());
    }

    #[test]
    fn a_setting_wants_some_classes() {
        let wants = |keep: Keep| {
            [Class::Original, Class::Export, Class::Proxy, Class::Media]
                .map(|class| keep.wants(class))
        };
        assert_eq!(wants(Keep::Everything), [true; 4]);
        assert_eq!(wants(Keep::default()), [false, false, true, true]);
        assert_eq!(wants(Keep::Nothing), [false; 4]);
    }

    #[test]
    fn restored_versions_are_told_from_the_project() {
        assert!(is_restored("Film", &restored_name("Film", 12)));
        assert!(is_restored("Film", "Film (version 3) 2"));
        for other in [
            "Film",
            "Film (3f2a9c1b)",
            "Film (version longue)",
            "Pub (version 3)",
        ] {
            assert!(!is_restored("Film", other), "{other}");
        }
    }

    #[test]
    fn paths_that_leave_the_project_or_a_system_are_refused() {
        for path in [
            "Audio/Été à Paris (Paul, 11-11).wav",
            "Rushes/D01/CamA/COM10.mov",
            "Media/console.mov",
        ] {
            assert!(valid_path(path), "{path}");
        }
        let long = "a".repeat(MAX_NAME + 1);
        let deep = "abcd/".repeat(MAX_PATH / 5) + "abcd";
        for path in [
            "",
            "/etc/passwd",
            "../secret",
            "Audio/../../secret",
            "Audio//a.wav",
            "Audio/",
            r"Audio\a.wav",
            "C:/a.wav",
            ".banc/index.json",
            "Audio/.DS_Store",
            "Audio/what?.wav",
            "Audio/a.wav ",
            "Audio/a.",
            "Audio/nul.wav",
            "Audio/com1.wav",
            "Audio/a\nb.wav",
            &long,
            &deep,
        ] {
            assert!(!valid_path(path), "{path}");
        }
    }

    #[test]
    fn a_full_page_of_the_longest_paths_fits_in_a_frame() {
        let file = ProjectFile {
            path: "é".repeat(MAX_PATH / 2),
            hash: Hash::of(b"x"),
            size: u64::MAX,
            revision: u32::MAX,
            change: i64::MAX,
            retired: true,
        };
        let reply = Reply::Files {
            files: vec![file; crate::services::PAGE],
            latest: i64::MAX,
            restored: i64::MAX,
        };
        let project = Project {
            id: i64::MAX,
            uid: "f".repeat(32),
            name: "é".repeat(MAX_NAME / 2),
            title: Some("é".repeat(MAX_NAME / 2)),
            files: u64::MAX,
            bytes: u64::MAX,
            at_depot: u64::MAX,
            created_at: i64::MAX,
            archived_at: Some(i64::MAX),
            erased: true,
            layout: Layout::Numbered,
            on_proxies: u64::MAX,
        };
        let name = "🎬".repeat(crate::enroll::MAX_NAME_LEN);
        let behind = Behind {
            user: name.clone(),
            machine: name.clone(),
        };
        let projects = Reply::Projects {
            projects: vec![project; crate::services::PAGE],
            behind: vec![behind; MAX_BEHIND],
        };
        let presence = Reply::Presence {
            present: vec![
                Presence {
                    project: i64::MAX,
                    machine_id: i64::MAX,
                    user: name.clone(),
                    machine: name.clone(),
                    apart: Some(crate::collaborators::Apart::Agent),
                };
                MAX_PRESENT
            ],
            older: vec![
                OlderResolve {
                    machine_id: i64::MAX,
                    user: name.clone(),
                    machine: name.clone(),
                    version: "21.1.0".to_owned(),
                    newer_machine: name.clone(),
                    newer_version: "21.1.0".to_owned(),
                };
                crate::collaborators::MAX_OLDER
            ],
        };
        let summary = FileSummary {
            path: "é".repeat(MAX_PATH / 2),
            size: u64::MAX,
            revision: u32::MAX,
            user: name.clone(),
            machine: name.clone(),
            published_at: i64::MAX,
            retired_at: Some(i64::MAX),
            timeline: Some("é".repeat(MAX_RESOLVE_NAME / 2)),
            on_proxies: Some(u32::MAX),
            change: i64::MAX,
        };
        let browsed = Reply::Browsed {
            files: vec![summary; HISTORY_PAGE],
        };
        let revision = FileRevision {
            revision: u32::MAX,
            hash: Hash::of(b"x"),
            size: u64::MAX,
            user: name.clone(),
            machine: name.clone(),
            published_at: i64::MAX,
            restored_from: Some(u32::MAX),
            copies: u32::MAX,
            at_depot: false,
        };
        let history = Reply::History {
            revisions: vec![revision; HISTORY_PAGE],
        };
        let version = Version {
            number: u32::MAX,
            hash: Hash::of(b"x"),
            size: u64::MAX,
            user: name.clone(),
            machine: name,
            published_at: i64::MAX,
            comment: "🎬".repeat(MAX_COMMENT),
            base: Some(u32::MAX),
        };
        let versions = Reply::Versions {
            versions: vec![version; VERSIONS_PAGE],
        };
        let template = NamedTemplate {
            id: i64::MAX,
            name: "🎬".repeat(crate::template::MAX_TEMPLATE_NAME),
            template: serde_json::from_str(
                r#"{"width":16384,"height":16384,"frame_rate":"23.976",
                    "color":"davinci_yrgb_color_managed"}"#,
            )
            .unwrap(),
        };
        let templates = Reply::Templates {
            templates: vec![template; crate::template::MAX_TEMPLATES],
        };
        for reply in [
            reply, projects, presence, versions, templates, browsed, history,
        ] {
            let json = serde_json::to_vec(&crate::services::Reply::Project { reply }).unwrap();
            assert!(json.len() < 60 * 1024, "{}", json.len());
        }
    }

    #[test]
    fn an_older_peer_refuses_the_version_requests() {
        #[derive(Debug, Deserialize)]
        #[serde(tag = "type", rename_all = "snake_case")]
        enum OldRequest {
            Create { name: String },
        }
        let create = Request::Create {
            name: "Film".to_owned(),
            template: None,
            layout: Layout::Numbered,
        };
        let json = serde_json::to_string(&create).unwrap();
        let OldRequest::Create { name } = serde_json::from_str(&json).unwrap();
        assert_eq!(name, "Film");
        for request in [
            Request::Versions {
                project: 1,
                before: None,
            },
            Request::PublishVersion {
                project: 1,
                hash: Hash::of(b"x"),
                base: Some(2),
                comment: String::new(),
            },
            Request::Templates,
            Request::OpenInResolve { project: 1 },
            Request::Present {
                resolve: None,
                library: None,
            },
            Request::Present {
                resolve: None,
                library: Some("21.2.0".to_owned()),
            },
            Request::Presence,
            Request::Browse {
                project: 1,
                search: String::new(),
                retired: false,
                before: None,
            },
            Request::Restore {
                project: 1,
                path: "a.png".to_owned(),
                revision: 1,
                base: 2,
            },
        ] {
            let json = serde_json::to_string(&request).unwrap();
            assert!(serde_json::from_str::<OldRequest>(&json).is_err());
        }
    }

    #[test]
    fn a_file_in_use_is_written_as_before() {
        let json = format!(
            r#"{{"path":"a.png","hash":"{}","size":1,"revision":2,"change":3}}"#,
            Hash::of(b"x")
        );
        let file: ProjectFile = serde_json::from_str(&json).unwrap();
        assert!(!file.retired);
        assert_eq!(serde_json::to_string(&file).unwrap(), json);
    }

    #[test]
    fn projects_of_resolve() {
        let project = |id: &str, name: &str| ResolveProject {
            id: id.to_owned(),
            name: name.to_owned(),
        };
        let id = "6f0b4a5e-727b-49d4-bb07-dfab5ece8476";
        assert!(project(id, "Forêt d’été: 1/2 🎬").is_valid());
        for (id, name) in [("", "Film"), ("../x", "Film"), (id, ""), (id, "a\nb")] {
            assert!(!project(id, name).is_valid(), "{id} {name}");
        }
        let long = project(&"a".repeat(MAX_RESOLVE_ID + 1), "Film");
        assert!(!long.is_valid());
        assert_eq!(
            provisional_name("Film", "3f2a9c1b0d4e5f60"),
            "Film (3f2a9c1b)"
        );
        let longest = provisional_name(&"é".repeat(MAX_NAME / 2), &"f".repeat(32));
        assert!(project(id, &longest).is_valid());
    }

    #[test]
    fn comments() {
        assert!(valid_comment("") && valid_comment("Montage validé\n\tà étalonner"));
        assert!(valid_comment(&"é".repeat(MAX_COMMENT)));
        assert!(!valid_comment(&"é".repeat(MAX_COMMENT + 1)));
        assert!(!valid_comment("a\0b"));
    }
}
