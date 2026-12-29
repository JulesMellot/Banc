//! A Resolve project that was begun without Banc, once its copy is open in
//! the team's library: what its files become, shown to a person, then the
//! copies and the clips that point at them. `banc-session existing` runs it,
//! after it has brought the project itself (`open/existing.rs`).
//!
//! `.banc/existing/` remembers each step, so that a cut anywhere goes on from
//! there. `banc-agent project existing` plans and copies; the bridge replaces,
//! with its comparison of every timeline and the safety stop of the
//! consolidation. See `docs/projects.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use banc_proto::existing::{Copied, End, Kind, Match, Place as Fate, Plan, Progress, Source, Why};
use banc_proto::existing::{Request, Wanted};
use banc_proto::folders::Folder;
use banc_proto::hash::Hash;
use banc_proto::project::LOCAL_DIR;
use banc_resolve::bridge::{
    Bridge, BridgeError, ProxySwap, Replace, Replacement, Replacing, Swap, Watch,
};
use banc_resolve::media::{self, Candidate, Compare, Comparing, Likeness, Media, Pool, Used};
use banc_resolve::rushes::Place;
use serde::{Deserialize, Serialize};

use crate::consolidation::{self, inside, write_json, Permission};
use crate::presence::team_library;
use crate::versions::{self, reason};

/// Private folder of the project, in `.banc/`.
const FOLDER: &str = "existing";
/// The `.drp` that the person gave, kept as it was.
pub const ORIGINAL: &str = "project.drp";
/// Clips given to Resolve in one call. The bridge reads every timeline again
/// after each group of them, and its groups grow.
const CLIPS_PER_CALL: usize = 200;
const COMPARED_PER_CALL: usize = 50;

/// What this needs from the workstation, replaced in tests. The errors are
/// codes of the interface text.
pub trait Desk {
    fn bridge(&mut self) -> &mut dyn Bridge;
    fn plan(&mut self, at: &Scene, request: &Request) -> Result<Plan, String>;
    fn copy(
        &mut self,
        at: &Scene,
        request: &Request,
        say: &mut dyn FnMut(Progress),
    ) -> Result<Vec<Copied>, String>;
    /// Saves the project and makes a version of it. False if it will have to
    /// be done again.
    fn keep_version(&mut self, at: &Scene) -> bool;
}

/// The project that is open.
#[derive(Debug, Clone)]
pub struct Scene {
    pub volume: PathBuf,
    /// Its name in Banc, and its folder in the volume.
    pub name: String,
    /// Resolve's identifier.
    pub project: String,
    /// Of the consolidation: whether clips may be replaced here.
    pub settings: PathBuf,
}

impl Scene {
    pub fn folder(&self) -> PathBuf {
        self.volume.join(&self.name)
    }

    fn place(&self) -> Place {
        Place {
            library: team_library(),
            project: self.project.clone(),
        }
    }
}

// ---------------------------------------------------------------- the memory

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// The project is not in the library yet, or nobody saw it there.
    #[default]
    Importing,
    /// It is, and a person has not agreed to the copies yet.
    Choosing,
    /// They agreed.
    Copying,
    /// All was tried, and something is left.
    Partial,
    /// Nothing is left, or the person said that it is fine.
    Finished,
}

/// `.banc/existing/state.json`. One program at a time writes it, with
/// [`lock`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// Of the `.drp`.
    pub drp: Option<Hash>,
    /// Its name, for the person.
    pub file: String,
    pub stage: Stage,
    /// Resolve was asked to import it, and may have done it.
    pub imported: bool,
    /// Someone created the project at the same time: the copy made here stays
    /// in the library under this name.
    pub duplicate: Option<String>,
    choice: Choice,
    leads: Vec<Lead>,
    /// By path of the clip, then of its proxy.
    proxies: BTreeMap<String, BTreeMap<String, Likeness>>,
    /// The first files that were copied, as Resolve gave them. The
    /// consolidation has nothing to do with them any more.
    copied: BTreeSet<String>,
    /// Given to Resolve, without an answer yet.
    trying: BTreeSet<String>,
    report: Option<Report>,
}

/// What a person agrees to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// The folders of videos that go to the rushes.
    pub rushes: Option<BTreeSet<String>>,
    /// By missing path, the file that takes its place.
    pub found: BTreeMap<String, String>,
}

/// A file that may be a missing one, and what Resolve said of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Lead {
    #[serde(flatten)]
    file: Match,
    likeness: Likeness,
}

pub fn folder_of(project: &Path) -> PathBuf {
    project.join(LOCAL_DIR).join(FOLDER)
}

impl Memory {
    pub fn load(project: &Path) -> Option<Self> {
        let json = fs::read(folder_of(project).join("state.json")).ok()?;
        serde_json::from_slice(&json).ok()
    }

    pub fn save(&self, project: &Path) -> io::Result<()> {
        write_json(&folder_of(project).join("state.json"), self)
    }
}

