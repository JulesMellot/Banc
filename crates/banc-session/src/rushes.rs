//! Rushes in Resolve, on a person's click: the cards copied into a project,
//! and the sounds, images and videos dropped on it, come into bins, then
//! Resolve renders the proxies that are missing.
//!
//! A proxy is rendered in `.banc/proxies/`, which the synchronization does
//! not look at, and compared with its original. Only then does it get its
//! place in `Proxy/`, which it never takes from another file. What Banc makes
//! in Resolve for a render is written down before it is made, so that the
//! next run can remove it. See `docs/ingest.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use banc_platform::fs::rename_new;
use banc_platform::volume::{UNIX_PATH, WINDOWS_PATH};
use banc_proto::local::VolumeState;
use banc_proto::project::{self, valid_name, valid_path, ARRIVED, INGESTS, LOCAL_DIR, PROXIES};
use banc_proto::template::ProxyFormat;
use banc_resolve::bridge::{Bridge, BridgeError, Watch};
use banc_resolve::rushes::{
    AttachProxies, Attached, Attaching, Folder, FollowProxy, Following, ImportRushes, Importing,
    Listed, Names, NotStarted, Place, Progress, Proxy, Rush, StartProxy, Starting, SweepProxy,
    Sweeping, TAG,
};
use serde::{Deserialize, Serialize};

use crate::consolidation::{inside, read_json, write_json};
use crate::originals::run_listed;
use crate::presence::team_library;
use crate::versions::{self, is_synchronized, linked, reason};

/// Between two looks at a render. Each one starts a Python.
const LOOK_EVERY: Duration = Duration::from_secs(5);
/// Looks without an answer in a row, before giving up: Resolve may be busy
/// with a long picture.
const SILENT_LOOKS: u32 = 30;
/// A render that does not advance for this long waits for a person.
const STUCK: i64 = 30 * 60;
/// A file changed since less than this may still be written.
const QUIET: Duration = Duration::from_secs(60);
/// Proxies compared and linked in one call.
const PROXIES_PER_CALL: usize = 20;
/// Names kept for each reason.
const NAMES_KEPT: usize = 20;
/// Largest side and smallest side of a proxy.
const LARGEST: (u32, u32) = (1920, 1080);
/// Pictures alone in a file.
const STILLS: [&str; 14] = [
    "ari", "bmp", "cin", "dng", "dpx", "exr", "heic", "jpeg", "jpg", "png", "psd", "tga", "tif",
    "tiff",
];

/// The answer of `banc-agent project rushes`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Copied {
    pub cards: Vec<Card>,
    /// The sounds, images and videos, by folder. An older agent has none.
    #[serde(default)]
    pub assets: Vec<Card>,
    /// Proxies that the team has and this workstation has not.
    pub away: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Card {
    pub folder: String,
    pub bins: Vec<String>,
    pub files: Vec<String>,
}

/// What this needs from the workstation, replaced in tests.
pub trait Desk {
    fn bridge(&mut self) -> &mut dyn Bridge;
    /// The cards whose every file is verified, and unchanged since.
    fn copied(&mut self, volume: &Path, name: &str) -> Result<Copied, String>;
    /// That of the project's template.
    fn format(&mut self, name: &str) -> Result<ProxyFormat, String>;
    fn is_present(&mut self, volume: &Path) -> bool;
    fn available(&mut self, volume: &Path) -> io::Result<u64>;
    /// Waits between two looks.
    fn pause(&mut self);
    /// Unix time.
    fn now(&self) -> i64;
}

/// What `banc-session rushes` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Look,
    Import,
    /// What there is to render, and what it takes.
    Plan,
    Render,
    Stop,
    /// The render settings were not as before; a person looked at them.
    Resume,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Answer {
    Known(Box<Known>),
    Plan(Plan),
    /// Like those of `banc-session open`.
    Blocked {
        reason: String,
        detail: Vec<String>,
    },
}

/// What is remembered, whatever happened to the window.
#[derive(Debug, PartialEq, Serialize)]
pub struct Known {
    /// Another program renders now.
    pub running: bool,
    /// It was asked to stop.
    pub stopping: bool,
    pub import: Option<Import>,
    /// Files were copied since.
    pub to_import: bool,
    pub run: Option<Run>,
    /// Something of Banc is still in Resolve.
    pub leftover: bool,
    /// The render settings of a person were not as before.
    pub lost: bool,
}

/// `.banc/proxies/state.json`. Only written by who holds the lock.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct State {
    import: Option<Import>,
    run: Option<Run>,
    leftover: Option<Leftover>,
}

/// The last import, all cards and folders together.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Import {
    pub at: i64,
    /// Clips, as Resolve groups files.
    pub imported: usize,
    pub already: usize,
    pub refused: Names,
    pub unread: Names,
    /// Bins that Resolve did not make: a colleague may hold them.
    pub later: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub started_at: i64,
    /// Proxies to render.
    pub total: usize,
    pub done: usize,
    /// Proxies that were there already.
    pub linked: usize,
    /// The one being rendered.
    pub current: Option<String>,
    pub percent: u8,
    pub failed: Vec<Failure>,
    /// `None` without a program that runs: it was cut.
    pub end: Option<End>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum End {
    Done,
    Stopped,
    /// By a person, in Resolve.
    StoppedInResolve,
    Blocked {
        reason: String,
    },
}

/// What Banc made in Resolve, written before it is made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Leftover {
    tag: String,
    /// Its folder in `.banc/proxies/`.
    id: String,
    page: Option<String>,
}

/// The version of Resolve that did not give the settings of a person back.
/// For every project of this workstation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    lost: Option<String>,
}

