//! The clips on their proxies in the fake Resolve.

use std::path::Path;

use super::rushes::{is_on_proxy, Elsewhere, Media};
use super::{Project, ReplaceFault, World};
use crate::bridge::BridgeError;
use crate::links::{LinkOriginals, Linked, Linking, OnProxy};

/// What the timelines may show or play otherwise.
fn differs(world: &World, project: &Project, clip: &str, small: &Media, large: &Media) -> bool {
    let shape = |media: &Media| f64::from(media.width) / f64::from(media.height);
    let mut items = project.timelines.iter().flat_map(|one| &one.items);
    let is_used = items.any(|item| item.clip.as_deref() == Some(clip));
    let sounds = small.sound != 0 && large.sound != 0 && small.sound != large.sound;
    let resized = (small.width, small.height) != (large.width, large.height);
    let rule = project.settings.get("timelineInputResMismatchBehavior");
    let as_they_are = rule.is_some_and(|rule| rule == "centerCrop");
    let reshaped = (shape(small) / shape(large) - 1.0).abs() > 0.01;
    is_used && (sounds || resized && (reshaped || as_they_are || !world.framing.is_empty()))
}

impl World {
    pub(super) fn link_originals(&mut self, order: &LinkOriginals) -> Result<Linking, BridgeError> {
        match self.enter(&order.place)? {
            Ok(_) => {}
            Err(Elsewhere::Library) => return Ok(Linking::OtherLibrary),
            Err(Elsewhere::Project) => return Ok(Linking::OtherProject),
        }
        if order.quiet && self.selected.len() > 1 {
            return Ok(Linking::Selecting);
        }
        let (mut outcomes, mut graded) = (Vec::new(), Vec::new());
        for one in &order.clips {
            let outcome = self.link_original(one, order)?;
            outcomes.push(outcome);
            if outcome == Linked::Linked && self.graded && self.is_used(&one.id) {
                graded.push(one.id.clone());
            }
            if outcome.stops() {
                break;
            }
        }
        Ok(Linking::Tried { outcomes, graded })
    }

    fn is_used(&self, clip: &str) -> bool {
        let project = self.open_project();
        let mut items = project
            .into_iter()
            .flat_map(|one| &one.timelines)
            .flat_map(|one| &one.items);
        items.any(|item| item.clip.as_deref() == Some(clip))
    }

    fn link_original(
        &mut self,
        one: &OnProxy,
        order: &LinkOriginals,
    ) -> Result<Linked, BridgeError> {
        let world = self.clone();
        let Ok(project) = self.enter(&order.place)? else {
            return Ok(Linked::Unchecked);
        };
        let before = project.clone();
        let Some(clip) = project.root.find_mut(&one.id) else {
            return Ok(Linked::Changed);
        };
        let original = one.original.to_string_lossy().into_owned();
        let proxy = one.proxy.to_string_lossy().into_owned();
        if clip.path.as_ref() == Some(&original) {
            let is_linked = clip.proxy.is_some();
            return Ok(if is_linked {
                Linked::Already
            } else {
                Linked::Changed
            });
        }
        if clip.path.as_ref() != Some(&one.from) {
            return Ok(Linked::Changed);
        }
        if clip.proxy.is_some() || !clip.linked_audio.is_empty() {
            return Ok(Linked::Attached);
        }
        if ![&one.original, &one.proxy]
            .iter()
            .all(|file| file.is_file())
        {
            return Ok(Linked::FileMissing);
        }
        if world.bins_locked {
            return Ok(Linked::Refused);
        }
        let is_unread = |path: &Path| {
            let name = path.file_name().unwrap_or_default();
            world
                .unreadable
                .iter()
                .any(|one| Path::new(one) == Path::new(name))
        };
        let large = Media::read(&original).filter(|_| !is_unread(&one.original));
        let (Some(large), Some(small)) = (large, Media::read(&proxy)) else {
            return Ok(Linked::Unreadable);
        };
        if !small.is_like(&large) {
            return Ok(Linked::Different);
        }
        if !order.agreed && differs(&world, &before, &one.id, &small, &large) {
            return Ok(Linked::Doubt);
        }
        let only = world.fault_clip.as_ref().is_none_or(|clip| *clip == one.id);
        match world.replace_fault.filter(|_| only) {
            Some(ReplaceFault::Refuses) => return Ok(Linked::Refused),
            Some(ReplaceFault::Moves) if world.is_used(&one.id) => return Ok(Linked::Undone),
            Some(ReplaceFault::MovesForGood) if world.is_used(&one.id) => {
                let items = project.timelines.iter_mut().flat_map(|one| &mut one.items);
                for item in items.filter(|item| item.clip.as_ref() == Some(&one.id)) {
                    item.end += 1;
                }
                return Ok(Linked::NotUndone);
            }
            Some(ReplaceFault::LosesColor) if clip.color.take().is_some() => {
                return Ok(Linked::NotUndone);
            }
            _ => {}
        }
        clip.path = Some(original);
        clip.proxy = Some(proxy);
        Ok(Linked::Linked)
    }
}

impl Project {
    /// How many clips of a timeline are on their proxies.
    pub(super) fn on_proxies(&self, timeline: &str) -> Option<u32> {
        let timeline = self.timelines.iter().find(|one| one.name == timeline)?;
        let paths = self.sources_of(timeline).paths;
        u32::try_from(paths.iter().filter(|path| is_on_proxy(path)).count()).ok()
    }
}
