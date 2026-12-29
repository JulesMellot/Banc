//! The good takes and the words of the team on the clips of Resolve.

use banc_resolve::notes::*;
use banc_resolve::rushes::Place;

use super::*;

contract!(
    a_note_goes_on_its_clip_and_follows_the_team,
    what_a_person_did_stays,
    a_version_that_refuses_the_words_is_told,
    a_clip_that_is_not_as_expected_gets_no_note,
    notes_go_to_the_right_project_only,
);

const FILE: &str = "/Volumes/Banc/Film/Rushes/D01/CamA/A001.mov";

fn film(case: &mut dyn Case) {
    case.change(&|world| {
        let project = world.open_new("p1", "Film");
        project.root.add_clip("c1", "A001.mov", Some(FILE));
    });
}

fn order(good: bool, text: &str, our_flag: bool, our_text: &str) -> PlaceNotes {
    PlaceNotes {
        place: Place {
            library: ours(),
            project: "p1".to_owned(),
        },
        clips: vec![Note {
            id: "c1".to_owned(),
            path: FILE.to_owned(),
            good,
            text: text.to_owned(),
            our_flag,
            our_text: our_text.to_owned(),
        }],
        seconds: 60,
    }
}

fn place(case: &mut dyn Case, order: &PlaceNotes) -> Noted {
    match case.bridge().place_notes(order).unwrap() {
        Noting::Tried { mut outcomes } => {
            assert_eq!(outcomes.len(), 1);
            outcomes.remove(0)
        }
        other => panic!("{other:?}"),
    }
}

fn placed(flag: bool, text: &str) -> Noted {
    let text = text.to_owned();
    Noted::Placed { flag, text }
}

/// Of the only clip: its flags and its comments.
fn seen(case: &dyn Case) -> (Vec<String>, String) {
    let world = case.world();
    let clip = &world.projects[0].root.clips[0];
    let words = clip.metadata.get(FIELD).cloned().unwrap_or_default();
    (clip.flags.clone(), words)
}

fn a_note_goes_on_its_clip_and_follows_the_team(case: &mut dyn Case) {
    film(case);
    case.change(&|world| world.projects[0].root.clips[0].flags = vec!["Red".to_owned()]);
    let first = order(true, "la bonne, dès \u{ab} moteur \u{bb}", false, "");
    let text = &first.clips[0].text;
    assert_eq!(place(case, &first), placed(true, text));
    let flags = vec!["Red".to_owned(), FLAG.to_owned()];
    assert_eq!(seen(case), (flags.clone(), text.clone()));
    // A call that was cut may come again.
    assert_eq!(
        place(case, &order(true, text, true, "")),
        placed(true, text)
    );
    assert_eq!(
        place(case, &order(true, "plutôt la 4", true, text)),
        placed(true, "plutôt la 4")
    );
    assert_eq!(seen(case), (flags, "plutôt la 4".to_owned()));
    // The team takes it all away: only what is Banc's goes.
    let nothing = order(false, "", true, "plutôt la 4");
    assert_eq!(place(case, &nothing), placed(false, ""));
    assert_eq!(seen(case), (vec!["Red".to_owned()], String::new()));
}

fn what_a_person_did_stays(case: &mut dyn Case) {
    film(case);
    let typed = |world: &mut World| {
        let clip = &mut world.projects[0].root.clips[0];
        clip.flags = vec![FLAG.to_owned()];
        clip.metadata.insert(FIELD.to_owned(), "à moi".to_owned());
    };
    case.change(&typed);
    let before = case.world();
    // Their own flag and their own words, before Banc and after it.
    for (good, text, our_flag, our_text) in [
        (true, "la bonne", false, ""),
        (false, "", false, ""),
        (false, "autre", false, "la bonne"),
    ] {
        let done = place(case, &order(good, text, our_flag, our_text));
        assert_eq!(done, placed(our_flag, our_text));
        assert_eq!(case.world(), before);
    }
    // They took away what Banc had put.
    case.change(&|world| {
        let clip = &mut world.projects[0].root.clips[0];
        clip.flags.clear();
        clip.metadata.clear();
    });
    let before = case.world();
    let done = place(case, &order(true, "encore", true, "la bonne"));
    assert_eq!(done, placed(true, "la bonne"));
    assert_eq!(case.world(), before);
}

fn a_version_that_refuses_the_words_is_told(case: &mut dyn Case) {
    film(case);
    case.change(&|world| world.unknown_metadata = vec![FIELD.to_owned()]);
    let done = place(case, &order(true, "la bonne", false, ""));
    let refused = Noted::Refused {
        flag: true,
        text: String::new(),
    };
    assert_eq!(done, refused);
    assert_eq!(seen(case), (vec![FLAG.to_owned()], String::new()));
}

fn a_clip_that_is_not_as_expected_gets_no_note(case: &mut dyn Case) {
    film(case);
    let before = case.world();
    let mut other = order(true, "la bonne", false, "");
    other.clips[0].path = "/Volumes/Banc/Film/other.mov".to_owned();
    assert_eq!(place(case, &other), Noted::Changed);
    let mut gone = order(true, "la bonne", false, "");
    gone.clips[0].id = "c9".to_owned();
    assert_eq!(place(case, &gone), Noted::Changed);
    assert_eq!(case.world(), before);
}

fn notes_go_to_the_right_project_only(case: &mut dyn Case) {
    film(case);
    case.change(&|world| {
        world.open_new("p2", "Autre");
    });
    let before = case.world();
    let order = order(true, "la bonne", false, "");
    let done = case.bridge().place_notes(&order).unwrap();
    assert_eq!(done, Noting::OtherProject);
    assert_eq!(case.world(), before);
}
