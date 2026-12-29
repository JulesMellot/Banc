//! Brings a project folder and the team's list of files together.
//!
//! Runs as the user, never in the service: it reads and writes the files of
//! the Banc volume, and asks the service, through its local endpoint, for
//! the transfers and the list. What it fetches follows from the choice of
//! [`keep`]. A content it replaces is one the team already has. Only
//! [`free`] deletes, when a person asks or for that choice.
//!
//! The service holds the files where they are. It opens them itself, from
//! the names given here; a file it refuses (a hard link, a folder other than
//! the Banc volume) is handed over as bytes, and costs a copy.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use anyhow::Context;
use banc_blobs::{Hash, Store};
use banc_platform::fs::Space;
use banc_platform::local;
use banc_platform::volume::{is_present, remove_empty_folder};
use banc_proto::control::{read_frame, write_frame};
use banc_proto::folders::{Layout, LAYOUT};
use banc_proto::local::{
    CacheFill, Creation, Holding, PlacedFile, Position, Registration, Request, Response, HELD_PAGE,
    RELEASE_PAGE, WAIT_LIMIT,
};
use banc_proto::project::{
    self, valid_name, valid_path, Behind, Choice, Class, Keep, Project, Refusal, Reply, INDEX,
    LAST_SYNC, LOCAL_DIR, OPENED,
};
use banc_proto::template::NamedTemplate;
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

use crate::files::SourceBusy;

pub mod bring;
pub mod cameras;
mod clips;
pub mod consolidate;
pub mod existing;
pub mod facts;
pub mod find;
pub mod free;
pub mod hand_over;
pub mod importable;
pub mod ingest;
pub mod keep;
pub mod media;
pub mod notes;
pub mod originals;
pub mod plugged;
pub mod refile;
mod renders;
pub mod shoot;
pub mod sort;

/// Files received at the same time.
const PARALLEL: usize = 4;
/// Among those, the ones that nobody waits for: a proxy that arrives while
/// rushes come always finds a place.
const PARALLEL_ORIGINALS: usize = PARALLEL - 1;
/// After the service could not tell what changed.
const NOTICE_RETRY: Duration = Duration::from_secs(60);
/// Conflicts call for another look at the list. Someone who publishes faster
/// than that is caught up at the next synchronization.
const PASSES: usize = 4;
/// While files are received, how soon a new choice stops them.
const CHOICE_CHECK: Duration = Duration::from_secs(1);
const SAVE_EVERY: Duration = Duration::from_secs(5);
/// A file written more recently than this may still be growing.
pub const SETTLE: Duration = Duration::from_secs(2);
/// The same for a rush, a proxy or an export in a synchronization nobody
/// asked for. Published too early, such a file could never be corrected.
pub const QUIET: Duration = Duration::from_secs(60);
/// How many times [`QUIET`] an export waits.
const EXPORT_LOOKS: u32 = 3;
/// Conflicts stay in the record of the last synchronization this long, and
/// no more than this many.
const CONFLICTS_KEPT: Duration = Duration::from_secs(7 * 24 * 3600);
const MAX_CONFLICTS_KEPT: usize = 20;

/// `code` is stable: the window shows the French text of `error.<code>`.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct ProjectError {
    pub code: String,
    pub message: String,
}

impl ProjectError {
    fn new(code: &str, message: impl std::fmt::Display) -> Self {
        Self {
            code: code.to_owned(),
            message: message.to_string(),
        }
    }

    fn refused(reason: Refusal) -> Self {
        let code = match reason {
            Refusal::UnknownProject => "project_unknown",
            Refusal::BadName => "bad_name",
            Refusal::NameTaken => "project_name_taken",
            Refusal::Immutable => "project_immutable",
            Refusal::UnknownTemplate => "template_unknown",
            Refusal::UnknownFile => "project_file_unknown",
            Refusal::Changed => "project_file_changed",
            Refusal::Archived => "project_archived",
            Refusal::Erased => "project_erased",
            Refusal::NotAnnounced
            | Refusal::NotAllowed
            | Refusal::BadComment
            | Refusal::Unknown => "bad_request",
        };
        Self::new(code, format!("refused by the server: {reason:?}"))
    }

    fn unexpected() -> Self {
        Self::new("bad_request", "unexpected answer")
    }
}

/// Anything without a code of its own concerns this workstation's disk.
impl From<anyhow::Error> for ProjectError {
    fn from(error: anyhow::Error) -> Self {
        Self::new("project_disk", format!("{error:#}"))
    }
}

type Result<T, E = ProjectError> = std::result::Result<T, E>;

// ---------------------------------------------------------------- requests

async fn ask(socket: &Path, request: &Request) -> Result<Response> {
    let exchange = async {
        let mut stream = local::connect(socket).await?;
        write_frame(&mut stream, request).await?;
        read_frame::<_, Response>(&mut stream)
            .await?
            .context("the agent closed the connection")
    };
    match exchange.await {
        Ok(Response::Error { code, message }) => Err(ProjectError { code, message }),
        Ok(response) => Ok(response),
        Err(error) => Err(ProjectError::new("agent_unreachable", format!("{error:#}"))),
    }
}

async fn ask_server(socket: &Path, request: project::Request) -> Result<Reply> {
    match ask(socket, &Request::Project { request }).await? {
        Response::Project {
            reply: Reply::Refused { reason },
        } => Err(ProjectError::refused(reason)),
        Response::Project { reply } => Ok(reply),
        _ => Err(ProjectError::unexpected()),
    }
}

/// The team's projects, by name.
pub async fn list(socket: &Path) -> Result<Vec<Project>> {
    Ok(list_all(socket).await?.0)
}

/// The same, and the workstations that do not see all of them until their
/// Banc is updated.
pub async fn list_all(socket: &Path) -> Result<(Vec<Project>, Vec<Behind>)> {
    let mut projects: Vec<Project> = Vec::new();
    let late = loop {
        let after = projects.last().map_or(0, |project| project.id);
        let request = project::Request::List {
            after,
            numbered: true,
        };
        let Reply::Projects {
            projects: page,
            behind,
        } = ask_server(socket, request).await?
        else {
            return Err(ProjectError::unexpected());
        };
        // Also ends on a server that would repeat itself.
        if page.first().is_none_or(|project| project.id <= after) {
            break behind;
        }
        projects.extend(page);
    };
    projects.sort_by_key(|project| project.name.to_lowercase());
    Ok((projects, late))
}

/// The project with this name, whatever its case.
pub async fn find(socket: &Path, name: &str) -> Result<Project> {
    list(socket)
        .await?
        .into_iter()
        .find(|project| project.name.to_lowercase() == name.to_lowercase())
        .ok_or_else(|| ProjectError::refused(Refusal::UnknownProject))
}

/// Not the number of any project: without the server, nobody knows it.
const NO_NUMBER: i64 = 0;

/// The same, or what this workstation knows of it while the server does not
/// answer: enough to look at what is here, and to write what leaves later.
pub async fn find_or_here(socket: &Path, volume: &Path, name: &str) -> Result<Project> {
    let error = match find(socket, name).await {
        Err(error) if error.code != "project_unknown" => error,
        found => return found,
    };
    here(volume, name).ok_or(error)
}

fn here(volume: &Path, name: &str) -> Option<Project> {
    if !valid_name(name) {
        return None;
    }
    let private = volume.join(name).join(LOCAL_DIR);
    let index = Index::load(&private.join(INDEX)).ok()??;
    let layout = fs::read_to_string(private.join(LAYOUT)).ok();
    Some(Project {
        id: NO_NUMBER,
        uid: index.uid,
        name: name.to_owned(),
        title: None,
        files: 0,
        bytes: 0,
        at_depot: 0,
        created_at: 0,
        archived_at: None,
        erased: false,
        // Without a word, it is a classic one.
        layout: layout
            .and_then(|name| name.parse().ok())
            .unwrap_or_default(),
        on_proxies: 0,
    })
}

/// Refuses early what the server would refuse at the end, once a card is
/// copied or a file fetched.
fn check_open(project: &Project) -> Result<()> {
    if project.erased {
        return Err(ProjectError::refused(Refusal::Erased));
    }
    if project.archived_at.is_some() {
        return Err(ProjectError::refused(Refusal::Archived));
    }
    Ok(())
}

/// With the numbered folders, unless the server is older than them: the
/// project it answers with says which ones it has.
pub async fn create(socket: &Path, name: &str, template: Option<i64>) -> Result<Project> {
    let name = name.to_owned();
    let request = project::Request::Create {
        name,
        template,
        layout: Layout::Numbered,
    };
    match ask_server(socket, request).await? {
        Reply::Created { project } => Ok(project),
        _ => Err(ProjectError::unexpected()),
    }
}

/// The templates the admin made for new projects.
pub async fn templates(socket: &Path) -> Result<Vec<NamedTemplate>> {
    match ask_server(socket, project::Request::Templates).await? {
        Reply::Templates { templates } => Ok(templates),
        _ => Err(ProjectError::unexpected()),
    }
}