impl Answer {
    fn known(known: Known) -> Self {
        Self::Known(Box::new(known))
    }
}

fn blocked(reason: &str) -> Answer {
    Answer::Blocked {
        reason: reason.to_owned(),
        detail: Vec::new(),
    }
}

fn error(code: &str) -> Answer {
    Answer::Blocked {
        reason: "error".to_owned(),
        detail: vec![code.to_owned()],
    }
}

/// With its disk unplugged, a project is not one that is not here.
pub fn unplugged(volume: VolumeState) -> Option<Answer> {
    (volume == VolumeState::Missing).then(|| error("volume_missing"))
}

// ------------------------------------------------------------- what to render

/// A clip's file, with every clip that uses it.
#[derive(Debug, Clone, PartialEq)]
struct Rendering {
    name: String,
    /// Identifier and path of each clip.
    clips: Vec<(String, String)>,
    original: PathBuf,
    size: (u32, u32),
    seconds: f64,
    bytes: u64,
    /// `Proxy/`, beside the original.
    folder: PathBuf,
    /// Without its extension, which is that of the render.
    stem: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Linking {
    name: String,
    proxy: Proxy,
}

#[derive(Debug, Default, PartialEq)]
struct Work {
    render: Vec<Rendering>,
    link: Vec<Linking>,
    skipped: BTreeMap<&'static str, Names>,
}

/// What a person sees before they click.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    pub render: usize,
    /// Proxies that are there, and only have to be linked.
    pub link: usize,
    /// Of picture, all clips together.
    pub seconds: u64,
    /// An estimate.
    pub bytes: u64,
    pub available: u64,
    pub fits: bool,
    pub skipped: Vec<Skipped>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skipped {
    pub reason: &'static str,
    #[serde(flatten)]
    pub clips: Names,
}

/// The whole picture in HD, never larger than the original. Resolve only
/// takes even sizes.
fn proxy_size((width, height): (u32, u32)) -> (u32, u32) {
    let (wide, high) = if width >= height {
        LARGEST
    } else {
        (LARGEST.1, LARGEST.0)
    };
    let scale = (f64::from(wide) / f64::from(width))
        .min(f64::from(high) / f64::from(height))
        .min(1.0);
    let even = |side: u32| ((f64::from(side) * scale / 2.0).round() as u32 * 2).max(2);
    (even(width), even(height))
}

/// Bits for each pixel, above what Avid and Apple document. For H.264 and
/// H.265 Resolve decides: this is far above what it usually writes.
fn estimate(format: ProxyFormat, (width, height): (u32, u32), frames: u64, seconds: f64) -> u64 {
    let bits = match format {
        ProxyFormat::DnxhrLb => 0.8,
        ProxyFormat::ProresProxy => 1.0,
        ProxyFormat::ProresLt => 2.0,
        ProxyFormat::DnxhrSq | ProxyFormat::H264 | ProxyFormat::H265 => 2.5,
        ProxyFormat::Prores422 => 2.9,
        ProxyFormat::DnxhrHq | ProxyFormat::DnxhrHqx | ProxyFormat::ProresHq => 4.3,
    };
    // With eight tracks of sound.
    let picture = f64::from(width) * f64::from(height) * frames as f64 * bits / 8.0;
    (picture + seconds * 1_200_000.0) as u64
}

/// The same margin as for a card (`banc_agent::project::ingest`).
fn fits(needed: u64, available: u64) -> bool {
    let margin = needed / 100 + (256 << 20);
    needed.saturating_add(margin) <= available
}

fn is_quiet(file: &Path) -> bool {
    let changed = fs::metadata(file).and_then(|metadata| metadata.modified());
    // A date in the future comes from another clock.
    changed.is_ok_and(|at| at.elapsed().map_or(true, |age| age >= QUIET))
}

/// The files of a folder, by their name without extension, in lower case.
fn by_stem(folder: &Path) -> BTreeMap<String, PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<_> = entries
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| {
            !path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        })
        .collect();
    files.sort_by(|a, b| b.cmp(a));
    let stem = |path: &PathBuf| Some(path.file_stem()?.to_str()?.to_lowercase());
    files
        .into_iter()
        .filter_map(|path| Some((stem(&path)?, path)))
        .collect()
}

/// The folder and the name without extension of a path of the project.
fn split(path: &str) -> (&str, &str) {
    let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
    (folder, file.rsplit_once('.').map_or(file, |(stem, _)| stem))
}

/// Why no proxy is made of a clip.
fn unsuited(path: &str, clip: &Rush, original: &Path) -> Option<&'static str> {
    if path.contains('[') {
        Some("sequence")
    } else if clip.lut {
        Some("lut")
    } else if !original.is_file() {
        Some("absent")
    } else if !is_quiet(original) {
        Some("writing")
    } else if clip.fps.is_none_or(|fps| fps <= 0.0) || clip.frames.is_none() {
        Some("unreadable")
    } else {
        None
    }
}

/// A picture that moves, in the rushes of this project, without a proxy.
fn wants_proxy(path: &str, clip: &Rush) -> bool {
    let extension = path.rsplit_once('.').map(|(_, end)| end.to_lowercase());
    let is_still = extension.is_some_and(|end| STILLS.contains(&&*end)) && !path.contains('[');
    project::Class::of(path) == project::Class::Original
        && !clip.proxy
        && clip
            .size
            .is_some_and(|(width, height)| width > 0 && height > 0)
        && !is_still
        && clip.frames != Some(1)
}

