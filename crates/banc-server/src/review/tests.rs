use super::comments::{
    add, counts, of_link, remove, seen, set_done, Added, Author, New, Reader, DRAWN, MOST,
};
use super::direct;
use super::links::{self, *};
use super::movie::Movie;
use super::told;
use crate::projects::tests::{Team, NOW};
use crate::store::Admin;
use banc_blobs::Hash;
use banc_proto::news::Event;
use banc_proto::project::{Refusal, Reply, Request};
use banc_proto::review::{Drawing, Ink, Stroke, Tool, MOST_POINTS};

const DAY: i64 = 24 * 3600;
const EXPORT: &str = "Exports/Film v1.mov";

fn movie() -> Movie {
    Movie {
        video: "avc1.640028".into(),
        sound: None,
        width: 1920,
        height: 1080,
        rate: (25, 1),
        frames: 100,
        start_frame: Some(90_000),
        drop_frame: false,
    }
}

impl Team {
    /// A link to the export, for ten days.
    fn share(&mut self, token: u8) -> i64 {
        crate::store::create_admin(&self.db, "admin", "hash", NOW).unwrap();
        let film = film(&self.db, self.project, EXPORT).unwrap().unwrap();
        let new = NewLink {
            project: self.project,
            token_hash: [token; 32],
            title: "Pub",
            password_hash: None,
            days: 10,
        };
        create(&mut self.db, 1, &new, &film, &movie(), NOW).unwrap()
    }

    fn shows(&self, content: &[u8], now: i64) -> bool {
        shows(&self.db, &Hash::of(content), now).unwrap()
    }
}

#[test]
fn a_link_takes_other_versions_once_each() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    team.publish(1, "Exports/Film v2.mov", b"two", 0);
    assert!(team.shows(b"one", NOW) && !team.shows(b"two", NOW));

    let film = film(&team.db, team.project, "Exports/Film v2.mov");
    let film = film.unwrap().unwrap();
    let mut add = |film: &Film| add_version(&mut team.db, 1, link, film, &movie(), NOW).unwrap();
    assert_eq!(add(&film), links::Added::Version(2));
    assert_eq!(add(&film), links::Added::Already);
    for number in 3..=VERSIONS {
        let content = [number as u8];
        let hash = team.announce(1, &content);
        let blob = "SELECT id FROM blobs WHERE hash = ?1";
        let blob = team
            .db
            .query_row(blob, [hash.to_string()], |row| row.get(0));
        let film = Film {
            blob: blob.unwrap(),
            hash,
            ..film.clone()
        };
        let added = add_version(&mut team.db, 1, link, &film, &movie(), NOW).unwrap();
        assert_eq!(added, links::Added::Version(number));
    }
    team.publish(1, "Exports/last.mov", b"last", 0);
    let last = super::links::film(&team.db, team.project, "Exports/last.mov");
    let last = last.unwrap().unwrap();
    let full = add_version(&mut team.db, 1, link, &last, &movie(), NOW).unwrap();
    assert_eq!(full, links::Added::Full);
    let numbers: Vec<_> = versions(&team.db, link).unwrap();
    assert_eq!(numbers.len() as i64, VERSIONS);
    assert_eq!(numbers[1].start_frame, Some(90_000));
}

#[test]
fn a_link_ends_or_is_cut_and_gives_nothing_more() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    let end = NOW + 10 * DAY;
    assert!(team.shows(b"one", end - 1) && !team.shows(b"one", end));
    assert!(prolong(&team.db, 1, link, 5, end).unwrap());
    assert!(team.shows(b"one", end + 5 * DAY - 1));

    assert!(cut(&team.db, 1, link, NOW + 1).unwrap());
    assert!(!cut(&team.db, 1, link, NOW + 2).unwrap());
    assert!(!prolong(&team.db, 1, link, 5, NOW + 2).unwrap());
    assert!(!team.shows(b"one", NOW + 2));
    // Opened again, but not at the old address.
    assert!(renew(&team.db, 1, link, [8; 32], 1, NOW + 3).unwrap());
    assert!(by_token(&team.db, &[7; 32]).unwrap().is_none());
    let found = by_token(&team.db, &[8; 32]).unwrap().unwrap();
    assert!(found.opens(NOW + 3) && !found.opens(NOW + 3 + DAY));
    for unknown in [link + 1, 0, -1] {
        assert!(!cut(&team.db, 1, unknown, NOW).unwrap());
        assert!(!renew(&team.db, 1, unknown, [9; 32], 1, NOW).unwrap());
    }
}

