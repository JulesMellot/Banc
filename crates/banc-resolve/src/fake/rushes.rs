//! The rushes and the render queue of the fake Resolve.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use banc_proto::folders::may_hold_rushes;
use banc_proto::proxies::is_movie;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Bin, PoolClip, Project, World};
use crate::bridge::BridgeError;
use crate::rushes::{
    AttachProxies, Attached, Attaching, Folder, FollowProxy, Following, ImportRushes, Importing,
    Listed, NotStarted, Place, Progress, Proxy, Rush, RushesImported, StartProxy, Starting,
    SweepProxy, Sweeping,
};
use crate::settings::Key;

const IMAGES: [&str; 3] = ["dpx", "png", "jpg"];
const MEDIA: [&str; 4] = ["mov", "mp4", "mxf", "wav"];
const SEQUENCES: [&str; 7] = ["cin", "dpx", "exr", "png", "tga", "tif", "tiff"];
/// Some of those of `rushes.py`.
const PHOTOS: [&str; 3] = ["dsc", "img", "_mg"];

/// What a render does instead of ending well.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderFault {
    /// Resolve does not start it.
    Refused,
    /// It ends with an error.
    Fails,
    /// A person stops it halfway, in Resolve.
    Stopped,
    /// It stays where it is.
    Stuck,
    /// The file has a frame less.
    Shorter,
    /// Resolve does not load the preset that holds the person's settings.
    SettingsLost,
}

/// What Resolve accepts during an import.
struct Limits {
    unreadable: Vec<String>,
    unknown_metadata: Vec<String>,
    locked: bool,
    /// Entries.
    count: usize,
}

/// The Deliver page of a project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Render {
    /// All but the target folder, which is with those of the project.
    pub settings: BTreeMap<String, Value>,
    pub jobs: Vec<Job>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub name: String,
    /// Name of its timeline.
    pub timeline: String,
    pub settings: BTreeMap<String, Value>,
    pub percent: u8,
    pub failed: bool,
    /// Resolve says nothing of its state.
    #[serde(default)]
    pub silent: bool,
    #[serde(default)]
    pub took_ms: Option<u64>,
}

/// A media file of the tests: a JSON object with what Resolve would read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Media {
    pub frames: u64,
    pub fps: f64,
    pub start: String,
    pub width: u32,
    pub height: u32,
    /// The input LUT that a person gave to its clip.
    #[serde(default)]
    pub lut: String,
    /// Tracks. 0: Resolve does not tell.
    #[serde(default)]
    pub sound: u32,
    /// The input color space that Resolve reads in the file.
    #[serde(default)]
    pub color_space: String,
    /// The metadata that Resolve reads in the file.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, String>,
}

impl Default for Media {
    /// Four seconds of UHD.
    fn default() -> Self {
        Self {
            frames: 100,
            fps: 25.0,
            start: "01:00:00:00".to_owned(),
            width: 3840,
            height: 2160,
            lut: String::new(),
            sound: 0,
            color_space: String::new(),
            metadata: BTreeMap::new(),
        }
    }
}

impl Media {
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(path, serde_json::to_vec(self)?)
    }

    pub(super) fn read(path: &str) -> Option<Self> {
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    pub(super) fn is_like(&self, other: &Self) -> bool {
        (self.frames, self.fps, &self.start) == (other.frames, other.fps, &other.start)
    }
}

/// What stops a call before it starts, in the words of each answer.
pub(super) enum Elsewhere {
    Library,
    Project,
}

macro_rules! elsewhere {
    ($place:expr, $answer:ident) => {
        match $place {
            Ok(found) => found,
            Err(Elsewhere::Library) => return Ok($answer::OtherLibrary),
            Err(Elsewhere::Project) => return Ok($answer::OtherProject),
        }
    };
}

/// Prefix, number and extension of an image that may be one of a sequence,
/// with the rules of `image_of` in `rushes.py`.
fn image_of(file: &str) -> Option<(&str, &str, &str)> {
    let (name, extension) = file.rsplit_once('.')?;
    let digits = name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let (before, number) = name.split_at(digits);
    let prefix = before.rsplit('/').next().unwrap_or(before);
    let prefix = prefix.trim_end_matches([' ', '.', '_', '-']).to_lowercase();
    let is_image = SEQUENCES.contains(&&*extension.to_lowercase());
    let is_photo = PHOTOS.contains(&&*prefix);
    let possible = is_image && !is_photo && !file.contains('%') && (4..=7).contains(&number.len());
    possible.then_some((before, number, extension))
}