/// What each clip needs. Reads the disk, and changes nothing.
fn sort_out(
    volume: &Path,
    name: &str,
    clips: &[Rush],
    away: &[String],
    format: ProxyFormat,
) -> Work {
    let mut work = Work::default();
    let mut files: BTreeMap<String, Vec<&Rush>> = BTreeMap::new();
    for clip in clips {
        if let Some(path) = inside(&clip.path, volume, name).filter(|path| wants_proxy(path, clip))
        {
            files.entry(path).or_default().push(clip);
        }
    }
    // `A001.mov` and `A001.mp4` would have the same proxy.
    let key = |path: &str| {
        let (folder, stem) = split(path);
        format!("{folder}/{stem}").to_lowercase()
    };
    let mut uses: BTreeMap<String, usize> = BTreeMap::new();
    for path in files.keys() {
        *uses.entry(key(path)).or_default() += 1;
    }
    let away: BTreeSet<_> = away.iter().map(|path| key(path)).collect();
    let mut beside: BTreeMap<String, BTreeMap<String, PathBuf>> = BTreeMap::new();
    for (path, clips) in &files {
        let clip = clips[0];
        let (folder, stem) = split(path);
        let at = |path: &str| {
            let root = volume.join(name);
            path.split('/').fold(root, |at, name| at.join(name))
        };
        let original = at(path);
        let there = beside
            .entry(folder.to_owned())
            .or_insert_with(|| by_stem(&at(folder).join("Proxy")))
            .get(&stem.to_lowercase())
            .cloned();
        let why = if uses[&key(path)] > 1 {
            Some("same_name")
        } else if let Some(why) = unsuited(path, clip, &original) {
            Some(why)
        } else if there.as_ref().is_some_and(|file| !is_quiet(file)) {
            Some("writing")
        } else if there.is_none() && away.contains(&key(&format!("{folder}/Proxy/{stem}"))) {
            Some("away")
        } else if !valid_path(&format!("{folder}/Proxy/{stem}.mov")) {
            Some("bad_name")
        } else {
            None
        };
        if let Some(why) = why {
            add_name(work.skipped.entry(why).or_default(), &clip.name);
            continue;
        }
        if let Some(file) = there {
            work.link.extend(clips.iter().map(|clip| Linking {
                name: clip.name.clone(),
                proxy: Proxy {
                    clip: clip.id.clone(),
                    path: clip.path.clone(),
                    file: file.clone(),
                },
            }));
            continue;
        }
        let size = proxy_size(clip.size.unwrap_or(LARGEST));
        let frames = clip.frames.unwrap_or_default();
        let seconds = frames as f64 / clip.fps.unwrap_or(25.0);
        work.render.push(Rendering {
            name: clip.name.clone(),
            clips: clips
                .iter()
                .map(|clip| (clip.id.clone(), clip.path.clone()))
                .collect(),
            original,
            size,
            seconds,
            bytes: estimate(format, size, frames, seconds),
            folder: at(folder).join("Proxy"),
            stem: stem.to_owned(),
        });
    }
    work
}

fn add_name(names: &mut Names, name: &str) {
    names.count += 1;
    if names.names.len() < NAMES_KEPT {
        names.names.push(name.to_owned());
    }
}

impl Work {
    fn plan(&self, available: u64) -> Plan {
        let bytes = self.render.iter().map(|one| one.bytes).sum();
        Plan {
            render: self.render.len(),
            link: self.link.len(),
            seconds: self.render.iter().map(|one| one.seconds).sum::<f64>() as u64,
            bytes,
            available,
            fits: self.render.is_empty() || fits(bytes, available),
            skipped: self
                .skipped
                .iter()
                .map(|(reason, clips)| Skipped {
                    reason,
                    clips: clips.clone(),
                })
                .collect(),
        }
    }
}

// ------------------------------------------------------------------ the files

/// `.banc/proxies/` of a project.
struct Shelf {
    dir: PathBuf,
}

impl Shelf {
    fn of(project: &Path) -> Self {
        Self {
            dir: project.join(LOCAL_DIR).join(PROXIES),
        }
    }

    fn load(&self) -> State {
        read_json(&self.dir.join("state.json"))
    }

    /// Without its disk, the folder must not come back somewhere else.
    fn save(&self, state: &State) -> io::Result<()> {
        if !self.dir.is_dir() {
            return Err(io::ErrorKind::NotFound.into());
        }
        write_json(&self.dir.join("state.json"), state)
    }

    /// Unix time of the last copy that brought something for Resolve.
    fn arrived(&self) -> Option<i64> {
        let copies = self.dir.with_file_name(INGESTS).join(ARRIVED);
        fs::read_to_string(copies).ok()?.trim().parse().ok()
    }

    fn stop_file(&self) -> PathBuf {
        self.dir.join("stop")
    }

    fn output(&self, id: &str) -> PathBuf {
        // A folder of this name tells the job from those of people, whose
        // renders Banc follows.
        self.dir.join(id).join("Proxy")
    }

