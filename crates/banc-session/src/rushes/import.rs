//! The files of a project come into the Media Pool of Resolve by themselves,
//! once each for the whole team.
//!
//! The session helper only decides when ([`Importer`]), from the one
//! observation a minute. The work is that of another program, which ends with
//! it: `banc-session rushes --automatic`. It takes the turn of this machine
//! on the server, gives the files to Resolve a few seconds at a time, and
//! tells the server which ones are in the Media Pool before it goes on. See
//! `docs/ingest.md`.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::SystemTime;
use std::{fs, io};

use banc_platform::volume::{UNIX_PATH, WINDOWS_PATH};
use banc_proto::clip::ClipFacts;
use banc_proto::news::Event;
use banc_proto::project::{INDEX, NOTES};
use banc_resolve::bridge::Project;
use banc_resolve::metadata::metadata_of;
use banc_resolve::rushes::{Folder, ImportRushes, Importing, RushesImported};

use super::link::{Kept, Links, Order};
use super::note::ToPlace;
use super::*;
use crate::consolidation::{folder_of, spacing};
use crate::existing::{self, Claim};
use crate::notify::Teller;

/// Resolve answers nobody while it reads files.
pub(super) const SECONDS_PER_CALL: u64 = 10;
/// Calls in a row that bring nothing, before trying again later.
pub(super) const VAIN_CALLS: u32 = 3;
/// Folders that cameras fill with their own small copies of the clips.
const SMALL_COPIES: [&str; 2] = ["sub", "thmbnl"];
/// What a person expects to see in Resolve. The rest is not worth a word.
const EXPECTED: [&str; 34] = [
    "aac", "aif", "aiff", "ari", "arx", "avi", "bmp", "braw", "cine", "crm", "dng", "dpx", "exr",
    "flac", "jpeg", "jpg", "m2ts", "m4a", "m4v", "mkv", "mov", "mp3", "mp4", "mpg", "mts", "mxf",
    "ogg", "png", "psd", "r3d", "tif", "tiff", "wav", "webm",
];

/// The answer of `banc-agent project importable`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Importable {
    pub units: Vec<Unit>,
    /// Folders whose rushes are on other machines, and not in Resolve yet.
    pub elsewhere: Vec<String>,
    /// Something has to settle first.
    pub waiting: bool,
    /// The clips on their proxies, for the whole team. An older agent knows
    /// none.
    #[serde(default)]
    pub links: Vec<Link>,
    /// Of an older agent, none.
    #[serde(default)]
    pub notes: Vec<ToPlace>,
}

/// A clip that was made from a proxy, and that waits for its original.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Link {
    pub proxy: String,
    /// The original, if it is here as the team has it.
    pub original: Option<String>,
    /// Seconds since the clip was made.
    pub age: u32,
}

/// A folder of the project that goes into one bin.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Unit {
    pub folder: String,
    pub bins: Vec<String>,
    /// A card: what is below goes into the same bin.
    pub deep: bool,
    /// Every file that is here.
    pub files: Vec<String>,
    /// Those that no clip ever had.
    pub fresh: Vec<String>,
    /// What the cameras wrote in some of the fresh ones.
    #[serde(default)]
    pub facts: BTreeMap<String, ClipFacts>,
}

/// The last import that had something to do, and how things are since.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Import {
    pub at: i64,
    /// Files, for the progress.
    pub total: usize,
    pub done: usize,
    /// Clips, as Resolve groups files.
    pub imported: usize,
    pub already: usize,
    /// Kept until a person tries again.
    pub refused: Names,
    pub unread: Names,
    /// See [`Importable::elsewhere`].
    pub elsewhere: Vec<String>,
    /// The clips on their proxies.
    pub links: Links,
    /// `None` while a program works, or if it was cut.
    pub end: Option<Ended>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum Ended {
    Done,
    /// By a person.
    Stopped,
    /// Tried again later. The reasons are those of [`Answer::Blocked`].
    Waiting {
        reason: String,
        detail: Vec<String>,
    },
}