/// What Banc gives to Resolve for these files, with the files of each entry:
/// five images that follow each other or more are one. `stills` are in the
/// Media Pool one by one.
fn group<'a>(files: &'a [String], stills: &[String]) -> Vec<(String, Vec<&'a String>)> {
    let mut images: BTreeMap<_, BTreeMap<u32, &String>> = BTreeMap::new();
    for file in files {
        if let Some((before, number, extension)) = image_of(file) {
            let key = (before, number.len(), extension);
            let value = number.parse().unwrap_or_default();
            images.entry(key).or_default().insert(value, file);
        }
    }
    let mut runs: Vec<Vec<&String>> = Vec::new();
    for images in images.values() {
        let mut last = None;
        for (value, file) in images {
            match runs.last_mut().filter(|_| last == value.checked_sub(1)) {
                Some(run) if last.is_some() => run.push(file),
                _ => runs.push(vec![file]),
            }
            last = Some(*value);
        }
    }
    let is_still = |file: &&String| stills.contains(&file.to_lowercase());
    runs.retain(|run| run.len() >= 5 && !run.iter().any(is_still));
    let is_read = |file: &&String| {
        let extension = file.rsplit_once('.').unwrap_or_default().1.to_lowercase();
        IMAGES.contains(&&*extension) || MEDIA.contains(&&*extension)
    };
    let alone = files.iter().filter(is_read);
    let alone = alone.filter(|file| !runs.iter().any(|run| run.contains(file)));
    let mut entries: Vec<_> = alone.map(|file| (file.clone(), vec![file])).collect();
    for run in runs {
        let last = run.last().and_then(|file| image_of(file));
        if let (Some((before, first, extension)), Some((_, last, _))) = (image_of(run[0]), last) {
            entries.push((format!("{before}[{first}-{last}].{extension}"), run));
        }
    }
    entries
}

/// Whether the file of a clip is a proxy, whatever system wrote the path.
pub(super) fn is_on_proxy(path: &str) -> bool {
    let plain = path.replace('\\', "/").to_lowercase();
    let mut folders = plain.rsplit('/').skip(1);
    folders.next() == Some("proxy") && folders.any(may_hold_rushes)
}

/// The file of a clip that is this one in its other size.
fn beside(known: &[String], entry: &str, is_proxy: bool) -> Option<String> {
    let (at, name) = entry.rsplit_once('/')?;
    let at = match at.rsplit_once('/') {
        Some((above, _)) if is_proxy => above.to_owned(),
        _ => format!("{at}/proxy"),
    };
    let stem = |name: &str| name.rsplit_once('.').map(|(stem, _)| stem.to_owned());
    let is_it = |one: &&String| {
        let split = one.rsplit_once('/');
        split.is_some_and(|(folder, file)| folder == at && stem(file) == stem(name))
    };
    let movies = known.iter().filter(|one| is_movie(one));
    movies.filter(|_| is_movie(entry)).find(is_it).cloned()
}

/// A sequence that grew, or lost images, is the same one.
fn is_known(entry: &str, known: &[String]) -> bool {
    fn span(entry: &str) -> Option<(&str, u32, u32, &str)> {
        let (before, rest) = entry.split_once('[')?;
        let (numbers, after) = rest.split_once(']')?;
        let (first, last) = numbers.split_once('-')?;
        Some((before, first.parse().ok()?, last.parse().ok()?, after))
    }
    let Some((before, first, last, after)) = span(entry) else {
        return known.iter().any(|one| one == entry);
    };
    known
        .iter()
        .filter_map(|one| span(one))
        .any(|one| (one.0, one.3) == (before, after) && one.1 <= last && first <= one.2)
}

/// In lower case, without the folder of the project.
fn inside(path: &str, roots: &[String]) -> Option<String> {
    let plain = |path: &str| path.replace('\\', "/").to_lowercase();
    let path = plain(path);
    roots.iter().find_map(|root| {
        let root = format!("{}/", plain(root).trim_end_matches('/'));
        path.strip_prefix(&root).map(str::to_owned)
    })
}

