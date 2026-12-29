//! A Resolve in memory, for the tests of everything that uses a [`Bridge`].
//!
//! It passes the same contract tests as the real script
//! (`tests/contract.rs`). A test arranges [`FakeBridge::world`] directly,
//! as a user would in Resolve.

mod links;
mod media;
mod notes;
mod renders;
mod review;
mod rushes;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::bridge::{
    self, Bridge, BridgeError, Clip, Database, DatabaseKind, Export, Exported, Import, Imported,
    Join, Joining, Leave, Observation, Opening, Order, Replace, Replacement, Replacing,
    ResolveInfo, SettingOutcome, SettingResult, Settled, Setup, Sourced, Sources, Swap, Target,
    TimelineSources, TrackKind, Watch, CLIPS_PER_CALL, RENDERS_PER_CALL,
};
use crate::links::{LinkOriginals, Linking};
use crate::media::{Compare, Comparing, Pool};
use crate::notes::{Noting, PlaceNotes};
use crate::renders::{Look, Looked, Quitting, RemoveProject, Removing, RenderStart, StartRender};
use crate::review::{AddReview, Adding, Clearing, RemoveReview, ReviewLook};
use crate::rushes::{
    AttachProxies, Attaching, FollowProxy, Following, ImportRushes, Importing, Listed, Place,
    StartProxy, Starting, SweepProxy, Sweeping,
};
use crate::settings::{self, Key, Setting};

pub use review::{Mark, Montage, ReviewFault, VideoTrack};
pub use rushes::{Job, Media, Render, RenderFault};

/// The time limit the fake says it reached, without waiting.
pub const FAKE_LIMIT: Duration = Duration::from_secs(1);

/// Everything the fake Resolve holds. The simulated scripting module of
/// `resolve-scripts/simulated` reads the same data as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct World {
    pub product: String,
    pub version: String,
    pub database: Database,
    /// The other libraries declared in Resolve.
    pub other_databases: Vec<Database>,
    /// Resolve does not connect to the library asked for.
    pub library_unreachable: bool,
    /// Resolve does not save the open project.
    pub unsaved: bool,
    pub fault: Option<Fault>,
    pub projects: Vec<Project>,
    /// Identifier of the open project.
    pub current_project: Option<String>,
    /// Identifiers of the projects opened by name, in order.
    pub opened: Vec<String>,
    /// Names of the settings that Resolve does not change.
    pub fixed_settings: Vec<String>,
    /// Resolve does not write, or does not read, `.drp` files.
    pub no_export: bool,
    pub no_import: bool,
    /// What goes wrong when a clip gets another file.
    #[serde(default)]
    pub replace_fault: Option<ReplaceFault>,
    /// The only clip that it is about.
    #[serde(default)]
    pub fault_clip: Option<String>,
    /// This version of Resolve has no `LinkFullResolutionMedia`.
    #[serde(default)]
    pub no_full_link: bool,
    /// What a person set in the inspector of every item, as `CropLeft`.
    #[serde(default)]
    pub framing: BTreeMap<String, i32>,
    /// Every item has a grade.
    #[serde(default)]
    pub graded: bool,
    /// A colleague holds the bins: nothing can be added.
    pub bins_locked: bool,
    /// Names of the media that Resolve does not read.
    pub unreadable: Vec<String>,
    /// Names of metadata that this version of Resolve refuses.
    #[serde(default)]
    pub unknown_metadata: Vec<String>,
    /// Identifiers of the clips selected in the Media Pool.
    #[serde(default)]
    pub selected: Vec<String>,
    /// An import stops after so many files, as if its time was over.
    #[serde(default)]
    pub files_per_call: Option<usize>,
    /// `edit`, `deliver`.
    pub page: String,
    /// Identifier of the job being rendered. Meanwhile Resolve does not say
    /// which library is open, and changes nothing.
    pub rendering: Option<String>,
    /// A dialog waits for a person. It hides the library as a render does,
    /// and nothing can be changed before the answer.
    #[serde(default)]
    pub dialog: bool,
    /// Looks at the render until a stop is over. The fake stops at once.
    #[serde(default)]
    pub stopping: u32,
    /// How many times Resolve still gives no job when one is added.
    #[serde(default)]
    pub jobs_refused: u32,
    pub render_fault: Option<RenderFault>,
    /// What goes wrong when a review is shown.
    #[serde(default)]
    pub review_fault: Option<ReviewFault>,
    /// The render presets of the person.
    pub presets: BTreeMap<String, serde_json::Value>,
    /// This version of Resolve has no list of the render jobs.
    #[serde(default)]
    pub no_render_list: bool,
    /// Resolve deletes no project.
    #[serde(default)]
    pub no_delete: bool,
    /// The bytes of every export, in place of the project itself.
    #[serde(default)]
    pub drp: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplaceFault {
    /// Resolve does nothing.
    Refuses,
    /// The items of the clip get longer, until it is back on its file.
    Moves,
    /// They get longer each time.
    MovesForGood,
    /// The clip loses the color that a person gave to it.
    LosesColor,
}

