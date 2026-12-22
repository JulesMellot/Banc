//! A Resolve in memory, for the tests of everything that uses a [`Bridge`].
//!
//! It passes the same contract tests as the real script
//! (`tests/contract.rs`). A test arranges [`FakeBridge::world`] directly,
//! as a user would in Resolve.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::bridge::{
    self, Bridge, BridgeError, Clip, Database, DatabaseKind, Join, Joining, Observation,
    ResolveInfo, TrackKind, Watch, CLIPS_PER_CALL,
};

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
    /// The Media Pool.
    pub root: Bin,
    pub timelines: Vec<Timeline>,
    /// Identifier of the open timeline.
    pub current_timeline: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bin {
    pub name: String,
    pub clips: Vec<PoolClip>,
    pub bins: Vec<Bin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolClip {
    pub id: String,
    pub name: String,
    pub path: Option<String>,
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
            root: Bin::default(),
            timelines: Vec::new(),
            current_timeline: None,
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
        });
    }

    /// Every clip of this bin and of those it contains.
    fn all_clips(&self) -> Vec<&PoolClip> {
        let mut clips: Vec<_> = self.clips.iter().collect();
        for bin in &self.bins {
            clips.extend(bin.all_clips());
        }
        clips
    }
}

impl Project {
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
        world.answers()?;
        let mut observation = Observation {
            resolve: ResolveInfo {
                product: world.product.clone(),
                version: world.version.clone(),
            },
            database: world.database.clone(),
            project: None,
            project_withheld: false,
            clips: Vec::new(),
            more_clips: false,
            timeline: None,
        };
        let Some(project) = world.open_project() else {
            return Ok(observation);
        };
        if !world.database.is_shared() && !watch.local_projects {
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
        Ok(observation)
    }

    fn join(&mut self, wanted: &Database, how: Join) -> Result<Joining, BridgeError> {
        self.calls += 1;
        let world = &mut self.world;
        world.answers()?;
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
        if world.open_project().is_some() {
            if how == Join::WhenIdle {
                return Ok(Joining::ProjectOpen);
            }
            if world.unsaved {
                return Ok(Joining::ProjectNotSaved);
            }
        }
        world.current_project = None;
        if world.library_unreachable {
            return Ok(Joining::NotSelected);
        }
        std::mem::swap(&mut world.database, &mut world.other_databases[index]);
        Ok(Joining::Joined)
    }
}
