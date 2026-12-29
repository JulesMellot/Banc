use banc_resolve::bridge::TrackKind;
use banc_resolve::fake::{Item, Media, PoolClip, ReplaceFault, Timeline, World};

use super::super::import::{Ended, Importer, Moment};
use super::super::tests::{reason_of, write_old, Fake, NOW};
use super::*;

const CARD: &str = "Rushes/D03/A2";
const DAY: u32 = 24 * 3600;

fn proxy(number: usize) -> String {
    format!("{CARD}/Proxy/A{number:03}.mp4")
}

fn original(number: usize) -> String {
    format!("{CARD}/A{number:03}.braw")
}

impl Fake {
    /// Clips made from the proxies of a camera, in a timeline of a person.
    /// Their originals just came.
    fn shoot(count: usize) -> Self {
        let mut fake = Self::new(&[]);
        for number in 0..count {
            let small = Media {
                width: 1920,
                height: 1080,
                ..Media::default()
            };
            write_old(&at(&fake.project(), &proxy(number)), &small);
            write_old(&at(&fake.project(), &original(number)), &Media::default());
            fake.found.links.push(Link {
                proxy: proxy(number),
                original: Some(original(number)),
                age: 60,
            });
        }
        fake.found.units[0].folder = format!("{CARD}/Proxy");
        fake.found.units[0].deep = false;
        fake.found.units[0].files = (0..count).map(proxy).collect();
        fake.found.units[0].fresh = fake.found.units[0].files.clone();
        // The server knows none of them before they are clips.
        let links = std::mem::take(&mut fake.found.links);
        let known = fake.known(Step::Automatic);
        assert_eq!(known.import.unwrap().imported, count);
        assert_eq!(fake.noted.len(), count);
        fake.found.links = links;
        let ids: Vec<_> = fake.clips().iter().map(|clip| clip.id.clone()).collect();
        let item = |(place, id): (usize, &String)| Item {
            track: TrackKind::Video,
            track_index: 1,
            start: place as i64 * 50,
            end: place as i64 * 50 + 50,
            source_start: Some(10),
            source_end: Some(59),
            clip: Some(id.clone()),
        };
        fake.bridge.world.projects[0].timelines = vec![Timeline {
            id: "t1".to_owned(),
            name: "Montage".to_owned(),
            items: ids.iter().enumerate().map(item).collect(),
        }];
        fake
    }

    fn card(&mut self) -> &mut Vec<PoolClip> {
        &mut self.bridge.world.projects[0].root.bins[0].bins[0].clips
    }

    fn clips(&self) -> &[PoolClip] {
        &self.bridge.world.projects[0].root.bins[0].bins[0].clips
    }

    fn links(&mut self, step: Step) -> Links {
        self.known(step).import.unwrap().links
    }

    fn path(&self, path: &str) -> Option<String> {
        Some(at(&self.project(), path).to_str().unwrap().to_owned())
    }

    fn is_linked(&self, number: usize) -> bool {
        let (large, small) = (self.path(&original(number)), self.path(&proxy(number)));
        let mut clips = self.clips().iter();
        clips.any(|clip| clip.path == large && clip.proxy == small)
    }

    fn timelines(&self) -> Vec<Timeline> {
        self.bridge.world.projects[0].timelines.clone()
    }

    /// A square proxy, as of a camera that films more than it shows.
    fn reframed(self, number: usize) -> Self {
        let square = Media {
            width: 4000,
            height: 3000,
            ..Media::default()
        };
        write_old(&at(&self.project(), &original(number)), &square);
        self
    }
}

#[test]
fn a_clip_gets_its_original_without_anyone_asking() {
    let mut fake = Fake::shoot(2);
    let before = fake.timelines();
    let links = fake.links(Step::Automatic);
    assert_eq!((links.linked, links.waiting, links.total), (2, 0, 0));
    assert!(links.kept.is_empty() && !links.stopped);
    assert!(fake.is_linked(0) && fake.is_linked(1));
    assert_eq!(fake.replaced, [proxy(0), proxy(1)]);
    assert_eq!(fake.timelines(), before);
    fake.assert_untouched();

    let calls = fake.bridge.calls;
    fake.known(Step::Automatic);
    assert_eq!(fake.bridge.calls, calls, "Resolve was left alone");
}

