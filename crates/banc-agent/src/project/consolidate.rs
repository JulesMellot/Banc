//! Brings into a project the files that someone imported from elsewhere
//! (section 6 of the plan, "Automatic consolidation"): copied, verified, then
//! published. The session helper says which files the clips use, and points
//! the clips at the copies afterwards.
//!
//! Runs as the user, like the synchronization. The source is only ever read.
//! A copy gets its name once it has been read back from the disk, and never
//! takes the name of another file. `copies.json` remembers where the content
//! of each source went, so that a pass that was cut, or a replacement that
//! waits, never makes a second copy. Without it, the search for a name finds
//! the copy again: it has the same name and the same content.
//!
//! The finished renders of Resolve take the same way ([`Options::exports`]),
//! to the folder of the exports, with a memory of their own that also holds their timeline:
//! whichever synchronization publishes them sends it. A render already in
//! that folder is not copied. If it was written over a published export, it
//! gets another name, since an export never changes.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::Context;
use banc_blobs::Hash;
use banc_proto::folders::{Folder, Layout};
use banc_proto::local::{Request, Response};
use banc_proto::manifest::Limits;
use banc_proto::project::{
    valid_name, valid_path, Class, Project, CONSOLIDATION, INDEX, LOCAL_DIR,
};
use icu_normalizer::ComposingNormalizerBorrowed;
use serde::{Deserialize, Serialize};

use super::originals::{fits, inside, same, Sequence};
use super::{
    ask, check_open, folder_of, ingest, is_clutter, is_settled, lock, place, scan, sync, Index,
    ProjectError, Result, Stamp, QUIET, SETTLE,
};

const PIECE: usize = 1024 * 1024;
/// Longest name of a copy, in bytes: a number may be added.
const LONGEST_NAME: usize = 150;
/// How long the publication waits for another synchronization.
const SYNC_WAIT: Duration = Duration::from_secs(60);
const SYNC_RETRY: Duration = Duration::from_secs(1);

pub(super) const AUDIO: &[&str] = &[
    "aac", "ac3", "aif", "aifc", "aiff", "au", "bwf", "caf", "eac3", "flac", "m4a", "mp3", "oga",
    "ogg", "opus", "wav", "wave", "wma",
];
pub(super) const GRAPHICS: &[&str] = &[
    "bmp", "cin", "dpx", "exr", "gif", "hdr", "heic", "heif", "jp2", "jpeg", "jpg", "pdf", "png",
    "psb", "psd", "sgi", "svg", "tga", "tif", "tiff", "webp",
];
pub(super) const VIDEO: &[&str] = &[
    "3gp", "avi", "flv", "m2t", "m2ts", "m4v", "mkv", "mov", "mp4", "mpeg", "mpg", "mts", "mxf",
    "ogv", "ts", "vob", "webm", "wmv",
];
/// Camera formats: rushes, often in several files.
pub(super) const CAMERA: &[&str] = &["ari", "arx", "braw", "cine", "crm", "dng", "r3d", "rmf"];
/// Folders in which a clip has other files beside it.
pub(super) const CAMERA_FOLDERS: &[&str] = &["avchd", "bdmv", "m4root", "xdroot"];

/// A file that a clip uses, as Resolve gives its path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub path: String,
    /// A person agreed to copy it, whatever its size.
    #[serde(default)]
    pub agreed: bool,
    #[serde(flatten)]
    pub render: Render,
    /// Where it goes in the project, for a file whose type does not tell: a
    /// proxy goes beside its original.
    #[serde(default)]
    pub folder: Option<String>,
}

/// What is known of the file of a render.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Render {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<String>,
    /// How many of its clips were on their proxies. `None`: nobody looked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_proxies: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    /// [`Item::path`].
    pub path: String,
    #[serde(flatten)]
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Outcome {
    /// In the project, verified and published.
    Ready {
        /// Path in the project.
        target: String,
        /// The same on this workstation.
        file: String,
        bytes: u64,
    },
    /// The clip already uses a file of the project.
    Inside,
    /// Not on this workstation: someone else imported it.
    Absent,
    /// Nothing is copied until a person agrees.
    Ask {
        bytes: u64,
    },
    Skipped {
        reason: Skip,
    },
    /// To be asked again.
    Later {
        reason: Delay,
    },
}

/// Why a file is never copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Skip {
    Sequence,
    /// A camera format, or a clip of several files: "Adding rushes" is for
    /// them.
    Camera,
    UnknownType,
    /// A folder, a device.
    NotAFile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Delay {
    /// Still being written, or changed during the copy.
    Busy,
    NoSpace,
    Unreadable,
    /// The Banc volume could not be written, or read back.
    Disk,
    /// Copied, and not published yet.
    NotPublished,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub settle: Duration,
    /// A file written more recently than this waits.
    pub quiet: Duration,
    /// Files that nobody agreed to are copied up to this many bytes in all.
    pub ask_above: u64,
    /// The files are renders that Resolve finished.
    pub exports: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            settle: SETTLE,
            quiet: QUIET,
            ask_above: Limits::default().consolidation_ask_above(),
            exports: false,
        }
    }
}