/// Makes a new revision of a file with the content of an old one. The
/// content comes to this workstation first: if nobody can give it, nothing
/// changes. `base` is the revision the person saw as the current one. Returns
/// where the content went: another path if someone published meanwhile.
///
/// The files of the project change at the next synchronization.
pub async fn restore(
    socket: &Path,
    project: &Project,
    path: &str,
    revision: u32,
    base: u32,
) -> Result<(String, u32)> {
    check_open(project)?;
    // With its disk unplugged, what is here is not known: nothing starts.
    volume(socket, Creation::OnlyDisk).await?;
    let request = project::Request::History {
        project: project.id,
        path: path.to_owned(),
        before: revision.checked_add(1),
    };
    let Reply::History { revisions } = ask_server(socket, request).await? else {
        return Err(ProjectError::unexpected());
    };
    let old = revisions
        .first()
        .filter(|old| old.revision == revision)
        .ok_or_else(|| ProjectError::refused(Refusal::UnknownFile))?;
    crate::files::hold(socket, old.hash)
        .await
        .map_err(|error| {
            let code = if error.is::<SourceBusy>() {
                "project_source_renders"
            } else {
                "project_content_missing"
            };
            ProjectError::new(code, format!("{error:#}"))
        })?;
    let request = project::Request::Restore {
        project: project.id,
        path: path.to_owned(),
        revision,
        base,
    };
    match ask_server(socket, request).await? {
        Reply::Committed { path, revision } => Ok((path, revision)),
        _ => Err(ProjectError::unexpected()),
    }
}

/// The Banc volume, created on the way if this workstation never had one and
/// `create` allows it.
pub async fn volume(socket: &Path, create: Creation) -> Result<PathBuf> {
    let request = Request::PrepareVolume { disk: None, create };
    match ask(socket, &request).await? {
        Response::Volume { path } => Ok(path),
        _ => Err(ProjectError::unexpected()),
    }
}

/// What the server says of the projects, once it says something. The numbers
/// of the projects that changed after `seen`, `None` if that is not known.
async fn next_notice(
    socket: PathBuf,
    seen: Option<Position>,
) -> (Option<Position>, Option<Vec<i64>>) {
    let request = Request::NextChange { after: seen };
    // The service answers first, unless the computer slept.
    let answer = tokio::time::timeout(WAIT_LIMIT * 2, ask(&socket, &request)).await;
    match answer {
        Ok(Ok(Response::Changes { position, projects })) => (Some(position), projects),
        _ => {
            tokio::time::sleep(NOTICE_RETRY).await;
            (seen, Some(Vec::new()))
        }
    }
}

// ---------------------------------------------------------------- decisions

/// A content under a path, at a revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Version {
    hash: Hash,
    revision: u32,
}

#[derive(Debug, PartialEq, Eq)]
enum Decision {
    Nothing,
    /// Same content on both sides.
    Record,
    Publish {
        base: u32,
    },
    /// Not here yet.
    Fetch,
    /// Here in an older revision, unmodified.
    Replace,
    /// Available, fetched when someone asks for it.
    OnDemand,
    /// A rush, a proxy or an export whose content is not the published one.
    Damaged,
}

/// What to do with a path. `here` is the content on the disk, `known` the
/// last version this workstation shared with the team, `team` the current
/// one. `wanted`: a file that is not here comes ([`keep::fetches`]).
fn decide(
    here: Option<Hash>,
    known: Option<Version>,
    team: Option<Version>,
    class: Class,
    wanted: bool,
) -> Decision {
    let (here, team) = match (here, team) {
        (None, None) => return Decision::Nothing,
        (Some(_), None) => return Decision::Publish { base: 0 },
        // Deleted here or never received: a deletion is not shared.
        (None, Some(_)) if wanted => return Decision::Fetch,
        (None, Some(_)) => return Decision::OnDemand,
        (Some(here), Some(team)) => (here, team),
    };
    if here == team.hash {
        return Decision::Record;
    }
    if !class.is_mutable() {
        return Decision::Damaged;
    }
    match known {
        Some(known) if known.hash == here && known.revision < team.revision => Decision::Replace,
        // The server came back from a backup and lost this revision.
        Some(known) if known.hash == here => Decision::Publish {
            base: team.revision,
        },
        Some(known) => Decision::Publish {
            base: known.revision,
        },
        // Two files under the same path, neither replaces the other.
        None => Decision::Publish { base: 0 },
    }
}

/// The same for a retired file. Nobody receives it, and those who have it
/// keep it as it is. Only someone's work on it still goes to the team, which
/// brings the file back.
fn decide_retired(
    here: Option<Hash>,
    known: Option<Version>,
    team: Version,
    class: Class,
) -> Decision {
    match decide(here, known, Some(team), class, false) {
        Decision::Fetch | Decision::Replace | Decision::OnDemand => Decision::Nothing,
        decision => decision,
    }
}

// ---------------------------------------------------------------- the folder

/// What tells that a file changed, without reading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn of(path: &Path) -> io::Result<Self> {
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_file() {
            return Err(io::Error::other("not a regular file"));
        }
        Ok(Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }

    /// `None` for a date in the future, from another clock.
    fn age(&self) -> Option<Duration> {
        self.modified?.elapsed().ok()
    }
}

/// Whether nobody is writing a file any more. `before` and `now` are two
/// looks at it, a moment apart, and `age` the time since its last change: a
/// slow program may write nothing between the two looks, and a copy may
/// already carry the old date of its source.
fn is_settled(before: Option<Stamp>, now: Stamp, age: Option<Duration>, quiet: Duration) -> bool {
    before == Some(now) && age.is_none_or(|age| age >= quiet)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Known {
    #[serde(flatten)]
    version: Version,
    stamp: Stamp,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Remote {
    #[serde(flatten)]
    version: Version,
    size: u64,
    #[serde(default)]
    retired: bool,
}

/// A file deleted here to free some space.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Gone {
    #[serde(flatten)]
    version: Version,
    /// Besides the depot, a workstation proved that it had it. Not known of
    /// those freed by an older version.
    #[serde(default)]
    doubled: bool,
}

/// Written in the index. A version of Banc that did not know the retired
/// files has read past them: the list is then read again from its start.
const INDEX_FORMAT: u32 = 1;

/// What this workstation remembers of the project, in `.banc/index.json`.
/// Lost, it is rebuilt by hashing the files again.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Index {
    #[serde(default)]
    format: u32,
    uid: String,
    /// Position in the project's history.
    change: i64,
    /// Which history: another one after the server was restored from a
    /// backup.
    #[serde(default)]
    restored: i64,
    team: BTreeMap<String, Remote>,
    here: BTreeMap<String, Known>,
    /// Deleted here by [`free`], with the revision they had: absent on
    /// purpose. Marked before the deletion, and a file that is there after
    /// all loses its mark. An older version of Banc forgets them, and
    /// fetches the automatic ones again.
    #[serde(default)]
    freed: BTreeMap<String, Gone>,
    /// The number of the last choice taken into account, see [`keep`].
    #[serde(default)]
    followed: u64,
    /// What was here and that this choice does not want.
    #[serde(default)]
    to_free: BTreeSet<String>,
    /// Asked for one by one on a workstation that keeps nothing, with the
    /// Unix time.
    #[serde(default)]
    asked: BTreeMap<String, i64>,
    /// Of the project, for good: what the server says, at each run.
    #[serde(default, skip_serializing_if = "Layout::is_classic")]
    layout: Layout,
}

impl Index {
    fn load(path: &Path) -> anyhow::Result<Option<Self>> {
        match fs::read(path) {
            Ok(json) => Ok(serde_json::from_slice(&json).ok()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).context("reading the project index"),
        }
    }

    /// The one of this project, new if there is none.
    fn of(project: &Project, root: &Path) -> Result<Self> {
        let index = Self::load(&root.join(LOCAL_DIR).join(INDEX))?.unwrap_or_default();
        if !index.uid.is_empty() && index.uid != project.uid {
            return Err(ProjectError::new(
                "project_folder_taken",
                format!("{} belongs to another project", root.display()),
            ));
        }
        // A lost index does not know what came since the choice: nothing goes
        // for it.
        let followed = if index.uid.is_empty() {
            keep::load(root).map_or(0, |choice| choice.number)
        } else {
            index.followed
        };
        Ok(Self {
            uid: project.uid.clone(),
            followed,
            // What is known of the team stays until then.
            change: if index.format < INDEX_FORMAT {
                0
            } else {
                index.change
            },
            format: INDEX_FORMAT,
            layout: project.layout,
            ..index
        })
    }