impl Bin {
    fn at(&mut self, name: &str) -> &mut Bin {
        let found = self.bins.iter().position(|bin| bin.name == name);
        let found = found.unwrap_or_else(|| {
            self.bins.push(Bin {
                name: name.to_owned(),
                ..Bin::default()
            });
            self.bins.len() - 1
        });
        &mut self.bins[found]
    }

    /// Adds the fresh files of a folder. True if its bin cannot be made.
    fn import(
        &mut self,
        order: &ImportRushes,
        part: &Folder,
        known: &[String],
        limits: &Limits,
        done: &mut RushesImported,
    ) -> bool {
        let mut wanted = Vec::new();
        let mut read = Vec::new();
        for (entry, files) in group(&part.files, known) {
            // The proxies of rushes are linked to their clips, never imported.
            if part.deep && entry.contains("/Proxy/") {
                continue;
            }
            read.extend(&files);
            let count = files.len();
            let fresh = files.into_iter().filter(|file| part.fresh.contains(file));
            let fresh: Vec<_> = fresh.cloned().collect();
            if fresh.is_empty() {
                continue;
            }
            let lower = entry.to_lowercase();
            let is_proxy = is_on_proxy(&lower);
            let other = beside(known, &lower, is_proxy);
            if is_known(&lower, known) {
                done.already += 1;
                done.there.extend(fresh);
            } else if is_proxy && other.is_some() {
                done.apart.extend(fresh);
            } else if let Some(proxy) = other {
                done.proxied.extend(fresh);
                done.there.push(proxy);
            } else if fresh.len() == count {
                wanted.push((entry, fresh));
            } else {
                done.apart.extend(fresh);
            }
        }
        let unread = part.fresh.iter().filter(|file| !read.contains(file));
        done.unread.extend(unread.cloned());
        if wanted.is_empty() || limits.locked {
            return limits.locked && !wanted.is_empty();
        }
        let left = limits.count.saturating_sub(done.imported);
        done.more |= wanted.len() > left;
        wanted.truncate(left);
        let bin = part.bins.iter().fold(self, |bin, name| bin.at(name));
        for (entry, files) in wanted {
            let root = Path::new(&order.roots[0]).to_owned();
            let path = entry.split('/').fold(root, |at, name| at.join(name));
            let name = entry.rsplit('/').next().unwrap_or(&entry).to_owned();
            if limits.unreadable.contains(&name) {
                done.refused.extend(files);
                continue;
            }
            let path = path.to_string_lossy().into_owned();
            let read = Media::read(&path).unwrap_or_default().metadata;
            let mut metadata = part.metadata.get(&entry).cloned().unwrap_or_default();
            metadata.retain(|name, _| {
                !read.contains_key(name) && !limits.unknown_metadata.contains(name)
            });
            bin.clips.push(PoolClip {
                id: entry,
                name,
                path: Some(path),
                metadata,
                ..PoolClip::default()
            });
            done.imported += 1;
            done.there.extend(files);
        }
        false
    }
}

impl Project {
    fn output(job: &Job) -> &str {
        job.settings[Key::RenderFolder.name()]
            .as_str()
            .unwrap_or_default()
    }
}

impl World {
    pub(super) fn enter(
        &mut self,
        place: &Place,
    ) -> Result<Result<&mut Project, Elsewhere>, BridgeError> {
        self.library_is_told()?;
        if !self.database.is(&place.library) {
            return Ok(Err(Elsewhere::Library));
        }
        Ok(self.enter_project(place))
    }

    /// Like `enter`, for what follows or stops a render of Banc's: during it,
    /// the identifier of the project stands for the library.
    fn enter_render(
        &mut self,
        place: &Place,
    ) -> Result<Result<&mut Project, Elsewhere>, BridgeError> {
        match self.library_is_told() {
            Err(BridgeError::Rendering) => Ok(self.enter_project(place)),
            other => other.and_then(|()| self.enter(place)),
        }
    }

    fn enter_project(&mut self, place: &Place) -> Result<&mut Project, Elsewhere> {
        let open = self.current_project.as_ref() == Some(&place.project);
        let mut projects = self.projects.iter_mut();
        let found = projects.find(|one| open && one.id == place.project);
        found.ok_or(Elsewhere::Project)
    }