    /// `None` while another program holds it. One that was killed lets go.
    fn lock(&self) -> io::Result<Option<File>> {
        fs::create_dir_all(&self.dir)?;
        let file = File::create(self.dir.join("lock"))?;
        // `is_busy` holds it for an instant.
        for _ in 0..3 {
            match file.try_lock() {
                Ok(()) => return Ok(Some(file)),
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
        Ok(None)
    }
}

/// Whether a program of Banc works on the rushes of this project in Resolve.
/// Its Media Pool is then left alone.
pub(crate) fn is_busy(project: &Path) -> bool {
    let Ok(file) = File::open(Shelf::of(project).dir.join("lock")) else {
        return false;
    };
    matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
}

// ------------------------------------------------------------------ the steps

/// The project that a step works on.
struct Scene<'a> {
    volume: &'a Path,
    name: &'a str,
    /// Of [`Settings`].
    settings: &'a Path,
    place: Place,
    shelf: Shelf,
}

/// Does a step, and says one answer. `Render` says it before its work, which
/// goes on without anyone.
pub fn answer(
    desk: &mut dyn Desk,
    settings: &Path,
    volume: &Path,
    name: &str,
    step: Step,
    say: &mut dyn FnMut(Answer),
) {
    // The name is a folder here.
    let folder = valid_name(name).then(|| volume.join(name));
    let Some(folder) = folder.filter(|folder| is_synchronized(folder)) else {
        return say(blocked("not_synchronized"));
    };
    let shelf = Shelf::of(&folder);
    if step == Step::Look {
        return say(Answer::known(known(&shelf, settings, is_busy(&folder))));
    }
    if step == Step::Resume {
        return say(match write_json(settings, &Settings::default()) {
            Ok(()) => Answer::known(known(&shelf, settings, is_busy(&folder))),
            Err(_) => error("project_disk"),
        });
    }
    let lock = match shelf.lock() {
        Ok(Some(lock)) => lock,
        Ok(None) if step == Step::Stop => {
            return say(match fs::write(shelf.stop_file(), b"") {
                Ok(()) => Answer::known(known(&shelf, settings, true)),
                Err(_) => error("project_disk"),
            });
        }
        Ok(None) => return say(blocked("rushes_busy")),
        Err(_) => return say(error("project_disk")),
    };
    let Some(project) = linked(&folder) else {
        return say(blocked("never_opened"));
    };
    let place = Place {
        library: team_library(),
        project: project.id,
    };
    let mut scene = Scene {
        volume,
        name,
        settings,
        place,
        shelf,
    };
    let done = match step {
        Step::Import => scene.import(desk),
        Step::Plan => scene.plan(desk).map(|(_, plan)| Answer::Plan(plan)),
        Step::Render => return scene.render(desk, say),
        _ => scene.clean(desk, true),
    };
    drop(lock);
    // The error is what blocks.
    say(done.unwrap_or_else(|blocked| blocked));
}

fn known(shelf: &Shelf, settings: &Path, running: bool) -> Known {
    let state = shelf.load();
    let settings: Settings = read_json(settings);
    let is_going = running && state.run.as_ref().is_some_and(|run| run.end.is_none());
    Known {
        running: is_going,
        stopping: is_going && shelf.stop_file().exists(),
        to_import: shelf.arrived() > state.import.as_ref().map(|import| import.at),
        import: state.import,
        run: state.run,
        leftover: state.leftover.is_some(),
        lost: settings.lost.is_some(),
    }
}

/// Resolve said no, or nothing.
fn unanswered(error: &BridgeError) -> Answer {
    blocked(reason(error))
}

const OTHER_LIBRARY: &str = "library_not_selected";
const OTHER_PROJECT: &str = "other_project";

impl Scene<'_> {
    fn save(&self, state: &State) -> Result<(), Answer> {
        self.shelf.save(state).map_err(|_| error("project_disk"))
    }

    fn known(&self, running: bool) -> Answer {
        Answer::known(known(&self.shelf, self.settings, running))
    }

    /// Removes what a run that was cut left in Resolve.
    fn clean(&mut self, desk: &mut dyn Desk, stop: bool) -> Result<Answer, Answer> {
        let mut state = self.shelf.load();
        if let Some(leftover) = state.leftover.clone() {
            match self.sweep(desk, &leftover, stop) {
                Ok(Sweeping::Clean) => {}
                // A person put something in the bin: it is theirs now.
                Ok(Sweeping::Left) => {
                    tracing::warn!(name: "proxy_bin_left", "a bin of Banc holds something else, and stays in Resolve");
                }
                Ok(Sweeping::SettingsLost) => self.settings_lost(desk),
                Ok(Sweeping::Rendering) => return Err(blocked("resolve_rendering")),
                Ok(Sweeping::OtherLibrary) => return Err(blocked(OTHER_LIBRARY)),
                Ok(Sweeping::OtherProject) => return Err(blocked(OTHER_PROJECT)),
                Err(error) => return Err(unanswered(&error)),
            }
            self.forget_output(&leftover);
            state.leftover = None;
        }
        if let Some(run) = state.run.as_mut().filter(|run| run.end.is_none()) {
            run.end = Some(End::Stopped);
            run.current = None;
        }
        self.save(&state)?;
        Ok(self.known(false))
    }

    fn sweep(
        &self,
        desk: &mut dyn Desk,
        leftover: &Leftover,
        stop: bool,
    ) -> Result<Sweeping, BridgeError> {
        let order = SweepProxy {
            place: self.place.clone(),
            tag: leftover.tag.clone(),
            output: self.shelf.output(&leftover.id),
            page: leftover.page.clone(),
            stop,
        };
        let mut swept = desk.bridge().sweep_proxy(&order);
        // It may end while it is asked to stop.
        for _ in 0..3 {
            if !stop || swept != Ok(Sweeping::Rendering) {
                break;
            }
            desk.pause();
            swept = desk.bridge().sweep_proxy(&order);
        }
        swept
    }

    /// What was rendered and not kept. Nobody but Banc writes there.
    fn forget_output(&self, leftover: &Leftover) {
        let _ = fs::remove_dir_all(self.shelf.dir.join(&leftover.id));
    }

