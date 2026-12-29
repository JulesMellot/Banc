//! One click for a card: what Banc works out by itself, and the one question
//! that it asks when it cannot.
//!
//! The card is read by [`super::bring`] and sorted by [`super::sort`], like
//! anything that a person drops. A folder that is not only a card, such as a
//! whole disk, goes back to the plan that a person reads.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::cameras;
use super::ingest::Cameras;
use super::sort::{is_only_a_card, DayFrom, Dropped, Group, Kind};

/// The answer is a copy with this day and this camera.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub source: PathBuf,
    pub files: usize,
    pub bytes: u64,
    /// `false`: the person says whether all of it is a card.
    pub is_card: bool,
    pub day: u16,
    pub day_known: bool,
    pub camera: String,
    pub camera_known: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Copy {
        /// In what was chosen.
        root: String,
        day: u16,
        camera: String,
    },
    Ask {
        root: String,
        question: Question,
    },
    /// The person looks at the plan.
    Choose,
}

/// What to do of a folder that a person chose as a card.
pub fn decide(dropped: &[Dropped], groups: &[Group], cameras: &Cameras) -> Decision {
    let [drop] = dropped else {
        return Decision::Choose;
    };
    let bytes = groups.iter().map(|group| group.bytes).sum();
    let ask = |root: &str, question: Question| Decision::Ask {
        root: root.to_owned(),
        question,
    };
    if let [group] = groups {
        if is_only_a_card(drop, group) {
            let (camera, camera_known) = camera_of(group, cameras);
            // With no rushes yet, this is the first day.
            let day_known = group.day_from != DayFrom::Nothing || cameras.used.is_empty();
            if camera_known && day_known {
                return Decision::Copy {
                    root: group.root.clone(),
                    day: group.day,
                    camera,
                };
            }
            let question = Question {
                source: PathBuf::new(),
                files: group.files.len(),
                bytes,
                is_card: true,
                day: group.day,
                day_known,
                camera,
                camera_known,
            };
            return ask(&group.root, question);
        }
    }
    // Clips in a folder that nothing tells to be whole, or a camera that Banc
    // does not know: videos on a disk of their own, and nothing that a person
    // would put with them. Only the person knows.
    let is_video = |group: &&Group| matches!(group.kind, Kind::Rushes | Kind::Video);
    let plain = |group: &Group| is_video(&group) || group.kind == Kind::Other;
    let videos = groups.iter().find(is_video);
    let only_rushes = groups.iter().all(|group| group.kind == Kind::Rushes);
    let maybe = only_rushes || (drop.is_disk && groups.iter().all(plain));
    match videos.filter(|_| maybe) {
        Some(videos) => {
            let (camera, camera_known) = camera_of(videos, cameras);
            let question = Question {
                source: PathBuf::new(),
                files: groups.iter().map(|group| group.files.len()).sum(),
                bytes,
                is_card: false,
                day: videos.day,
                day_known: videos.day_from != DayFrom::Nothing || cameras.used.is_empty(),
                camera,
                camera_known,
            };
            ask("", question)
        }
        None => Decision::Choose,
    }
}

/// A card copied here before keeps the place it has, which a person may have
/// said: nothing to ask, whatever its names tell.
pub fn as_before(decision: Decision, before: Option<(u16, String)>) -> Decision {
    match (decision, before) {
        (Decision::Copy { root, .. } | Decision::Ask { root, .. }, Some((day, camera))) => {
            Decision::Copy { root, day, camera }
        }
        (decision, _) => decision,
    }
}

/// The camera of a card, and whether that is sure: its names say it, or no
/// camera was used in the project yet. The last one of its family is only
/// proposed: two cameras of one model give their clips the same names.
fn camera_of(group: &Group, cameras: &Cameras) -> (String, bool) {
    if group.camera_known {
        return (group.camera.clone(), true);
    }
    let family = cameras::family_of(group.files.iter().map(|(_, path)| path.as_str()));
    let same = family.map(|family| {
        let copied = cameras.copied.iter();
        copied.filter(|(of, _)| of.as_deref() == Some(family.id.as_str()))
    });
    if let Some((_, last)) = same.into_iter().flatten().next_back() {
        return (last.clone(), false);
    }
    let letters = (b'A'..=b'Z').map(|letter| char::from(letter).to_string());
    let free = letters.into_iter().find(|one| !cameras.used.contains(one));
    let free = free.unwrap_or_else(|| "A".to_owned());
    (free, cameras.used.is_empty())
}

#[cfg(test)]
#[path = "shoot_tests.rs"]
mod tests;
