//! What a person of the team says of a clip: a good take, and a few words
//! for whoever edits it.
//!
//! It goes with the place of the clip, not with a content: on a shoot, the
//! note is there before the rush left, and the proxy has the same one
//! ([`crate::proxies::key_of_clip`]).

use serde::{Deserialize, Serialize};

/// Longest note, in characters.
pub const MAX_NOTE: usize = 300;
/// Between the words of two people who wrote at the same time.
const BETWEEN: &str = " / ";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipNote {
    pub good: bool,
    /// One line, empty for none.
    pub text: String,
}

/// On one line, without what hides or turns over the text around it.
fn one_line(raw: &str) -> String {
    let words: Vec<_> = raw.split_whitespace().collect();
    let visible = words.join(" ");
    let short: String = visible
        .chars()
        .filter(|c| !crate::clip::hidden(*c))
        .take(MAX_NOTE)
        .collect();
    short.trim().to_owned()
}

impl ClipNote {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    #[must_use]
    pub fn checked(self) -> Self {
        Self {
            good: self.good,
            text: one_line(&self.text),
        }
    }

    /// What this note becomes when someone else wrote `theirs` meanwhile. The
    /// words of both stay, and the mark is the last one given.
    #[must_use]
    pub fn joined(self, theirs: &str) -> Self {
        let text = if self.text.contains(theirs) {
            self.text
        } else if theirs.contains(&self.text) {
            theirs.to_owned()
        } else {
            one_line(&format!("{theirs}{BETWEEN}{}", self.text))
        };
        Self {
            good: self.good,
            text,
        }
    }
}

/// What Banc itself put on the clip in Resolve, and for which note. Anything
/// else there is the work of a person.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InResolve {
    /// [`TeamNote::revision`] that was looked at.
    pub revision: u32,
    pub flag: bool,
    pub text: String,
}

/// The note of a clip, as the server keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamNote {
    /// The place of the clip: [`crate::proxies::key_of_clip`].
    pub clip: String,
    pub note: ClipNote,
    /// One more at each change of the note.
    pub revision: u32,
    #[serde(default)]
    pub in_resolve: InResolve,
    /// The cursor of the next page.
    pub position: i64,
}

impl TeamNote {
    /// The clip in Resolve does not have it yet.
    pub fn is_new_in_resolve(&self) -> bool {
        let nothing = self.note.is_empty() && self.in_resolve == InResolve::default();
        self.in_resolve.revision < self.revision && !nothing
    }
}

/// What a workstation did in Resolve with the note of a clip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    pub clip: String,
    pub in_resolve: InResolve,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(good: bool, text: &str) -> ClipNote {
        ClipNote {
            good,
            text: text.to_owned(),
        }
    }

    #[test]
    fn a_note_is_one_short_line() {
        let long = "é".repeat(MAX_NOTE + 5);
        for (raw, kept) in [
            ("  Son à\nrefaire ", "Son à refaire"),
            ("a\u{202e}b\u{7}", "ab"),
            ("\t\n", ""),
            (&long, &"é".repeat(MAX_NOTE)),
        ] {
            assert_eq!(note(true, raw).checked(), note(true, kept));
        }
    }

    #[test]
    fn the_words_of_two_people_stay() {
        for (mine, theirs, kept) in [
            ("la bonne", "", "la bonne"),
            ("", "flou au début", "flou au début"),
            ("la bonne", "la bonne", "la bonne"),
            ("la bonne, je crois", "la bonne", "la bonne, je crois"),
            ("bonne", "la bonne", "la bonne"),
            ("la bonne", "flou", "flou / la bonne"),
        ] {
            assert_eq!(note(true, mine).joined(theirs), note(true, kept));
        }
    }

    #[test]
    fn an_empty_note_that_resolve_never_had_is_nothing_to_do() {
        let mut one = TeamNote {
            clip: "a".to_owned(),
            note: note(false, ""),
            revision: 2,
            in_resolve: InResolve::default(),
            position: 1,
        };
        assert!(!one.is_new_in_resolve());
        one.note.good = true;
        assert!(one.is_new_in_resolve());
        one.in_resolve = InResolve {
            revision: 1,
            flag: true,
            text: String::new(),
        };
        one.note.good = false;
        assert!(one.is_new_in_resolve(), "the flag has to go");
        one.in_resolve.revision = 2;
        assert!(!one.is_new_in_resolve());
    }
}