impl Ended {
    pub(super) fn waiting(reason: &str) -> Self {
        Self::Waiting {
            reason: reason.to_owned(),
            detail: Vec::new(),
        }
    }
}

impl Import {
    /// Not one of an older version of Banc, which wrote no end.
    pub(super) fn is_begun(&self) -> bool {
        self.end.is_none() && (self.total > 0 || self.links.total > 0)
    }
}

/// `.banc/proxies/tried.json`: the files that this workstation cannot bring
/// into Resolve. Another one may.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Tried {
    /// Of Resolve: another one is given its chance.
    pub(super) version: String,
    pub(super) files: BTreeSet<String>,
    /// The clips that stay on these proxies.
    pub(super) links: BTreeMap<String, Kept>,
    /// A timeline was not as before once a clip had its original: no other
    /// clip gets its own.
    pub(super) stopped: bool,
    /// The person was told that it is.
    pub(super) told: bool,
}

impl Tried {
    fn is_empty(&self) -> bool {
        self.files.is_empty() && self.links.is_empty() && !self.stopped
    }

    /// For another version of Resolve. One that was not known when the links
    /// stopped may be the same.
    fn renewed(self, version: &str) -> Self {
        let stopped = self.stopped && self.version.is_empty();
        Self {
            version: version.to_owned(),
            stopped,
            told: stopped && self.told,
            ..Self::default()
        }
    }
}

/// Who wants the files in Resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wish {
    /// Nobody asked, and nobody reads the answer.
    Automatic,
    Import,
    /// The originals too, whatever becomes of the framing.
    Link,
}

impl Shelf {
    fn tried_file(&self) -> PathBuf {
        self.dir.join("tried.json")
    }

    pub(super) fn tried(&self) -> Tried {
        read_json(&self.tried_file())
    }

    pub(super) fn save_tried(&self, tried: &Tried) -> io::Result<()> {
        if !self.dir.is_dir() {
            return Err(io::ErrorKind::NotFound.into());
        }
        write_json(&self.tried_file(), tried)
    }
}

/// Whether someone would look for this file in Resolve.
fn is_expected(path: &str) -> bool {
    let lower = path.to_lowercase();
    let mut names = lower.rsplit('/');
    let file = names.next().unwrap_or_default();
    let extension = file.rsplit_once('.').map_or("", |(_, end)| end);
    EXPECTED.contains(&extension) && !names.any(|name| SMALL_COPIES.contains(&name))
}

/// A path of the project, on this disk.
pub(super) fn at(local: &Path, path: &str) -> PathBuf {
    let names = path.split('/').filter(|name| !name.is_empty());
    names.fold(local.to_owned(), |at, name| at.join(name))
}

/// Takes what a call settled out of the work. Says how many files.
fn settle(folders: &mut Vec<Folder>, done: &RushesImported) -> usize {
    let lists = [
        &done.there,
        &done.proxied,
        &done.refused,
        &done.unread,
        &done.apart,
    ];
    let settled: BTreeSet<_> = lists.into_iter().flatten().collect();
    let count = |folders: &[Folder]| folders.iter().map(|one| one.fresh.len()).sum::<usize>();
    let before = count(folders);
    for folder in &mut *folders {
        folder.fresh.retain(|path| !settled.contains(path));
    }
    let after = count(folders);
    folders.retain(|one| !one.fresh.is_empty() && !done.later.contains(&one.bins));
    before - after
}

