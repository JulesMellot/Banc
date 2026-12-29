//! The temporary projects of the render queue, in the fake Resolve.

use serde_json::Value;

use super::rushes::Elsewhere;
use super::{Job, Project, RenderFault, World};
use crate::bridge::BridgeError;
use crate::renders::{
    is_temporary, Contents, Look, Looked, NotRendered, Quitting, RemoveProject, Removing,
    RenderStart, StartRender,
};
use crate::settings::Key;

fn not_ours() -> BridgeError {
    BridgeError::Refused("this project is not Banc's".to_owned())
}

impl Project {
    fn files_to_render(&self, name: &str) -> Option<Vec<String>> {
        let mut named = self.timelines.iter().filter(|one| one.name == name);
        let (timeline, None) = (named.next()?, named.next()) else {
            return None;
        };
        let found = self.sources_of(timeline);
        let mut paths = found.paths;
        if !found.unopened.is_empty() {
            for clip in self.root.all_clips() {
                for path in clip.path.iter().chain(&clip.linked_audio) {
                    if !paths.contains(path) {
                        paths.push(path.clone());
                    }
                }
            }
        }
        Some(paths)
    }
}

impl World {
    pub(super) fn look_at_renders(&mut self, look: &Look) -> Result<Looked, BridgeError> {
        let presets = self.presets.keys().cloned().collect();
        let project = match self.enter(&look.place)? {
            Ok(project) => project,
            Err(Elsewhere::Library) => return Ok(Looked::OtherLibrary),
            Err(Elsewhere::Project) => return Ok(Looked::OtherProject),
        };
        let open = project.current_timeline.as_ref();
        let current = project.timelines.iter().find(|one| Some(&one.id) == open);
        Ok(Looked::Found(Contents {
            timelines: project.timelines.iter().map(|t| t.name.clone()).collect(),
            current: current.map(|one| one.name.clone()),
            presets,
            sources: look
                .timeline
                .as_ref()
                .and_then(|name| project.files_to_render(name)),
        }))
    }

    pub(super) fn start_render(&mut self, order: &StartRender) -> Result<RenderStart, BridgeError> {
        let refused = |reason| Ok(RenderStart::NotStarted { reason });
        self.answers()?;
        if self.rendering.is_some() {
            return refused(NotRendered::Rendering);
        }
        let (fault, unsaved) = (self.render_fault, self.unsaved);
        let preset = self.presets.get(&order.preset).cloned();
        let project = match self.enter(&order.place)? {
            Ok(project) => project,
            Err(Elsewhere::Library) => return Ok(RenderStart::OtherLibrary),
            Err(Elsewhere::Project) => return Ok(RenderStart::OtherProject),
        };
        if !is_temporary(&project.name) {
            return Err(not_ours());
        }
        if order.reload && project.locked {
            return refused(NotRendered::NotReloaded);
        }
        let mut named = project
            .timelines
            .iter()
            .filter(|one| one.name == order.timeline);
        let (Some(timeline), None) = (named.next(), named.next()) else {
            return refused(NotRendered::Timeline);
        };
        let Some(preset) = preset else {
            return refused(NotRendered::Preset);
        };
        if unsaved
            || matches!(
                fault,
                Some(RenderFault::Refused | RenderFault::SettingsLost)
            )
        {
            return refused(NotRendered::Refused);
        }
        let first = timeline.items.iter().find_map(|item| item.clip.as_ref());
        let clips = project.root.all_clips();
        let clip = clips.iter().find(|clip| Some(&clip.id) == first);
        let clip = clip.and_then(|clip| clip.path.clone()).unwrap_or_default();
        let mut settings: std::collections::BTreeMap<_, _> = match preset {
            Value::Object(settings) => settings.into_iter().collect(),
            _ => Default::default(),
        };
        let folder = order.folder.to_string_lossy();
        settings.insert(Key::RenderFolder.name().to_owned(), folder.into());
        settings.insert("CustomName".to_owned(), order.file.as_str().into());
        settings.insert("OutputFilename".to_owned(), "render_0001.mov".into());
        settings.insert("clip".to_owned(), clip.into());
        for side in ["FormatWidth", "FormatHeight"] {
            settings
                .entry(side.to_owned())
                .or_insert_with(|| 1080.into());
        }
        let id = format!("job-{}", project.render.jobs.len() + 1);
        let timeline = timeline.id.clone();
        project.hide_review();
        project.current_timeline = Some(timeline);
        project.render.jobs.push(Job {
            id: id.clone(),
            name: "Job".to_owned(),
            timeline: order.timeline.clone(),
            settings,
            ..Job::default()
        });
        self.rendering = Some(id.clone());
        self.jobs_refused = 0;
        self.page = "deliver".to_owned();
        Ok(RenderStart::Started { job: id })
    }

    pub(super) fn remove_project(
        &mut self,
        order: &RemoveProject,
    ) -> Result<Removing, BridgeError> {
        self.answers()?;
        if !is_temporary(&order.name) || order.name == crate::renders::TAG {
            return Err(not_ours());
        }
        let hidden = match self.library_is_told() {
            Err(BridgeError::Rendering) => true,
            other => other.map(|()| false)?,
        };
        if !hidden && !self.database.is(&order.library) {
            return Ok(Removing::OtherLibrary);
        }
        let open = self.open_project().filter(|one| one.name == order.name);
        let was_open = open.is_some();
        if hidden && !was_open {
            return Err(BridgeError::Rendering);
        }
        if let Some(open) = open {
            let by_name = order.id.is_none() && !hidden;
            if !by_name && order.id.as_ref() != Some(&open.id) {
                return Ok(Removing::Kept);
            }
            if !order.close {
                return Ok(Removing::Open);
            }
            self.rendering = None;
            if !self.database.is(&order.library) {
                return Ok(Removing::OtherLibrary);
            }
            self.current_project = None;
        }
        let named = |one: &Project| one.saved && one.name == order.name;
        match self.projects.iter().filter(|one| named(one)).count() {
            0 => return Ok(Removing::Absent),
            1 if !self.no_delete => {}
            _ => return Ok(Removing::Kept),
        }
        self.projects.retain(|one| !named(one));
        Ok(Removing::Removed { was_open })
    }

    pub(super) fn quit(&mut self) -> Result<Quitting, BridgeError> {
        if self.fault == Some(super::Fault::Closed) {
            return Ok(Quitting::Quitting);
        }
        match self.library_is_told() {
            // The project that renders is open.
            Ok(()) | Err(BridgeError::Rendering) => {}
            Err(error) => return Err(error),
        }
        if self.leave(false).is_some() {
            return Ok(Quitting::ProjectOpen);
        }
        self.current_project = None;
        self.fault = Some(super::Fault::Closed);
        Ok(Quitting::Quitting)
    }
}