/// One program at a time brings the files of a project. `None` if another
/// one does.
pub fn lock(project: &Path) -> io::Result<Option<fs::File>> {
    let folder = folder_of(project);
    fs::create_dir_all(&folder)?;
    let file = fs::File::create(folder.join("lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

/// What the consolidation must leave alone in a project.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) enum Claim {
    /// The whole project: a person has not said yet where its files go.
    All,
    /// These files have their copy.
    Files(BTreeSet<String>),
    #[default]
    Nothing,
}

pub(crate) fn claim(project: &Path) -> Claim {
    let file = folder_of(project).join("state.json");
    match Memory::load(project) {
        None if file.exists() => Claim::All,
        None => Claim::Nothing,
        Some(memory) => match memory.stage {
            Stage::Importing | Stage::Choosing | Stage::Copying => Claim::All,
            Stage::Partial | Stage::Finished => Claim::Files(memory.copied),
        },
    }
}

// --------------------------------------------------------------- the answers

/// One line of `banc-session existing`. The last one is `plan`, `finished`,
/// `known` or `blocked`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Answer {
    Comparing {
        done: usize,
        total: usize,
    },
    Plan {
        plan: Box<Shown>,
    },
    Copying(Progress),
    Replacing {
        done: usize,
        total: usize,
    },
    Saving,
    Finished {
        report: Box<Report>,
    },
    /// Without Resolve: where the project is.
    Known {
        /// `None`: it was not begun without Banc.
        stage: Option<Stage>,
        file: String,
        report: Option<Box<Report>>,
    },
    /// Like those of `banc-session open`.
    Blocked {
        reason: &'static str,
        detail: Vec<String>,
    },
}

pub fn blocked(reason: &'static str) -> Answer {
    let detail = Vec::new();
    Answer::Blocked { reason, detail }
}

pub fn error(code: impl Into<String>) -> Answer {
    Answer::Blocked {
        reason: "error",
        detail: vec![code.into()],
    }
}

/// What the copy will do, before anything is copied.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Shown {
    pub project: String,
    /// Different files that the project uses, without the proxies.
    pub files: usize,
    /// Files to copy, most often more than those: cards are copied whole.
    pub count: usize,
    pub bytes: u64,
    pub available: u64,
    pub fits: bool,
    /// How many files go where.
    pub places: Vec<Places>,
    pub cards: Vec<Source>,
    pub videos: Vec<Source>,
    pub missing: Vec<Missing>,
    /// The folder to look in was too large, or could not be read whole.
    pub search_cut: bool,
    /// Not taken, and why.
    pub left: Vec<Named>,
    /// Copied, and to point at the copy by hand.
    pub by_hand: Vec<Named>,
    /// Compound, multicam and Fusion clips: what they hold cannot be read.
    pub made: Vec<String>,
    /// Proxies that are not kept: nothing proves that they match.
    pub proxies_left: usize,
    pub replace: Permission,
    pub duplicate: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Places {
    pub kind: Kind,
    pub files: usize,
    /// Of the project. None for the proxies, which go beside their originals.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<&'static str>,
}

/// A clip, or its file, with a key of the interface text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub name: String,
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Missing {
    pub name: String,
    /// Where Resolve expects it.
    pub path: String,
    pub clips: usize,
    #[serde(flatten)]
    pub lead: Leads,
}

/// What the search gave for a missing file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "lead", rename_all = "snake_case")]
pub enum Leads {
    None,
    /// Same name, length, frame rate, start and size of image.
    Found {
        at: String,
        bytes: u64,
    },
    /// A person decides.
    Doubt {
        files: Vec<Doubt>,
    },
    /// The same name, and another content.
    Other {
        at: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Doubt {
    pub at: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    /// Files of the project that are here, published.
    pub files: usize,
    /// Clips that use them.
    pub clips: usize,
    /// Clips that could, and still use their first file: replacing is off or
    /// stopped here.
    pub waiting: usize,
    pub replace: Permission,
    /// Not on this workstation.
    pub missing: Vec<Named>,
    /// Not taken, and why.
    pub left: Vec<Named>,
    /// The same, for a reason that may pass.
    pub again: Vec<Named>,
    pub by_hand: Vec<Named>,
    pub made: Vec<String>,
    pub proxies_left: usize,
    /// A version holds all this.
    pub version: bool,
    pub duplicate: Option<String>,
}

impl Report {
    fn is_complete(&self) -> bool {
        self.version && self.waiting == 0 && self.missing.is_empty() && self.again.is_empty()
    }
}

// ----------------------------------------------------------------- the media

fn failed(error: &banc_resolve::bridge::BridgeError) -> Answer {
    blocked(reason(error))
}

fn read_pool(desk: &mut dyn Desk, scene: &Scene) -> Result<Media, Answer> {
    let pool = desk.bridge().media(&scene.place());
    match pool.map_err(|error| failed(&error))? {
        Pool::Listed(media) => Ok(media),
        Pool::OtherLibrary => Err(blocked("library_not_selected")),
        Pool::OtherProject => Err(blocked("existing_closed")),
    }
}

/// The name of a path of any system.
fn name_of(path: &str) -> &str {
    let is_windows = path.as_bytes().get(1) == Some(&b':') || path.starts_with(r"\\");
    let ends: &[char] = if is_windows { &['/', '\\'] } else { &['/'] };
    path.rsplit(ends).next().unwrap_or(path)
}

/// `name.[0001-0240].dpx`: Resolve is not known to replace one well.
fn is_sequence(path: &str) -> bool {
    let range = |name: &str| {
        let (_, rest) = name.rsplit_once('[')?;
        let (first, last) = rest.split_once(']')?.0.split_once('-')?;
        let digits = |text: &str| !text.is_empty() && text.bytes().all(|c| c.is_ascii_digit());
        (digits(first) && digits(last)).then_some(())
    };
    range(name_of(path)).is_some()
}

/// Why a clip has to be pointed at its copy by a person.
fn by_hand(clip: &Used) -> Option<&'static str> {
    if is_sequence(&clip.path) {
        Some("sequence")
    } else if clip.sounds.is_empty() {
        None
    } else {
        Some("attached")
    }
}

/// Compares files with the clips of the project, as many calls as it takes.
/// What was not compared has no answer.
fn compare(
    desk: &mut dyn Desk,
    scene: &Scene,
    files: &[Candidate],
    say: &mut dyn FnMut(Answer),
) -> Result<Vec<Likeness>, Answer> {
    let mut outcomes = Vec::new();
    while outcomes.len() < files.len() {
        say(Answer::Comparing {
            done: outcomes.len(),
            total: files.len(),
        });
        let rest = files.iter().skip(outcomes.len()).take(COMPARED_PER_CALL);
        let order = Compare {
            place: scene.place(),
            tag: media::TAG.to_owned(),
            files: rest.cloned().collect(),
        };
        let compared = desk.bridge().compare(&order);
        match compared.map_err(|error| failed(&error))? {
            Comparing::Compared { outcomes: some } if some.is_empty() => break,
            Comparing::Compared { outcomes: some } => outcomes.extend(some),
            Comparing::OtherLibrary => return Err(blocked("library_not_selected")),
            Comparing::OtherProject => return Err(blocked("existing_closed")),
        }
    }
    Ok(outcomes)
}

/// Asks Resolve about the proxies that nobody compared yet.
fn compare_proxies(
    desk: &mut dyn Desk,
    scene: &Scene,
    media: &Media,
    memory: &mut Memory,
    say: &mut dyn FnMut(Answer),
) -> Result<(), Answer> {
    let mut candidates: Vec<Candidate> = Vec::new();
    for clip in &media.clips {
        let Some(proxy) = &clip.proxy else { continue };
        let known = memory.proxies.get(&clip.path);
        let is_known = known.is_some_and(|known| known.contains_key(proxy));
        let is_asked = candidates
            .iter()
            .any(|one| one.path == clip.path && one.file == Path::new(proxy));
        if is_known || is_asked || !Path::new(proxy).is_file() {
            continue;
        }
        candidates.push(Candidate {
            clip: clip.id.clone(),
            path: clip.path.clone(),
            file: proxy.into(),
            exact: false,
        });
    }
    let outcomes = compare(desk, scene, &candidates, say)?;
    for (one, likeness) in candidates.into_iter().zip(outcomes) {
        // The two others are about the moment, not about the file.
        if !matches!(likeness, Likeness::Changed | Likeness::Refused) {
            let known = memory.proxies.entry(one.path).or_default();
            known.insert(one.file.to_string_lossy().into_owned(), likeness);
        }
    }
    Ok(())
}

impl Memory {
    fn is_proven(&self, clip: &Used, proxy: &str) -> bool {
        let known = self.proxies.get(&clip.path);
        known.and_then(|known| known.get(proxy)) == Some(&Likeness::Same)
    }

    /// The files of the project, each once: those of the clips, their sounds,
    /// then the proxies that match.
    fn request(&self, media: &Media, choice: &Choice) -> Request {
        let mut seen = BTreeSet::new();
        let mut files = Vec::new();
        let paths = media.clips.iter().map(|clip| &clip.path);
        for path in paths.chain(media.clips.iter().flat_map(|clip| &clip.sounds)) {
            if seen.insert(path) {
                files.push(Wanted {
                    path: path.clone(),
                    at: choice.found.get(path).cloned(),
                    proxy_of: None,
                });
            }
        }
        for clip in &media.clips {
            let proxy = clip.proxy.as_ref();
            let Some(proxy) = proxy.filter(|proxy| self.is_proven(clip, proxy)) else {
                continue;
            };
            if seen.insert(proxy) {
                files.push(Wanted {
                    path: proxy.clone(),
                    at: None,
                    proxy_of: Some(clip.path.clone()),
                });
            }
        }
        Request {
            files,
            rushes: choice.rushes.clone(),
            search: None,
        }
    }

    /// What is known of a missing file, from the files that have its name.
    fn leads(&self, path: &str) -> Leads {
        let of = |wanted: fn(Likeness) -> bool| {
            let leads = self.leads.iter();
            let leads = leads.filter(|lead| lead.file.path == path && wanted(lead.likeness));
            leads.map(|lead| &lead.file).collect::<Vec<_>>()
        };
        let doubts = |files: &[&Match]| Leads::Doubt {
            files: files
                .iter()
                .map(|file| Doubt {
                    at: file.at.clone(),
                    bytes: file.size,
                })
                .collect(),
        };
        let same = of(|likeness| likeness == Likeness::Same);
        if let Some(first) = same.first() {
            // Several copies of one file are no doubt, two files are.
            return if same.iter().all(|one| one.mark == first.mark) {
                Leads::Found {
                    at: first.at.clone(),
                    bytes: first.size,
                }
            } else {
                doubts(&same)
            };
        }
        let unknown = of(|likeness| {
            matches!(
                likeness,
                Likeness::Unknown | Likeness::Refused | Likeness::Changed
            )
        });
        if !unknown.is_empty() {
            return doubts(&unknown);
        }
        match of(|_| true).first() {
            Some(other) => Leads::Other {
                at: other.at.clone(),
            },
            None => Leads::None,
        }
    }

    /// Only the files that Banc showed for this missing one.
    fn accepts(&self, path: &str, at: &str) -> bool {
        match self.leads(path) {
            Leads::Found { at: found, .. } => found == at,
            Leads::Doubt { files } => files.iter().any(|file| file.at == at),
            Leads::None | Leads::Other { .. } => false,
        }
    }

    /// The missing files that nobody has to decide about.
    fn sure(&self, plan: &Plan) -> BTreeMap<String, String> {
        let missing = plan.files.iter().filter(|file| file.place == Fate::Missing);
        let sure = missing.filter_map(|file| match self.leads(&file.path) {
            Leads::Found { at, .. } => Some((file.path.clone(), at)),
            _ => None,
        });
        sure.collect()
    }
}

// ------------------------------------------------------------------ the plan

/// Shows what the copy will do, and looks for the missing files in `search`.
/// Copies nothing.
pub fn look(
    desk: &mut dyn Desk,
    scene: &Scene,
    search: Option<PathBuf>,
    say: &mut dyn FnMut(Answer),
) -> Answer {
    planned(desk, scene, search, say).unwrap_or_else(|blocked| blocked)
}

fn planned(
    desk: &mut dyn Desk,
    scene: &Scene,
    search: Option<PathBuf>,
    say: &mut dyn FnMut(Answer),
) -> Result<Answer, Answer> {
    let folder = scene.folder();
    let mut memory = Memory::load(&folder).ok_or_else(|| blocked("existing_unknown"))?;
    let media = read_pool(desk, scene)?;
    unseen(desk, scene, &mut memory, &media)?;
    compare_proxies(desk, scene, &media, &mut memory, say)?;
    let mut request = memory.request(&media, &Choice::default());
    request.rushes.clone_from(&memory.choice.rushes);
    let searched = search.is_some();
    request.search = search;
    let mut plan = desk.plan(scene, &request).map_err(error)?;
    let search_cut = plan.search_cut;
    if searched {
        let matches = std::mem::take(&mut plan.matches);
        // Of the others, nothing new is known.
        let looked: BTreeSet<_> = matches.iter().map(|one| one.path.clone()).collect();
        memory
            .leads
            .retain(|lead| !looked.contains(&lead.file.path));
        let new = follow(desk, scene, &media, matches, say)?;
        memory.leads.extend(new);
    }
    // A disk may have been unplugged since.
    let is_there = |lead: &Lead| is_sequence(&lead.file.at) || Path::new(&lead.file.at).is_file();
    memory.leads.retain(is_there);
    let sure = memory.sure(&plan);
    let missing = missing(&media, &plan, &memory);
    if !sure.is_empty() {
        for file in &mut request.files {
            file.at = sure.get(&file.path).cloned();
        }
        request.search = None;
        plan = desk.plan(scene, &request).map_err(error)?;
    }
    if memory.stage == Stage::Importing {
        memory.stage = Stage::Choosing;
    }
    memory.save(&folder).map_err(|_| error("project_disk"))?;
    let replace = permission(desk, scene)?;
    let shown = Shown {
        missing,
        search_cut,
        replace,
        ..show(scene, &media, &memory, plan)
    };
    Ok(Answer::Plan {
        plan: Box::new(shown),
    })
}

/// Asks Resolve whether the files that have the right name are the right
/// ones.
fn follow(
    desk: &mut dyn Desk,
    scene: &Scene,
    media: &Media,
    matches: Vec<Match>,
    say: &mut dyn FnMut(Answer),
) -> Result<Vec<Lead>, Answer> {
    let clip_of = |one: &Match| media.clips.iter().find(|clip| clip.path == one.path);
    let candidate = |one: &Match| {
        // A sound of a clip, or a sequence: Resolve cannot say.
        let clip = clip_of(one).filter(|_| !is_sequence(&one.path))?;
        Some(Candidate {
            clip: clip.id.clone(),
            path: one.path.clone(),
            file: (&one.at).into(),
            exact: true,
        })
    };
    let candidates: Vec<_> = matches.iter().filter_map(candidate).collect();
    let mut outcomes = compare(desk, scene, &candidates, say)?.into_iter();
    let leads = matches.iter().map(|one| Lead {
        file: one.clone(),
        likeness: candidate(one)
            .and_then(|_| outcomes.next())
            .unwrap_or(Likeness::Unknown),
    });
    Ok(leads.collect())
}

fn missing(media: &Media, plan: &Plan, memory: &Memory) -> Vec<Missing> {
    let missing = plan.files.iter().filter(|file| file.place == Fate::Missing);
    let missing = missing.map(|file| Missing {
        name: name_of(&file.path).to_owned(),
        clips: users(media, &file.path).count(),
        lead: memory.leads(&file.path),
        path: file.path.clone(),
    });
    missing.collect()
}

fn users<'a>(media: &'a Media, path: &'a str) -> impl Iterator<Item = &'a Used> {
    let uses = move |clip: &&Used| clip.path == path || clip.sounds.iter().any(|one| one == path);
    media.clips.iter().filter(uses)
}

fn why(reason: Why) -> &'static str {
    match reason {
        Why::UnknownType => "unknown_type",
        Why::NotAFile => "not_a_file",
        Why::BadName => "bad_name",
        Why::OtherProject => "other_project",
        Why::PartOfSequence => "part_of_sequence",
        Why::NoOriginal => "no_original",
        Why::Unreadable => "unreadable",
        Why::Busy => "busy",
        Why::NoSpace => "no_space",
        Why::Disk => "disk",
        Why::NotPublished => "not_published",
    }
}

fn named(path: &str, reason: &str) -> Named {
    Named {
        name: name_of(path).to_owned(),
        path: path.to_owned(),
        reason: reason.to_owned(),
    }
}

/// The clips that a person has to point at their copy, by name.
fn all_by_hand(scene: &Scene, media: &Media, taken: impl Fn(&str) -> bool) -> Vec<Named> {
    let clips = media.clips.iter().filter(|clip| {
        let is_here = |path: &str| inside(path, &scene.volume, &scene.name).is_some();
        let outside = !is_here(&clip.path) || clip.sounds.iter().any(|sound| !is_here(sound));
        outside && taken(&clip.path)
    });
    let clips = clips.filter_map(|clip| {
        Some(Named {
            name: clip.name.clone(),
            path: clip.path.clone(),
            reason: by_hand(clip)?.to_owned(),
        })
    });
    clips.collect()
}

fn proxies_left(media: &Media, kept: impl Fn(&Used, &str) -> bool) -> usize {
    let clips = media.clips.iter();
    let proxies = clips.filter_map(|clip| Some((clip, clip.proxy.as_deref()?)));
    proxies.filter(|(clip, proxy)| !kept(clip, proxy)).count()
}

fn show(scene: &Scene, media: &Media, memory: &Memory, plan: Plan) -> Shown {
    let fates: BTreeMap<_, _> = plan
        .files
        .iter()
        .map(|file| (file.path.as_str(), &file.place))
        .collect();
    let layout = crate::folders::layout(&scene.folder());
    let mut places: BTreeMap<&'static str, Places> = BTreeMap::new();
    let mut left = Vec::new();
    let mut files = 0;
    for file in &plan.files {
        files += usize::from(!matches!(
            file.place,
            Fate::Copy {
                to: Kind::Proxy,
                ..
            }
        ));
        match &file.place {
            Fate::Copy { to, .. } => {
                let (key, folder) = match to {
                    Kind::Rushes => ("1", Some(Folder::Rushes)),
                    Kind::Video => ("2", Some(Folder::Media)),
                    Kind::Audio => ("3", Some(Folder::Audio)),
                    Kind::Graphics => ("4", Some(Folder::Graphics)),
                    Kind::Proxy => ("5", None),
                };
                let place = places.entry(key).or_insert(Places {
                    kind: *to,
                    files: 0,
                    folder: folder.map(|folder| layout.folder(folder)),
                });
                place.files += 1;
            }
            Fate::Left { reason } => left.push(named(&file.path, why(*reason))),
            Fate::Inside | Fate::Missing => {}
        }
    }
    let is_taken = |path: &str| matches!(fates.get(path), Some(Fate::Copy { .. } | Fate::Inside));
    Shown {
        project: scene.name.clone(),
        files,
        count: plan.count,
        bytes: plan.bytes,
        available: plan.available,
        fits: plan.fits,
        places: places.into_values().collect(),
        by_hand: all_by_hand(scene, media, is_taken),
        proxies_left: proxies_left(media, |_, proxy| is_taken(proxy)),
        left,
        cards: plan.cards,
        videos: plan.videos,
        missing: Vec::new(),
        search_cut: false,
        made: media.made.clone(),
        replace: Permission::default(),
        duplicate: memory.duplicate.clone(),
    }
}

// ------------------------------------------------------------------ the copy

fn resolve_version(desk: &mut dyn Desk) -> Result<String, Answer> {
    let seen = desk.bridge().observe(&Watch::default());
    Ok(seen.map_err(|error| failed(&error))?.resolve.version)
}

fn permission(desk: &mut dyn Desk, scene: &Scene) -> Result<Permission, Answer> {
    let version = resolve_version(desk)?;
    Ok(consolidation::permission(&scene.settings, &version))
}

/// A clip that was being replaced when Banc lost sight of it, and that has
/// its new file: nobody compared the timelines after that.
fn unseen(
    desk: &mut dyn Desk,
    scene: &Scene,
    memory: &mut Memory,
    media: &Media,
) -> Result<(), Answer> {
    if memory.trying.is_empty() {
        return Ok(());
    }
    let is_moved = |clip: &&Used| {
        memory.trying.contains(&clip.id) && inside(&clip.path, &scene.volume, &scene.name).is_some()
    };
    if let Some(clip) = media.clips.iter().find(is_moved) {
        let version = resolve_version(desk)?;
        stop(scene, &version, Swap::Unchecked, &clip.name);
    }
    memory.trying.clear();
    let saved = memory.save(&scene.folder());
    saved.map_err(|_| error("project_disk"))
}

fn stop(scene: &Scene, version: &str, why: Swap, clip: &str) -> bool {
    consolidation::stop(&scene.settings, version, why, &scene.name, clip).is_ok()
}

/// Copies what [`look`] showed, publishes it, and points the clips at the
/// copies. `choice` is `None` to go on with the last one.
pub fn bring(
    desk: &mut dyn Desk,
    scene: &Scene,
    choice: Option<Choice>,
    say: &mut dyn FnMut(Answer),
) -> Answer {
    let answer = brought(desk, scene, choice, say).unwrap_or_else(|blocked| blocked);
    match &answer {
        Answer::Finished { report } => {
            let number = report.files as i64;
            tracing::info!(name: "existing_project_brought", number, "a project begun without Banc was brought in: {number} files");
        }
        Answer::Blocked { reason, .. } => {
            tracing::warn!(name: "existing_project_blocked", fault = reason, "bringing in a project begun without Banc stopped: {reason}");
        }
        _ => {}
    }
    answer
}

fn brought(
    desk: &mut dyn Desk,
    scene: &Scene,
    choice: Option<Choice>,
    say: &mut dyn FnMut(Answer),
) -> Result<Answer, Answer> {
    let folder = scene.folder();
    let disk = |_: io::Error| error("project_disk");
    let mut memory = Memory::load(&folder).ok_or_else(|| blocked("existing_unknown"))?;
    if let Some(mut choice) = choice {
        choice.found.retain(|path, at| memory.accepts(path, at));
        // What was found before stays: some copies may be made already.
        let mut found = std::mem::take(&mut memory.choice.found);
        found.append(&mut choice.found);
        choice.found = found;
        memory.choice = choice;
    } else if memory.stage == Stage::Choosing {
        // Nobody agreed to anything.
        return planned(desk, scene, None, say);
    }
    memory.stage = Stage::Copying;
    memory.save(&folder).map_err(disk)?;

    let media = read_pool(desk, scene)?;
    unseen(desk, scene, &mut memory, &media)?;
    compare_proxies(desk, scene, &media, &mut memory, say)?;
    let request = memory.request(&media, &memory.choice);
    let copied = desk
        .copy(scene, &request, &mut |progress| {
            say(Answer::Copying(progress))
        })
        .map_err(error)?;
    let ends: BTreeMap<String, End> = copied
        .into_iter()
        .map(|one| (one.path, one.result))
        .collect();
    let ready = ends
        .iter()
        .filter(|(_, end)| matches!(end, End::Ready { .. }));
    memory.copied.extend(ready.map(|(path, _)| path.clone()));
    memory.save(&folder).map_err(disk)?;

    let mut report = Report {
        files: ends
            .values()
            .filter(|end| matches!(end, End::Ready { .. } | End::Inside))
            .count(),
        made: media.made.clone(),
        duplicate: memory.duplicate.clone(),
        by_hand: all_by_hand(scene, &media, |path| {
            matches!(ends.get(path), Some(End::Ready { .. } | End::Inside))
        }),
        proxies_left: proxies_left(&media, |_, proxy| {
            matches!(ends.get(proxy), Some(End::Ready { .. } | End::Inside))
        }),
        ..Report::default()
    };
    for (path, end) in &ends {
        match end {
            End::Ready { .. } | End::Inside => {}
            End::Missing => report.missing.push(named(path, "missing")),
            End::Left { reason } if reason.may_pass() => {
                report.again.push(named(path, why(*reason)));
            }
            End::Left { reason } => report.left.push(named(path, why(*reason))),
        }
    }
    let orders = orders(&media, &memory, &ends);
    replace(desk, scene, &mut memory, &media, orders, &mut report, say)?;
    let is_here = |clip: &&Used| matches!(ends.get(&clip.path), Some(End::Inside));
    report.clips += media.clips.iter().filter(is_here).count();

    say(Answer::Saving);
    report.version = desk.keep_version(scene);
    memory.stage = if report.is_complete() {
        Stage::Finished
    } else {
        Stage::Partial
    };
    memory.report = Some(report.clone());
    memory.save(&folder).map_err(disk)?;
    Ok(Answer::Finished {
        report: Box::new(report),
    })
}

/// The clips to point at their copy: those that Banc could put back first.
fn orders(media: &Media, memory: &Memory, ends: &BTreeMap<String, End>) -> Vec<Replacement> {
    let mut orders: Vec<Replacement> = Vec::new();
    for clip in &media.clips {
        let Some(End::Ready { file, .. }) = ends.get(&clip.path) else {
            continue;
        };
        if by_hand(clip).is_some() {
            continue;
        }
        let proxy = clip.proxy.as_ref().map(|from| ProxySwap {
            from: from.clone(),
            to: match ends.get(from).filter(|_| memory.is_proven(clip, from)) {
                Some(End::Ready { file, .. }) => Some(file.clone()),
                Some(End::Inside) => Some(from.clone()),
                _ => None,
            },
        });
        // The proxy only waits for its turn: so does the clip.
        let waits = |from: &String| {
            let end = ends.get(from).filter(|_| memory.is_proven(clip, from));
            matches!(end, Some(End::Left { reason }) if reason.may_pass())
        };
        if clip.proxy.as_ref().is_some_and(waits) {
            continue;
        }
        orders.push(Replacement {
            id: clip.id.clone(),
            from: clip.path.clone(),
            to: file.clone(),
            proxy,
            offline: memory.choice.found.contains_key(&clip.path),
        });
    }
    orders.sort_by_key(|order| order.offline);
    orders
}

fn replace(
    desk: &mut dyn Desk,
    scene: &Scene,
    memory: &mut Memory,
    media: &Media,
    orders: Vec<Replacement>,
    report: &mut Report,
    say: &mut dyn FnMut(Answer),
) -> Result<(), Answer> {
    let folder = scene.folder();
    let version = resolve_version(desk)?;
    report.replace = consolidation::permission(&scene.settings, &version);
    let total = orders.len();
    if report.replace != Permission::On {
        report.waiting = total;
        return Ok(());
    }
    let names: BTreeMap<_, _> = media
        .clips
        .iter()
        .map(|clip| (&clip.id, &clip.name))
        .collect();
    let name = |order: &Replacement| names.get(&order.id).map_or("", |name| name.as_str());
    let mut rest = orders.as_slice();
    while !rest.is_empty() {
        say(Answer::Replacing {
            done: total - rest.len(),
            total,
        });
        // Those that Banc could not put back go in calls of their own.
        let offline = rest[0].offline;
        let same = rest.iter().take_while(|order| order.offline == offline);
        let (now, later) = rest.split_at(same.take(CLIPS_PER_CALL).count());
        // Written first: see `unseen`.
        memory.trying = now.iter().map(|order| order.id.clone()).collect();
        memory.save(&folder).map_err(|_| error("project_disk"))?;
        let order = Replace {
            library: team_library(),
            project: scene.project.clone(),
            clips: now.to_vec(),
        };
        let outcomes = match desk.bridge().replace(&order) {
            Ok(Replacing::Tried { outcomes }) => outcomes,
            Ok(Replacing::OtherLibrary | Replacing::OtherProject) => {
                memory.trying.clear();
                memory.save(&folder).map_err(|_| error("project_disk"))?;
                return Err(blocked("existing_closed"));
            }
            // Nothing was tried.
            Err(failure @ (BridgeError::Rendering | BridgeError::DialogOpen)) => {
                memory.trying.clear();
                memory.save(&folder).map_err(|_| error("project_disk"))?;
                return Err(failed(&failure));
            }
            // Perhaps done, perhaps not: they stay in `trying`.
            Err(failure) => return Err(failed(&failure)),
        };
        let mut stopped = None;
        for (order, outcome) in now.iter().zip(&outcomes) {
            match outcome {
                Swap::Replaced | Swap::Already => report.clips += 1,
                // The person changed it, during the copy.
                Swap::Changed => {}
                Swap::Attached => report.by_hand.push(Named {
                    name: name(order).to_owned(),
                    path: order.from.clone(),
                    reason: "attached".to_owned(),
                }),
                Swap::FileMissing => report.again.push(named(&order.from, "file_missing")),
                Swap::Refused => report.again.push(named(&order.from, "refused")),
                Swap::Undone | Swap::NotUndone | Swap::Unchecked => {
                    stopped = Some((*outcome, name(order).to_owned()));
                }
            }
        }
        // The stop first: cut in between, the next pass must know it.
        if let Some((why, clip)) = stopped {
            if !stop(scene, &version, why, &clip) {
                return Err(error("project_disk"));
            }
            memory.trying.clear();
            report.replace = Permission::Stopped;
            let untried = now.len().saturating_sub(outcomes.len());
            report.waiting = later.len() + untried + 1;
            return Ok(());
        }
        memory.trying.clear();
        memory.save(&folder).map_err(|_| error("project_disk"))?;
        // Each call tries one clip at least.
        let tried = outcomes.len().clamp(1, now.len());
        rest = &rest[tried..];
    }
    Ok(())
}

// --------------------------------------------------------------- on request

/// Where a project is, without Resolve.
pub fn known(project: &Path) -> Answer {
    match Memory::load(project) {
        Some(memory) => Answer::Known {
            stage: Some(memory.stage),
            file: memory.file,
            report: memory.report.map(Box::new),
        },
        None => Answer::Known {
            stage: None,
            file: String::new(),
            report: None,
        },
    }
}

/// The person said that what is left is fine.
pub fn close(project: &Path) -> Answer {
    let Some(mut memory) = Memory::load(project) else {
        return known(project);
    };
    if memory.stage == Stage::Partial {
        memory.stage = Stage::Finished;
        if memory.save(project).is_err() {
            return error("project_disk");
        }
    }
    known(project)
}

// ------------------------------------------------------------------ for real

impl Desk for versions::Workstation {
    fn bridge(&mut self) -> &mut dyn Bridge {
        self.bridge.as_mut()
    }

    fn plan(&mut self, at: &Scene, request: &Request) -> Result<Plan, String> {
        run(self, at, true, request, "plan", &mut |_| {})
    }

    fn copy(
        &mut self,
        at: &Scene,
        request: &Request,
        say: &mut dyn FnMut(Progress),
    ) -> Result<Vec<Copied>, String> {
        run(self, at, false, request, "files", say)
    }

    fn keep_version(&mut self, at: &Scene) -> bool {
        let step = versions::Step::Publish {
            comment: String::new(),
        };
        let answer = versions::answer(self, &at.volume, &at.name, step);
        // One that waits is on the disk, and goes with the next look.
        !matches!(answer, versions::Answer::Blocked { .. })
    }
}

/// Runs `banc-agent project existing`, and gives the field `wanted` of its
/// last line.
fn run<T: serde::de::DeserializeOwned>(
    station: &versions::Workstation,
    at: &Scene,
    look: bool,
    request: &Request,
    wanted: &str,
    say: &mut dyn FnMut(Progress),
) -> Result<T, String> {
    let input = serde_json::to_vec(request).map_err(|_| "internal".to_owned())?;
    let mut program = Command::new(&station.agent);
    program
        .arg("--socket")
        .arg(&station.socket)
        .args(["project", "existing"])
        .args(look.then_some("--look"))
        .arg("--volume")
        .arg(&at.volume)
        .args(["--", &at.name])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    banc_platform::process::without_console(&mut program);
    let mut child = program.spawn().map_err(|_| "agent_missing".to_owned())?;
    // The program reads all of it before it writes.
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&input);
    }
    let answer = match child.stdout.take() {
        Some(output) => read(BufReader::new(output), wanted, say),
        None => Err("internal".to_owned()),
    };
    let _ = child.wait();
    answer
}

fn read<T: serde::de::DeserializeOwned>(
    output: impl BufRead,
    wanted: &str,
    say: &mut dyn FnMut(Progress),
) -> Result<T, String> {
    for line in output.lines().map_while(Result::ok) {
        let Ok(mut line) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if let Some(code) = line["code"].as_str() {
            return Err(code.to_owned());
        }
        if let Ok(progress) = serde_json::from_value(line["progress"].take()) {
            say(progress);
        } else if !line[wanted].is_null() {
            let answer = serde_json::from_value(line[wanted].take());
            return answer.map_err(|_| "bad_request".to_owned());
        }
    }
    Err("agent_unreachable".to_owned())
}

#[cfg(test)]
#[path = "existing_tests.rs"]
mod tests;