    pub(super) fn import_rushes(&mut self, order: &ImportRushes) -> Result<Importing, BridgeError> {
        let limits = Limits {
            unreadable: self.unreadable.clone(),
            unknown_metadata: self.unknown_metadata.clone(),
            locked: self.bins_locked,
            count: self.files_per_call.unwrap_or(usize::MAX),
        };
        let selected = self.selected.len();
        let project = elsewhere!(self.enter(&order.place)?, Importing);
        if order.quiet && selected > 1 {
            return Ok(Importing::Selecting);
        }
        let clips = project.root.all_clips();
        let known: Vec<_> = clips
            .iter()
            .filter_map(|clip| inside(clip.path.as_ref()?, &order.roots))
            .collect();
        let mut done = RushesImported::default();
        for part in &order.folders {
            let refused = project.root.import(order, part, &known, &limits, &mut done);
            if refused {
                done.later.push(part.bins.clone());
            }
        }
        if done.imported > 0 && selected > 1 {
            self.selected.clear();
        }
        Ok(Importing::Done(done))
    }

    pub(super) fn rushes(&mut self, place: &Place) -> Result<Listed, BridgeError> {
        let project = elsewhere!(self.enter(place)?, Listed);
        let clips = project.root.all_clips().into_iter().filter_map(|clip| {
            let path = clip.path.clone()?;
            let folders = path.replace('\\', "/");
            let mut folders = folders.split('/').rev().skip(1);
            if !folders.any(may_hold_rushes) {
                return None;
            }
            let media = Media::read(&path);
            Some(Rush {
                id: clip.id.clone(),
                name: clip.name.clone(),
                proxy: clip.proxy.is_some(),
                frames: Some(media.as_ref().map_or(0, |media| media.frames)),
                fps: media.as_ref().map(|media| media.fps),
                size: media
                    .as_ref()
                    .filter(|media| media.width > 0)
                    .map(|media| (media.width, media.height)),
                lut: media.is_some_and(|media| !media.lut.is_empty()),
                path,
            })
        });
        let clips = clips.collect();
        Ok(Listed::Clips { clips })
    }

    pub(super) fn start_proxy(&mut self, order: &StartProxy) -> Result<Starting, BridgeError> {
        let refused = |reason| Ok(Starting::NotStarted { reason });
        self.answers()?;
        if self.rendering.is_some() {
            return refused(NotStarted::Rendering);
        }
        let (locked, fault, unsaved) = (self.bins_locked, self.render_fault, self.unsaved);
        let page = self.page.clone();
        let fixed = self
            .fixed_settings
            .iter()
            .any(|one| one == "colorScienceMode");
        let project = elsewhere!(self.enter(&order.place)?, Starting);
        let clip = project.root.find_mut(&order.clip);
        let right = clip.is_some_and(|clip| {
            clip.path.as_ref() == Some(&order.path)
                && clip.proxy.is_none()
                && Media::read(&order.path).is_some()
        });
        if !right {
            return refused(NotStarted::Changed);
        }
        if !["DNXHRLB", "DNXHRHQX", "PRORES422", "PRORES422PROXY"].contains(&order.codec) {
            return refused(NotStarted::NoCodec);
        }
        if locked {
            return refused(NotStarted::Held);
        }
        let color = project.settings.get("colorScienceMode");
        if fixed && color.is_none_or(|color| color != "davinciYRGB") {
            return refused(NotStarted::Color);
        }
        if !project.settings.contains_key(Key::RenderFolder.name()) {
            return refused(NotStarted::NoTarget);
        }
        match fault {
            Some(RenderFault::SettingsLost) => {
                project
                    .render
                    .settings
                    .insert("codec".to_owned(), order.codec.into());
                return refused(NotStarted::SettingsLost);
            }
            Some(RenderFault::Refused) => return refused(NotStarted::Refused),
            _ if unsaved => return refused(NotStarted::Refused),
            _ => {}
        }
        let settings = [
            (
                Key::RenderFolder.name(),
                order.output.to_string_lossy().into(),
            ),
            ("clip", Value::from(order.path.as_str())),
            ("FormatWidth", order.width.into()),
            ("FormatHeight", order.height.into()),
            ("OutputFilename", "render_0001.mov".into()),
        ];
        project.root.at(&order.tag);
        project.render.jobs.push(Job {
            id: order.tag.clone(),
            name: "Job".to_owned(),
            timeline: order.tag.clone(),
            settings: settings
                .map(|(name, value)| (name.to_owned(), value))
                .into(),
            ..Job::default()
        });
        self.rendering = Some(order.tag.clone());
        self.jobs_refused = 0;
        self.page = "deliver".to_owned();
        Ok(Starting::Started {
            job: order.tag.clone(),
            page: Some(page),
        })
    }