impl Options {
    /// Someone asked for these files, whatever their size, and Resolve says
    /// that they are finished.
    pub fn exports() -> Self {
        Self {
            quiet: SETTLE,
            ask_above: u64::MAX,
            exports: true,
            ..Self::default()
        }
    }

    /// Someone saw the list of these files and their size, and agreed.
    pub fn agreed() -> Self {
        Self {
            quiet: SETTLE,
            ask_above: u64::MAX,
            ..Self::default()
        }
    }

    /// With the limit of the signed manifest.
    pub async fn of_the_team(socket: &Path) -> Result<Self> {
        let Response::Status(status) = ask(socket, &Request::Status).await? else {
            return Err(ProjectError::unexpected());
        };
        let default = Self::default();
        let limit = status.packages.and_then(|one| one.consolidation_ask_above);
        Ok(Self {
            ask_above: limit.unwrap_or(default.ask_above),
            ..default
        })
    }
}

// -------------------------------------------------------------- the memory

/// Where the content of a source went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Copy {
    source: Stamp,
    hash: Hash,
    /// Path in the project.
    target: String,
    /// The copy once in place.
    placed: Stamp,
    /// It reached the team. From then on it lives its own life: a new
    /// revision of it is still the file of this source.
    published: bool,
    #[serde(flatten)]
    render: Render,
}

/// By path of the source, in a file of [`folder`].
#[derive(Debug, Default)]
struct Copies {
    file: &'static str,
    all: BTreeMap<String, Copy>,
}

/// What was imported, and what was rendered.
const COPIES: &str = "copies.json";
const EXPORTS: &str = "exports.json";

fn folder(root: &Path) -> PathBuf {
    root.join(LOCAL_DIR).join(CONSOLIDATION)
}

impl Copies {
    fn load(root: &Path, file: &'static str) -> Self {
        let all = fs::read(folder(root).join(file))
            .ok()
            .and_then(|json| serde_json::from_slice(&json).ok())
            .unwrap_or_default();
        Self { file, all }
    }

    fn save(&self, root: &Path) -> anyhow::Result<()> {
        let file = folder(root).join(self.file);
        let temporary = file.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec(&self.all)?)?;
        fs::rename(temporary, file).context("writing the list of copies")
    }

    /// The copy of this source that is still there. `source` is `None` if
    /// the source is gone.
    fn of(&self, root: &Path, path: &str, source: Option<Stamp>) -> Option<&Copy> {
        let copy = self.all.get(path)?;
        let there = Stamp::of(&place(root, &copy.target).ok()?).ok()?;
        let same_source = source.is_none_or(|source| source == copy.source);
        (same_source && (copy.published || there == copy.placed)).then_some(copy)
    }
}

/// Whether this source has its copy in the project already.
pub(super) fn has_copy(root: &Path, path: &str, source: Stamp) -> bool {
    Copies::load(root, COPIES)
        .of(root, path, Some(source))
        .is_some()
}

/// The content of the copies, for the synchronization that publishes them.
pub(super) fn copied(root: &Path) -> BTreeMap<String, (Stamp, Hash)> {
    let copies = [COPIES, EXPORTS].map(|file| Copies::load(root, file).all.into_values());
    let copies = copies.into_iter().flatten();
    copies
        .map(|copy| (copy.target, (copy.placed, copy.hash)))
        .collect()
}

/// The files that a clip brought in, with their content.
pub(super) fn from_resolve(root: &Path) -> impl Iterator<Item = (String, Hash)> {
    let copies = Copies::load(root, COPIES).all.into_values();
    copies.map(|copy| (copy.target, copy.hash))
}

/// What Banc saw of the render of an export about to be published.
pub(super) fn render_of(root: &Path, layout: Layout, path: &str, hash: Hash) -> Render {
    if layout.class_of(path) != Class::Export {
        return Render::default();
    }
    let mut copies = Copies::load(root, EXPORTS).all.into_values();
    let copy = copies.find(|copy| copy.target == path && copy.hash == hash);
    copy.map(|copy| copy.render).unwrap_or_default()
}

// --------------------------------------------------------------- the source

/// What a path of Resolve is on this workstation.
#[derive(Debug, PartialEq)]
enum Look {
    Known(Outcome),
    /// Reached through a link: a file of the project, by its path there.
    Linked(String),
    File {
        /// Without links.
        path: PathBuf,
        stamp: Stamp,
        folder: String,
    },
    /// A render in `05_EXPORTS/`, by its path there, valid or not.
    Export {
        path: PathBuf,
        stamp: Stamp,
        relative: String,
    },
}

