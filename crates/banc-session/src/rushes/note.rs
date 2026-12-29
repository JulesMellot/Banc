//! What the team says of the clips goes on them in Resolve: a green flag for
//! a good take, and the comments of the clip.
//!
//! It goes with the import: same program, same turn. The server remembers
//! what Banc put on each clip, whichever workstation did it. So a flag or
//! words that differ are those of a person, and stay. A note whose clip is
//! not there yet waits for it. See `docs/ingest.md`.

use banc_proto::note::{ClipNote, InResolve, Placed};
use banc_proto::proxies::key_of_clip;
use banc_resolve::notes::{Note, Noted, Noting, PlaceNotes};

use super::import::{hold, SECONDS_PER_CALL, VAIN_CALLS};
use super::*;

/// Clips given to Resolve in one call. It may take fewer.
const CLIPS_PER_CALL: usize = 50;

/// A note that the clip in Resolve does not have yet, from
/// `banc-agent project importable`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ToPlace {
    /// The place of the clip, for the rush and for its proxies.
    pub clip: String,
    pub revision: u32,
    pub note: ClipNote,
    /// What Banc put there before.
    pub ours: InResolve,
}

/// What became of one note, on every clip of its rush.
struct Work<'a> {
    note: &'a ToPlace,
    left: usize,
    refused: bool,
    changed: bool,
    flag: bool,
    /// Banc's words are those of the note, on one clip at least.
    written: bool,
}

impl Work<'_> {
    fn add(&mut self, outcome: Noted) {
        self.left -= 1;
        let (flag, text) = match outcome {
            Noted::Placed { flag, text } => (flag, text),
            Noted::Refused { flag, text } => {
                self.refused = true;
                (flag, text)
            }
            Noted::Changed => {
                self.changed = true;
                return;
            }
        };
        self.flag |= flag;
        self.written |= text == self.note.note.text;
    }

    /// What to tell the team. Without the whole of it, the next look tries
    /// again, and has to know what is Banc's already.
    fn placed(&self) -> Option<Placed> {
        let ours = &self.note.ours;
        let text = if self.written {
            &self.note.note.text
        } else {
            &ours.text
        };
        let is_done = !self.refused && !self.changed;
        let now = InResolve {
            revision: if is_done {
                self.note.revision
            } else {
                ours.revision
            },
            flag: self.flag,
            text: text.clone(),
        };
        (now != *ours).then(|| Placed {
            clip: self.note.clip.clone(),
            in_resolve: now,
        })
    }
}