/// Why this Resolve does not answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    Closed,
    ScriptingDisabled,
    PythonMissing,
    Refuses,
    Hangs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    /// Folder of the project manager, empty for the first level.
    pub folder: String,
    /// False for the project without a name that Resolve starts with.
    pub saved: bool,
    /// Resolve does not open it.
    pub locked: bool,
    /// Open on another workstation, without collaboration: Resolve shows a
    /// dialog, and the call never returns.
    #[serde(default)]
    pub in_use: bool,
    pub settings: BTreeMap<String, String>,
    /// The Media Pool.
    pub root: Bin,
    pub timelines: Vec<Timeline>,
    /// Identifier of the open timeline.
    pub current_timeline: Option<String>,
    /// Name of the bin that is shown, empty for the first level.
    #[serde(default)]
    pub current_bin: String,
    #[serde(default)]
    pub render: Render,
    /// What a timeline has besides its items, by its identifier. Nothing is
    /// said of most of them.
    #[serde(default)]
    pub montages: BTreeMap<String, Montage>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bin {
    pub name: String,
    pub clips: Vec<PoolClip>,
    pub bins: Vec<Bin>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PoolClip {
    pub id: String,
    pub name: String,
    pub path: Option<String>,
    /// Sound files synchronized with it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub linked_audio: Vec<String>,
    /// Identifier of the timeline it stands for. A compound clip has neither
    /// this nor a path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<String>,
    /// What Resolve read in its file before the file went away: some of the
    /// fields of [`Media`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remembered: Option<serde_json::Value>,
    /// Typed by a person, or written by Banc.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timeline {
    pub id: String,
    pub name: String,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub track: TrackKind,
    pub track_index: u32,
    pub start: i64,
    pub end: i64,
    pub source_start: Option<i64>,
    pub source_end: Option<i64>,
    /// Identifier of a clip of the Media Pool.
    pub clip: Option<String>,
}

impl Default for World {
    /// Resolve Studio, connected to a shared database, without a project.
    fn default() -> Self {
        Self {
            product: "DaVinci Resolve Studio".to_owned(),
            version: "21.1.0.14".to_owned(),
            database: Database {
                kind: DatabaseKind::PostgreSql,
                name: "banc".to_owned(),
                address: Some("127.0.0.2".to_owned()),
            },
            other_databases: Vec::new(),
            library_unreachable: false,
            unsaved: false,
            fault: None,
            projects: Vec::new(),
            current_project: None,
            opened: Vec::new(),
            fixed_settings: Vec::new(),
            no_export: false,
            no_import: false,
            replace_fault: None,
            fault_clip: None,
            no_full_link: false,
            framing: BTreeMap::new(),
            graded: false,
            bins_locked: false,
            unreadable: Vec::new(),
            unknown_metadata: Vec::new(),
            selected: Vec::new(),
            files_per_call: None,
            page: "edit".to_owned(),
            rendering: None,
            dialog: false,
            stopping: 0,
            jobs_refused: 0,
            render_fault: None,
            review_fault: None,
            presets: BTreeMap::new(),
            no_render_list: false,
            no_delete: false,
            drp: None,
        }
    }
}

impl World {
    /// Adds an empty project and opens it.
    pub fn open_new(&mut self, id: &str, name: &str) -> &mut Project {
        self.current_project = Some(id.to_owned());
        self.projects.push(Project {
            id: id.to_owned(),
            name: name.to_owned(),
            folder: String::new(),
            saved: true,
            locked: false,
            in_use: false,
            settings: BTreeMap::new(),
            root: Bin::default(),
            timelines: Vec::new(),
            current_timeline: None,
            current_bin: String::new(),
            render: Render::default(),
            montages: BTreeMap::new(),
        });
        let last = self.projects.len() - 1;
        &mut self.projects[last]
    }

    /// Fails like the real Resolve would.
    fn answers(&self) -> Result<(), BridgeError> {
        Err(match self.fault {
            None => return Ok(()),
            Some(Fault::Closed) => BridgeError::ResolveClosed,
            Some(Fault::ScriptingDisabled) => BridgeError::ScriptingDisabled,
            Some(Fault::PythonMissing) => BridgeError::PythonMissing("none found".to_owned()),
            Some(Fault::Refuses) => BridgeError::Refused("fake".to_owned()),
            Some(Fault::Hangs) => BridgeError::TimedOut(FAKE_LIMIT),
        })
    }

    /// Like `answers`, for what needs to know which library is open.
    fn library_is_told(&self) -> Result<(), BridgeError> {
        self.answers()?;
        match self.rendering {
            Some(_) if self.open_project().is_some() => Err(BridgeError::Rendering),
            None if !self.dialog => Ok(()),
            // A render needs a project: without one, nothing explains the silence.
            _ => Err(BridgeError::DialogOpen),
        }
    }

    fn saved_as(&self, name: &str) -> Option<&Project> {
        self.projects.iter().find(|p| p.saved && p.name == name)
    }

    fn load(&mut self, id: &str) -> Result<(), BridgeError> {
        if self.projects.iter().any(|one| one.id == id && one.in_use) {
            self.dialog = true;
            return Err(BridgeError::TimedOut(FAKE_LIMIT));
        }
        self.opened.push(id.to_owned());
        self.current_project = Some(id.to_owned());
        Ok(())
    }

    /// Opens the projects one after the other, those with the name first,
    /// until the right one.
    fn search(&mut self, id: &str, name: &str) -> Result<Opening, BridgeError> {
        let mut searched = false;
        for same_name in [true, false] {
            let mut refused = false;
            for project in self.projects.clone() {
                if !project.saved || (project.name == name) != same_name {
                    continue;
                }
                if project.locked {
                    refused |= same_name;
                    continue;
                }
                self.load(&project.id)?;
                searched = true;
                if project.id == id {
                    let project = project.describe();
                    let created = false;
                    return Ok(Opening::Opened { project, created });
                }
            }
            if refused {
                self.leave_searched(searched);
                return Ok(Opening::NotLoaded);
            }
        }
        self.leave_searched(searched);
        Ok(Opening::NotFound)
    }

    /// The search closes the last project it opened.
    fn leave_searched(&mut self, searched: bool) {
        if searched {
            self.current_project = None;
        }
    }

    /// Leaves the open project if `agreed` or if there is nothing in it.
    /// Otherwise returns the answer to give.
    fn leave(&mut self, agreed: bool) -> Option<Left> {
        let unsaved = self.unsaved;
        if let Some(project) = self.open_project() {
            if project.saved || !project.is_blank() {
                if !agreed {
                    return Some(Left::Open);
                }
                if unsaved || !project.saved {
                    return Some(Left::NotSaved);
                }
            }
        }
        None
    }

    fn open_project(&self) -> Option<&Project> {
        let id = self.current_project.as_ref()?;
        self.projects.iter().find(|project| project.id == *id)
    }
}

impl Bin {
    pub fn add_clip(&mut self, id: &str, name: &str, path: Option<&str>) {
        self.clips.push(PoolClip {
            id: id.to_owned(),
            name: name.to_owned(),
            path: path.map(str::to_owned),
            ..PoolClip::default()
        });
    }

    fn find_mut(&mut self, id: &str) -> Option<&mut PoolClip> {
        let here = self.clips.iter_mut().find(|clip| clip.id == id);
        here.or_else(|| self.bins.iter_mut().find_map(|bin| bin.find_mut(id)))
    }

    /// Every clip of this bin and of those it contains.
    pub fn all_clips(&self) -> Vec<&PoolClip> {
        let mut clips: Vec<_> = self.clips.iter().collect();
        for bin in &self.bins {
            clips.extend(bin.all_clips());
        }
        clips
    }
}

/// Why the open project stays open.
enum Left {
    Open,
    NotSaved,
}

impl Project {
    fn is_blank(&self) -> bool {
        self.timelines.is_empty() && self.root.all_clips().is_empty()
    }

    fn describe(&self) -> bridge::Project {
        bridge::Project {
            id: self.id.clone(),
            name: self.name.clone(),
        }
    }

    fn apply(&mut self, setting: &Setting, fixed: &[String], keep: &[Key]) -> SettingResult {
        let key = setting.key;
        let name = key.name();
        let found = self.settings.get(name);
        let foreign = found.is_some_and(|found| settings::is_foreign(found, &setting.value));
        let outcome = if keep.contains(&key) && foreign {
            SettingOutcome::Kept
        } else if fixed.iter().any(|one| one == name) {
            // A setting that cannot change may have the right value.
            match found {
                Some(found) if settings::same(found, &setting.value) => SettingOutcome::Applied,
                _ => SettingOutcome::Refused,
            }
        } else {
            // The right value, written otherwise, is not written again.
            let right = found.is_some_and(|found| settings::same(found, &setting.value));
            if key == Key::RenderFolder || !right {
                self.settings.insert(name.to_owned(), setting.value.clone());
            }
            if key == Key::RenderFolder {
                SettingOutcome::Accepted
            } else {
                SettingOutcome::Applied
            }
        };
        SettingResult { key, outcome }
    }

    fn new_clips(&self, index: &bridge::ClipIndex) -> (Vec<Clip>, bool) {
        let mut clips: Vec<_> = self
            .root
            .all_clips()
            .into_iter()
            .filter(|clip| !index.holds(&self.id, &clip.id))
            .map(|clip| Clip {
                id: clip.id.clone(),
                name: clip.name.clone(),
                path: clip.path.clone(),
            })
            .collect();
        let more = clips.len() > CLIPS_PER_CALL;
        clips.truncate(CLIPS_PER_CALL);
        (clips, more)
    }

    fn render_queue(&self, finished: &BTreeSet<String>, rendering: bool) -> bridge::Renders {
        let jobs = &self.render.jobs;
        let text = |job: &Job, name: &str| Some(job.settings.get(name)?.as_str()?.to_owned());
        let queue = jobs.iter().map(|job| job.id.clone()).collect();
        let mut jobs: Vec<_> = jobs
            .iter()
            .filter(|job| !finished.contains(&job.id))
            .map(|job| bridge::RenderJob {
                id: job.id.clone(),
                timeline: job.timeline.clone(),
                path: text(job, Key::RenderFolder.name())
                    .zip(text(job, "OutputFilename"))
                    .map(|(folder, file)| {
                        let path = std::path::Path::new(&folder).join(file);
                        path.to_string_lossy().into_owned()
                    }),
                percent: (!job.silent).then_some(job.percent),
                failed: job.failed,
                took_ms: job.took_ms,
                on_proxies: None,
            })
            .collect();
        jobs.drain(..jobs.len().saturating_sub(RENDERS_PER_CALL));
        bridge::Renders {
            rendering,
            queue,
            jobs,
        }
    }

    fn sources(&self) -> Option<TimelineSources> {
        let find = |id: &String| self.timelines.iter().find(|one| one.id == *id);
        Some(self.sources_of(find(self.current_timeline.as_ref()?)?))
    }

    fn sources_of(&self, first: &Timeline) -> TimelineSources {
        let find = |id: &String| self.timelines.iter().find(|one| one.id == *id);
        let clips = self.root.all_clips();
        let mut found = TimelineSources {
            name: first.name.clone(),
            paths: Vec::new(),
            generated: 0,
            unopened: Vec::new(),
        };
        let mut seen = BTreeSet::new();
        let mut waiting = vec![first];
        while let Some(timeline) = waiting.pop() {
            for item in &timeline.items {
                let clip = clips
                    .iter()
                    .find(|clip| Some(&clip.id) == item.clip.as_ref());
                let Some(clip) = clip else {
                    found.generated += 1;
                    continue;
                };
                if !seen.insert(&clip.id) || review::picture(clip).is_some() {
                    continue;
                }
                for path in clip.path.iter().chain(&clip.linked_audio) {
                    if !found.paths.contains(path) {
                        found.paths.push(path.clone());
                    }
                }
                match clip.timeline.as_ref().and_then(find) {
                    _ if clip.path.is_some() => {}
                    Some(nested) => waiting.push(nested),
                    None => found.unopened.push(clip.name.clone()),
                }
            }
        }
        found
    }

    fn replace(&mut self, order: &Replacement, fault: Option<ReplaceFault>) -> Swap {
        let is_file = |path: &str| std::path::Path::new(path).is_file();
        let Some(clip) = self.root.find_mut(&order.id) else {
            return Swap::Changed;
        };
        if clip.path.as_ref() == Some(&order.to) {
            return Swap::Already;
        }
        if clip.path.as_ref() != Some(&order.from) {
            return Swap::Changed;
        }
        let known = order.proxy.as_ref().filter(|_| clip.proxy.is_some());
        if clip.proxy.as_ref() != known.map(|proxy| &proxy.from) || !clip.linked_audio.is_empty() {
            return Swap::Attached;
        }
        let proxy = known.and_then(|proxy| proxy.to.clone());
        let there = |file: &Option<String>| file.as_ref().is_none_or(|file| is_file(file));
        if !(order.offline || is_file(&order.from)) || !is_file(&order.to) || !there(&proxy) {
            return Swap::FileMissing;
        }
        let used = self.timelines.iter_mut().flat_map(|one| &mut one.items);
        let mut used = used.filter(|item| item.clip.as_ref() == Some(&order.id));
        match fault {
            Some(ReplaceFault::Refuses) => return Swap::Refused,
            Some(ReplaceFault::Moves) if used.next().is_some() => return Swap::Undone,
            Some(ReplaceFault::MovesForGood) => {
                let mut moved = false;
                for item in used {
                    // Once each way.
                    item.end += 2;
                    moved = true;
                }
                if moved {
                    return Swap::NotUndone;
                }
            }
            Some(ReplaceFault::LosesColor) if clip.color.take().is_some() => {
                return Swap::NotUndone;
            }
            _ => {}
        }
        clip.path = Some(order.to.clone());
        clip.proxy = proxy;
        Swap::Replaced
    }

    fn open_timeline(&self) -> Option<bridge::Timeline> {
        let id = self.current_timeline.as_ref()?;
        let timeline = self.timelines.iter().find(|one| one.id == *id)?;
        let mut items: Vec<_> = timeline.items.iter().collect();
        items.sort_by_key(|item| (item.track == TrackKind::Audio, item.track_index, item.start));
        let clips = self.root.all_clips();
        Some(bridge::Timeline {
            id: timeline.id.clone(),
            name: timeline.name.clone(),
            items: items
                .into_iter()
                .map(|item| bridge::TimelineItem {
                    track: item.track,
                    track_index: item.track_index,
                    start: item.start,
                    end: item.end,
                    source_start: item.source_start,
                    source_end: item.source_end,
                    clip: item.clip.clone(),
                    path: clips
                        .iter()
                        .find(|clip| Some(&clip.id) == item.clip.as_ref())
                        .and_then(|clip| clip.path.clone()),
                })
                .collect(),
        })
    }
}

#[derive(Debug, Default)]
pub struct FakeBridge {
    pub world: World,
    /// Calls received. The real bridge starts at least one process for each.
    pub calls: usize,
}

impl Bridge for FakeBridge {
    fn observe(&mut self, watch: &Watch<'_>) -> Result<Observation, BridgeError> {
        self.calls += 1;
        let world = &self.world;
        let hidden = match world.library_is_told() {
            Err(BridgeError::Rendering) => true,
            other => other.map(|()| false)?,
        };
        let mut observation = Observation {
            resolve: ResolveInfo {
                product: world.product.clone(),
                version: world.version.clone(),
            },
            database: (!hidden).then(|| world.database.clone()),
            project: None,
            project_withheld: false,
            clips: Vec::new(),
            more_clips: false,
            timeline: None,
            renders: None,
            review_shown: None,
        };
        let Some(project) = world.open_project() else {
            return Ok(observation);
        };
        let known = if hidden {
            watch.team_project == Some(project.id.as_str())
        } else {
            world.database.is_shared()
        };
        if !known && !watch.local_projects {
            observation.project_withheld = true;
            return Ok(observation);
        }
        observation.project = Some(bridge::Project {
            id: project.id.clone(),
            name: project.name.clone(),
        });
        if let Some(index) = watch.clips {
            (observation.clips, observation.more_clips) = project.new_clips(index);
        }
        if watch.timeline {
            observation.timeline = project.open_timeline();
        }
        if watch.renders.is_some() {
            observation.review_shown = project.review_shown();
        }
        if let Some(finished) = watch.renders.filter(|_| !world.no_render_list) {
            let mut queue = project.render_queue(finished, world.rendering.is_some());
            for job in &mut queue.jobs {
                let new = watch.counted.is_some_and(|known| !known.contains(&job.id));
                if new && job.percent.is_some_and(|percent| percent > 0) {
                    job.on_proxies = project.on_proxies(&job.timeline);
                }
            }
            observation.renders = Some(queue);
        }
        Ok(observation)
    }

    fn join(&mut self, wanted: &Database, how: Join) -> Result<Joining, BridgeError> {
        self.calls += 1;
        let world = &mut self.world;
        world.library_is_told()?;
        if world.database.is(wanted) {
            return Ok(Joining::Joined);
        }
        let others = &world.other_databases;
        let Some(index) = others.iter().position(|one| one.is(wanted)) else {
            let mut all = others.iter().chain([&world.database]);
            return Ok(if all.any(|one| one.may_be(wanted)) {
                Joining::Unrecognized
            } else {
                Joining::NotDeclared
            });
        };
        if how == Join::Look {
            return Ok(Joining::NotSelected);
        }
        match world.leave(how == Join::CloseProject) {
            Some(Left::Open) => return Ok(Joining::ProjectOpen),
            Some(Left::NotSaved) => return Ok(Joining::ProjectNotSaved),
            None => {}
        }
        world.current_project = None;
        if world.library_unreachable {
            return Ok(Joining::NotSelected);
        }
        std::mem::swap(&mut world.database, &mut world.other_databases[index]);
        Ok(Joining::Joined)
    }

    fn open(&mut self, order: &Order) -> Result<Opening, BridgeError> {
        self.calls += 1;
        let world = &mut self.world;
        world.library_is_told()?;
        if !world.database.is(&order.library) {
            return Ok(Opening::OtherLibrary);
        }
        let mut agreed = order.leave == Leave::Agreed;
        if let Some(open) = world.open_project() {
            let wanted = match &order.target {
                Target::Known { id, .. } => open.id == *id,
                Target::New { name } => open.saved && open.name == *name,
            };
            if wanted {
                let project = open.describe();
                let created = false;
                return Ok(Opening::Opened { project, created });
            }
            agreed |= matches!(&order.leave, Leave::Only { id } if *id == open.id);
        }
        match world.leave(agreed) {
            Some(Left::Open) => return Ok(Opening::ProjectOpen),
            Some(Left::NotSaved) => return Ok(Opening::ProjectNotSaved),
            None => {}
        }
        let name = match &order.target {
            Target::Known { id, name } => return world.search(id, name),
            Target::New { name } => name,
        };
        if let Some(project) = world.saved_as(name) {
            if project.locked {
                return Ok(Opening::NotLoaded);
            }
            let project = project.describe();
            world.load(&project.id)?;
            let created = false;
            return Ok(Opening::Opened { project, created });
        }
        let id = format!("new-{}", world.projects.len() + 1);
        let project = world.open_new(&id, name).describe();
        let created = true;
        Ok(Opening::Opened { project, created })
    }

    fn set_up(&mut self, setup: &Setup) -> Result<Settled, BridgeError> {
        self.calls += 1;
        let world = &mut self.world;
        world.library_is_told()?;
        let open = world.current_project.as_ref() == Some(&setup.project);
        if !open || !world.database.is(&setup.library) {
            return Ok(Settled::OtherProject);
        }
        let taken = world.saved_as(&setup.name).is_some();
        let fixed = world.fixed_settings.clone();
        let mut projects = world.projects.iter_mut();
        let Some(project) = projects.find(|one| one.id == setup.project) else {
            return Ok(Settled::OtherProject);
        };
        let provisional = project.name == setup.provisional;
        let new = provisional && project.is_blank();
        let first = if new { &setup.first[..] } else { &[] };
        let settings = first
            .iter()
            .chain(&setup.always)
            .map(|setting| project.apply(setting, &fixed, &setup.keep))
            .collect();
        if (new || provisional && setup.imported) && !taken {
            project.name.clone_from(&setup.name);
        }
        let name = project.name.clone();
        Ok(Settled::Done { name, settings })
    }

    /// The file is the project as JSON, as in the simulated module.
    fn export(&mut self, export: &Export) -> Result<Exported, BridgeError> {
        self.calls += 1;
        let world = &self.world;
        world.library_is_told()?;
        if !world.database.is(&export.library) {
            return Ok(Exported::OtherLibrary);
        }
        let project = match world.open_project() {
            Some(open) if open.id == export.project => {
                if export.save && world.unsaved {
                    return Ok(Exported::NotSaved);
                }
                open
            }
            Some(open) if open.name == export.name => return Ok(Exported::NotFound),
            _ => match world.saved_as(&export.name) {
                Some(project) => project,
                None => return Ok(Exported::NotFound),
            },
        };
        let named = |one: &&Project| one.saved && one.name == project.name;
        if world.projects.iter().filter(named).count() != 1 {
            return Ok(Exported::NotFound);
        }
        let failed = |error: String| BridgeError::Failed(error);
        if world.no_export {
            return Ok(Exported::NotExported);
        }
        let json = serde_json::to_vec(project).map_err(|e| failed(e.to_string()))?;
        std::fs::write(&export.file, world.drp.as_ref().unwrap_or(&json))
            .map_err(|e| failed(e.to_string()))?;
        let name = project.name.clone();
        Ok(Exported::Exported { name })
    }

    fn import(&mut self, import: &Import) -> Result<Imported, BridgeError> {
        self.calls += 1;
        let world = &mut self.world;
        world.library_is_told()?;
        if !world.database.is(&import.library) {
            return Ok(Imported::OtherLibrary);
        }
        let mut names = import.names.iter();
        let Some(name) = names.find(|name| world.saved_as(name).is_none()) else {
            return Ok(Imported::NoName);
        };
        let project = std::fs::read(&import.file)
            .ok()
            .and_then(|json| serde_json::from_slice::<Project>(&json).ok());
        let Some(mut project) = project.filter(|_| !world.no_import) else {
            return Ok(Imported::NotImported);
        };
        project.id = format!("new-{}", world.projects.len() + 1);
        project.name.clone_from(name);
        project.folder = String::new();
        world.projects.push(project);
        Ok(Imported::Imported { name: name.clone() })
    }

    fn sources(&mut self, wanted: &Sources) -> Result<Sourced, BridgeError> {
        self.calls += 1;
        let world = &self.world;
        world.library_is_told()?;
        if !world.database.is(&wanted.library) {
            return Ok(Sourced::OtherLibrary);
        }
        Ok(match world.open_project() {
            Some(open) if open.id == wanted.project => open
                .sources()
                .map_or(Sourced::NoTimeline, Sourced::Timeline),
            _ => Sourced::OtherProject,
        })
    }

    fn replace(&mut self, order: &Replace) -> Result<Replacing, BridgeError> {
        self.calls += 1;
        let world = &mut self.world;
        world.library_is_told()?;
        if !world.database.is(&order.library) {
            return Ok(Replacing::OtherLibrary);
        }
        let (fault, only) = (world.replace_fault, world.fault_clip.clone());
        let open = world.current_project.as_ref() == Some(&order.project);
        let mut projects = world.projects.iter_mut();
        let Some(project) = projects.find(|one| open && one.id == order.project) else {
            return Ok(Replacing::OtherProject);
        };
        let mut outcomes = Vec::new();
        for clip in &order.clips {
            let about = only.as_ref().is_none_or(|only| *only == clip.id);
            let outcome = project.replace(clip, fault.filter(|_| about));
            outcomes.push(outcome);
            if matches!(outcome, Swap::Undone | Swap::NotUndone) {
                break;
            }
        }
        Ok(Replacing::Tried { outcomes })
    }

    fn import_rushes(&mut self, order: &ImportRushes) -> Result<Importing, BridgeError> {
        self.calls += 1;
        self.world.import_rushes(order)
    }

    fn rushes(&mut self, place: &Place) -> Result<Listed, BridgeError> {
        self.calls += 1;
        self.world.rushes(place)
    }

    fn start_proxy(&mut self, order: &StartProxy) -> Result<Starting, BridgeError> {
        self.calls += 1;
        self.world.start_proxy(order)
    }

    fn follow_proxy(&mut self, job: &FollowProxy) -> Result<Following, BridgeError> {
        self.calls += 1;
        self.world.follow_proxy(job)
    }

    fn sweep_proxy(&mut self, order: &SweepProxy) -> Result<Sweeping, BridgeError> {
        self.calls += 1;
        self.world.sweep_proxy(order)
    }

    fn attach_proxies(&mut self, order: &AttachProxies) -> Result<Attaching, BridgeError> {
        self.calls += 1;
        self.world.attach_proxies(order)
    }

    fn link_originals(&mut self, order: &LinkOriginals) -> Result<Linking, BridgeError> {
        self.calls += 1;
        self.world.link_originals(order)
    }

    fn place_notes(&mut self, order: &PlaceNotes) -> Result<Noting, BridgeError> {
        self.calls += 1;
        self.world.place_notes(order)
    }

    fn media(&mut self, place: &Place) -> Result<Pool, BridgeError> {
        self.calls += 1;
        self.world.media(place)
    }

    fn compare(&mut self, order: &Compare) -> Result<Comparing, BridgeError> {
        self.calls += 1;
        self.world.compare(order)
    }

    fn look_at_renders(&mut self, look: &Look) -> Result<Looked, BridgeError> {
        self.calls += 1;
        self.world.look_at_renders(look)
    }

    fn start_render(&mut self, order: &StartRender) -> Result<RenderStart, BridgeError> {
        self.calls += 1;
        self.world.start_render(order)
    }

    fn remove_project(&mut self, order: &RemoveProject) -> Result<Removing, BridgeError> {
        self.calls += 1;
        self.world.remove_project(order)
    }

    fn quit(&mut self) -> Result<Quitting, BridgeError> {
        self.calls += 1;
        self.world.quit()
    }

    fn look_at_review(&mut self, place: &Place) -> Result<ReviewLook, BridgeError> {
        self.calls += 1;
        self.world.look_at_review(place)
    }

    fn add_review(&mut self, order: &AddReview) -> Result<Adding, BridgeError> {
        self.calls += 1;
        self.world.add_review(order)
    }

    fn remove_review(&mut self, order: &RemoveReview) -> Result<Clearing, BridgeError> {
        self.calls += 1;
        self.world.remove_review(order)
    }
}