impl Scene<'_> {
    pub(super) fn import(&mut self, desk: &mut dyn Desk, wish: Wish) -> Result<Answer, Answer> {
        if wish == Wish::Automatic && self.shelf.load().paused {
            return Ok(self.known(false));
        }
        let result = self
            .clean(desk, false)
            .and_then(|_| self.take_turn(desk, wish));
        let (end, answer) = match result {
            Ok(end) => (end, None),
            Err(Answer::Blocked { reason, detail }) => {
                let answer = Answer::Blocked {
                    reason: reason.clone(),
                    detail: detail.clone(),
                };
                (Ended::Waiting { reason, detail }, Some(answer))
            }
            Err(other) => return Err(other),
        };
        let mut state = self.shelf.load();
        state.paused = end == Ended::Stopped;
        let mut import = state.import.take().unwrap_or_default();
        import.end = Some(end);
        if import.done > 0 && import.imported > 0 {
            let number = import.imported as i64;
            tracing::info!(name: "rushes_imported", number, "{number} clips imported into Resolve");
        }
        // Of this one only.
        (import.total, import.done) = (0, 0);
        if import.links.total > 0 {
            (import.links.total, import.links.tried) = (0, 0);
            let number = import.links.linked as i64;
            if number > 0 {
                tracing::info!(name: "originals_linked", number, "{number} clips on their proxies got their originals");
            }
        }
        state.import = Some(import);
        self.save(&state)?;
        let _ = fs::remove_file(self.shelf.stop_file());
        answer.map_or_else(|| Ok(self.known(false)), Err)
    }

    /// One machine at a time adds to the Media Pool, which is shared.
    fn take_turn(&mut self, desk: &mut dyn Desk, wish: Wish) -> Result<Ended, Answer> {
        let _ = fs::remove_file(self.shelf.stop_file());
        if wish != Wish::Automatic {
            self.forgive(wish)?;
        }
        let number = desk.number(self.name).map_err(|code| error(&code))?;
        hold(desk, number)?;
        let end = self.bring(desk, number, wish);
        // It would end by itself.
        let _ = desk.turn(number, false);
        end
    }

    /// A person asks: what failed is tried again.
    fn forgive(&self, wish: Wish) -> Result<(), Answer> {
        let mut state = self.shelf.load();
        state.paused = false;
        if let Some(import) = &mut state.import {
            (import.refused, import.unread) = Default::default();
            import.links.graded = Names::default();
        }
        self.save(&state)?;
        let tried = self.shelf.tried();
        if tried.is_empty() {
            return Ok(());
        }
        // What may damage a timeline takes a click of its own.
        let stopped = tried.stopped && wish != Wish::Link;
        let saved = self.shelf.save_tried(&Tried {
            version: tried.version,
            stopped,
            told: stopped && tried.told,
            ..Tried::default()
        });
        saved.map_err(|_| error("project_disk"))
    }

    fn bring(&mut self, desk: &mut dyn Desk, number: i64, wish: Wish) -> Result<Ended, Answer> {
        let found = desk
            .importable(self.volume, self.name)
            .map_err(|code| error(&code))?;
        let mut tried = self.shelf.tried();
        let mut order = self.order(found.units, &tried, wish);
        let mut state = self.shelf.load();
        let mut import = state.import.take().unwrap_or_default();
        import.elsewhere = found.elsewhere;
        let total: usize = order.folders.iter().map(|one| one.fresh.len()).sum();
        if total > 0 {
            import = Import {
                at: desk.now(),
                total,
                refused: import.refused,
                unread: import.unread,
                elsewhere: import.elsewhere,
                links: import.links,
                ..Import::default()
            };
        }
        let mut later = Vec::new();
        let mut vain = 0;
        let mut is_first = true;
        while !order.folders.is_empty() {
            state.import = Some(import.clone());
            self.save(&state)?;
            if !std::mem::take(&mut is_first) {
                // The person has Resolve back for a moment.
                desk.pause();
                hold(desk, number)?;
            }
            if !desk.is_present(self.volume) {
                return Err(error("volume_missing"));
            }
            if self.shelf.stop_file().exists() {
                return Ok(Ended::Stopped);
            }
            let done = match desk.bridge().import_rushes(&order) {
                Ok(Importing::Done(done)) => done,
                Ok(Importing::Selecting) => return Err(blocked("selecting")),
                Ok(Importing::OtherLibrary) => return Err(blocked(OTHER_LIBRARY)),
                Ok(Importing::OtherProject) => return Err(blocked(OTHER_PROJECT)),
                Err(error) => return Err(unanswered(&error)),
            };
            import.imported += done.imported;
            import.already += done.already;
            for path in &done.refused {
                add_name(&mut import.refused, path);
            }
            for path in done.unread.iter().filter(|path| is_expected(path)) {
                add_name(&mut import.unread, path);
            }
            let settled = settle(&mut order.folders, &done);
            import.done += settled;
            state.import = Some(import.clone());
            self.save(&state)?;
            // Without it, the next look finds them in the Media Pool.
            let there = [done.there, done.proxied].concat();
            desk.note(number, &there).map_err(|code| error(&code))?;
            let failed = [done.refused, done.unread, done.apart]
                .into_iter()
                .flatten();
            let before = tried.files.len();
            tried.files.extend(failed);
            if tried.files.len() > before {
                let saved = self.shelf.save_tried(&tried);
                saved.map_err(|_| error("project_disk"))?;
            }
            later.extend(done.later.iter().map(|bins| bins.join(" / ")));
            vain = if settled == 0 { vain + 1 } else { 0 };
            if vain >= VAIN_CALLS {
                return Err(blocked("interrupted"));
            }
        }
        state.import = Some(import);
        self.save(&state)?;
        let links = Order {
            number,
            links: &found.links,
            by_person: wish != Wish::Automatic,
            agreed: wish == Wish::Link,
        };
        if !self.link(desk, &links, &mut state)? {
            return Ok(Ended::Stopped);
        }
        self.note(desk, number, &found.notes)?;
        Ok(if !later.is_empty() {
            let reason = "bins_held".to_owned();
            Ended::Waiting {
                reason,
                detail: later,
            }
        } else if found.waiting {
            Ended::waiting("settling")
        } else {
            Ended::Done
        })
    }

    fn order(&self, units: Vec<Unit>, tried: &Tried, wish: Wish) -> ImportRushes {
        let local = self.volume.join(self.name);
        let folder = |mut unit: Unit| {
            unit.fresh.retain(|path| !tried.files.contains(path));
            let facts = unit.facts.into_iter();
            let facts = facts.map(|(path, facts)| (path, metadata_of(&facts)));
            Folder {
                folder: at(&local, &unit.folder),
                deep: unit.deep,
                bins: unit.bins,
                files: unit.files,
                fresh: unit.fresh,
                metadata: facts.filter(|(_, fields)| !fields.is_empty()).collect(),
            }
        };
        let folders = units.into_iter().map(folder);
        ImportRushes {
            place: self.place.clone(),
            roots: vec![
                local.to_string_lossy().into_owned(),
                format!("{UNIX_PATH}/{}", self.name),
                format!("{WINDOWS_PATH}{}", self.name),
            ],
            folders: folders.filter(|one| !one.fresh.is_empty()).collect(),
            quiet: wish == Wish::Automatic,
            seconds: SECONDS_PER_CALL,
        }
    }
}