    /// No other render on this version of Resolve, until a person says so.
    fn settings_lost(&self, desk: &mut dyn Desk) {
        let version = desk
            .bridge()
            .observe(&Watch::default())
            .map_or_else(|_| String::new(), |seen| seen.resolve.version);
        let lost = Some(version);
        let _ = write_json(self.settings, &Settings { lost });
        tracing::error!(name: "render_settings_lost", "the render settings of the project were not as before: no other proxy is rendered on this version of Resolve");
    }

    fn import(&mut self, desk: &mut dyn Desk) -> Result<Answer, Answer> {
        self.clean(desk, false)?;
        let copied = desk
            .copied(self.volume, self.name)
            .map_err(|code| error(&code))?;
        if copied.cards.is_empty() && copied.assets.is_empty() {
            return Err(blocked("no_rushes"));
        }
        let mut import = Import {
            at: desk.now(),
            ..Import::default()
        };
        for card in &copied.cards {
            self.import_folders(desk, std::slice::from_ref(card), true, &mut import)?;
        }
        if !copied.assets.is_empty() {
            self.import_folders(desk, &copied.assets, false, &mut import)?;
        }
        if import.imported > 0 {
            let number = import.imported as i64;
            tracing::info!(name: "rushes_imported", number, "{number} clips imported into Resolve");
        }
        let state = State {
            import: Some(import),
            ..self.shelf.load()
        };
        self.save(&state)?;
        Ok(self.known(false))
    }

    /// `deep` for a card, whose folders are all in its bin.
    fn import_folders(
        &self,
        desk: &mut dyn Desk,
        copied: &[Card],
        deep: bool,
        import: &mut Import,
    ) -> Result<(), Answer> {
        let at = |root: PathBuf, path: &str| path.split('/').fold(root, |at, name| at.join(name));
        let local = self.volume.join(self.name);
        let folder = |card: &Card| Folder {
            folder: at(local.clone(), &card.folder),
            deep,
            bins: card.bins.clone(),
            files: card.files.clone(),
        };
        let mut order = ImportRushes {
            place: self.place.clone(),
            roots: vec![
                local.to_string_lossy().into_owned(),
                format!("{UNIX_PATH}/{}", self.name),
                format!("{WINDOWS_PATH}{}", self.name),
            ],
            folders: copied.iter().map(folder).collect(),
            skip: Vec::new(),
        };
        let mut is_first = true;
        loop {
            if !desk.is_present(self.volume) {
                return Err(error("volume_missing"));
            }
            let done = match desk.bridge().import_rushes(&order) {
                Ok(Importing::Done(done)) => done,
                Ok(Importing::OtherLibrary) => return Err(blocked(OTHER_LIBRARY)),
                Ok(Importing::OtherProject) => return Err(blocked(OTHER_PROJECT)),
                Err(error) => return Err(unanswered(&error)),
            };
            import.imported += done.imported;
            // The next calls count what the first ones brought.
            if std::mem::take(&mut is_first) {
                import.already += done.already;
                import.unread.count += done.unread.count;
                let room = NAMES_KEPT.saturating_sub(import.unread.names.len());
                let names = done.unread.names.into_iter().take(room);
                import.unread.names.extend(names);
            }
            // Not tried again: a colleague holds them.
            order.folders.retain(|one| !done.later.contains(&one.bins));
            import
                .later
                .extend(done.later.iter().map(|bins| bins.join(" / ")));
            for entry in &done.refused {
                add_name(&mut import.refused, entry);
            }
            let stuck = done.imported == 0 && done.refused.is_empty() && done.later.is_empty();
            order.skip.extend(done.refused);
            if !done.more || stuck {
                return Ok(());
            }
        }
    }

    fn plan(&mut self, desk: &mut dyn Desk) -> Result<(Work, Plan), Answer> {
        self.clean(desk, false)?;
        let settings: Settings = read_json(self.settings);
        if let Some(version) = settings.lost {
            let seen = desk.bridge().observe(&Watch::default());
            if seen.map_err(|e| unanswered(&e))?.resolve.version == version {
                return Err(blocked("settings_lost"));
            }
            // Another version is given its chance.
            let _ = write_json(self.settings, &Settings::default());
        }
        let copied = desk
            .copied(self.volume, self.name)
            .map_err(|code| error(&code))?;
        let format = desk.format(self.name).map_err(|code| error(&code))?;
        let clips = match desk.bridge().rushes(&self.place) {
            Ok(Listed::Clips { clips }) => clips,
            Ok(Listed::OtherLibrary) => return Err(blocked(OTHER_LIBRARY)),
            Ok(Listed::OtherProject) => return Err(blocked(OTHER_PROJECT)),
            Err(error) => return Err(unanswered(&error)),
        };
        let work = sort_out(self.volume, self.name, &clips, &copied.away, format);
        let available = desk
            .available(self.volume)
            .map_err(|_| error("project_disk"))?;
        let plan = work.plan(available);
        Ok((work, plan))
    }