#[test]
fn a_watched_link_is_written_once_a_minute() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    let seen = |team: &Team| of_project(&team.db, team.project).unwrap()[0].watched_at;
    assert_eq!(seen(&team), None);
    for (at, kept) in [(0, 0), (59, 0), (60, 60), (61, 60)] {
        watched(&team.db, link, false, NOW + at).unwrap();
        assert_eq!(seen(&team), Some(NOW + kept));
    }
    // A video that becomes direct says so at once, and stays so for a minute.
    let direct = |team: &Team| of_project(&team.db, team.project).unwrap()[0].watched_direct;
    assert!(!direct(&team));
    for (at, way, kept, expected) in [
        (62, true, 62, true),
        (63, false, 62, true),
        (64, true, 62, true),
        (122, false, 122, false),
    ] {
        watched(&team.db, link, way, NOW + at).unwrap();
        assert_eq!((seen(&team), direct(&team)), (Some(NOW + kept), expected));
    }
}

#[test]
fn a_video_is_direct_until_the_admin_says_otherwise() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    team.share(7);
    assert!(direct::is_allowed(&team.db).unwrap());
    for allowed in [false, false, true] {
        direct::allow(&team.db, 1, allowed, NOW).unwrap();
        assert_eq!(direct::is_allowed(&team.db).unwrap(), allowed);
    }
}

#[test]
fn the_rate_of_a_video_is_that_of_its_file() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    let mut version = versions(&team.db, link).unwrap().remove(0);
    // 100 pictures at 25 per second.
    version.size = 40_000_000;
    assert_eq!(version.bytes_per_second(), 10_000_000);
    version.frames = 0;
    assert_eq!(version.bytes_per_second(), 1_000_000_000);
}

/// Retired: the link goes on, its content is still at the depot.
#[test]
fn a_retired_export_makes_no_new_link() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    team.share(7);
    team.db
        .execute("UPDATE project_files SET retired_at = 1", [])
        .unwrap();
    assert!(film(&team.db, team.project, EXPORT).unwrap().is_none());
    assert!(team.shows(b"one", NOW));
}

const VIEWER: [u8; 16] = [3; 16];

fn drawing(points: usize) -> Drawing {
    Drawing {
        strokes: vec![Stroke {
            tool: Tool::Pen,
            color: Ink::Red,
            points: vec![[10_000, 10_000]; points],
        }],
    }
}

fn said(text: &str) -> New<'_> {
    New {
        version: 1,
        parent: None,
        frame: 40,
        text,
        drawing: None,
    }
}

fn viewer(session: [u8; 16]) -> Author<'static> {
    Author::Viewer {
        session,
        name: "Lou",
    }
}

fn written(added: Added) -> i64 {
    match added {
        Added::Comment(id) => id,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_comment_keeps_its_version_its_frame_and_its_answers() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    let admin = Admin {
        id: 1,
        name: "admin".into(),
    };
    let drawn = drawing(3);
    let new = New {
        drawing: Some(&drawn),
        ..said("Too dark")
    };
    let first = written(add(&mut team.db, link, &viewer(VIEWER), &new, NOW).unwrap());
    let new = New {
        parent: Some(first),
        frame: 0,
        ..said("Better?")
    };
    let answer = written(add(&mut team.db, link, &Author::Team(&admin), &new, NOW).unwrap());

    let outside = of_link(&team.db, link, Reader::Viewer(VIEWER)).unwrap();
    assert_eq!(outside[0].drawing.as_ref(), Some(&drawn));
    assert_eq!((outside[0].name.as_str(), outside[0].frame), ("Lou", 40));
    // An answer has the frame of its comment, and the team no name.
    assert_eq!((outside[1].name.as_str(), outside[1].frame), ("", 40));
    assert!(outside[1].team && outside[1].parent == Some(first));
    // Not once someone answered.
    assert!(!outside[0].removable && !outside[1].removable);
    assert!(!remove(&team.db, link, first, Reader::Viewer(VIEWER)).unwrap());
    let inside = of_link(&team.db, link, Reader::Team).unwrap();
    assert_eq!(inside[1].name, "admin");

    assert!(set_done(&team.db, link, first, 1, true, NOW).unwrap());
    assert!(!set_done(&team.db, link, answer, 1, true, NOW).unwrap());
    assert!(!set_done(&team.db, link + 1, first, 1, true, NOW).unwrap());
    let done = |team: &Team| of_link(&team.db, link, Reader::Team).unwrap()[0].done;
    assert!(done(&team));
    assert!(set_done(&team.db, link, first, 1, false, NOW).unwrap());
    assert!(!done(&team));

    // The answers go with it.
    assert!(remove(&team.db, link, first, Reader::Team).unwrap());
    assert!(of_link(&team.db, link, Reader::Team).unwrap().is_empty());
}

#[test]
fn a_comment_goes_nowhere_else() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    let author = viewer(VIEWER);
    let mut say = |new: &New<'_>| add(&mut team.db, link, &author, new, NOW).unwrap();
    let first = written(say(&said("a")));
    let answer = written(say(&New {
        parent: Some(first),
        ..said("b")
    }));
    for (version, parent, frame, expected) in [
        (2, None, 0, Added::Unknown),
        (0, None, 0, Added::Unknown),
        (1, Some(99), 0, Added::Unknown),
        (1, Some(answer), 0, Added::Unknown),
        (1, None, 100, Added::Outside),
        (1, None, u32::MAX, Added::Outside),
    ] {
        let new = New {
            version,
            parent,
            frame,
            ..said("c")
        };
        assert_eq!(say(&new), expected);
    }
    // Someone else, or from another link.
    assert!(!remove(&team.db, link, answer, Reader::Viewer([4; 16])).unwrap());
    assert!(!remove(&team.db, link + 1, answer, Reader::Team).unwrap());
    assert!(remove(&team.db, link, answer, Reader::Viewer(VIEWER)).unwrap());
}