#[test]
fn nothing_is_asked_of_resolve_before_an_original_comes() {
    let mut fake = Fake::shoot(2);
    for link in &mut fake.found.links {
        link.original = None;
    }
    let calls = fake.bridge.calls;
    let known = fake.known(Step::Automatic);
    assert!(!known.linking);
    let import = known.import.unwrap();
    assert_eq!((import.links.waiting, import.end), (2, Some(Ended::Done)));
    assert_eq!(fake.bridge.calls, calls);

    // One comes, alone.
    fake.found.links[1].original = Some(original(1));
    let links = fake.links(Step::Automatic);
    assert_eq!((links.linked, links.waiting), (1, 1));
    assert!(!fake.is_linked(0) && fake.is_linked(1));
}

#[test]
fn what_a_person_did_to_a_clip_stays() {
    // They linked it to its original themselves.
    let mut fake = Fake::shoot(1);
    let path = fake.path(&original(0));
    fake.card()[0].path = path;
    let before = fake.bridge.world.clone();
    assert_eq!(fake.links(Step::Automatic).linked, 0);
    assert_eq!(fake.replaced, [proxy(0)]);
    assert_eq!(fake.bridge.world, before);

    // They deleted it. At first, a colleague may just have added it.
    let mut fake = Fake::shoot(1);
    fake.bridge.world.projects[0].timelines.clear();
    fake.card().clear();
    fake.known(Step::Automatic);
    assert!(fake.replaced.is_empty());
    fake.found.links[0].age = DAY;
    fake.known(Step::Automatic);
    assert_eq!(fake.replaced, [proxy(0)]);
    assert!(fake.clips().is_empty());

    // They renamed it: it is still the clip of this file.
    let mut fake = Fake::shoot(1);
    fake.card()[0].name = "Interview".to_owned();
    fake.known(Step::Automatic);
    assert!(fake.is_linked(0));
    assert_eq!(fake.clips()[0].name, "Interview");
}

#[test]
fn a_person_who_asks_settles_what_is_gone() {
    let mut fake = Fake::shoot(2);
    fake.found.links[0].original = None;
    fake.found.links[0].age = 3600;
    fake.bridge.world.projects[0].timelines.clear();
    fake.card().remove(0);
    fake.known(Step::Import);
    assert_eq!(fake.replaced, [proxy(0), proxy(1)]);
}

#[test]
fn another_framing_waits_for_a_person() {
    let mut fake = Fake::shoot(2).reframed(0);
    let links = fake.links(Step::Automatic);
    assert_eq!(links.linked, 1);
    assert_eq!(links.kept[&Kept::Doubt].names, [original(0)]);
    assert_eq!(fake.replaced, [proxy(1)]);
    // Not looked at again by itself, nor agreed by who only imports.
    let calls = fake.bridge.calls;
    fake.known(Step::Automatic);
    assert_eq!(fake.bridge.calls, calls);
    let links = fake.links(Step::Import);
    assert_eq!(links.kept[&Kept::Doubt].count, 1);

    let links = fake.links(Step::Link);
    assert!(links.kept.is_empty() && fake.is_linked(0));
    assert_eq!(links.linked, 1);
}

#[test]
fn a_timeline_that_moves_stops_everything() {
    for fault in [ReplaceFault::Moves, ReplaceFault::MovesForGood] {
        let mut fake = Fake::shoot(3);
        fake.bridge.world.replace_fault = Some(fault);
        let links = fake.links(Step::Automatic);
        assert!(links.stopped && links.linked == 0);
        assert!(fake.replaced.is_empty());
        let version = fake.bridge.world.version.clone();
        assert_eq!(fake.shelf().tried().version, version);
        // Only what a person asks by name goes on.
        fake.bridge.world.replace_fault = None;
        for step in [Step::Automatic, Step::Import] {
            assert!(fake.links(step).stopped);
        }
        assert!(!fake.is_linked(1));
        let links = fake.links(Step::Link);
        assert!(!links.stopped && links.linked == 3);
    }
}