    /// Links what is there, then renders the rest, one proxy after the other.
    fn render(&mut self, desk: &mut dyn Desk, say: &mut dyn FnMut(Answer)) {
        let planned = self.plan(desk).and_then(|(work, plan)| {
            if !plan.fits {
                return Err(blocked("no_space"));
            }
            let format = desk.format(self.name).map_err(|code| error(&code))?;
            let _ = fs::remove_file(self.shelf.stop_file());
            let mut state = self.shelf.load();
            state.run = Some(Run {
                started_at: desk.now(),
                total: work.render.len(),
                ..Run::default()
            });
            self.save(&state)?;
            Ok((work, format, state))
        });
        let (work, format, state) = match planned {
            Ok(planned) => planned,
            Err(blocked) => return say(blocked),
        };
        say(self.known(true));
        let mut maker = Maker {
            scene: self,
            run: state.run.clone().unwrap_or_default(),
            state,
            format,
            made: 0,
        };
        let end = match maker.work(desk, &work) {
            Ok(()) => End::Done,
            Err(end) => end,
        };
        maker.run.current = None;
        maker.run.end = Some(end);
        let _ = maker.save();
        let (done, failed) = (maker.run.done as i64, maker.run.failed.len());
        tracing::info!(name: "proxies_rendered", number = done, "{done} proxies rendered, {failed} failed");
        let _ = fs::remove_file(self.shelf.stop_file());
    }
}

// ----------------------------------------------------------------- the renders

struct Maker<'a, 'b> {
    scene: &'a Scene<'b>,
    state: State,
    run: Run,
    format: ProxyFormat,
    made: u32,
}

/// Why a proxy is not there.
enum Trouble {
    /// The others go on.
    Clip(&'static str),
    All(End),
}

impl From<End> for Trouble {
    fn from(end: End) -> Self {
        Self::All(end)
    }
}

fn because(reason: &str) -> End {
    End::Blocked {
        reason: reason.to_owned(),
    }
}

impl Maker<'_, '_> {
    fn save(&mut self) -> Result<(), End> {
        self.state.run = Some(self.run.clone());
        self.scene
            .shelf
            .save(&self.state)
            .map_err(|_| because("project_disk"))
    }

    fn work(&mut self, desk: &mut dyn Desk, work: &Work) -> Result<(), End> {
        self.link(desk, &work.link)?;
        for one in &work.render {
            self.check(desk)?;
            self.run.current = Some(one.name.clone());
            self.run.percent = 0;
            self.save()?;
            match self.make(desk, one) {
                Ok(()) => self.run.done += 1,
                Err(Trouble::Clip(why)) => self.fail(&one.name, why),
                Err(Trouble::All(end)) => return Err(end),
            }
            self.save()?;
        }
        Ok(())
    }

    fn fail(&mut self, name: &str, why: &str) {
        self.run.failed.push(Failure {
            name: name.to_owned(),
            reason: why.to_owned(),
        });
    }

    /// Whether to go on.
    fn check(&self, desk: &mut dyn Desk) -> Result<(), End> {
        let folder = self.scene.volume.join(self.scene.name);
        if !desk.is_present(self.scene.volume) || !is_synchronized(&folder) {
            return Err(because("volume_missing"));
        }
        if self.scene.shelf.stop_file().exists() {
            return Err(End::Stopped);
        }
        Ok(())
    }

    /// A name that nothing in Resolve has, and a folder for the render.
    fn next(&mut self, desk: &mut dyn Desk) -> Leftover {
        self.made += 1;
        let id = format!("{:x}-{:x}-{}", desk.now(), std::process::id(), self.made);
        Leftover {
            tag: format!("{TAG}{id}"),
            id,
            page: None,
        }
    }

    fn attach(
        &self,
        desk: &mut dyn Desk,
        leftover: &Leftover,
        proxies: Vec<Proxy>,
        link: bool,
    ) -> Result<Vec<Attached>, End> {
        let order = AttachProxies {
            place: self.scene.place.clone(),
            tag: leftover.tag.clone(),
            output: self.scene.shelf.output(&leftover.id),
            proxies,
            link,
        };
        match desk.bridge().attach_proxies(&order) {
            Ok(Attaching::Tried { outcomes }) => Ok(outcomes),
            Ok(Attaching::OtherLibrary) => Err(because(OTHER_LIBRARY)),
            Ok(Attaching::OtherProject) => Err(because(OTHER_PROJECT)),
            Err(error) => Err(because(reason(&error))),
        }
    }

    /// The proxies that are there already, by whatever tool.
    fn link(&mut self, desk: &mut dyn Desk, mut left: &[Linking]) -> Result<(), End> {
        while !left.is_empty() {
            self.check(desk)?;
            let batch = &left[..left.len().min(PROXIES_PER_CALL)];
            let leftover = self.next(desk);
            self.state.leftover = Some(leftover.clone());
            self.save()?;
            let proxies = batch.iter().map(|one| one.proxy.clone()).collect();
            let outcomes = self.attach(desk, &leftover, proxies, true)?;
            if outcomes.is_empty() {
                return Err(because("bridge_failed"));
            }
            for (one, outcome) in batch.iter().zip(&outcomes) {
                match why_not_attached(*outcome) {
                    None => self.run.linked += 1,
                    Some(why) => self.fail(&one.name, why),
                }
            }
            left = &left[outcomes.len().min(batch.len())..];
            self.state.leftover = None;
            self.save()?;
        }
        Ok(())
    }

