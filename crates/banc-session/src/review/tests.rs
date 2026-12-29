use banc_proto::hash::Hash;
use banc_proto::review::{is_picture, Ink, Stroke, Tool};
use banc_resolve::bridge::{Bridge, TrackKind};
use banc_resolve::fake::{FakeBridge, Fault, Item, Montage, ReviewFault, Timeline};
use banc_resolve::review::MARK;
use serde_json::json;

use super::*;

struct Fake {
    bridge: FakeBridge,
    exports: Vec<Reviewed>,
    comments: Vec<Comment>,
    archived: bool,
    /// Entries in one page.
    page: usize,
    dir: tempfile::TempDir,
}

impl Desk for Fake {
    fn bridge(&mut self) -> &mut dyn Bridge {
        &mut self.bridge
    }

    fn find(&mut self, name: &str) -> Result<i64, String> {
        assert_eq!(name, "Film");
        Ok(7)
    }

    fn find_open(&mut self, name: &str) -> Result<i64, String> {
        if self.archived {
            return Err("project_archived".to_owned());
        }
        self.find(name)
    }

    fn server(&mut self, request: project::Request) -> Result<Reply, String> {
        Ok(match request {
            project::Request::Reviews { project: 7, after } => {
                let left = self.exports.iter().filter(|one| one.id > after);
                Reply::Reviews {
                    reviews: left.clone().take(self.page).cloned().collect(),
                    more: left.count() > self.page,
                    address: Some("https://banc.example/".to_owned()),
                }
            }
            project::Request::ReviewComments {
                project: 7,
                review: 3,
                after,
            } => {
                let left = self.comments.iter().filter(|one| one.id > after);
                Reply::ReviewComments {
                    comments: left.clone().take(self.page).cloned().collect(),
                    more: left.count() > self.page,
                }
            }
            other => panic!("{other:?}"),
        })
    }

    fn publish(&mut self, _: &Path) -> Result<Hash, String> {
        panic!("the synchronization does it")
    }

    fn fetch(&mut self, _: Hash, _: &Path) -> Result<(), String> {
        panic!("nothing to fetch")
    }

    fn now(&self) -> i64 {
        0
    }
}

fn comment(id: i64, frame: u32, drawn: bool) -> Comment {
    let stroke = Stroke {
        tool: Tool::Arrow,
        color: Ink::Red,
        points: vec![[1_000, 1_000], [5_000, 5_000]],
    };
    Comment {
        id,
        parent: None,
        team: false,
        name: "Lou".to_owned(),
        text: "Trop sombre".to_owned(),
        frame,
        drawing: drawn.then(|| Drawing {
            strokes: vec![stroke],
        }),
        at: 0,
        done: false,
    }
}

fn export(id: i64, timeline: &str) -> Reviewed {
    Reviewed {
        id,
        link: 2,
        title: "Film".to_owned(),
        number: 1,
        path: "Exports/film.mp4".to_owned(),
        timeline: Some(timeline.to_owned()),
        at: id,
        width: 192,
        height: 108,
        rate: (25, 1),
        frames: 500,
        start_frame: Some(90_000),
        drop_frame: false,
        comments: 3,
        drawings: 2,
        project_version: Some(4),
        changed_since: false,
    }
}