/// `real` is the folder of the project, without links. `folder` is
/// [`Item::folder`].
fn look(raw: &str, volume: &str, real: &Path, project: &Project, folder: Option<&str>) -> Look {
    let known = Look::Known;
    if inside(raw, &[volume], &project.name).is_some() {
        return known(Outcome::Inside);
    }
    let path = Path::new(raw);
    // The path of another system names nothing here.
    if !path.is_absolute() {
        return known(Outcome::Absent);
    }
    let skipped = |reason| known(Outcome::Skipped { reason });
    let unreadable = known(Outcome::Later {
        reason: Delay::Unreadable,
    });
    // Through the links: what Resolve reads is what they lead to.
    let real_path = match path.canonicalize() {
        Ok(real_path) => real_path,
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return unreadable,
        Err(_) => {
            let sequence = Sequence::of(raw).map(|sequence| sequence.first_image());
            return if sequence.is_some_and(|first| Path::new(&first).is_file()) {
                skipped(Skip::Sequence)
            } else {
                known(Outcome::Absent)
            };
        }
    };
    let Ok(stamp) = Stamp::of(&real_path) else {
        let is_there = real_path.symlink_metadata().is_ok();
        return if is_there {
            skipped(Skip::NotAFile)
        } else {
            unreadable
        };
    };
    if let Ok(relative) = real_path.strip_prefix(real) {
        let names: Vec<_> = relative.iter().map(|name| name.to_string_lossy()).collect();
        let relative = names.join("/");
        return if valid_path(&relative) {
            Look::Linked(relative)
        } else {
            skipped(Skip::NotAFile)
        };
    }
    let folder = folder.filter(|folder| valid_path(folder));
    let by_type = || folder_for(&real_path).map(|folder| project.layout.folder(folder));
    match folder.map_or_else(by_type, Ok) {
        Ok(folder) => Look::File {
            path: real_path,
            stamp,
            folder: folder.to_owned(),
        },
        Err(reason) => skipped(reason),
    }
}

/// The sounds, the graphics or the added videos, by the extension alone.
pub(super) fn folder_for(path: &Path) -> Result<Folder, Skip> {
    let lower = |name: Option<&std::ffi::OsStr>| {
        name.map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    let extension = lower(path.extension());
    let is_in = |list: &[&str]| list.contains(&extension.as_str());
    if is_in(CAMERA) {
        return Err(Skip::Camera);
    }
    if is_in(AUDIO) {
        return Ok(Folder::Audio);
    }
    if is_in(GRAPHICS) {
        return Ok(Folder::Graphics);
    }
    if !is_in(VIDEO) {
        return Err(Skip::UnknownType);
    }
    let in_card = path.ancestors().skip(1).any(|folder| {
        let name = lower(folder.file_name());
        CAMERA_FOLDERS.contains(&name.as_str())
            || name.ends_with(".rdc")
            // P2 cards. Applications of macOS have such a folder too.
            || (name == "contents" && extension == "mxf")
    });
    // Sony writes the description of `C0001.MP4` in `C0001M01.XML`.
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let described = ["M01.XML", "m01.xml", ".sidecar"]
        .iter()
        .any(|end| path.with_file_name(format!("{stem}{end}")).is_file());
    if in_card || described {
        return Err(Skip::Camera);
    }
    Ok(Folder::Media)
}

/// Which files nobody has to agree to: the smallest ones, as long as all of
/// them together stay under the limit. Gives the others, by position.
fn to_ask(sizes: &[(usize, u64)], limit: u64) -> Vec<usize> {
    let mut sizes = sizes.to_vec();
    sizes.sort_by_key(|(position, size)| (*size, *position));
    let mut total: u64 = 0;
    sizes
        .into_iter()
        .filter(|(_, size)| {
            total = total.saturating_add(*size);
            total > limit
        })
        .map(|(position, _)| position)
        .collect()
}

/// The same for a render. Its extension says nothing about where it goes,
/// except that an image is one of a sequence.
fn look_at_render(raw: &str, volume: &str, real: &Path, project: &Project) -> Look {
    let known = Look::Known;
    let path = inside(raw, &[volume], &project.name).map_or_else(
        || PathBuf::from(raw),
        |relative| real.join(relative.split('/').collect::<PathBuf>()),
    );
    let path = match path.canonicalize() {
        Ok(found) if path.is_absolute() => found,
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            return known(Outcome::Later {
                reason: Delay::Unreadable,
            });
        }
        _ => return known(Outcome::Absent),
    };
    let skipped = |reason| known(Outcome::Skipped { reason });
    let Ok(stamp) = Stamp::of(&path) else {
        return skipped(Skip::NotAFile);
    };
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let extension = extension.to_lowercase();
    if [GRAPHICS, CAMERA].concat().contains(&&*extension) {
        return skipped(Skip::Sequence);
    }
    let Ok(relative) = path.strip_prefix(real) else {
        return Look::File {
            path,
            stamp,
            folder: project.layout.folder(Folder::Exports).to_owned(),
        };
    };
    let names: Vec<_> = relative.iter().map(|name| name.to_string_lossy()).collect();
    let relative = names.join("/");
    if project.layout.class_of(&relative) == Class::Export {
        Look::Export {
            path,
            stamp,
            relative,
        }
    } else {
        // The team gets it from there, like any file of the project.
        known(Outcome::Inside)
    }
}