#[test]
fn a_link_holds_a_number_of_comments_and_of_drawings() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    let author = viewer(VIEWER);
    let large = drawing(MOST_POINTS);
    let mut count = 0;
    loop {
        let new = New {
            drawing: Some(&large),
            ..said("a")
        };
        match add(&mut team.db, link, &author, &new, NOW).unwrap() {
            Added::Comment(_) => count += 1,
            other => break assert_eq!(other, Added::Full),
        }
    }
    let one = serde_json::to_string(&large).unwrap().len() as i64;
    assert_eq!(count, DRAWN / one);
    // Words still fit.
    for _ in count..MOST {
        written(add(&mut team.db, link, &author, &said("a"), NOW).unwrap());
    }
    let full = add(&mut team.db, link, &author, &said("a"), NOW).unwrap();
    assert_eq!(full, Added::Full);
}

#[test]
fn the_team_sees_what_is_new() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    let admin = Admin {
        id: 1,
        name: "admin".into(),
    };
    let first = written(add(&mut team.db, link, &viewer(VIEWER), &said("a"), NOW).unwrap());
    add(&mut team.db, link, &Author::Team(&admin), &said("b"), NOW).unwrap();
    assert_eq!(counts(&team.db, link).unwrap(), (2, 1));
    seen(&team.db, link, first).unwrap();
    assert_eq!(counts(&team.db, link).unwrap(), (2, 0));
    add(&mut team.db, link, &viewer(VIEWER), &said("c"), NOW).unwrap();
    // An older page does not hide it, nor bring back what was seen.
    seen(&team.db, link, 0).unwrap();
    let listed = of_project(&team.db, team.project).unwrap();
    assert_eq!((listed[0].comments, listed[0].unseen), (3, 1));
}

/// What each machine was told, in the order of the news.
fn told(team: &Team) -> Vec<(i64, Event)> {
    let mut query = team
        .db
        .prepare("SELECT machine_id, event FROM news ORDER BY id")
        .unwrap();
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)));
    rows.unwrap()
        .map(|row| row.map(|(machine, event)| (machine, serde_json::from_str(&event).unwrap())))
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn twenty_comments_are_told_once() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    let mut now = NOW;
    for _ in 0..20 {
        now += 20;
        written(add(&mut team.db, link, &viewer(VIEWER), &said("a"), now).unwrap());
        told::tell(&mut team.db, now).unwrap();
    }
    assert_eq!(told(&team), []);
    // Machine 1 has the export, machine 2 nothing of the project, and the
    // depot nobody to tell.
    team.announce(3, b"one");
    told::tell(&mut team.db, now + 180).unwrap();
    let event = Event::Comments {
        project: "Film".into(),
        folder: "Film".into(),
        link: "Pub".into(),
        count: 20,
    };
    assert_eq!(told(&team), [(1, event)]);
    told::tell(&mut team.db, now + 9_000).unwrap();
    assert_eq!(told(&team).len(), 1);
    // Later, only what is new.
    written(add(&mut team.db, link, &viewer(VIEWER), &said("b"), now + 9_000).unwrap());
    told::tell(&mut team.db, now + 9_180).unwrap();
    assert!(matches!(told(&team)[1].1, Event::Comments { count: 1, .. }));
}