    fn save(&self, path: &Path) -> anyhow::Result<()> {
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec(self)?)?;
        fs::rename(&temporary, path).context("writing the project index")
    }

    async fn refresh(&mut self, socket: &Path, project: i64) -> Result<()> {
        loop {
            let request = project::Request::Files {
                project,
                after: self.change,
            };
            let Reply::Files {
                files,
                latest,
                restored,
            } = ask_server(socket, request).await?
            else {
                return Err(ProjectError::unexpected());
            };
            // A server restored from an older backup: its list replaces ours.
            if latest < self.change || restored != self.restored {
                self.change = 0;
                self.restored = restored;
                self.team.clear();
                continue;
            }
            if files.is_empty() {
                return Ok(());
            }
            for file in files {
                if file.change <= self.change || !valid_path(&file.path) {
                    return Err(ProjectError::new(
                        "bad_request",
                        "invalid list from the server",
                    ));
                }
                self.change = file.change;
                self.team.insert(
                    file.path,
                    Remote {
                        version: Version {
                            hash: file.hash,
                            revision: file.revision,
                        },
                        size: file.size,
                        retired: file.retired,
                    },
                );
            }
        }
    }
}

/// Files the systems and programs leave behind, of no use to the others.
fn is_clutter(name: &str) -> bool {
    name.starts_with('.')
        || name.starts_with("~$")
        || ["Thumbs.db", "desktop.ini"]
            .iter()
            .any(|known| name.eq_ignore_ascii_case(known))
}

#[derive(Debug, Default)]
struct Scan {
    files: BTreeMap<String, Stamp>,
    /// Paths that another system could not hold.
    refused: Vec<String>,
}

/// Every regular file of the project. Links are not followed: they could
/// lead anywhere on the workstation.
fn scan(root: &Path) -> anyhow::Result<Scan> {
    let mut found = Scan::default();
    let mut folders = vec![(root.to_owned(), String::new())];
    while let Some((folder, prefix)) = folders.pop() {
        // A folder that cannot be read stops here rather than pass for empty.
        let entries =
            fs::read_dir(&folder).with_context(|| format!("reading {}", folder.display()))?;
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let shown = name.to_string_lossy();
            if is_clutter(&shown) {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                continue;
            }
            let path = format!("{prefix}{shown}");
            if name.to_str().is_none() || !valid_path(&path) {
                found.refused.push(path);
            } else if kind.is_dir() {
                folders.push((entry.path(), format!("{path}/")));
            } else if kind.is_file() {
                match Stamp::of(&entry.path()) {
                    Ok(stamp) => {
                        found.files.insert(path, stamp);
                    }
                    // Deleted or renamed since the folder was listed.
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }
    Ok(found)
}

/// Where a file goes on this disk. The path comes from the server.
fn place(root: &Path, path: &str) -> anyhow::Result<PathBuf> {
    anyhow::ensure!(valid_path(path), "invalid path from the server");
    Ok(path
        .split('/')
        .fold(root.to_owned(), |at, name| at.join(name)))
}

// ---------------------------------------------------------------- the work

#[derive(Debug, Clone)]
pub struct Options {
    /// Also fetch the files that are only fetched on demand.
    pub originals: bool,
    /// Among those, the paths to fetch all the same. The synchronization then
    /// refuses to start if the disk is too small for what it would fetch.
    pub listed: BTreeSet<String>,
    /// Also fetch the automatic files that were freed here.
    pub freed: bool,
    /// A person looks at the report in the window: the server does not have
    /// to tell them.
    pub by_hand: bool,
    /// Fetch nothing: this workstation is about to be turned off.
    pub publish_only: bool,
    /// Time between two looks at a new file, see [`SETTLE`].
    pub settle: Duration,
    /// For the files that never change once published, see [`QUIET`].
    pub quiet: Duration,
    /// For the files that the choice of [`keep`] does not want.
    pub offload: free::Options,
    /// Measures the disk of a folder.
    pub disk: fn(&Path) -> io::Result<Space>,
}

impl Options {
    /// For a synchronization that no person asked for.
    pub fn automatic() -> Self {
        Self {
            quiet: QUIET,
            ..Self::default()
        }
    }

    fn quiet(&self, class: Class) -> Duration {
        match class {
            Class::Media => self.settle,
            Class::Original | Class::Proxy => self.quiet.max(self.settle),
            // The session helper looks at the render queue every minute: it
            // must have the time to say that this render is not over, or was
            // cancelled.
            Class::Export if self.quiet > self.settle => self.quiet * EXPORT_LOOKS,
            Class::Export => self.settle,
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            originals: false,
            listed: BTreeSet::new(),
            freed: false,
            by_hand: false,
            publish_only: false,
            settle: SETTLE,
            quiet: SETTLE,
            offload: free::Options::default(),
            disk: banc_platform::fs::disk_space,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueKind {
    /// A name that does not exist on the three systems.
    BadName,
    /// A file that never changes has another content than the published one.
    Damaged,
    /// Still being written, or changed meanwhile: seen next time.
    Busy,
    /// A render of Resolve that is not over, or that was stopped.
    Unfinished,
    /// The only workstation that has it renders, and sends nothing meanwhile.
    SourceRenders,
    /// Only here: the project was archived before it was published. It goes
    /// to the team if an admin opens the project again.
    Archived,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub path: String,
    pub kind: IssueKind,
    pub detail: String,
}

/// Two versions of the same file, both kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub path: String,
    /// Where this workstation's version went.
    pub kept_as: String,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub folder: PathBuf,
    pub published: usize,
    pub received: usize,
    pub on_demand: usize,
    pub on_demand_bytes: u64,
    /// Among those on demand, the ones that Resolve expects to find: proxies
    /// and media freed on this workstation, or that it does not keep.
    pub freed: usize,
    /// What this workstation keeps of the project.
    #[serde(default)]
    pub keep: Keep,
    /// Wanted here, and left out to keep some space free on the disk.
    #[serde(default)]
    pub left_out: usize,
    #[serde(default)]
    pub left_out_bytes: u64,
    /// Rushes of cards copied here, that the person chose to send later.
    #[serde(default)]
    pub held: usize,
    #[serde(default)]
    pub held_bytes: u64,
    /// What went from here, and what stays although it is not wanted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offload: Option<keep::Offload>,
    pub conflicts: Vec<Conflict>,
    pub issues: Vec<Issue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub path: String,
    /// The files are being checked and deleted here, not received.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub frees: bool,
}

/// The folder of a project, there or not.
fn folder_of(volume: &Path, name: &str) -> Result<PathBuf> {
    if !valid_name(name) {
        return Err(ProjectError::refused(Refusal::BadName));
    }
    // An unplugged disk is not an empty project.
    if !is_present(volume) {
        return Err(ProjectError::new(
            "volume_missing",
            format!("{} is not there", volume.display()),
        ));
    }
    Ok(volume.join(name))
}

/// Held for as long as something changes the files of a project here: a
/// synchronization, or [`free`].
fn lock(private: &Path) -> Result<fs::File> {
    let lock = fs::File::create(private.join("lock")).context("locking the project")?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(fs::TryLockError::WouldBlock) => Err(ProjectError::new(
            "project_syncing",
            "this project is already being synchronized",
        )),
        Err(fs::TryLockError::Error(error)) => Err(anyhow::Error::from(error).into()),
    }
}

/// Publishes what is new here and fetches what is new elsewhere, once.
///
/// Then follows the choice made for this workstation, and frees what it does
/// not want. A choice made meanwhile is followed too, before the end.
///
/// Of an archived project, nothing moves: it only says which files the team
/// does not have, and frees.
pub async fn sync(
    socket: &Path,
    volume: &Path,
    project: &Project,
    options: &Options,
    mut progress: impl FnMut(Progress),
) -> Result<Report> {
    let root = folder_of(volume, &project.name)?;
    // Nothing to fetch, so no folder to make either. A person who asks for
    // files learns why none comes.
    let asks = options.originals || options.freed || !options.listed.is_empty();
    if project.erased || asks || !root.is_dir() {
        check_open(project)?;
    }
    if options.originals || options.freed {
        keep::check_here(&root)?;
    }
    let private = root.join(LOCAL_DIR);
    fs::create_dir_all(&private).context("creating the project folder")?;
    let _lock = lock(&private)?;
    keep::put_away(socket, volume, project, &root).await?;
    let choice = keep::load(&root);
    let for_camera = keep::is_for_camera(socket).await;
    let index = Index::of(project, &root)?;
    // Nobody knows when it was last opened: it counts from now.
    let opened = private.join(OPENED);
    if !opened.exists() {
        let _ = fs::write(opened, b"1");
    }
    // The session helper does not ask the server, and reads the names from it.
    if !project.layout.is_classic() {
        fs::write(private.join(LAYOUT), project.layout.as_str()).context("noting the folders")?;
    }
    // What an interrupted synchronization left. The lock is held.
    let work = private.join("tmp");
    match fs::remove_dir_all(&work) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            return Err(anyhow::Error::from(error).into());
        }
        _ => {}
    }
    fs::create_dir(&work).context("creating the working folder")?;

    let mut run = Run {
        socket,
        volume,
        project,
        options,
        choice,
        for_camera,
        index,
        in_resolve: consolidate::from_resolve(&root)
            .chain(ingest::from_resolve(&root))
            .collect(),
        report: Report {
            folder: root.clone(),
            ..Report::default()
        },
        root,
        work: work.clone(),
        saved: Instant::now(),
    };
    let result = run.follow(&mut progress).await;
    // What was done counts, even if the server went away in the middle.
    let saved = run.save();
    let _ = fs::remove_dir_all(&work);
    let result = result.and_then(|()| Ok(saved?));
    let last = private.join(LAST_SYNC);
    // Only information for the window: the files matter more.
    let _ = LastSync::read(&last)
        .after(&run.report, result.as_ref().err(), SystemTime::now())
        .write(&last);
    result?;
    if !options.publish_only {
        // For the others to have the new files when no depot can take them
        // from here. The service decides, and an older one does not know.
        let start = Some(CacheFill::IfNeeded);
        let _ = ask(socket, &Request::FillCache { start }).await;
    }
    Ok(run.report)
}

fn unix_time(date: SystemTime) -> i64 {
    date.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

/// How the last synchronizations of a project went on this workstation, by
/// hand or not. The window shows it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct LastSync {
    /// Unix time of the last one that went to its end, and its report.
    at: Option<i64>,
    report: Option<serde_json::Value>,
    /// Set when a later one failed.
    failed: Option<FailedSync>,
    /// The latest last. Each report only has its own.
    conflicts: Vec<PastConflict>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct FailedSync {
    at: i64,
    code: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct PastConflict {
    at: i64,
    path: String,
    kept_as: String,
}

impl LastSync {
    /// Missing or unreadable, it starts again from nothing.
    fn read(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|json| serde_json::from_slice(&json).ok())
            .unwrap_or_default()
    }

    fn write(&self, path: &Path) -> anyhow::Result<()> {
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec(self)?)?;
        Ok(fs::rename(&temporary, path)?)
    }

    fn after(mut self, report: &Report, error: Option<&ProjectError>, now: SystemTime) -> Self {
        let now = unix_time(now);
        // A conflict of a synchronization that failed later is real too.
        let new = report.conflicts.iter().map(|conflict| PastConflict {
            at: now,
            path: conflict.path.clone(),
            kept_as: conflict.kept_as.clone(),
        });
        self.conflicts.extend(new);
        self.conflicts
            .retain(|conflict| now - conflict.at < CONFLICTS_KEPT.as_secs() as i64);
        let extra = self.conflicts.len().saturating_sub(MAX_CONFLICTS_KEPT);
        self.conflicts.drain(..extra);
        match error {
            Some(error) => {
                self.failed = Some(FailedSync {
                    at: now,
                    code: error.code.clone(),
                });
            }
            None => {
                self.at = Some(now);
                self.report = serde_json::to_value(report).ok();
                self.failed = None;
            }
        }
        self
    }
}

struct Run<'a> {
    socket: &'a Path,
    volume: &'a Path,
    project: &'a Project,
    options: &'a Options,
    choice: Option<Choice>,
    /// See [`keep::brings`].
    for_camera: bool,
    root: PathBuf,
    /// On the same disk as the project, so that a rename is enough.
    work: PathBuf,
    index: Index,
    /// The files that come from clips of Resolve, with their content.
    in_resolve: BTreeSet<(String, Hash)>,
    report: Report,
    saved: Instant,
}