// ------------------------------------------------------------------ the name

/// A name that the three systems take, and that the synchronization does not
/// ignore. Accents are written in one piece, as Windows and Linux do.
pub(super) fn clean(name: &str) -> String {
    let name = ComposingNormalizerBorrowed::new_nfc().normalize(name);
    let replaced: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let (stem, extension) = replaced.rsplit_once('.').unwrap_or((&replaced, ""));
    let mut end = stem
        .len()
        .min(LONGEST_NAME.saturating_sub(extension.len() + 1));
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    let stem = stem[..end].trim_matches([' ', '.']);
    let name = format!("{stem}.{}", extension.trim());
    if valid_name(&name) && !is_clutter(&name) {
        name
    } else {
        format!("_{name}")
    }
}

/// `theme.wav`, `theme 2.wav`, `theme 3.wav`.
fn numbered(name: &str, number: u32) -> String {
    match name.rsplit_once('.') {
        _ if number == 1 => name.to_owned(),
        Some((stem, extension)) => format!("{stem} {number}.{extension}"),
        None => format!("{name} {number}"),
    }
}

/// The names of the project, here or on another workstation, by what makes
/// two of them the same on macOS or Windows.
#[derive(Default)]
struct Names(BTreeMap<String, Vec<String>>);

impl Names {
    fn add(&mut self, path: &str) {
        let known = self.0.entry(same(path)).or_default();
        if !known.iter().any(|one| one == path) {
            known.push(path.to_owned());
        }
    }

    fn has(&self, path: &str) -> bool {
        self.0.contains_key(&same(path))
    }

    /// The first name that is free, or whose file is the same one: `is_ours`
    /// tells.
    fn choose(&self, folder: &str, name: &str, mut is_ours: impl FnMut(&str) -> bool) -> String {
        let mut number = 1;
        loop {
            let path = format!("{folder}/{}", numbered(name, number));
            let Some(known) = self.0.get(&same(&path)) else {
                return path;
            };
            if let Some(ours) = known.iter().find(|path| is_ours(path)) {
                return ours.clone();
            }
            number += 1;
        }
    }
}

// ------------------------------------------------------------------ the copy

fn hash_of(file: &Path) -> io::Result<Hash> {
    let mut hasher = blake3::Hasher::new();
    banc_platform::fs::read_back(file, |piece| {
        hasher.update(piece);
    })?;
    Ok(hasher.finalize().into())
}

/// Writes a copy under a temporary name, and reads it back.
fn copy_to(source: &Path, stamp: Stamp, temporary: &Path) -> Result<Hash, Delay> {
    let mut from = File::open(source).map_err(|_| Delay::Unreadable)?;
    let mut to = File::create(temporary).map_err(|_| Delay::Disk)?;
    banc_platform::fs::avoid_cache(&to);
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0; PIECE];
    let mut size = 0;
    loop {
        let read = from.read(&mut buffer).map_err(|_| Delay::Unreadable)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        to.write_all(&buffer[..read]).map_err(|_| Delay::Disk)?;
        size += read as u64;
    }
    if size != stamp.size || Stamp::of(source).ok() != Some(stamp) {
        return Err(Delay::Busy);
    }
    if let Some(modified) = stamp.modified {
        // A date that the disk cannot hold is no reason to stop.
        let _ = to.set_modified(modified);
    }
    to.sync_all().map_err(|_| Delay::Disk)?;
    drop(to);
    let hash = Hash::from(hasher.finalize());
    match hash_of(temporary) {
        Ok(read) if read == hash => Ok(hash),
        _ => Err(Delay::Disk),
    }
}

/// The project, for as long as files are added to it.
struct Work<'a> {
    root: &'a Path,
    temporary: PathBuf,
    index: Index,
    names: Names,
    copies: Copies,
}