#[test]
fn the_team_is_not_told_what_it_knows() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    let admin = Admin {
        id: 1,
        name: "admin".into(),
    };
    let late = NOW + DAY;
    // Its own words.
    add(&mut team.db, link, &Author::Team(&admin), &said("a"), NOW).unwrap();
    told::tell(&mut team.db, late).unwrap();
    // What it saw on the page, and what was taken away.
    let first = written(add(&mut team.db, link, &viewer(VIEWER), &said("b"), NOW).unwrap());
    seen(&team.db, link, first).unwrap();
    let second = written(add(&mut team.db, link, &viewer(VIEWER), &said("c"), NOW).unwrap());
    remove(&team.db, link, second, Reader::Team).unwrap();
    told::tell(&mut team.db, late).unwrap();
    assert_eq!(told(&team), []);
}

#[test]
fn a_workstation_reads_every_review_of_its_project() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    let project = team.project;
    let reviews = |team: &mut Team, machine| {
        let request = Request::Reviews { project, after: 0 };
        team.ask(machine, request)
    };
    let Reply::Reviews { reviews: none, .. } = reviews(&mut team, 2) else {
        panic!("reviews expected");
    };
    assert_eq!(none, []);

    let large = drawing(MOST_POINTS);
    let new = New {
        drawing: Some(&large),
        ..said("Too dark")
    };
    let first = written(add(&mut team.db, link, &viewer(VIEWER), &new, NOW).unwrap());
    let answer = New {
        parent: Some(first),
        ..said("Yes")
    };
    add(&mut team.db, link, &viewer(VIEWER), &answer, NOW).unwrap();
    for _ in 0..8 {
        add(&mut team.db, link, &viewer(VIEWER), &new, NOW).unwrap();
    }
    set_done(&team.db, link, first, 1, true, NOW).unwrap();
    // The work goes on after the end of the link.
    cut(&team.db, 1, link, NOW).unwrap();
    let Reply::Reviews {
        reviews: found,
        more,
        ..
    } = reviews(&mut team, 2)
    else {
        panic!("reviews expected");
    };
    assert_eq!((found.len(), more), (1, false));
    assert_eq!((found[0].comments, found[0].drawings), (9, 9));
    assert_eq!((found[0].link, found[0].start_frame), (link, Some(90_000)));
    assert_eq!(
        (found[0].project_version, found[0].changed_since),
        (None, false)
    );

    // The drawings take several pages, and none is lost.
    let (mut after, mut all, mut pages) = (0, Vec::new(), 0);
    loop {
        let request = Request::ReviewComments {
            project,
            review: found[0].id,
            after,
        };
        let Reply::ReviewComments { comments, more } = team.ask(2, request) else {
            panic!("comments expected");
        };
        after = comments.last().unwrap().id;
        all.extend(comments);
        pages += 1;
        if !more {
            break;
        }
    }
    assert!(pages > 1);
    assert_eq!(all.len(), 10);
    assert!(all[0].done && all[0].drawing.as_ref() == Some(&large));
    assert_eq!(all[1].parent, Some(first));

    // Not through another project, and not for the depot.
    let elsewhere = Request::ReviewComments {
        project: project + 1,
        review: found[0].id,
        after: 0,
    };
    let Reply::ReviewComments { comments, .. } = team.ask(2, elsewhere) else {
        panic!("comments expected");
    };
    assert_eq!(comments, []);
    let reason = Refusal::NotAllowed;
    assert_eq!(reviews(&mut team, 3), Reply::Refused { reason });
}

#[test]
fn a_project_that_changed_since_its_export_says_so() {
    let mut team = Team::new();
    team.publish(1, EXPORT, b"one", 0);
    let link = team.share(7);
    add(&mut team.db, link, &viewer(VIEWER), &said("a"), NOW).unwrap();
    for (content, at) in [(b"v1", NOW - 60), (b"v2", NOW + 60)] {
        let request = Request::PublishVersion {
            project: team.project,
            hash: team.announce(1, content),
            base: None,
            comment: String::new(),
        };
        team.ask_at(1, request, at);
        let request = Request::Reviews {
            project: team.project,
            after: 0,
        };
        let Reply::Reviews { reviews, .. } = team.ask(1, request) else {
            panic!("reviews expected");
        };
        assert_eq!(reviews[0].project_version, Some(1));
        assert_eq!(reviews[0].changed_since, at > NOW);
    }
}