#[test]
fn a_refusal_is_tried_again_later() {
    let mut fake = Fake::shoot(2);
    fake.bridge.world.bins_locked = true;
    let answer = fake.answer(Step::Automatic);
    assert_eq!(reason_of(&answer), ("originals_refused", vec![]));
    fake.bridge.world.bins_locked = false;
    assert_eq!(fake.links(Step::Automatic).linked, 2);
}

#[test]
fn only_the_same_take_is_linked() {
    let mut fake = Fake::shoot(2);
    let short = Media {
        frames: 90,
        ..Media::default()
    };
    write_old(&at(&fake.project(), &original(0)), &short);
    let links = fake.links(Step::Link);
    assert_eq!(links.kept[&Kept::Different].names, [original(0)]);
    assert!(!fake.is_linked(0) && fake.is_linked(1));
    // Another machine did it, or the file is gone: nothing more to say.
    fake.found.links.remove(0);
    assert!(fake.links(Step::Automatic).kept.is_empty());
}

#[test]
fn a_grade_made_on_a_proxy_is_told_until_a_person_asks() {
    let mut fake = Fake::shoot(1);
    fake.bridge.world.graded = true;
    let links = fake.links(Step::Automatic);
    assert_eq!(links.graded.names, [original(0)]);
    assert_eq!(fake.links(Step::Automatic).graded.count, 1);
    assert_eq!(fake.links(Step::Import).graded.count, 0);
}

#[test]
fn a_person_stops_the_links() {
    let fake = Fake::shoot(1);
    let look = fake.looks + 1;
    let mut fake = fake.at(look, |fake| {
        let known = fake.known(Step::Look);
        assert!(known.linking && !known.importing);
        assert!(fake.known(Step::Stop).stopping);
    });
    let known = fake.known(Step::Automatic);
    assert!(known.paused && !known.linking);
    assert!(!fake.is_linked(0));
    fake.known(Step::Import);
    assert!(fake.is_linked(0));
}

#[test]
fn a_server_that_does_not_answer_is_told_the_next_time() {
    let mut fake = Fake::shoot(1);
    fake.offline = true;
    let answer = fake.answer(Step::Automatic);
    assert_eq!(reason_of(&answer), ("error", vec!["offline"]));
    assert!(fake.is_linked(0) && fake.replaced.is_empty());
    let world: World = fake.bridge.world.clone();
    fake.offline = false;
    fake.known(Step::Automatic);
    assert_eq!(fake.replaced, [proxy(0)]);
    assert_eq!(fake.bridge.world, world);
}

#[test]
fn the_person_is_told_once_and_another_version_gets_its_chance() {
    let mut fake = Fake::shoot(1);
    fake.bridge.world.replace_fault = Some(ReplaceFault::Moves);
    fake.known(Step::Automatic);
    let (teller, mut told) = crate::notify::channel();
    let mut importer = Importer::telling(teller);
    let (volume, shelf) = (fake.volume(), fake.shelf());
    let open = banc_resolve::bridge::Project {
        id: "p1".to_owned(),
        name: "Film".to_owned(),
    };
    let mut look = |version: &str| {
        let moment = Moment {
            open: Some(&open),
            version,
            consolidating: false,
            now: NOW,
        };
        importer.look(&volume, moment, &mut |_| Err(io::ErrorKind::Other.into()));
    };
    let version = fake.bridge.world.version.clone();
    look(&version);
    look(&version);
    assert!(shelf.tried().stopped);
    look("22.0");
    assert!(!shelf.tried().stopped);
    let event = told.try_recv().unwrap();
    let project = "Film".to_owned();
    assert_eq!(event, banc_proto::news::Event::OriginalsStopped { project });
    assert!(told.try_recv().is_err());
}