impl Scene<'_> {
    pub(super) fn note(
        &self,
        desk: &mut dyn Desk,
        number: i64,
        notes: &[ToPlace],
    ) -> Result<(), Answer> {
        if notes.is_empty() {
            return Ok(());
        }
        let clips = self.clips(desk)?;
        let layout = folders::layout(&self.volume.join(self.name));
        let mut by_key: BTreeMap<String, Vec<&Rush>> = BTreeMap::new();
        for clip in &clips {
            let path = inside(&clip.path, self.volume, self.name);
            if let Some(key) = path.and_then(|path| key_of_clip(layout, &path)) {
                by_key.entry(key).or_default().push(clip);
            }
        }
        let mut works = Vec::new();
        let mut orders = Vec::new();
        for note in notes {
            let Some(clips) = by_key.get(&note.clip) else {
                continue;
            };
            let place = works.len();
            works.push(Work {
                note,
                left: clips.len(),
                refused: false,
                changed: false,
                flag: false,
                written: false,
            });
            orders.extend(clips.iter().map(|clip| {
                let order = Note {
                    id: clip.id.clone(),
                    path: clip.path.clone(),
                    good: note.note.good,
                    text: note.note.text.clone(),
                    our_flag: note.ours.flag,
                    our_text: note.ours.text.clone(),
                };
                (place, order)
            }));
        }
        let mut vain = 0;
        while !orders.is_empty() {
            // The person has Resolve back for a moment.
            desk.pause();
            hold(desk, number)?;
            let asked = orders.iter().take(CLIPS_PER_CALL);
            let request = PlaceNotes {
                place: self.place.clone(),
                clips: asked.map(|(_, order)| order.clone()).collect(),
                seconds: SECONDS_PER_CALL,
            };
            let outcomes = match desk.bridge().place_notes(&request) {
                Ok(Noting::Tried { outcomes }) => outcomes,
                Ok(Noting::OtherLibrary) => return Err(blocked(OTHER_LIBRARY)),
                Ok(Noting::OtherProject) => return Err(blocked(OTHER_PROJECT)),
                Err(error) => return Err(unanswered(&error)),
            };
            vain = if outcomes.is_empty() { vain + 1 } else { 0 };
            if vain >= VAIN_CALLS {
                return Err(blocked("interrupted"));
            }
            let count = outcomes.len().min(orders.len());
            let mut ended = Vec::new();
            for ((place, _), outcome) in orders.drain(..count).zip(outcomes) {
                works[place].add(outcome);
                if works[place].left == 0 {
                    ended.extend(works[place].placed());
                }
            }
            if !ended.is_empty() {
                desk.noted(number, &ended).map_err(|code| error(&code))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use banc_resolve::notes::{FIELD, FLAG};

    use super::super::tests::Fake;
    use super::*;

    const KEY: &str = "rushes/d03/a2/a001";

    fn note(text: &str, revision: u32, ours: InResolve) -> ToPlace {
        ToPlace {
            clip: KEY.to_owned(),
            revision,
            note: ClipNote {
                good: true,
                text: text.to_owned(),
            },
            ours,
        }
    }

    fn placed(revision: u32, flag: bool, text: &str) -> InResolve {
        InResolve {
            revision,
            flag,
            text: text.to_owned(),
        }
    }

    impl Fake {
        fn told(&self) -> &InResolve {
            &self.placed.last().unwrap().in_resolve
        }

        /// The flags and the comments of the first clip.
        fn seen(&self) -> (Vec<String>, String) {
            let clips = self.bridge.world.projects[0].root.all_clips();
            let words = clips[0].metadata.get(FIELD).cloned().unwrap_or_default();
            (clips[0].flags.clone(), words)
        }
    }

    #[test]
    fn a_note_goes_with_the_import_and_changes_later() {
        let mut fake = Fake::new(&["A001.mov", "A002.mov"]);
        fake.found.notes = vec![note("la bonne", 1, InResolve::default())];
        fake.known(Step::Automatic);
        assert_eq!(*fake.told(), placed(1, true, "la bonne"));
        assert_eq!(fake.seen(), (vec![FLAG.to_owned()], "la bonne".to_owned()));

        fake.found.notes = vec![note("non, la 4", 2, fake.told().clone())];
        fake.known(Step::Automatic);
        assert_eq!(*fake.told(), placed(2, true, "non, la 4"));
        assert_eq!(fake.seen().1, "non, la 4");
    }

    #[test]
    fn a_note_waits_for_its_clip() {
        let mut fake = Fake::new(&["A002.mov"]);
        fake.found.notes = vec![note("la bonne", 1, InResolve::default())];
        fake.known(Step::Automatic);
        assert!(fake.placed.is_empty());
    }

    #[test]
    fn half_of_a_note_is_told_as_such() {
        let mut fake = Fake::new(&["A001.mov"]);
        fake.bridge.world.unknown_metadata = vec![FIELD.to_owned()];
        fake.found.notes = vec![note("la bonne", 1, InResolve::default())];
        fake.known(Step::Automatic);
        // The flag is Banc's, and the rest is still to do.
        assert_eq!(*fake.told(), placed(0, true, ""));
        fake.found.notes = vec![note("la bonne", 1, fake.told().clone())];
        fake.known(Step::Automatic);
        assert_eq!(fake.placed.len(), 1, "nothing new to tell");
        fake.bridge.world.unknown_metadata.clear();
        fake.known(Step::Automatic);
        assert_eq!(*fake.told(), placed(1, true, "la bonne"));
    }
}