pub(super) fn hold(desk: &mut dyn Desk, number: i64) -> Result<(), Answer> {
    match desk.turn(number, true).map_err(|code| error(&code))? {
        None => Ok(()),
        Some(by) => Err(Answer::Blocked {
            reason: "colleague_imports".to_owned(),
            detail: vec![by],
        }),
    }
}

// ----------------------------------------------------------------- the moment

/// An observation of Resolve, on the team's library and without a render.
#[derive(Debug, Clone, Copy)]
pub struct Moment<'a> {
    pub open: Option<&'a Project>,
    /// Of Resolve.
    pub version: &'a str,
    /// Clips are about to be replaced.
    pub consolidating: bool,
    pub now: i64,
}

/// What tells whether it is worth a try, of the project open in Resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Signs {
    /// A person stopped it.
    paused: bool,
    /// Something else of Banc works on the Media Pool.
    taken: bool,
    /// Something changed in the project since the last try.
    changed: bool,
    /// The last try left something to do, and it was long ago.
    due: bool,
}

fn is_time(signs: Signs) -> bool {
    !signs.paused && !signs.taken && (signs.changed || signs.due)
}

/// Decides when the files of the open project are looked at. Never looks at
/// Resolve.
#[derive(Debug, Default)]
pub struct Importer {
    /// The project open, with its index and its notes at the last try: a
    /// synchronization that brings or sends something writes them.
    last: Option<(PathBuf, [Option<Mark>; 2])>,
    tries: u32,
    not_before: i64,
    running: Option<Child>,
    teller: Option<Teller>,
}