/// A file of the folder.
struct Local {
    stamp: Stamp,
    hash: Hash,
}

/// A file whose content the team knows, that the service does not hold in
/// place.
struct Unplaced {
    path: String,
    hash: Hash,
    size: u64,
    holding: Holding,
}

/// Why a file was not handed to the service.
enum Unshared {
    /// The file does not have the content expected.
    Different,
    Failed(String),
}

/// A content to receive, and the paths that want it with what they hold now.
type Wanted = BTreeMap<Hash, Vec<(String, Option<Stamp>)>>;

impl Run<'_> {
    fn save(&mut self) -> anyhow::Result<()> {
        self.saved = Instant::now();
        self.index.save(&self.root.join(LOCAL_DIR).join(INDEX))
    }

    fn save_sometimes(&mut self) -> anyhow::Result<()> {
        if self.saved.elapsed() >= SAVE_EVERY {
            self.save()?;
        }
        Ok(())
    }

    fn issue(&mut self, path: &str, kind: IssueKind, detail: impl std::fmt::Display) {
        self.report.issues.push(Issue {
            path: path.to_owned(),
            kind,
            detail: detail.to_string(),
        });
    }

    fn keep(&self) -> Keep {
        self.choice.unwrap_or_default().keep
    }

    /// The choice made since this one was read.
    fn chosen_since(&self) -> Option<Choice> {
        keep::load(&self.root).filter(|choice| Some(*choice) != self.choice)
    }

    async fn follow(&mut self, progress: &mut impl FnMut(Progress)) -> Result<()> {
        loop {
            self.report.keep = self.keep();
            self.passes(progress).await?;
            if self.options.publish_only {
                return Ok(());
            }
            // Before a rush leaves this workstation.
            if let Err(error) =
                clips::share(self.socket, self.project, &self.root, &self.index).await
            {
                // Also a server that does not know them yet.
                tracing::debug!("the facts of the clips wait: {error}");
            }
            if let Err(error) = notes::share(self.socket, self.project, &self.root).await {
                tracing::debug!("the notes of the clips wait: {error}");
            }
            // The files of a list are for someone who waits for them.
            if self.options.listed.is_empty() {
                self.offload(progress).await?;
            }
            match self.chosen_since() {
                Some(choice) => self.choice = Some(choice),
                None => return Ok(()),
            }
        }
    }

    /// Frees what the choice does not want. Whatever cannot go stays, and is
    /// named: this never fails for a file.
    async fn offload(&mut self, progress: &mut impl FnMut(Progress)) -> Result<()> {
        let keep = self.keep();
        let now = unix_time(SystemTime::now());
        let here = scan(&self.root)?.files;
        self.index.to_free.retain(|path| here.contains_key(path));
        self.index.asked.retain(|path, _| here.contains_key(path));
        let unwanted: Vec<_> = here
            .into_iter()
            .filter(|(path, _)| self.index.frees(keep, path, now))
            .collect();
        // What the rounds before this one freed counts.
        let mut done = self.report.offload.take().unwrap_or_default();
        done = keep::Offload {
            files: done.files,
            bytes: done.bytes,
            alone: done.alone,
            ..keep::Offload::default()
        };
        if keep != Keep::Nothing && unwanted.is_empty() && done.files == 0 {
            return Ok(());
        }
        let awaited = ingest::awaited(&self.root);
        let mut free = Vec::new();
        for (path, stamp) in unwanted {
            let reason = if stamp.size == 0 {
                free::Reason::Empty
            } else if awaited.contains(&path) {
                free::Reason::Card
            } else {
                free.push((path, stamp));
                continue;
            };
            done.keep(free::Kept {
                path,
                size: stamp.size,
                reason,
                machine: None,
            });
        }
        let settle = self.options.offload.settle;
        let (asked, kept) = free::examine(&self.index, free.into_iter(), settle);
        kept.into_iter().for_each(|file| done.keep(file));
        if !asked.is_empty() {
            self.free(asked, &mut done, progress).await?;
        }
        if keep == Keep::Nothing || done.files > 0 {
            self.tidy(keep);
        }
        self.report.offload = Some(done);
        Ok(())
    }

    async fn free(
        &mut self,
        files: Vec<free::Shown>,
        done: &mut keep::Offload,
        progress: &mut impl FnMut(Progress),
    ) -> Result<()> {
        let reports = ingest::folder_of_reports(&self.root);
        fs::create_dir_all(&reports).context("locking the copies")?;
        // What holds every file left.
        let mut stopped = None;
        let copies = ingest::lock_for_copy(&reports);
        if copies.is_err() {
            stopped = Some((free::Reason::Copying, None));
        } else if let Err(error) =
            free::in_use(self.socket, self.project.id, self.options.offload.resolve).await
        {
            let reason = match error.code.as_str() {
                "resolve_unknown" | "project_in_resolve" => free::Reason::InUse,
                _ => free::Reason::Unknown,
            };
            stopped = Some((reason, None));
        }
        let desk = free::Desk {
            socket: self.socket,
            volume: self.volume,
            project: self.project,
            options: &self.options.offload,
        };
        let total = files.len();
        let mut seen = 0;
        let mut left = files.into_iter().peekable();
        while left.peek().is_some() {
            let page: Vec<_> = left.by_ref().take(RELEASE_PAGE).collect();
            let count = page.len();
            if let Some((reason, machine)) = &stopped {
                for file in page {
                    done.keep(file.kept(*reason, Option::clone(machine)));
                }
                continue;
            }
            // Nothing is read before a first proof: with the depot off, this
            // ends at once.
            let (safe, kept) =
                match free::prove(self.socket, self.project.layout, page.clone()).await {
                    Ok(answer) => answer,
                    Err(_) => {
                        let unknown = |file: free::Shown| file.kept(free::Reason::Unknown, None);
                        (Vec::new(), page.into_iter().map(unknown).collect())
                    }
                };
            let mut index = std::mem::take(&mut self.index);
            let chosen_since = || self.chosen_since().is_some();
            let say = |at: usize, path: &str| {
                progress(Progress {
                    done: seen + at,
                    total,
                    path: path.to_owned(),
                    frees: true,
                });
            };
            let freed = desk.free(&mut index, &safe, chosen_since, say).await;
            self.index = index;
            let freed = freed?;
            seen += count;
            done.files += freed.files;
            done.bytes += freed.bytes;
            done.alone += freed.alone;
            // One that timed out among others says nothing of the next page.
            let nobody = safe.is_empty().then_some(&kept).into_iter().flatten();
            stopped = nobody
                .chain(&freed.kept)
                .find(|file| file.reason.stops())
                .map(|file| (file.reason, file.machine.clone()));
            for file in kept.into_iter().chain(freed.kept) {
                done.keep(file);
            }
            if self.chosen_since().is_some() {
                break;
            }
        }
        Ok(())
    }

    /// Deletes the folders that nothing is left in. Someone's own folder,
    /// or one with anything else, stays.
    fn tidy(&self, keep: Keep) {
        let layout = self.index.layout;
        for folder in keep::folders_to_look_at(layout, keep, self.index.freed.keys()) {
            let path = format!("{}/{folder}", self.project.name);
            if let Err(error) = remove_empty_folder(self.volume, &path) {
                if error.kind() != io::ErrorKind::NotFound {
                    tracing::debug!("an empty folder stays: {error}");
                }
            }
        }
    }

    async fn passes(&mut self, progress: &mut impl FnMut(Progress)) -> Result<()> {
        for _ in 0..PASSES {
            // Each pass looks at everything again: only the last one counts.
            self.report.issues.clear();
            let conflicts = self.report.conflicts.len();
            self.pass(progress).await?;
            if self.report.conflicts.len() == conflicts {
                break;
            }
        }
        Ok(())
    }

    async fn pass(&mut self, progress: &mut impl FnMut(Progress)) -> Result<()> {
        self.refresh().await?;
        let keep = self.keep();
        if keep != Keep::Nothing {
            for folder in self.index.layout.created() {
                fs::create_dir_all(self.root.join(folder))
                    .context("creating the project folders")?;
            }
        }
        let store = Store::open(self.work.join("read")).map_err(anyhow::Error::from)?;
        let files = self.read(&store).await?;
        self.index.follow(self.choice, files.keys());
        self.ask_for(keep);
        let brings = keep::brings(keep, self.for_camera);

        let paths: BTreeSet<String> = files
            .keys()
            .chain(self.index.team.keys())
            .cloned()
            .collect();
        let busy: BTreeSet<String> = self
            .report
            .issues
            .iter()
            .map(|issue| issue.path.clone())
            .collect();
        let mut publish = Vec::new();
        let mut wanted = Wanted::new();
        let mut settled = Vec::new();
        let held = ingest::HeldBack::read(&self.root);
        (self.report.held, self.report.held_bytes) = (0, 0);
        (self.report.on_demand, self.report.on_demand_bytes) = (0, 0);
        self.report.freed = 0;
        (self.report.left_out, self.report.left_out_bytes) = (0, 0);
        // Back, or never deleted: the work was cut before.
        let gone = |path: &String| !files.contains_key(path) && !busy.contains(path);
        self.index.freed.retain(|path, _| gone(path));
        for path in paths {
            // Present but unreadable for now: neither missing nor known.
            if busy.contains(&path) {
                continue;
            }
            let here = files.get(&path);
            let team = self.index.team.get(&path).copied();
            let known = self.index.here.get(&path).map(|known| known.version);
            let class = self.index.layout.class_of(&path);
            let content = here.map(|file| file.hash);
            let asked = self.options.originals
                || self.options.listed.contains(&path)
                || (self.options.freed && class.is_automatic());
            let freed = self.index.freed.contains_key(&path);
            let wanted_here = (asked || brings) && keep::fetches(keep, class, asked, freed);
            let decision = match team {
                Some(remote) if remote.retired => {
                    decide_retired(content, known, remote.version, class)
                }
                _ => decide(
                    content,
                    known,
                    team.map(|remote| remote.version),
                    class,
                    wanted_here,
                ),
            };
            if let (Decision::Record | Decision::Replace, Some(file)) = (&decision, here) {
                settled.push((path.clone(), file.hash, file.stamp.size));
            }
            match (decision, here, team) {
                (Decision::Record, Some(file), Some(team)) => {
                    self.index.here.insert(
                        path,
                        Known {
                            version: team.version,
                            stamp: file.stamp,
                        },
                    );
                }
                (Decision::Publish { .. }, Some(file), _)
                    if class == Class::Original && held.has(&path) =>
                {
                    self.report.held += 1;
                    self.report.held_bytes += file.stamp.size;
                }
                (Decision::Publish { base }, Some(file), _) => publish.push((path, base, file)),
                (Decision::Fetch | Decision::Replace, _, Some(team)) => wanted
                    .entry(team.version.hash)
                    .or_default()
                    .push((path, here.map(|file| file.stamp))),
                (Decision::OnDemand, _, Some(team)) => {
                    self.report.on_demand += 1;
                    self.report.on_demand_bytes += team.size;
                    self.report.freed += usize::from(class.is_automatic());
                }
                (Decision::Damaged, ..) => self.issue(
                    &path,
                    IssueKind::Damaged,
                    "differs from the published content",
                ),
                _ => {}
            }
        }

        if !self.options.listed.is_empty() {
            self.check_list(&files)?;
            self.check_space(&wanted)?;
        }
        let archived = self.project.archived_at.is_some();
        // An old revision that this workstation does not keep has to be the
        // current one before it can go.
        if self.options.publish_only || (archived && keep != Keep::Nothing) {
            wanted.clear();
        }
        if archived {
            for (path, ..) in std::mem::take(&mut publish) {
                self.issue(&path, IssueKind::Archived, "the project is archived");
            }
        }
        let unplaced = self.unplaced(settled).await?;
        // What editing needs first: a rush may take an hour to leave.
        let layout = self.index.layout;
        publish.sort_by_key(|(path, ..)| !layout.class_of(path).is_automatic());
        let total = unplaced.len() + publish.len() + wanted.values().map(Vec::len).sum::<usize>();
        let total = Cell::new(total);
        let mut done = 0;
        let mut step = |path: &str| {
            done += 1;
            progress(Progress {
                done,
                total: total.get(),
                path: path.to_owned(),
                frees: false,
            });
        };
        for file in unplaced {
            self.place_known(&store, &file).await?;
            step(&file.path);
            self.save_sometimes()?;
        }
        for (path, base, file) in publish {
            self.publish(&store, &path, base, file, &files).await?;
            step(&path);
            self.save_sometimes()?;
        }
        self.receive(wanted, &total, &mut step).await
    }

    /// What someone asks for is not freed by a choice they made before.
    fn ask_for(&mut self, keep: Keep) {
        if self.options.originals {
            self.index.to_free.clear();
        }
        let now = unix_time(SystemTime::now());
        for path in &self.options.listed {
            self.index.to_free.remove(path);
            if keep == Keep::Nothing {
                self.index.asked.insert(path.clone(), now);
            }
        }
    }

    /// Names the files asked for that neither this folder nor the team has.
    fn check_list(&mut self, files: &BTreeMap<String, Local>) -> Result<()> {
        let options = self.options;
        for path in &options.listed {
            if !valid_path(path) {
                return Err(ProjectError::new("bad_request", "invalid path in the list"));
            }
            let missing = match self.index.team.get(path) {
                _ if files.contains_key(path) => continue,
                None => "never published",
                Some(remote) if remote.retired => "retired",
                Some(_) => continue,
            };
            if !self.report.issues.iter().any(|issue| issue.path == *path) {
                self.issue(path, IssueKind::Failed, missing);
            }
        }
        Ok(())
    }

    /// Only counts what is left to receive: a download that was cut must be
    /// able to go on, and [`originals::Plan`] already counted what it takes
    /// on the way.
    fn check_space(&self, wanted: &Wanted) -> Result<()> {
        let size = |path: &String| self.index.team.get(path).map_or(0, |remote| remote.size);
        let needed = wanted.values().flatten().map(|(path, _)| size(path)).sum();
        let available =
            banc_platform::fs::available_space(&self.root).context("measuring the disk")?;
        if originals::fits(needed, available) {
            return Ok(());
        }
        Err(ProjectError::new(
            "project_no_space",
            format!("{needed} bytes to receive, {available} available"),
        ))
    }

    /// The list of files, from where it was left.
    async fn refresh(&mut self) -> Result<()> {
        self.index.refresh(self.socket, self.project.id).await
    }

    /// The files of the folder with their hash. Only reads what changed
    /// since the last time.
    async fn read(&mut self, store: &Store) -> Result<BTreeMap<String, Local>> {
        let mut found = scan(&self.root)?;
        let index = &self.index;
        let unknown = |path: &str, stamp: &Stamp| {
            index
                .here
                .get(path)
                .is_none_or(|known| known.stamp != *stamp)
        };
        let mut copied = BTreeMap::new();
        if found.files.iter().any(|(path, stamp)| unknown(path, stamp)) {
            tokio::time::sleep(self.options.settle).await;
            // Copied by Banc, and read back then. The service still reads
            // them before they go to the team.
            copied = ingest::copied(&self.root);
            copied.extend(consolidate::copied(&self.root));
            let is_copied =
                |path: &str, stamp: &Stamp| copied.get(path).is_some_and(|(then, _)| then == stamp);
            let unfinished = renders::Unfinished::load(&self.root, &self.project.name);
            let before = std::mem::replace(&mut found, scan(&self.root)?).files;
            let moving: Vec<_> = found
                .files
                .iter()
                .filter(|(path, stamp)| {
                    let before = before.get(*path).copied();
                    let quiet = self.options.quiet(self.index.layout.class_of(path));
                    unknown(path, stamp)
                        && !is_copied(path, stamp)
                        && !is_settled(before, **stamp, stamp.age(), quiet)
                })
                .map(|(path, _)| path.clone())
                .collect();
            let held: Vec<_> = found
                .files
                .iter()
                .filter(|(path, stamp)| {
                    unknown(path, stamp)
                        && !is_copied(path, stamp)
                        && unfinished.holds(path, **stamp)
                })
                .map(|(path, _)| path.clone())
                .collect();
            for path in moving.iter().filter(|path| !held.contains(path)) {
                found.files.remove(path);
                self.issue(path, IssueKind::Busy, "still being written");
            }
            for path in held {
                found.files.remove(&path);
                self.issue(&path, IssueKind::Unfinished, "this render is not over");
            }
        }
        for path in found.refused {
            self.issue(
                &path,
                IssueKind::BadName,
                "this name does not exist on every system",
            );
        }
        let mut files = BTreeMap::new();
        for (path, stamp) in found.files {
            if let Some(known) = self.index.here.get(&path).filter(|k| k.stamp == stamp) {
                let local = Local {
                    stamp,
                    hash: known.version.hash,
                };
                files.insert(path, local);
                continue;
            }
            if let Some((_, hash)) = copied.get(&path).filter(|(then, _)| *then == stamp) {
                files.insert(path, Local { stamp, hash: *hash });
                continue;
            }
            let full = place(&self.root, &path)?;
            match store.import(&full).await {
                // Changed between the scan and the reading.
                Ok(_) if Stamp::of(&full).ok() != Some(stamp) => {
                    self.issue(&path, IssueKind::Busy, "changed while being read");
                }
                Ok(entry) => {
                    let local = Local {
                        stamp,
                        hash: entry.hash,
                    };
                    files.insert(path, local);
                }
                Err(banc_blobs::StoreError::Changed) => {
                    self.issue(&path, IssueKind::Busy, "changed while being read");
                }
                Err(error) => self.issue(&path, IssueKind::Failed, error),
            }
        }
        Ok(files)
    }

    /// The files, among those the team knows, that the service does not hold
    /// in place: it has a copy from an older version, or stopped serving
    /// them.
    async fn unplaced(&self, settled: Vec<(String, Hash, u64)>) -> Result<Vec<Unplaced>> {
        let mut unplaced = Vec::new();
        for page in settled.chunks(HELD_PAGE) {
            let hashes = page.iter().map(|(_, hash, _)| *hash).collect();
            let Response::Held { holdings } = ask(self.socket, &Request::Held { hashes }).await?
            else {
                return Err(ProjectError::unexpected());
            };
            if holdings.len() != page.len() {
                return Err(ProjectError::unexpected());
            }
            for ((path, hash, size), holding) in page.iter().zip(holdings) {
                if holding != Holding::InPlace {
                    unplaced.push(Unplaced {
                        path: path.clone(),
                        hash: *hash,
                        size: *size,
                        holding,
                    });
                }
            }
        }
        Ok(unplaced)
    }

    async fn register(
        &self,
        path: &str,
        hash: Hash,
        size: u64,
        replaces: Option<Hash>,
    ) -> Result<Registration, Unshared> {
        let request = Request::Register {
            file: PlacedFile {
                project: self.project.name.clone(),
                path: path.to_owned(),
                hash,
            },
            size,
            replaces,
        };
        match ask(self.socket, &request).await {
            Ok(Response::Registered { registration }) => Ok(registration),
            Ok(_) => Err(Unshared::Failed("unexpected answer".to_owned())),
            Err(error) => Err(Unshared::Failed(error.to_string())),
        }
    }

    /// Has the service hold and announce a file: in place, or in a copy of
    /// its own if it does not open this one.
    async fn share(
        &self,
        store: &Store,
        path: &str,
        hash: Hash,
        size: u64,
        replaces: Option<Hash>,
    ) -> Result<(), Unshared> {
        let refused = match self.register(path, hash, size, replaces).await? {
            Registration::InPlace => return Ok(()),
            Registration::Refused { .. } => true,
            Registration::Different => false,
        };
        let entry = async {
            // Hashed a moment ago in this run.
            if let Some(entry) = store.entry(hash)?.filter(|_| refused) {
                return Ok(entry);
            }
            // Read again, with the rights of the user: this tells a file
            // that changed from one the service sees elsewhere or not at
            // all.
            anyhow::Ok(store.import(&place(&self.root, path)?).await?)
        };
        let entry = entry
            .await
            .map_err(|error| Unshared::Failed(format!("{error:#}")))?;
        if entry.hash != hash {
            return Err(Unshared::Different);
        }
        crate::files::send(self.socket, store, &entry)
            .await
            .map_err(|error| Unshared::Failed(format!("{error:#}")))
    }

    /// Has the service hold in place a file the team already knows. Its
    /// private copy, if it had one, goes once it has checked the file.
    async fn place_known(&mut self, store: &Store, file: &Unplaced) -> Result<()> {
        let Unplaced {
            path,
            hash,
            size,
            holding,
        } = file;
        let shared = if *holding == Holding::Copy {
            match self.register(path, *hash, *size, None).await {
                // The copy the service has is enough.
                Ok(Registration::InPlace | Registration::Refused { .. }) => return Ok(()),
                Ok(Registration::Different) => self.share(store, path, *hash, *size, None).await,
                Err(error) => Err(error),
            }
        } else {
            self.share(store, path, *hash, *size, None).await
        };
        match shared {
            Ok(()) => {}
            Err(Unshared::Different) => {
                // Same size and same date, another content. Read again next
                // time, whatever the date says.
                if let Some(known) = self.index.here.get_mut(path) {
                    known.stamp.modified = None;
                }
                let (kind, detail) = if self.index.layout.class_of(path).is_mutable() {
                    (IssueKind::Busy, "changed while being read")
                } else {
                    (IssueKind::Damaged, "differs from the published content")
                };
                self.issue(path, kind, detail);
            }
            Err(Unshared::Failed(error)) => self.issue(path, IssueKind::Failed, error),
        }
        Ok(())
    }

    async fn publish(
        &mut self,
        store: &Store,
        path: &str,
        base: u32,
        file: &Local,
        files: &BTreeMap<String, Local>,
    ) -> Result<()> {
        let known = self.index.here.get(path).map(|known| known.version.hash);
        let shared = self
            .share(store, path, file.hash, file.stamp.size, known)
            .await;
        match shared {
            Ok(()) => {}
            Err(Unshared::Different) => {
                // Copied from a card and verified, then another content under
                // the same size and date.
                let same = Stamp::of(&place(&self.root, path)?).ok() == Some(file.stamp);
                if same && !self.index.layout.class_of(path).is_mutable() {
                    self.issue(path, IssueKind::Damaged, "differs from what was copied");
                } else {
                    self.issue(path, IssueKind::Busy, "changed while being read");
                }
                return Ok(());
            }
            Err(Unshared::Failed(error)) => {
                self.issue(path, IssueKind::Failed, error);
                return Ok(());
            }
        }
        let render = consolidate::render_of(&self.root, self.index.layout, path, file.hash);
        let request = project::Request::Commit {
            project: self.project.id,
            path: path.to_owned(),
            hash: file.hash,
            base,
            timeline: render.timeline,
            on_proxies: render.on_proxies,
            by_hand: self.options.by_hand,
            in_resolve: self.in_resolve.contains(&(path.to_owned(), file.hash)),
        };
        let (kept_as, revision) = match ask_server(self.socket, request).await {
            Ok(Reply::Committed { path, revision }) => (path, revision),
            Ok(_) => return Err(ProjectError::unexpected()),
            // Someone published another content here a moment ago.
            Err(error) if error.code == "project_immutable" => {
                self.issue(path, IssueKind::Damaged, error);
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if kept_as != path {
            let target = place(&self.root, &kept_as)?;
            let only_case = kept_as.to_lowercase() == path.to_lowercase();
            // Where case does not count, the target is the file itself.
            let taken =
                files.contains_key(&kept_as) || (!only_case && target.symlink_metadata().is_ok());
            if taken {
                self.issue(
                    path,
                    IssueKind::Failed,
                    format!("{kept_as} already exists here"),
                );
                return Ok(());
            }
            if let Err(error) = fs::rename(place(&self.root, path)?, &target) {
                self.issue(path, IssueKind::Failed, error);
                return Ok(());
            }
            self.index.here.remove(path);
            self.report.conflicts.push(Conflict {
                path: path.to_owned(),
                kept_as: kept_as.clone(),
            });
        }
        self.report.published += 1;
        self.index.here.insert(
            kept_as,
            Known {
                version: Version {
                    hash: file.hash,
                    revision,
                },
                stamp: file.stamp,
            },
        );
        Ok(())
    }

    /// The proxies and the media files that the team got since the list was
    /// read. Only what is new enters the list: a file that changed meanwhile
    /// is for the next look at the folder.
    async fn arrived(&mut self) -> Result<Vec<(Hash, String)>> {
        let mut index = Index {
            uid: self.index.uid.clone(),
            change: self.index.change,
            restored: self.index.restored,
            ..Index::default()
        };
        index.refresh(self.socket, self.project.id).await?;
        let (keep, layout) = (self.keep(), self.index.layout);
        let mut new = Vec::new();
        if !self.options.freed && !keep::brings(keep, self.for_camera) {
            return Ok(new);
        }
        // Another history: the next pass reads all of it.
        if index.restored != self.index.restored {
            return Ok(new);
        }
        for (path, remote) in index.team {
            let class = layout.class_of(&path);
            if remote.retired
                || !class.is_automatic()
                || !keep::fetches(keep, class, self.options.freed, false)
                || self.index.team.contains_key(&path)
            {
                continue;
            }
            new.push((remote.version.hash, path.clone()));
            self.index.team.insert(path, remote);
        }
        Ok(new)
    }

    /// `total`: of the work shown, to which what arrives meanwhile is added.
    async fn receive(
        &mut self,
        wanted: Wanted,
        total: &Cell<usize>,
        step: &mut impl FnMut(&str),
    ) -> Result<()> {
        // What editing needs first, in case the disk cannot take it all.
        let mut wanted: Vec<_> = wanted.into_iter().collect();
        let layout = self.index.layout;
        let on_demand = |paths: &[(String, Option<Stamp>)]| {
            !paths
                .iter()
                .any(|(path, _)| layout.class_of(path).is_automatic())
        };
        wanted.sort_by_cached_key(|(_, paths)| {
            let first = paths.first().map(|(path, _)| path.clone());
            (on_demand(paths), first)
        });
        let mut waiting: VecDeque<_> = wanted.into();
        // Rushes take hours: the proxies of the next card do not wait for
        // the end. Nothing is listened to otherwise.
        let mut follows =
            self.options.listed.is_empty() && waiting.iter().any(|(_, paths)| on_demand(paths));
        let mut notices = JoinSet::new();
        if follows {
            notices.spawn(next_notice(self.socket.to_owned(), None));
        }
        let mut originals = 0;
        let mut started = 0usize;
        let mut transfers = JoinSet::new();
        let mut on_the_way: BTreeMap<Hash, u64> = BTreeMap::new();
        loop {
            while transfers.len() < PARALLEL {
                let Some((hash, paths)) = waiting.front() else {
                    break;
                };
                let first = paths
                    .first()
                    .and_then(|(path, _)| self.index.team.get(path));
                let size = first.map_or(0, |remote| remote.size);
                let class = if on_demand(paths) {
                    Class::Original
                } else {
                    Class::Proxy
                };
                if class == Class::Original && originals >= PARALLEL_ORIGINALS {
                    break;
                }
                let busy = on_the_way.values().sum();
                if !self.has_room(class, size, busy) {
                    // The others may leave more than this counts.
                    if !transfers.is_empty() {
                        break;
                    }
                    for (path, _) in paths {
                        self.report.left_out += 1;
                        self.report.left_out_bytes += size;
                        step(path);
                    }
                    waiting.pop_front();
                    continue;
                }
                on_the_way.insert(*hash, size);
                let Some((hash, paths)) = waiting.pop_front() else {
                    break;
                };
                let first = class != Class::Original;
                originals += usize::from(!first);
                started += 1;
                let number = started;
                // One folder per content: it goes away once placed.
                let folder = self.work.join(format!("in-{number}"));
                // Left by a pass that a new choice stopped.
                let _ = fs::remove_dir_all(&folder);
                let socket = self.socket.to_owned();
                transfers.spawn(async move {
                    let received = async {
                        let store = Store::open(&folder)?;
                        crate::files::receive(&socket, &store, hash, first).await
                    };
                    (received.await, folder, hash, paths, first)
                });
            }
            let finished = tokio::select! {
                finished = transfers.join_next() => finished,
                Some(notice) = notices.join_next(), if follows => {
                    let Ok((position, concerns)) = notice else {
                        follows = false;
                        continue;
                    };
                    notices.spawn(next_notice(self.socket.to_owned(), position));
                    if concerns.is_none_or(|projects| projects.contains(&self.project.id)) {
                        // The list is read again at the end anyway.
                        for (hash, path) in self.arrived().await.unwrap_or_default() {
                            total.set(total.get() + 1);
                            waiting.push_front((hash, vec![(path, None)]));
                        }
                    }
                    continue;
                }
                () = tokio::time::sleep(CHOICE_CHECK) => {
                    if self.chosen_since().is_some() {
                        transfers.shutdown().await;
                        return Ok(());
                    }
                    continue;
                }
            };
            let Some(finished) = finished else {
                return Ok(());
            };
            let (received, folder, hash, paths, first) = finished.map_err(anyhow::Error::from)?;
            originals -= usize::from(!first);
            on_the_way.remove(&hash);
            let last = paths.len();
            let waits = matches!(&received, Err(error) if error.is::<SourceBusy>());
            for (number, (path, before)) in (1..).zip(paths) {
                let old = before
                    .and_then(|_| self.index.here.get(&path))
                    .map(|known| known.version.hash);
                let placed = match (&received, old) {
                    (Err(error), _) => Err(anyhow::anyhow!("{error:#}")),
                    (Ok(entry), None) => self.put(&entry.path, number == last, &path, before),
                    (Ok(entry), Some(old)) => match self.keep_revision(old).await {
                        Ok(()) => self.put(&entry.path, number == last, &path, before),
                        Err(error) => Err(error),
                    },
                };
                match placed {
                    Ok(stamp) => {
                        let revision = self
                            .index
                            .team
                            .get(&path)
                            .map_or(0, |remote| remote.version.revision);
                        let version = Version { hash, revision };
                        self.index
                            .here
                            .insert(path.clone(), Known { version, stamp });
                        self.index.freed.remove(&path);
                        self.report.received += 1;
                        // Received is what counts. Otherwise the service
                        // keeps its copy, and the next synchronization
                        // tries again.
                        let _ = self.register(&path, hash, stamp.size, old).await;
                    }
                    Err(_) if waits => {
                        self.issue(&path, IssueKind::SourceRenders, SourceBusy);
                    }
                    Err(error) => self.issue(&path, IssueKind::Failed, format!("{error:#}")),
                }
                step(&path);
            }
            let _ = fs::remove_dir_all(folder);
            self.save_sometimes()?;
        }
    }

    /// The files of a list were measured before the first one.
    fn has_room(&self, class: Class, size: u64, on_the_way: u64) -> bool {
        !self.options.listed.is_empty()
            || (self.options.disk)(&self.root)
                .is_ok_and(|disk| keep::has_room(class, size, on_the_way, disk))
    }

    /// The content about to be replaced stays somewhere until the depot has
    /// it.
    async fn keep_revision(&self, hash: Hash) -> anyhow::Result<()> {
        match ask(self.socket, &Request::KeepRevision { hash }).await {
            Ok(Response::RevisionKept) => Ok(()),
            Ok(_) => anyhow::bail!("unexpected answer"),
            Err(error) => Err(error).context("keeping the previous revision"),
        }
    }

    /// Puts a verified file at its place in one step. `before` is what the
    /// path held when it was read: anything else is someone's work, kept.
    /// `last`: no other path needs this content.
    fn put(
        &self,
        received: &Path,
        last: bool,
        path: &str,
        before: Option<Stamp>,
    ) -> anyhow::Result<Stamp> {
        let target = place(&self.root, path)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let ready = received.with_extension("ready");
        if last {
            fs::rename(received, &ready)?;
        } else {
            // A copy, never a second link to the same content: a program
            // that edits one path in place would change the other.
            fs::copy(received, &ready)?;
            // The service drops its own copy once this one is in place: a
            // power cut must not take both.
            fs::File::options().write(true).open(&ready)?.sync_all()?;
        }
        match before {
            None => {
                let linked = fs::hard_link(&ready, &target);
                fs::remove_file(&ready)?;
                linked.context("a file appeared at this place")?;
            }
            Some(before) => {
                anyhow::ensure!(
                    Stamp::of(&target)? == before,
                    "changed during the synchronization"
                );
                fs::rename(&ready, &target).context("replacing the previous revision")?;
            }
        }
        Ok(Stamp::of(&target)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(content: &[u8], revision: u32) -> Option<Version> {
        Some(Version {
            hash: Hash::of(content),
            revision,
        })
    }

    fn media(here: Option<&[u8]>, known: Option<Version>, team: Option<Version>) -> Decision {
        decide(here.map(Hash::of), known, team, Class::Media, true)
    }

    #[test]
    fn new_files_travel_both_ways() {
        assert_eq!(media(None, None, None), Decision::Nothing);
        assert_eq!(media(Some(b"a"), None, None), Decision::Publish { base: 0 });
        assert_eq!(media(None, None, version(b"a", 1)), Decision::Fetch);
        assert_eq!(media(Some(b"a"), None, version(b"a", 3)), Decision::Record);
    }

    #[test]
    fn a_file_deleted_here_comes_back() {
        assert_eq!(
            media(None, version(b"a", 1), version(b"a", 1)),
            Decision::Fetch
        );
        // Deleted here, unknown to the server: nothing left to do.
        assert_eq!(media(None, version(b"a", 1), None), Decision::Nothing);
    }

    #[test]
    fn a_change_goes_to_the_side_that_does_not_have_it() {
        let team = version(b"b", 2);
        assert_eq!(
            media(Some(b"a"), version(b"a", 1), team),
            Decision::Replace,
            "changed elsewhere"
        );
        assert_eq!(
            media(Some(b"c"), version(b"b", 2), team),
            Decision::Publish { base: 2 },
            "changed here"
        );
        assert_eq!(
            media(Some(b"c"), version(b"a", 1), team),
            Decision::Publish { base: 1 },
            "changed on both sides: the server keeps both"
        );
        assert_eq!(
            media(Some(b"c"), None, team),
            Decision::Publish { base: 0 },
            "never shared: the server keeps both"
        );
    }

    #[test]
    fn a_server_that_lost_revisions_does_not_undo_work() {
        assert_eq!(
            media(Some(b"new"), version(b"new", 3), version(b"old", 2)),
            Decision::Publish { base: 2 }
        );
    }

    #[test]
    fn a_retired_file_stays_as_it_is_on_each_workstation() {
        let team = version(b"b", 2).unwrap();
        let retired = |here: Option<&[u8]>, known, class| {
            decide_retired(here.map(Hash::of), known, team, class)
        };
        let media = |here, known| retired(here, known, Class::Media);
        assert_eq!(media(None, None), Decision::Nothing, "never received");
        assert_eq!(media(None, version(b"b", 2)), Decision::Nothing, "deleted");
        assert_eq!(media(Some(b"b"), version(b"b", 2)), Decision::Record);
        assert_eq!(media(Some(b"b"), None), Decision::Record, "lost index");
        assert_eq!(
            media(Some(b"a"), version(b"a", 1)),
            Decision::Nothing,
            "offline since the first revision"
        );
        assert_eq!(
            media(Some(b"c"), version(b"b", 2)),
            Decision::Publish { base: 2 },
            "changed here since"
        );
        assert_eq!(
            media(Some(b"c"), None),
            Decision::Publish { base: 0 },
            "another file"
        );
        for class in [Class::Original, Class::Proxy, Class::Export] {
            assert_eq!(retired(None, None, class), Decision::Nothing);
            assert_eq!(retired(Some(b"b"), None, class), Decision::Record);
            assert_eq!(retired(Some(b"c"), None, class), Decision::Damaged);
        }
    }

    #[test]
    fn an_index_from_before_the_retired_files_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join(LOCAL_DIR);
        fs::create_dir(&private).unwrap();
        let hash = Hash::of(b"a");
        let old = format!(
            r#"{{"uid":"u","change":7,"here":{{}},
                "team":{{"a.png":{{"hash":"{hash}","revision":1,"size":1}}}}}}"#
        );
        fs::write(private.join(INDEX), old).unwrap();
        let project: Project = serde_json::from_str(
            r#"{"id":1,"uid":"u","name":"Film","files":0,"bytes":0,"at_depot":0,"created_at":0}"#,
        )
        .unwrap();
        let mut index = Index::of(&project, dir.path()).unwrap();
        assert_eq!((index.change, index.team.len()), (0, 1));
        assert!(!index.team["a.png"].retired);
        index.change = 8;
        index.save(&private.join(INDEX)).unwrap();
        assert_eq!(Index::of(&project, dir.path()).unwrap().change, 8);
    }

    #[test]
    fn rushes_and_exports_wait_for_a_request_and_never_change() {
        for class in [Class::Original, Class::Export] {
            let team = version(b"a", 1);
            assert_eq!(decide(None, None, team, class, false), Decision::OnDemand);
            assert_eq!(decide(None, None, team, class, true), Decision::Fetch);
        }
        for class in [Class::Original, Class::Proxy, Class::Export] {
            for known in [None, version(b"a", 1)] {
                assert_eq!(
                    decide(
                        Some(Hash::of(b"broken")),
                        known,
                        version(b"a", 1),
                        class,
                        true
                    ),
                    Decision::Damaged
                );
            }
        }
    }

    #[test]
    fn a_file_still_being_written_waits() {
        let stamp = |size, second| Stamp {
            size,
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(second)),
        };
        let now = stamp(10, 100);
        let secs = Duration::from_secs;
        let settled = |before, age| is_settled(before, now, age, secs(2));
        assert!(settled(Some(now), Some(secs(2))));
        assert!(
            !settled(None, Some(secs(500))),
            "appeared between the looks"
        );
        assert!(!settled(Some(stamp(9, 100)), Some(secs(500))), "grew");
        assert!(!settled(Some(stamp(10, 99)), Some(secs(500))), "written");
        assert!(!settled(Some(now), Some(secs(1))), "changed a moment ago");
        assert!(settled(Some(now), None), "dated by a clock in advance");
        assert!(!is_settled(Some(now), now, Some(secs(59)), QUIET));
    }

    #[test]
    fn only_what_never_changes_waits_longer_without_a_person() {
        let automatic = Options::automatic();
        for (path, times) in [
            ("Exports/v1.mov", EXPORT_LOOKS),
            ("Rushes/D01/A.mov", 1),
            ("Rushes/D01/Proxy/A.mov", 1),
        ] {
            assert_eq!(
                automatic.quiet(Layout::Classic.class_of(path)),
                QUIET * times,
                "{path}"
            );
            assert_eq!(
                Options::default().quiet(Layout::Classic.class_of(path)),
                SETTLE,
                "{path}"
            );
        }
        assert_eq!(automatic.quiet(Class::Media), SETTLE);
    }

    #[test]
    fn the_last_synchronization_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LAST_SYNC);
        let at = |second| SystemTime::UNIX_EPOCH + Duration::from_secs(second);
        let mut report = Report {
            published: 3,
            ..Report::default()
        };
        report.conflicts.push(Conflict {
            path: "a.png".to_owned(),
            kept_as: "a (Paul, 11-11).png".to_owned(),
        });
        let first = LastSync::read(&path).after(&report, None, at(1_000));
        first.write(&path).unwrap();
        assert_eq!(LastSync::read(&path), first);

        // A failure keeps what is known of the last good one.
        let error = ProjectError::new("server_unreachable", "x");
        let failed = first.after(&Report::default(), Some(&error), at(2_000));
        assert_eq!(failed.at, Some(1_000));
        assert_eq!(failed.report.as_ref().unwrap()["published"], 3);
        assert_eq!(failed.failed.as_ref().unwrap().code, "server_unreachable");
        assert_eq!(failed.conflicts.len(), 1);

        let good = failed.clone().after(&Report::default(), None, at(3_000));
        assert_eq!((good.at, &good.failed), (Some(3_000), &None));
        assert_eq!(good.conflicts, failed.conflicts, "still to be seen");
        let later = 3_000 + CONFLICTS_KEPT.as_secs();
        let much_later = good.after(&Report::default(), None, at(later));
        assert_eq!(much_later.conflicts, []);

        report.conflicts = vec![report.conflicts[0].clone(); 50];
        let many = much_later.after(&report, None, at(later));
        assert_eq!(many.conflicts.len(), MAX_CONFLICTS_KEPT);
        fs::write(&path, b"{").unwrap();
        assert_eq!(LastSync::read(&path), LastSync::default());
    }

    #[test]
    fn the_scan_leaves_out_what_is_not_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for path in [
            "Audio/a.wav",
            "Audio/.DS_Store",
            ".banc/index.json",
            "Media/Thumbs.db",
            "Rushes/D01/CamA/A001.mov",
        ] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"x").unwrap();
        }
        let found = scan(root).unwrap();
        let paths: Vec<_> = found.files.keys().map(String::as_str).collect();
        assert_eq!(paths, ["Audio/a.wav", "Rushes/D01/CamA/A001.mov"]);
        assert!(found.refused.is_empty());
        assert!(scan(&root.join("unplugged")).is_err());
    }

    #[test]
    fn a_path_from_the_server_stays_in_the_project() {
        let root = Path::new("project");
        assert_eq!(
            place(root, "Audio/a.wav").unwrap(),
            root.join("Audio").join("a.wav")
        );
        for path in ["../a", "/etc/passwd", ".banc/index.json", "a/../../b"] {
            assert!(place(root, path).is_err(), "{path}");
        }
    }
}