    /// One proxy, from its render to its link.
    fn make(&mut self, desk: &mut dyn Desk, one: &Rendering) -> Result<(), Trouble> {
        let available = desk.available(self.scene.volume);
        if !fits(one.bytes, available.map_err(|_| because("project_disk"))?) {
            return Err(because("no_space").into());
        }
        let original = Stamp::of(&one.original).ok_or(Trouble::Clip("absent"))?;
        let mut leftover = self.next(desk);
        let output = self.scene.shelf.output(&leftover.id);
        fs::create_dir_all(&output).map_err(|_| because("project_disk"))?;
        // Before anything is made in Resolve.
        self.state.leftover = Some(leftover.clone());
        self.save()?;
        let (clip, path) = &one.clips[0];
        let started = desk.bridge().start_proxy(&StartProxy {
            place: self.scene.place.clone(),
            tag: leftover.tag.clone(),
            clip: clip.clone(),
            path: path.clone(),
            output: output.clone(),
            codec: match self.format {
                ProxyFormat::DnxhrLb => "DNXHRLB",
                ProxyFormat::DnxhrSq => "DNXHRSQ",
                ProxyFormat::DnxhrHq => "DNXHRHQ",
                ProxyFormat::DnxhrHqx => "DNXHRHQX",
                ProxyFormat::ProresProxy => "PRORES422PROXY",
                ProxyFormat::ProresLt => "PRORES422LT",
                ProxyFormat::Prores422 => "PRORES422",
                ProxyFormat::ProresHq => "PRORES422HQ",
                ProxyFormat::H264 => "H264",
                ProxyFormat::H265 => "H265",
            },
            width: one.size.0,
            height: one.size.1,
        });
        let job = match started {
            Ok(Starting::Started { job, page }) => {
                leftover.page = page;
                self.state.leftover = Some(leftover.clone());
                self.save()?;
                job
            }
            Ok(refused) => {
                // Resolve is as it was.
                self.over(&leftover)?;
                return Err(self.not_started(desk, &refused));
            }
            Err(error) => {
                // Perhaps started, perhaps not.
                return self.give_up(desk, &leftover, because(reason(&error)).into());
            }
        };
        let rendered = self
            .follow(desk, &job)
            .and_then(|()| self.verify(desk, &leftover, one, &output));
        let file = match rendered {
            Ok(file) => file,
            Err(trouble) => return self.give_up(desk, &leftover, trouble),
        };
        self.sweep(desk, &leftover, false)?;
        if Stamp::of(&one.original) != Some(original) {
            self.over(&leftover)?;
            return Err(Trouble::Clip("changed"));
        }
        let placed = give_place(&file, one);
        self.over(&leftover)?;
        let target = placed?;
        let proxies = one.clips.iter().map(|(clip, path)| Proxy {
            clip: clip.clone(),
            path: path.clone(),
            file: target.clone(),
        });
        let proxies: Vec<_> = proxies.collect();
        let link = self.next(desk);
        self.state.leftover = Some(link.clone());
        self.save()?;
        let wanted = proxies.len();
        let outcomes = self.attach(desk, &link, proxies, true)?;
        self.state.leftover = None;
        // The file is right and in place: the next run links it.
        let is_linked = |one: &Attached| matches!(one, Attached::Linked | Attached::Already);
        if outcomes.len() != wanted || !outcomes.iter().all(is_linked) {
            return Err(Trouble::Clip("not_linked"));
        }
        Ok(())
    }

    fn not_started(&mut self, desk: &mut dyn Desk, answer: &Starting) -> Trouble {
        let Starting::NotStarted { reason } = answer else {
            let other_library = *answer == Starting::OtherLibrary;
            return because(if other_library {
                OTHER_LIBRARY
            } else {
                OTHER_PROJECT
            })
            .into();
        };
        match reason {
            NotStarted::Changed => Trouble::Clip("changed"),
            NotStarted::Refused => Trouble::Clip("refused"),
            NotStarted::Rendering => because("resolve_rendering").into(),
            NotStarted::NoTarget => because("no_target").into(),
            NotStarted::NoCodec => because("no_codec").into(),
            NotStarted::Held => because("held").into(),
            NotStarted::Color => because("color").into(),
            NotStarted::SettingsLost => {
                self.scene.settings_lost(desk);
                because("settings_lost").into()
            }
        }
    }

    /// Nothing of this proxy is left in Resolve.
    fn over(&mut self, leftover: &Leftover) -> Result<(), End> {
        self.scene.forget_output(leftover);
        self.state.leftover = None;
        self.save()
    }

    fn sweep(&mut self, desk: &mut dyn Desk, leftover: &Leftover, stop: bool) -> Result<(), End> {
        match self.scene.sweep(desk, leftover, stop) {
            Ok(Sweeping::Clean | Sweeping::Left) => Ok(()),
            Ok(Sweeping::SettingsLost) => {
                self.scene.settings_lost(desk);
                self.over(leftover)?;
                Err(because("settings_lost"))
            }
            // Written down: the next run removes it.
            Ok(Sweeping::Rendering) => Err(because("resolve_rendering")),
            Ok(Sweeping::OtherLibrary) => Err(because(OTHER_LIBRARY)),
            Ok(Sweeping::OtherProject) => Err(because(OTHER_PROJECT)),
            Err(error) => Err(because(reason(&error))),
        }
    }

    /// Removes a proxy that will not be, and gives the reason.
    fn give_up(
        &mut self,
        desk: &mut dyn Desk,
        leftover: &Leftover,
        trouble: Trouble,
    ) -> Result<(), Trouble> {
        match self.sweep(desk, leftover, true) {
            Ok(()) => match (self.over(leftover), trouble) {
                (Err(end), Trouble::Clip(_)) => Err(end.into()),
                (_, trouble) => Err(trouble),
            },
            // The first reason says more.
            Err(end) => Err(match trouble {
                Trouble::All(first) if end != because("settings_lost") => first.into(),
                _ => end.into(),
            }),
        }
    }

