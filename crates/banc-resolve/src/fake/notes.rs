//! What the team says of the clips, in the fake Resolve.

use super::rushes::Elsewhere;
use super::World;
use crate::bridge::BridgeError;
use crate::notes::{Note, Noted, Noting, PlaceNotes, FIELD, FLAG};

impl World {
    pub(super) fn place_notes(&mut self, order: &PlaceNotes) -> Result<Noting, BridgeError> {
        let refuses = self.unknown_metadata.iter().any(|name| name == FIELD);
        let project = match self.enter(&order.place)? {
            Ok(project) => project,
            Err(Elsewhere::Library) => return Ok(Noting::OtherLibrary),
            Err(Elsewhere::Project) => return Ok(Noting::OtherProject),
        };
        let place = |one: &Note| {
            let clip = project.root.find_mut(&one.id);
            let Some(clip) = clip.filter(|clip| clip.path.as_ref() == Some(&one.path)) else {
                return Noted::Changed;
            };
            let there = clip.flags.iter().any(|flag| flag == FLAG);
            let flag = match (one.good, one.our_flag) {
                (true, false) if !there => {
                    clip.flags.push(FLAG.to_owned());
                    true
                }
                (false, true) => {
                    clip.flags.retain(|flag| flag != FLAG);
                    false
                }
                (_, ours) => ours,
            };
            let words = clip.metadata.get(FIELD).cloned().unwrap_or_default();
            if words == one.text || words != one.our_text {
                let is_ours = words == one.text;
                let text = if is_ours { &one.text } else { &one.our_text };
                let text = text.clone();
                return Noted::Placed { flag, text };
            }
            if refuses {
                let text = one.our_text.clone();
                return Noted::Refused { flag, text };
            }
            clip.metadata.insert(FIELD.to_owned(), one.text.clone());
            let text = one.text.clone();
            Noted::Placed { flag, text }
        };
        let outcomes = order.clips.iter().map(place).collect();
        Ok(Noting::Tried { outcomes })
    }
}