type Mark = (Option<SystemTime>, u64);

impl Importer {
    pub fn telling(teller: Teller) -> Self {
        Self {
            teller: Some(teller),
            ..Self::default()
        }
    }

    /// Says once that no other clip gets its original. Written before it is
    /// told.
    fn tell_stop(&self, shelf: &Shelf, name: &str, tried: &mut Tried) {
        let teller = self.teller.as_ref();
        let Some(teller) = teller.filter(|_| tried.stopped && !tried.told) else {
            return;
        };
        let Ok(Some(_lock)) = shelf.lock() else {
            return;
        };
        *tried = shelf.tried();
        let is_new = tried.stopped && !std::mem::replace(&mut tried.told, true);
        if is_new && shelf.save_tried(tried).is_ok() {
            let project = name.to_owned();
            teller.tell(Event::OriginalsStopped { project });
        }
    }

    pub fn look(
        &mut self,
        volume: &Path,
        moment: Moment,
        start: &mut dyn FnMut(&str) -> io::Result<Child>,
    ) {
        if let Some(child) = &mut self.running {
            if matches!(child.try_wait(), Ok(None)) {
                return;
            }
            self.running = None;
        }
        let folder = moment.open.and_then(|open| folder_of(volume, open));
        let name = folder.as_ref().and_then(|one| one.file_name()?.to_str());
        let (Some(folder), Some(name)) = (&folder, name) else {
            self.last = None;
            return;
        };
        let shelf = Shelf::of(folder);
        let mark = [INDEX, NOTES].map(|file| {
            let file = fs::metadata(folder.join(LOCAL_DIR).join(file)).ok()?;
            Some((file.modified().ok(), file.len()))
        });
        let mut tried = shelf.tried();
        self.tell_stop(&shelf, name, &mut tried);
        let is_new = !tried.is_empty() && tried.version != moment.version;
        let changed = is_new || self.last.as_ref() != Some(&(folder.clone(), mark));
        let state = shelf.load();
        let end = state.import.as_ref().and_then(|import| import.end.as_ref());
        let is_left = matches!(end, None | Some(Ended::Waiting { .. }));
        let signs = Signs {
            paused: state.paused,
            taken: moment.consolidating || is_busy(folder) || existing::claim(folder) == Claim::All,
            changed,
            due: is_left && moment.now >= self.not_before,
        };
        if !is_time(signs) {
            return;
        }
        if is_new {
            let _ = shelf.save_tried(&tried.renewed(moment.version));
        }
        self.tries = if changed { 0 } else { self.tries + 1 };
        self.not_before = moment.now + spacing(self.tries);
        self.last = Some((folder.clone(), mark));
        match start(name) {
            Ok(child) => self.running = Some(child),
            Err(error) => {
                tracing::warn!(name: "import_not_started", fault = "io", "starting the import: {error}");
            }
        }
    }

    /// The next opening looks again.
    pub fn resolve_closed(&mut self) {
        self.last = None;
    }
}

/// Starts the import of a project, in a program that ends with it: Resolve
/// may need minutes, and the helper has other things to look at.
pub fn start(socket: &Path, volume: &Path, name: &str) -> io::Result<Child> {
    let mut program = Command::new(banc_platform::process::program()?);
    program
        .args(["rushes", "--automatic", "--socket"])
        .arg(socket)
        .arg("--volume")
        .arg(volume)
        .args(["--", name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    banc_platform::process::without_console(&mut program);
    program.spawn()
}

/// The project was just opened from Banc: no need to wait for the next look.
/// The importer does it all the same if this fails.
pub fn start_for_opening(socket: &Path, volume: &Path, name: &str) {
    let folder = volume.join(name);
    if is_synchronized(&folder) && existing::claim(&folder) != Claim::All {
        if let Err(error) = start(socket, volume, name) {
            tracing::warn!(name: "import_not_started", fault = "io", "starting the import: {error}");
        }
    }
}

#[cfg(test)]
#[path = "import_tests.rs"]
mod tests;
