//! The Media Pool of the fake Resolve, read as a whole.

use std::path::Path;

use serde_json::{json, Value};

use super::rushes::Elsewhere;
use super::{PoolClip, World};
use crate::bridge::BridgeError;
use crate::media::{Candidate, Compare, Comparing, Likeness, Media, Pool, Used};
use crate::rushes::Place;

/// What Resolve reads in a file, or remembers of it. `None`: nothing at all.
fn read(path: &str, remembered: Option<&Value>) -> Option<Value> {
    let Ok(content) = std::fs::read(path) else {
        return remembered.cloned();
    };
    // Any other file of the tests is a sound without a length.
    Some(serde_json::from_slice(&content).unwrap_or(json!({ "fps": 24.0, "start": "00:00:00:00" })))
}

fn compare(clip: &PoolClip, candidate: &Candidate) -> Likeness {
    let clip_path = clip.path.as_deref().unwrap_or_default();
    let first = read(clip_path, clip.remembered.as_ref()).unwrap_or(json!({}));
    let Some(second) = read(&candidate.file.to_string_lossy(), None) else {
        return Likeness::Unreadable;
    };
    let mut signs = vec!["frames", "fps", "start"];
    if candidate.exact {
        signs.extend(["width", "height"]);
    }
    let known = |value: &Value| !value.is_null() && value != &json!(0);
    let mut answer = Likeness::Same;
    for sign in signs {
        let (one, other) = (&first[sign], &second[sign]);
        if !known(one) || !known(other) {
            answer = Likeness::Unknown;
        } else if one != other {
            return Likeness::Different;
        }
    }
    answer
}

impl World {
    pub(super) fn media(&mut self, place: &Place) -> Result<Pool, BridgeError> {
        let project = match self.enter(place)? {
            Ok(project) => project,
            Err(Elsewhere::Library) => return Ok(Pool::OtherLibrary),
            Err(Elsewhere::Project) => return Ok(Pool::OtherProject),
        };
        let mut found = Media {
            timelines: project.timelines.len(),
            ..Media::default()
        };
        for clip in project.root.all_clips() {
            match &clip.path {
                Some(path) => found.clips.push(Used {
                    id: clip.id.clone(),
                    name: clip.name.clone(),
                    path: path.clone(),
                    proxy: clip.proxy.clone(),
                    sounds: clip.linked_audio.clone(),
                }),
                None if clip.timeline.is_none() => found.made.push(clip.name.clone()),
                None => {}
            }
        }
        Ok(Pool::Listed(found))
    }

    pub(super) fn compare(&mut self, order: &Compare) -> Result<Comparing, BridgeError> {
        let (locked, unreadable) = (self.bins_locked, self.unreadable.clone());
        let project = match self.enter(&order.place)? {
            Ok(project) => project,
            Err(Elsewhere::Library) => return Ok(Comparing::OtherLibrary),
            Err(Elsewhere::Project) => return Ok(Comparing::OtherProject),
        };
        let clips = project.root.all_clips();
        let outcomes = order.files.iter().map(|candidate| {
            let clip = clips.iter().find(|clip| clip.id == candidate.clip);
            let clip = clip.filter(|clip| clip.path.as_ref() == Some(&candidate.path));
            let name = candidate.file.file_name().map(Path::new);
            let unread = unreadable.iter().any(|one| name == Some(Path::new(one)));
            match clip {
                None => Likeness::Changed,
                Some(_) if locked => Likeness::Refused,
                Some(_) if unread => Likeness::Unreadable,
                Some(clip) => compare(clip, candidate),
            }
        });
        let outcomes = outcomes.collect();
        Ok(Comparing::Compared { outcomes })
    }
}