impl Fake {
    /// A project opened from Banc, that shows a timeline, and three comments
    /// on its export.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("Film/.banc");
        fs::create_dir_all(&private).unwrap();
        fs::write(private.join("index.json"), b"{}").unwrap();
        let record = br#"{"id":"p1","name":"Film","shared":true}"#;
        fs::write(private.join("resolve.json"), record).unwrap();
        let mut bridge = FakeBridge::default();
        let project = bridge.world.open_new("p1", "Film");
        for (key, value) in [
            ("timelineFrameRate", "25"),
            ("timelineResolutionWidth", "192"),
            ("timelineResolutionHeight", "108"),
        ] {
            project.settings.insert(key.to_owned(), value.to_owned());
        }
        project.root.add_clip("c1", "A001.mov", Some("/a/A001.mov"));
        project.timelines.push(Timeline {
            id: "t1".to_owned(),
            name: "Montage".to_owned(),
            items: vec![Item {
                track: TrackKind::Video,
                track_index: 1,
                start: 90_000,
                end: 90_500,
                source_start: None,
                source_end: None,
                clip: Some("c1".to_owned()),
            }],
        });
        project.current_timeline = Some("t1".to_owned());
        let montage = Montage {
            start: 90_000,
            ..Montage::default()
        };
        project.montages.insert("t1".to_owned(), montage);
        Self {
            bridge,
            exports: vec![export(3, "Montage"), export(4, "Teaser")],
            comments: vec![
                comment(11, 10, true),
                comment(12, 100, true),
                comment(13, 200, false),
            ],
            archived: false,
            page: 2,
            dir,
        }
    }

    fn answer(&mut self, step: Step) -> Answer {
        let volume = self.dir.path().to_owned();
        answer(self, &volume, "Film", step)
    }

    fn look(&mut self) -> Found {
        match self.answer(Step::Look(Choice::default())) {
            Answer::Found(found) => *found,
            other => panic!("{other:?}"),
        }
    }

    fn add(&mut self) -> Answer {
        self.answer(Step::Add {
            choice: Choice::default(),
            timeline: Some("t1".to_owned()),
        })
    }

    fn pictures(&self) -> Vec<String> {
        let folder = self.dir.path().join("Film");
        let folder = folder.join(folders::layout(&folder).review_pictures());
        let entries = fs::read_dir(folder).into_iter().flatten().flatten();
        let mut names: Vec<_> = entries
            .map(|entry| entry.file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn notes(&self) -> Vec<String> {
        let montage = &self.bridge.world.projects[0].montages["t1"];
        let mut marks: Vec<_> = montage.markers.values().collect();
        marks.sort_by_key(|mark| mark.custom.clone());
        marks.iter().map(|mark| mark.note.clone()).collect()
    }
}

fn added(comments: usize, drawings: usize, by_address: usize) -> Answer {
    Answer::Added {
        timeline: "Montage".to_owned(),
        comments,
        drawings,
        by_address,
        left: 0,
        outside: 0,
    }
}

#[test]
fn first_it_only_looks() {
    let mut fake = Fake::new();
    let before = fake.bridge.world.clone();
    let found = fake.look();
    assert_eq!(fake.bridge.world, before);
    assert!(fake.pictures().is_empty());
    assert_eq!(found.timeline_id, "t1");
    let exports: Vec<_> = found.exports.iter().map(|one| one.id).collect();
    assert_eq!((exports, found.chosen), (vec![4, 3], Some(3)));
    assert!(found.doubts.is_empty() && found.refused.is_none());
    let expected = Counts {
        comments: 3,
        drawings: 2,
        ..Counts::default()
    };
    assert_eq!(found.counts, Some(expected));
}

#[test]
fn the_drawings_of_a_numbered_project_go_with_its_graphics() {
    let mut fake = Fake::new();
    let folder = fake.dir.path().join("Film");
    fs::write(folder.join(".banc/layout"), "numbered").unwrap();
    assert_eq!(
        bins(folders::layout(&folder)),
        ["03_GRAPHICS", "Banc review"]
    );
    assert_eq!(fake.add(), added(3, 2, 0));
    assert!(folder.join("03_GRAPHICS/Banc review").is_dir());
    assert!(!folder.join("Graphics").exists());
    let before = fake.pictures();
    assert_eq!(before.len(), 2);
    // A second time finds them again by their path.
    assert!(fake.look().drawings_on);
}

#[test]
fn twice_adds_nothing_twice_and_all_goes_away_again() {
    let mut fake = Fake::new();
    let before = fake.bridge.world.clone();
    assert_eq!(fake.add(), added(3, 2, 0));
    let names = ["comment-11-192x108.png", "comment-12-192x108.png"];
    assert_eq!(fake.pictures(), names);
    assert!(is_picture(&format!("Graphics/Banc review/{}", names[0])));
    let there = fake.bridge.world.clone();
    let found = fake.look();
    assert!(found.drawings_on);
    assert_eq!((found.markers, found.pictures), (3, 2));
    let counts = found.counts.unwrap();
    assert_eq!((counts.comments_there, counts.drawings_there), (3, 2));

    assert_eq!(fake.add(), added(0, 0, 0));
    assert_eq!(fake.bridge.world, there);

    let step = Step::Remove {
        timeline: Some("t1".to_owned()),
    };
    let expected = Answer::Removed {
        timeline: "Montage".to_owned(),
        kept: 0,
        left: 0,
    };
    assert_eq!(fake.answer(step), expected);
    let after = &fake.bridge.world.projects[0];
    assert_eq!(after.timelines, before.projects[0].timelines);
    assert!(after.montages["t1"].markers.is_empty());
    // The files are published: only an admin takes them away.
    assert_eq!(fake.pictures().len(), 2);
    // Again: the same files serve.
    assert_eq!(fake.add(), added(3, 2, 0));
}

#[test]
fn without_a_track_the_marker_says_where_the_drawing_is() {
    let mut fake = Fake::new();
    fake.bridge.world.review_fault = Some(ReviewFault::NoTrack);
    assert_eq!(fake.add(), added(3, 0, 2));
    let page = "https://banc.example/review/#team-2";
    let expected = [
        format!("Trop sombre\n\n{page}/11"),
        format!("Trop sombre\n\n{page}/12"),
        "Trop sombre".to_owned(),
    ];
    assert_eq!(fake.notes(), expected);
    // Resolve takes them the next time: the address is not needed any more.
    fake.bridge.world.review_fault = None;
    assert_eq!(fake.add(), added(2, 2, 0));
    assert_eq!(fake.notes(), ["Trop sombre"; 3]);
}

#[test]
fn what_resolve_does_wrong_stops_everything() {
    let mut fake = Fake::new();
    fake.bridge.world.review_fault = Some(ReviewFault::MovesAClip);
    assert!(matches!(
        fake.add(),
        Answer::Blocked {
            reason: "timeline_undone" | "timeline_changed",
            ..
        }
    ));
    assert!(fake.notes().is_empty());

    let mut fake = Fake::new();
    fake.bridge.world.review_fault = Some(ReviewFault::NoMarker);
    fake.comments.retain(|one| one.drawing.is_none());
    assert_eq!(fake.add(), blocked("timeline_held"));
}

#[test]
fn a_person_says_what_nobody_knows() {
    let mut fake = Fake::new();
    fake.exports[0].start_frame = None;
    let found = fake.look();
    assert_eq!(found.refused, Some(Refusal::StartNeeded));
    assert_eq!(found.counts, None);
    assert_eq!(fake.add(), blocked("start_needed"));
    let with = |export, start| Step::Add {
        choice: Choice { export, start },
        timeline: None,
    };
    let at = |text: &str| Start::At(text.to_owned());
    assert_eq!(fake.answer(with(None, at("nine"))), blocked("bad_start"));
    assert_eq!(
        fake.answer(with(Some(99), Start::File)),
        blocked("no_export")
    );
    let done = fake.answer(with(None, at("01:00:01:00")));
    assert_eq!(done, added(3, 2, 0));
    let markers = &fake.bridge.world.projects[0].montages["t1"].markers;
    // 01:00:00:00 is the start of the timeline.
    assert_eq!(markers.keys().collect::<Vec<_>>(), ["125", "225", "35"]);

    // No export of this timeline: nothing is proposed.
    let mut fake = Fake::new();
    fake.exports.remove(0);
    let found = fake.look();
    assert_eq!((found.chosen, found.counts), (None, None));
    assert_eq!(fake.add(), blocked("no_export"));
}

#[test]
fn only_in_the_timeline_that_was_shown() {
    let mut fake = Fake::new();
    let other = Step::Add {
        choice: Choice::default(),
        timeline: Some("t9".to_owned()),
    };
    assert_eq!(fake.answer(other), blocked("other_timeline"));
    fake.archived = true;
    assert_eq!(fake.add(), failed("project_archived".to_owned()));
    assert_eq!(fake.look().chosen, Some(3));
    fake.archived = false;
    fake.bridge.world.projects[0].current_timeline = None;
    assert_eq!(fake.add(), blocked("no_timeline"));
    fake.bridge.world.database.name = "autre".to_owned();
    assert_eq!(fake.add(), blocked("library_not_selected"));
    fake.bridge.world.fault = Some(Fault::Closed);
    assert_eq!(fake.add(), blocked("resolve_needed"));
    assert!(fake.pictures().is_empty());
    let volume = fake.dir.path().to_owned();
    let step = Step::Look(Choice::default());
    assert_eq!(
        answer(&mut fake, &volume, "../Film", step),
        blocked("not_synchronized")
    );
}

#[test]
fn a_drawing_that_is_none_is_only_a_comment() {
    let mut fake = Fake::new();
    if let Some(drawing) = &mut fake.comments[0].drawing {
        drawing.strokes[0].points = vec![[60_000, 1], [2, 3]];
    }
    assert_eq!(fake.add(), added(3, 1, 0));
    assert_eq!(fake.pictures(), ["comment-12-192x108.png"]);
}

#[test]
fn the_answer_has_the_words_of_the_window() {
    let mut fake = Fake::new();
    fake.exports[0].start_frame = None;
    fake.exports[0].changed_since = true;
    let choice = Choice::default();
    let found = json!(fake.answer(Step::Look(choice)));
    assert_eq!(found["state"], "found");
    assert_eq!(found["refused"], "start_needed");
    assert_eq!(found["doubts"], json!(["project"]));
    assert_eq!(found["exports"][1]["file"], "film.mp4");
    assert_eq!(found["exports"][1]["version"], 4);
    let missing = json!(unplugged(VolumeState::Missing).unwrap());
    let expected = json!({
        "state": "blocked", "reason": "error", "detail": ["volume_missing"],
    });
    assert_eq!(missing, expected);
    assert!(unplugged(VolumeState::Ready).is_none());
    assert!(MARK.ends_with(':'));
}