impl Work<'_> {
    /// Whether this path of the project has this content. A retired file is
    /// not given to the others: it does not count.
    fn holds(&self, path: &str, hash: Hash, size: u64) -> bool {
        let team = self.index.team.get(path);
        let replaced = |team: &super::Remote| {
            team.retired
                || (self.index.layout.class_of(path) == Class::Export && team.version.hash != hash)
        };
        if team.is_some_and(replaced) {
            return false;
        }
        let Ok(full) = place(self.root, path) else {
            return false;
        };
        match Stamp::of(&full) {
            Ok(stamp) if stamp.size != size => false,
            Ok(stamp) => match self.index.here.get(path) {
                Some(known) if known.stamp == stamp => known.version.hash == hash,
                _ => hash_of(&full).is_ok_and(|found| found == hash),
            },
            // Freed here, or not received yet.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                team.is_some_and(|team| team.version.hash == hash)
            }
            Err(_) => false,
        }
    }

    /// The copy of a source, in its place. Gives its path in the project.
    fn bring(
        &mut self,
        raw: &str,
        source: &Path,
        stamp: Stamp,
        folder: &str,
        render: Render,
    ) -> Result<String, Delay> {
        let available = banc_platform::fs::available_space(self.root).map_err(|_| Delay::Disk)?;
        if !fits(stamp.size, available) {
            return Err(Delay::NoSpace);
        }
        let copied = copy_to(source, stamp, &self.temporary);
        let placed = copied.and_then(|hash| Ok((hash, self.put(source, hash, stamp, folder)?)));
        // Placed, it is not there any more.
        let _ = fs::remove_file(&self.temporary);
        let (hash, target) = placed?;
        let full = place(self.root, &target).map_err(|_| Delay::Disk)?;
        let copy = Copy {
            source: stamp,
            hash,
            target: target.clone(),
            placed: Stamp::of(&full).map_err(|_| Delay::Disk)?,
            published: false,
            render,
        };
        self.remember(raw, copy)?;
        Ok(target)
    }

    fn remember(&mut self, raw: &str, copy: Copy) -> Result<(), Delay> {
        self.copies.all.insert(raw.to_owned(), copy);
        self.copies.save(self.root).map_err(|_| Delay::Disk)
    }

    /// A render that is already in `05_EXPORTS/`: only read, to know its
    /// content. It gets another name if the team has another export under
    /// this one, or if a system cannot hold it. That name is remembered
    /// first: cut in between, the next pass finds the file where it was.
    fn adopt(
        &mut self,
        raw: &str,
        source: Stamp,
        path: &Path,
        relative: &str,
        render: Render,
    ) -> Result<String, Delay> {
        let stamp = Stamp::of(path).map_err(|_| Delay::Unreadable)?;
        let hash = hash_of(path).map_err(|_| Delay::Unreadable)?;
        if Stamp::of(path).ok() != Some(stamp) {
            return Err(Delay::Busy);
        }
        let mut copy = Copy {
            source,
            hash,
            target: relative.to_owned(),
            placed: stamp,
            published: false,
            render,
        };
        let team = self.index.team.iter();
        let mut team = team.filter(|(known, _)| same(known) == same(relative));
        let free = team
            .all(|(known, team)| known == relative && team.version.hash == hash && !team.retired);
        if free && valid_path(relative) {
            self.remember(raw, copy)?;
            return Ok(relative.to_owned());
        }
        let exports = self.index.layout.folder(Folder::Exports);
        let (folder, name) = relative.rsplit_once('/').unwrap_or((exports, relative));
        let folder = if valid_path(folder) { folder } else { exports };
        let name = clean(name);
        self.names.add(relative);
        loop {
            let target = self.names.choose(folder, &name, |_| false);
            let full = place(self.root, &target).map_err(|_| Delay::Disk)?;
            copy.target.clone_from(&target);
            self.remember(raw, copy.clone())?;
            match banc_platform::fs::rename_new(path, &full) {
                Ok(()) => {
                    self.names.add(&target);
                    return Ok(target);
                }
                Err(error)
                    if error.kind() == io::ErrorKind::AlreadyExists && !self.names.has(&target) =>
                {
                    self.names.add(&target);
                }
                // Another program has it open.
                Err(_) => return Err(Delay::Busy),
            }
        }
    }

    /// The export under this name that the team got from someone else since
    /// this copy was made: it is not there for the next synchronization.
    fn lost_its_name(&self, copy: &Copy) -> bool {
        let team = self.index.team.get(&copy.target);
        self.copies.file == EXPORTS
            && !copy.published
            && team.is_some_and(|team| team.version.hash != copy.hash || team.retired)
    }

    fn put(
        &mut self,
        source: &Path,
        hash: Hash,
        stamp: Stamp,
        folder: &str,
    ) -> Result<String, Delay> {
        let name = clean(&source.file_name().unwrap_or_default().to_string_lossy());
        loop {
            let is_ours = |path: &str| self.holds(path, hash, stamp.size);
            let target = self.names.choose(folder, &name, is_ours);
            let full = place(self.root, &target).map_err(|_| Delay::Disk)?;
            if self.holds(&target, hash, stamp.size) && full.is_file() {
                return Ok(target);
            }
            if let Some(parent) = full.parent() {
                fs::create_dir_all(parent).map_err(|_| Delay::Disk)?;
            }
            // Never takes the place of anything, a folder or a link included.
            match banc_platform::fs::rename_new(&self.temporary, &full) {
                Ok(()) => {
                    self.names.add(&target);
                    return Ok(target);
                }
                // Known from now on: the next name, if it is something else.
                Err(error)
                    if error.kind() == io::ErrorKind::AlreadyExists && !self.names.has(&target) =>
                {
                    self.names.add(&target);
                }
                Err(_) => return Err(Delay::Disk),
            }
        }
    }
}

// ------------------------------------------------------------------ the pass