    pub(super) fn follow_proxy(&mut self, order: &FollowProxy) -> Result<Following, BridgeError> {
        let fault = self.render_fault;
        let running = self.rendering.is_some();
        let ours = self.rendering.as_ref() == Some(&order.job);
        let project = elsewhere!(self.enter_render(&order.place)?, Following);
        let mut jobs = project.render.jobs.iter_mut();
        let Some(job) = jobs.find(|job| job.id == order.job) else {
            return Ok(Following::Gone);
        };
        if ours && fault != Some(RenderFault::Stuck) {
            if fault == Some(RenderFault::Fails) {
                job.failed = true;
            } else {
                job.percent += 50;
            }
        }
        let progress = Progress {
            running,
            percent: job.percent,
            failed: job.failed,
        };
        if job.percent == 100 && ours {
            let clip = job.settings["clip"].as_str().unwrap_or_default();
            let size = |name: &str| job.settings[name].as_u64().unwrap_or_default() as u32;
            let media = Media::read(clip).map(|media| Media {
                frames: media.frames - u64::from(fault == Some(RenderFault::Shorter)),
                width: size("FormatWidth"),
                height: size("FormatHeight"),
                ..media
            });
            let target = Path::new(Project::output(job)).join("render_0001.mov");
            media
                .map_or(Ok(()), |media| media.write(&target))
                .map_err(|error| BridgeError::Failed(error.to_string()))?;
        }
        let ends = job.percent == 100 || job.failed || fault == Some(RenderFault::Stopped);
        if ours && ends {
            self.rendering = None;
        }
        Ok(Following::Job(progress))
    }

    pub(super) fn sweep_proxy(&mut self, order: &SweepProxy) -> Result<Sweeping, BridgeError> {
        elsewhere!(self.enter_render(&order.place)?, Sweeping);
        let rendering = self.rendering.as_ref();
        if rendering.is_some_and(|job| !order.stop || *job != order.tag) {
            return Ok(Sweeping::Rendering);
        }
        self.rendering = None;
        // The library is told again.
        let project = elsewhere!(self.enter(&order.place)?, Sweeping);
        project.render.jobs.retain(|job| job.timeline != order.tag);
        let is_ours = |bin: &Bin| bin.name == order.tag;
        let kept = |bin: &Bin| !bin.clips.is_empty() || !bin.bins.is_empty();
        project.root.bins.retain(|bin| !is_ours(bin) || kept(bin));
        let left = project.root.bins.iter().any(is_ours);
        if let Some(page) = order.page.as_ref().filter(|_| self.page == "deliver") {
            self.page.clone_from(page);
        }
        Ok(if left {
            Sweeping::Left
        } else {
            Sweeping::Clean
        })
    }

    pub(super) fn attach_proxies(
        &mut self,
        order: &AttachProxies,
    ) -> Result<Attaching, BridgeError> {
        let locked = self.bins_locked;
        let project = elsewhere!(self.enter(&order.place)?, Attaching);
        let attach = |proxy: &Proxy| {
            let clip = project.root.find_mut(&proxy.clip);
            let Some(clip) = clip.filter(|clip| clip.path.as_ref() == Some(&proxy.path)) else {
                return Attached::Changed;
            };
            if clip.proxy.is_some() {
                return Attached::Already;
            }
            if locked {
                return Attached::Refused;
            }
            let file = proxy.file.to_string_lossy();
            match (Media::read(&proxy.path), Media::read(&file)) {
                (_, None) => Attached::Unreadable,
                (Some(original), Some(copy)) if original.is_like(&copy) => {
                    if order.link {
                        clip.proxy = Some(file.into_owned());
                        Attached::Linked
                    } else {
                        Attached::Same
                    }
                }
                _ => Attached::Different,
            }
        };
        let outcomes = order.proxies.iter().map(attach).collect();
        Ok(Attaching::Tried { outcomes })
    }
}