    /// Waits for the end of the render, in short calls: the observation of
    /// each minute goes between them.
    fn follow(&mut self, desk: &mut dyn Desk, job: &str) -> Result<(), Trouble> {
        let order = FollowProxy {
            place: self.scene.place.clone(),
            job: job.to_owned(),
        };
        let mut silent = 0;
        let mut idle = 0;
        let mut moved = desk.now();
        loop {
            desk.pause();
            self.check(desk)?;
            let Progress {
                running,
                percent,
                failed,
            } = match desk.bridge().follow_proxy(&order) {
                Ok(Following::Job(progress)) => progress,
                Ok(Following::Gone) => return Err(End::StoppedInResolve.into()),
                Ok(Following::OtherLibrary) => return Err(because(OTHER_LIBRARY).into()),
                Ok(Following::OtherProject) => return Err(because(OTHER_PROJECT).into()),
                Err(error) => {
                    silent += 1;
                    if error == BridgeError::ResolveClosed || silent > SILENT_LOOKS {
                        return Err(because(reason(&error)).into());
                    }
                    continue;
                }
            };
            silent = 0;
            if failed {
                return Err(Trouble::Clip("render_failed"));
            }
            if !running && percent >= 100 {
                return Ok(());
            }
            // Resolve may take a moment to start.
            idle = if running { 0 } else { idle + 1 };
            if idle > 1 {
                return Err(End::StoppedInResolve.into());
            }
            if percent != self.run.percent {
                self.run.percent = percent;
                moved = desk.now();
                self.save()?;
            } else if desk.now() - moved > STUCK {
                return Err(because("render_stuck").into());
            }
        }
    }

    /// The file that Resolve wrote, whole and like its original.
    fn verify(
        &mut self,
        desk: &mut dyn Desk,
        leftover: &Leftover,
        one: &Rendering,
        output: &Path,
    ) -> Result<PathBuf, Trouble> {
        let files = || -> Vec<(PathBuf, Option<Stamp>)> {
            let entries = fs::read_dir(output).into_iter().flatten().flatten();
            let paths = entries.map(|entry| entry.path());
            paths.map(|path| (path.clone(), Stamp::of(&path))).collect()
        };
        let before = files();
        desk.pause();
        self.check(desk)?;
        let mut now = files();
        let whole = matches!(&now[..], [(_, Some(stamp))] if stamp.size > 0) && before == now;
        let Some((file, _)) = now.pop().filter(|_| whole) else {
            return Err(Trouble::Clip("no_file"));
        };
        let (clip, path) = one.clips[0].clone();
        let proxy = Proxy {
            clip,
            path,
            file: file.clone(),
        };
        match self.attach(desk, leftover, vec![proxy], false)?.first() {
            Some(Attached::Same) => Ok(file),
            Some(outcome) => Err(Trouble::Clip(
                why_not_attached(*outcome).unwrap_or("changed"),
            )),
            None => Err(because("bridge_failed").into()),
        }
    }
}

fn why_not_attached(outcome: Attached) -> Option<&'static str> {
    match outcome {
        Attached::Same | Attached::Linked | Attached::Already => None,
        Attached::Different => Some("different"),
        Attached::Unreadable => Some("unreadable"),
        Attached::Changed => Some("changed"),
        Attached::Refused => Some("not_linked"),
    }
}

/// From here on, the synchronization sees it.
fn give_place(file: &Path, one: &Rendering) -> Result<PathBuf, Trouble> {
    let extension = file.extension().and_then(|extension| extension.to_str());
    let extension = extension.unwrap_or("mov").to_lowercase();
    // Something else may have written one meanwhile, with any extension.
    if by_stem(&one.folder).contains_key(&one.stem.to_lowercase()) {
        return Err(Trouble::Clip("exists"));
    }
    let target = one.folder.join(format!("{}.{extension}", one.stem));
    let placed = File::options()
        .write(true)
        .open(file)
        .and_then(|file| file.sync_all())
        .and_then(|()| match fs::create_dir(&one.folder) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => Err(error),
            _ => Ok(()),
        })
        .and_then(|()| rename_new(file, &target));
    match placed {
        Ok(()) => Ok(target),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(Trouble::Clip("exists")),
        Err(_) => Err(because("project_disk").into()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: Option<SystemTime>,
}

impl Stamp {
    fn of(file: &Path) -> Option<Self> {
        let metadata = fs::symlink_metadata(file).ok()?;
        metadata.is_file().then(|| Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

// ---------------------------------------------------------------- for real

impl Desk for versions::Workstation {
    fn bridge(&mut self) -> &mut dyn Bridge {
        self.bridge.as_mut()
    }

    fn copied(&mut self, volume: &Path, name: &str) -> Result<Copied, String> {
        let (agent, socket) = (&self.agent, &self.socket);
        let nothing = serde_json::Value::Null;
        let found = run_listed(agent, socket, "rushes", volume, name, &nothing, "rushes")?;
        serde_json::from_value(found).map_err(|_| "bad_request".to_owned())
    }

    fn format(&mut self, name: &str) -> Result<ProxyFormat, String> {
        let project = versions::Desk::find(self, name)?;
        // The project is linked already: this only reads.
        let request = project::Request::OpenInResolve { project };
        match versions::Desk::server(self, request)? {
            project::Reply::Resolve { template, .. } => {
                Ok(template.map(|template| template.proxy).unwrap_or_default())
            }
            _ => Err("bad_request".to_owned()),
        }
    }

    fn is_present(&mut self, volume: &Path) -> bool {
        banc_platform::volume::is_present(volume)
    }

    fn available(&mut self, volume: &Path) -> io::Result<u64> {
        banc_platform::fs::available_space(volume)
    }

    fn pause(&mut self) {
        std::thread::sleep(LOOK_EVERY);
    }

    fn now(&self) -> i64 {
        versions::Desk::now(self)
    }
}

#[cfg(test)]
#[path = "rushes_tests.rs"]
mod tests;