/// Brings these files into the project, and publishes them. In the order of
/// `items`.
pub async fn consolidate(
    socket: &Path,
    volume: &Path,
    project: &Project,
    items: &[Item],
    options: &Options,
) -> Result<Vec<Found>> {
    check_open(project)?;
    let root = folder_of(volume, &project.name)?;
    let private = root.join(LOCAL_DIR);
    if !private.join(INDEX).is_file() {
        return Err(ProjectError::new(
            "project_unknown",
            "this project was never synchronized here",
        ));
    }
    // Neither a synchronization, nor a card, nor files being freed meanwhile.
    let locks = {
        let sync = lock(&private)?;
        let reports = ingest::folder_of_reports(&root);
        fs::create_dir_all(&reports).context("locking the copies")?;
        (sync, ingest::lock_for_copy(&reports)?)
    };
    let mut index = Index::of(project, &root)?;
    index.refresh(socket, project.id).await?;
    fs::create_dir_all(folder(&root)).context("creating the working folder")?;

    let real = root.canonicalize().context("reading the project folder")?;
    let volume_text = volume.to_string_lossy();
    let looks: Vec<Look> = items
        .iter()
        .map(|item| {
            if options.exports {
                look_at_render(&item.path, &volume_text, &real, project)
            } else {
                let folder = item.folder.as_deref();
                look(&item.path, &volume_text, &real, project, folder)
            }
        })
        .collect();
    let mut names = Names::default();
    for path in scan(&root)?.files.keys().chain(index.team.keys()) {
        names.add(path);
    }
    let mut work = Work {
        root: &root,
        // Whatever a pass that was cut left there is written over.
        temporary: folder(&root).join("copy.tmp"),
        index,
        names,
        copies: Copies::load(&root, if options.exports { EXPORTS } else { COPIES }),
    };
    let mut outcomes = work.bring_all(items, &looks, options).await;
    drop(locks);

    let is_waiting = |outcome: &Outcome| matches!(outcome, Outcome::Ready { .. });
    let new = outcomes.iter().any(
        |outcome| matches!(outcome, Outcome::Ready { target, .. } if !work.is_published(target)),
    );
    if new {
        publish(socket, volume, project, options, &mut work.copies).await;
        if let Some(index) = Index::load(&private.join(INDEX))? {
            work.index = index;
        }
        // A publication may have changed the name of a copy.
        for (item, outcome) in items.iter().zip(&mut outcomes) {
            if let (Outcome::Ready { target, .. }, Some(copy)) =
                (outcome, work.copies.all.get(&item.path))
            {
                target.clone_from(&copy.target);
            }
        }
    }
    for outcome in outcomes.iter_mut().filter(|outcome| is_waiting(outcome)) {
        work.check(outcome);
    }
    work.copies.save(&root)?;
    let paths = items.iter().map(|item| item.path.clone());
    Ok(paths
        .zip(outcomes)
        .map(|(path, outcome)| Found { path, outcome })
        .collect())
}

/// One synchronization. Offline, the copies wait: the next one takes them.
async fn publish(
    socket: &Path,
    volume: &Path,
    project: &Project,
    options: &Options,
    copies: &mut Copies,
) {
    let options = super::Options {
        settle: options.settle,
        ..super::Options::automatic()
    };
    let start = Instant::now();
    let report = loop {
        match sync(socket, volume, project, &options, |_| {}).await {
            Err(error) if error.code == "project_syncing" && start.elapsed() < SYNC_WAIT => {
                tokio::time::sleep(SYNC_RETRY).await;
            }
            result => break result,
        }
    };
    // Someone published another file under the same name at the same moment.
    for conflict in report.map(|report| report.conflicts).unwrap_or_default() {
        for copy in copies.all.values_mut() {
            if copy.target == conflict.path && !copy.published {
                copy.target.clone_from(&conflict.kept_as);
            }
        }
    }
}

impl Work<'_> {
    async fn bring_all(
        &mut self,
        items: &[Item],
        looks: &[Look],
        options: &Options,
    ) -> Vec<Outcome> {
        let ready = |target: &str| Outcome::Ready {
            target: target.to_owned(),
            file: String::new(),
            bytes: 0,
        };
        let mut outcomes: Vec<Option<Outcome>> = Vec::new();
        let mut lost: BTreeMap<usize, Copy> = BTreeMap::new();
        let mut sizes = Vec::new();
        for (position, (item, look)) in items.iter().zip(looks).enumerate() {
            let source = match look {
                Look::File { stamp, .. } | Look::Export { stamp, .. } => Some(*stamp),
                _ => None,
            };
            let is_gone = *look == Look::Known(Outcome::Absent);
            let copy = (source.is_some() || is_gone)
                .then(|| self.copies.of(self.root, &item.path, source))
                .flatten();
            if let Some(copy) = copy.filter(|copy| self.lost_its_name(copy)) {
                lost.insert(position, copy.clone());
                outcomes.push(None);
                continue;
            }
            outcomes.push(match (look, copy) {
                (_, Some(copy)) => Some(ready(&copy.target)),
                (Look::Known(outcome), None) => Some(outcome.clone()),
                (Look::Linked(target), None) => Some(ready(target)),
                (Look::File { stamp, .. }, None) => {
                    if !item.agreed {
                        sizes.push((position, stamp.size));
                    }
                    None
                }
                (Look::Export { .. }, None) => None,
            });
        }
        for position in to_ask(&sizes, options.ask_above) {
            let size = sizes.iter().find(|(one, _)| *one == position);
            let bytes = size.map_or(0, |(_, size)| *size);
            outcomes[position] = Some(Outcome::Ask { bytes });
        }
        if outcomes.iter().any(Option::is_none) {
            tokio::time::sleep(options.settle).await;
        }
        let mut done = Vec::new();
        for (position, ((item, look), outcome)) in items.iter().zip(looks).zip(outcomes).enumerate()
        {
            let settled = |path: &Path, stamp: Stamp| {
                let settled = Stamp::of(path).is_ok_and(|now| {
                    now.size > 0 && is_settled(Some(stamp), now, now.age(), options.quiet)
                });
                settled.then_some(()).ok_or(Delay::Busy)
            };
            let (raw, render) = (&*item.path, item.render.clone());
            let brought = match (outcome, look) {
                _ if lost.contains_key(&position) => {
                    let copy = &lost[&position];
                    let at = place(self.root, &copy.target).map_err(|_| Delay::Disk);
                    at.and_then(|at| self.adopt(raw, copy.source, &at, &copy.target, render))
                }
                (Some(outcome), _) => {
                    done.push(outcome);
                    continue;
                }
                (
                    None,
                    Look::File {
                        path,
                        stamp,
                        folder,
                    },
                ) => settled(path, *stamp)
                    .and_then(|()| self.bring(raw, path, *stamp, folder, render)),
                (
                    None,
                    Look::Export {
                        path,
                        stamp,
                        relative,
                    },
                ) => settled(path, *stamp)
                    .and_then(|()| self.adopt(raw, *stamp, path, relative, render)),
                (None, Look::Known(_) | Look::Linked(_)) => {
                    done.push(Outcome::Absent);
                    continue;
                }
            };
            done.push(match brought {
                Ok(target) => ready(&target),
                Err(reason) => Outcome::Later { reason },
            });
        }
        done
    }

    /// Whether the team has what is at this path here.
    fn is_published(&self, target: &str) -> bool {
        let there = place(self.root, target).and_then(|full| Ok(Stamp::of(&full)?));
        let known = self.index.here.get(target);
        let team = self.index.team.get(target);
        there.is_ok_and(|there| known.is_some_and(|known| known.stamp == there))
            && team.is_none_or(|team| !team.retired)
    }

    /// Says where the file is, once it is published.
    fn check(&mut self, outcome: &mut Outcome) {
        let Outcome::Ready {
            target,
            file,
            bytes,
        } = outcome
        else {
            return;
        };
        let version = self.index.here.get(target).map(|known| known.version);
        let copies = self.copies.all.values();
        // Not published yet, it must still be the content that was copied.
        let mut waiting = copies.filter(|copy| copy.target == *target && !copy.published);
        let is_ours = waiting.all(|copy| Some(copy.hash) == version.map(|version| version.hash));
        let full = place(self.root, target).ok();
        let full = full.and_then(|full| Some((full.to_str()?.to_owned(), Stamp::of(&full).ok()?)));
        let Some((path, stamp)) = full.filter(|_| is_ours && self.is_published(target)) else {
            *outcome = Outcome::Later {
                reason: Delay::NotPublished,
            };
            return;
        };
        for copy in self.copies.all.values_mut() {
            copy.published |= copy.target == *target;
        }
        (*file, *bytes) = (path, stamp.size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        Project {
            id: 1,
            uid: "u".to_owned(),
            name: "Film".to_owned(),
            title: None,
            files: 0,
            bytes: 0,
            at_depot: 0,
            created_at: 0,
            archived_at: None,
            erased: false,
            layout: Layout::Numbered,
            on_proxies: 0,
        }
    }

    fn looked(raw: &Path) -> Look {
        look(
            raw.to_str().unwrap(),
            "/no/volume",
            Path::new("/no/volume/Film"),
            &project(),
            None,
        )
    }

    fn skipped(reason: Skip) -> Look {
        Look::Known(Outcome::Skipped { reason })
    }

    #[test]
    fn each_extension_has_its_folder() {
        for (name, expected) in [
            ("a.WAV", Ok(Folder::Audio)),
            ("a.mp3", Ok(Folder::Audio)),
            ("a.b.Png", Ok(Folder::Graphics)),
            ("a.mov", Ok(Folder::Media)),
            ("a.R3D", Err(Skip::Camera)),
            ("a.braw", Err(Skip::Camera)),
            ("AVCHD/BDMV/STREAM/00001.MTS", Err(Skip::Camera)),
            ("A001.RDC/preview.mov", Err(Skip::Camera)),
            ("CONTENTS/VIDEO/0001AB.MXF", Err(Skip::Camera)),
            ("Some.app/Contents/ding.wav", Ok(Folder::Audio)),
            ("a.drp", Err(Skip::UnknownType)),
            ("a.mov.crdownload", Err(Skip::UnknownType)),
            ("wav", Err(Skip::UnknownType)),
        ] {
            assert_eq!(folder_for(Path::new(name)), expected, "{name}");
        }
        let mut all: Vec<_> = [AUDIO, GRAPHICS, VIDEO, CAMERA].concat();
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count, "one folder for an extension");
    }

    #[test]
    fn what_is_not_a_plain_file_is_not_copied() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        fs::create_dir(at("folder.mov")).unwrap();
        for name in ["s.0001.dpx", "C0001.MP4", "C0001M01.XML", "alone.mp4"] {
            fs::write(at(name), b"x").unwrap();
        }
        assert_eq!(looked(&at("folder.mov")), skipped(Skip::NotAFile));
        assert_eq!(looked(&at("s.[0001-0009].dpx")), skipped(Skip::Sequence));
        assert_eq!(looked(&at("C0001.MP4")), skipped(Skip::Camera));
        assert!(matches!(looked(&at("alone.mp4")), Look::File { .. }));
        // Of a colleague: neither copied, nor a problem.
        for absent in [
            "/Users/lea/theme.wav",
            r"C:\Users\lea\theme.wav",
            r"\\nas\share\theme.wav",
            "/nowhere/s.[0001-0009].dpx",
            "theme.wav",
            "",
        ] {
            let expected = Look::Known(Outcome::Absent);
            assert_eq!(looked(Path::new(absent)), expected, "{absent}");
        }
        for ours in ["/Volumes/Banc/Film/Audio/a.wav", r"b:\film\Audio\a.wav"] {
            assert_eq!(looked(Path::new(ours)), Look::Known(Outcome::Inside));
        }
    }

    #[test]
    fn a_name_is_made_valid_on_every_system() {
        for (name, expected) in [
            ("theme.wav", "theme.wav"),
            ("a:b?.wav", "a_b_.wav"),
            ("CON.wav", "_CON.wav"),
            (".hidden.wav", "hidden.wav"),
            ("~$a.png", "_~$a.png"),
            ("theme .wav", "theme.wav"),
            ("...wav", "_.wav"),
            ("e\u{301}te\u{301}.wav", "\u{e9}t\u{e9}.wav"),
        ] {
            assert_eq!(clean(name), expected, "{name:?}");
        }
        let long = clean(&format!("{}.wav", "\u{e9}".repeat(300)));
        assert!(long.len() <= LONGEST_NAME && long.ends_with(".wav"));
        assert!(valid_path(&format!("Graphics/{}", numbered(&long, 1000))));
    }

    #[test]
    fn another_content_gets_another_name() {
        let mut names = Names::default();
        for path in ["Audio/Theme.WAV", "Audio/e\u{301}.wav", "Media/a.mov"] {
            names.add(path);
        }
        let never = |_: &str| false;
        assert_eq!(names.choose("Audio", "a.mov", never), "Audio/a.mov");
        assert_eq!(
            names.choose("Audio", "theme.wav", never),
            "Audio/theme 2.wav"
        );
        assert_eq!(
            names.choose("Audio", "\u{e9}.wav", never),
            "Audio/\u{e9} 2.wav"
        );
        names.add("Audio/theme 2.wav");
        assert_eq!(
            names.choose("Audio", "theme.wav", never),
            "Audio/theme 3.wav"
        );
        // The same content, whichever name it got.
        for known in ["Audio/Theme.WAV", "Audio/theme 2.wav"] {
            let ours = |path: &str| path == known;
            assert_eq!(names.choose("Audio", "theme.wav", ours), known);
        }
    }

    #[test]
    fn many_small_files_are_asked_like_a_large_one() {
        assert_eq!(to_ask(&[(0, 5), (1, 3)], 8), [0; 0]);
        assert_eq!(to_ask(&[(0, 5), (1, 3), (2, 9)], 8), [2]);
        assert_eq!(to_ask(&[(0, 3), (1, 3), (2, 3)], 8), [2]);
        assert_eq!(to_ask(&[(0, u64::MAX), (1, u64::MAX)], 8), [0, 1]);
        assert_eq!(to_ask(&[(0, 1)], 0), [0], "a limit of zero always asks");
    }

    #[test]
    fn a_source_that_changes_during_the_copy_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (source, copy) = (dir.path().join("a.wav"), dir.path().join("copy"));
        fs::write(&source, b"longer than before").unwrap();
        let seen = Stamp {
            size: 3,
            ..Stamp::of(&source).unwrap()
        };
        assert_eq!(copy_to(&source, seen, &copy), Err(Delay::Busy));
        let stamp = Stamp::of(&source).unwrap();
        let hash = Hash::of(b"longer than before");
        assert_eq!(copy_to(&source, stamp, &copy), Ok(hash));
        fs::remove_file(&source).unwrap();
        assert_eq!(copy_to(&source, stamp, &copy), Err(Delay::Unreadable));
    }
}
