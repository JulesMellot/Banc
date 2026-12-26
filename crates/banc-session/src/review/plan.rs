//! What to add to a timeline for the comments of an export, and where. Pure:
//! everything it needs was read before.

use std::collections::{BTreeMap, BTreeSet};

use banc_proto::hash::Hash;
use banc_proto::news::clean;
use banc_proto::review::{picture_name, Comment, Reviewed};
use banc_resolve::review::{Marker, NewMarker, NewPicture, Shown, MARK};
use serde::Serialize;

/// A comment to do, and one that is done.
const COLORS: [&str; 2] = ["Red", "Green"];
/// Of a marker, in characters: Resolve shows it in a small window.
const LONGEST_NOTE: usize = 2_000;
/// How long a drawing stays, in seconds.
const STAYS: f64 = 2.0;
/// "23.976" is 24000/1001 rounded. The closest two rates are 0.02 apart.
const SAME_RATE: f64 = 0.005;
/// A picture of another shape would fall beside what it shows.
const SAME_SHAPE: f64 = 0.01;

/// Where the first picture of the export is in the timeline.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Start {
    /// By its own time code.
    #[default]
    File,
    /// At the first frame of the timeline.
    Timeline,
    /// At a time code that a person read.
    At(String),
}

/// Why the place of the comments cannot be known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The timeline has other frames per second than the export.
    OtherRate,
    /// Resolve does not say those of the timeline.
    UnknownRate,
    /// The export has no time code, or one that does not count as the
    /// timeline does. A person has to say where it starts.
    StartNeeded,
    /// What a person typed is not a time code of this timeline.
    BadStart,
}

/// What tells that the timeline is not the one of the export any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Doubt {
    /// The export is of a timeline with another name, or nobody knows.
    Name,
    Length,
    /// A version of the project was published after the export.
    Project,
}

pub fn doubts(shown: &Shown, export: &Reviewed) -> Vec<Doubt> {
    let name = export.timeline.as_deref() != Some(shown.name.as_str());
    let found = [
        (name, Doubt::Name),
        (i64::from(export.frames) != shown.frames, Doubt::Length),
        (export.changed_since, Doubt::Project),
    ];
    let found = found.into_iter().filter(|(is, _)| *is);
    found.map(|(_, doubt)| doubt).collect()
}

/// The export to propose: the newest one of the open timeline.
pub fn suggested(shown: &Shown, exports: &[Reviewed]) -> Option<i64> {
    let ours = exports
        .iter()
        .filter(|one| one.timeline.as_ref() == Some(&shown.name));
    ours.max_by_key(|one| (one.at, one.id)).map(|one| one.id)
}

/// A time code as a number of frames, at so many whole frames per second.
fn frames_of(text: &str, per_second: i64, drop_frame: bool) -> Option<i64> {
    let parts: Vec<_> = text.trim().split([':', ';']).collect();
    let number = |part: &&str| {
        let is_number = matches!(part.len(), 1..=2) && part.bytes().all(|b| b.is_ascii_digit());
        is_number.then(|| part.parse::<i64>().ok()).flatten()
    };
    let parts: Option<Vec<_>> = parts.iter().map(number).collect();
    let [hours, minutes, seconds, frames] = parts?[..] else {
        return None;
    };
    if hours > 23 || minutes > 59 || seconds > 59 || frames >= per_second {
        return None;
    }
    let minutes = hours * 60 + minutes;
    let all = (minutes * 60 + seconds) * per_second + frames;
    if !drop_frame {
        return Some(all);
    }
    // Two numbers, or four, are skipped each minute, but not every tenth.
    let skipped = per_second / 15;
    if minutes % 10 != 0 && seconds == 0 && frames < skipped {
        return None;
    }
    Some(all - skipped * (minutes - minutes / 10))
}

/// The frames per second of the timeline, and whether its time code skips
/// numbers, which only makes sense at 29.97 and 59.94.
fn rate_of(shown: &Shown) -> Option<(f64, bool)> {
    let mut parts = shown.rate.split_whitespace();
    let rate = parts.next()?.parse::<f64>().ok()?;
    let skips = shown.drop_frame || parts.next() == Some("DF");
    let may_skip = [29.97, 59.94]
        .iter()
        .any(|one| (one - rate).abs() <= SAME_RATE);
    (rate.is_finite() && rate >= 1.0).then_some((rate, skips && may_skip))
}

/// Frame of the timeline, from its start, where the export begins.
pub fn offset(shown: &Shown, export: &Reviewed, start: &Start) -> Result<i64, Refusal> {
    let (rate, drop_frame) = rate_of(shown).ok_or(Refusal::UnknownRate)?;
    let (number, over) = export.rate;
    if ((f64::from(number) / f64::from(over.max(1))) - rate).abs() > SAME_RATE {
        return Err(Refusal::OtherRate);
    }
    match start {
        Start::Timeline => Ok(0),
        Start::At(text) => frames_of(text, rate.round() as i64, drop_frame)
            .map(|frames| frames - shown.start)
            .ok_or(Refusal::BadStart),
        Start::File => export
            .start_frame
            .filter(|_| export.drop_frame == drop_frame)
            .map(|frames| i64::from(frames) - shown.start)
            .ok_or(Refusal::StartNeeded),
    }
}

/// The size of the pictures, `None` if they would not fall in place.
pub fn size(shown: &Shown, export: &Reviewed) -> Option<(u32, u32)> {
    let width: u32 = shown.width.trim().parse().ok()?;
    let height: u32 = shown.height.trim().parse().ok()?;
    let largest = 1..=super::picture::MOST_SIDE;
    if !largest.contains(&width) || !largest.contains(&height) {
        return None;
    }
    let shape = |(width, height): (u32, u32)| f64::from(width) / f64::from(height.max(1));
    let (ours, theirs) = (shape((width, height)), shape((export.width, export.height)));
    ((ours / theirs - 1.0).abs() <= SAME_SHAPE).then_some((width, height))
}

/// What a person wrote, as text of a marker: lines, and nothing that a
/// terminal or a reader would take for something else.
fn lines(text: &str) -> String {
    let lines = text.lines().map(|line| {
        let hidden = |c: &char| {
            !c.is_control()
                && !matches!(c, '\u{200b}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        };
        line.chars().filter(hidden).collect::<String>()
    });
    lines.collect::<Vec<_>>().join("\n").trim().to_owned()
}

/// What tells whether a person changed a marker since Banc wrote it.
fn digest(color: &str, name: &str, note: &str) -> String {
    let text = format!("{color}\0{name}\0{note}");
    Hash::of(text.as_bytes()).to_string()[..16].to_owned()
}

/// The comment of a marker, and whether it is as Banc wrote it.
fn known(marker: &Marker) -> Option<(i64, bool)> {
    let custom = marker.custom.as_deref()?.strip_prefix(MARK)?;
    let (comment, written) = custom.split_once(':').unwrap_or((custom, ""));
    let same = digest(&marker.color, &marker.name, &marker.note) == written;
    Some((comment.parse().ok()?, same))
}

/// The marker of a comment: in green once it is done, with the answers below
/// it and, if its drawing is not in the timeline, where to see it.
fn marker(comment: &Comment, answers: &[&Comment], page: Option<&str>, frame: i64) -> NewMarker {
    let mut note = lines(&comment.text);
    for answer in answers {
        note.push_str(&format!(
            "\n\n{} : {}",
            clean(&answer.name),
            lines(&answer.text)
        ));
    }
    let end = page.map(|page| format!("\n\n{page}")).unwrap_or_default();
    let room = LONGEST_NOTE.saturating_sub(end.chars().count());
    if note.chars().count() > room {
        note = note.chars().take(room.saturating_sub(1)).collect();
        note.push('…');
    }
    let note = format!("{note}{end}").trim().to_owned();
    let name = clean(&comment.name);
    let color = COLORS[usize::from(comment.done)];
    NewMarker {
        frame,
        color: color.to_owned(),
        custom: format!("{MARK}{}:{}", comment.id, digest(color, &name, &note)),
        name,
        note,
        instead: None,
    }
}

/// A comment, and where it is in the timeline.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Placed<'a> {
    comment: &'a Comment,
    frame: i64,
}

/// The comments of an export on a timeline.
#[derive(Debug)]
pub struct Plan<'a> {
    shown: &'a Shown,
    comments: Vec<Placed<'a>>,
    answers: BTreeMap<i64, Vec<&'a Comment>>,
    /// Before the timeline or after its end.
    pub outside: usize,
    /// Of the pictures. `None`: they would not fall in place.
    pub size: Option<(u32, u32)>,
    /// Of the timeline.
    rate: f64,
}

/// How many of what. The window shows it before anything is added.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    /// In the timeline, already there or not.
    pub comments: usize,
    pub drawings: usize,
    pub comments_there: usize,
    pub drawings_there: usize,
    /// Markers of Banc to bring up to date: an answer, a comment that is done.
    pub updates: usize,
    /// Comments that fall outside the timeline.
    pub outside: usize,
    /// The timeline has another shape than the export: the drawings can only
    /// be seen on the page.
    pub other_shape: bool,
}

impl<'a> Plan<'a> {
    pub fn new(shown: &'a Shown, export: &Reviewed, all: &'a [Comment], offset: i64) -> Self {
        let mut comments = Vec::new();
        let mut answers: BTreeMap<i64, Vec<&Comment>> = BTreeMap::new();
        let mut outside = 0;
        for comment in all {
            if let Some(parent) = comment.parent {
                answers.entry(parent).or_default().push(comment);
                continue;
            }
            let frame = offset + i64::from(comment.frame);
            if (0..shown.frames).contains(&frame) {
                comments.push(Placed { comment, frame });
            } else {
                outside += 1;
            }
        }
        comments.sort_by_key(|placed| (placed.frame, placed.comment.id));
        Self {
            shown,
            comments,
            answers,
            outside,
            size: size(shown, export),
            rate: rate_of(shown).map_or(25.0, |(rate, _)| rate),
        }
    }

    fn has_picture(&self, comment: i64) -> bool {
        let start = format!("comment-{comment}-");
        let mut pictures = self.shown.pictures.iter();
        pictures.any(|picture| picture.name.starts_with(&start))
    }

    fn drawn(&self) -> impl Iterator<Item = &Placed<'a>> {
        let all = self.comments.iter();
        all.filter(|placed| placed.comment.drawing.is_some())
    }

    pub fn counts(&self) -> Counts {
        let markers: BTreeMap<_, _> = self.shown.markers.iter().filter_map(known).collect();
        let there = self.comments.iter().map(|placed| placed.comment.id);
        // As they would be with every drawing in its place.
        let pictures = self.drawn().map(|placed| placed.comment.id).collect();
        let (new, _) = self.markers(&pictures, "");
        Counts {
            comments: self.comments.len(),
            drawings: self.drawn().count(),
            comments_there: there.filter(|id| markers.contains_key(id)).count(),
            drawings_there: self
                .drawn()
                .filter(|placed| self.has_picture(placed.comment.id))
                .count(),
            updates: new.iter().filter(|one| one.instead.is_some()).count(),
            outside: self.outside,
            other_shape: self.size.is_none(),
        }
    }

    /// The drawings that are not in the timeline yet, each with the comment
    /// it is of. `path` gives the file of a picture, by its name.
    pub fn pictures(&self, path: impl Fn(&str) -> std::path::PathBuf) -> Vec<(i64, NewPicture)> {
        let Some((width, height)) = self.size else {
            return Vec::new();
        };
        let longest = ((self.rate * STAYS).round() as i64).max(1);
        let missing = self
            .drawn()
            .filter(|one| !self.has_picture(one.comment.id))
            .map(|one| {
                let next = self.drawn().map(|other| other.frame);
                let next = next.filter(|frame| *frame > one.frame).min();
                // The timeline must not become longer.
                let end = next.unwrap_or(self.shown.frames).min(self.shown.frames);
                let id = one.comment.id;
                let picture = NewPicture {
                    path: path(&picture_name(id, width, height)),
                    start: one.frame,
                    length: (end - one.frame).min(longest),
                };
                (id, picture)
            });
        missing.collect()
    }

    /// The markers to add or to replace, and how many comments found no free
    /// frame. `pictures`: the comments whose drawing is in the timeline.
    /// `page` is the address of the export, empty if nobody knows it.
    pub fn markers(&self, pictures: &BTreeSet<i64>, page: &str) -> (Vec<NewMarker>, usize) {
        let markers = &self.shown.markers;
        let there: BTreeMap<i64, (&Marker, bool)> = markers
            .iter()
            .filter_map(|marker| known(marker).map(|(id, same)| (id, (marker, same))))
            .collect();
        // One frame holds one marker, whoever put it.
        let mut taken: BTreeSet<_> = markers.iter().map(|marker| marker.frame).collect();
        let near = self.rate.round() as i64;
        let (mut found, mut crowded) = (Vec::new(), 0);
        for Placed { comment, frame } in &self.comments {
            let answers = self.answers.get(&comment.id);
            let answers = answers.map(Vec::as_slice).unwrap_or_default();
            let elsewhere = comment.drawing.is_some() && !pictures.contains(&comment.id);
            let page = (elsewhere && !page.is_empty()).then(|| format!("{page}/{}", comment.id));
            let new = |frame| marker(comment, answers, page.as_deref(), frame);
            match there.get(&comment.id) {
                // Someone changed it: it is theirs now.
                Some((_, false)) => {}
                Some((old, true)) => {
                    let mut new = new(old.frame);
                    if Some(&new.custom) != old.custom.as_ref() {
                        new.instead.clone_from(&old.custom);
                        found.push(new);
                    }
                }
                None => {
                    let mut frames = *frame..(*frame + near).min(self.shown.frames);
                    match frames.find(|frame| !taken.contains(frame)) {
                        Some(frame) => {
                            taken.insert(frame);
                            found.push(new(frame));
                        }
                        None => crowded += 1,
                    }
                }
            }
        }
        (found, crowded)
    }

    /// The comments whose drawing is in the timeline already.
    pub fn drawings_there(&self) -> BTreeSet<i64> {
        let drawn = self.drawn().map(|placed| placed.comment.id);
        drawn.filter(|id| self.has_picture(*id)).collect()
    }
}

#[cfg(test)]
mod tests {
    use banc_proto::review::{Drawing, Ink, Stroke, Tool};
    use banc_resolve::review::Picture;

    use super::*;

    fn shown() -> Shown {
        Shown {
            id: "t1".to_owned(),
            name: "Montage".to_owned(),
            start: 90_000,
            frames: 1_000,
            rate: "25".to_owned(),
            width: "1920".to_owned(),
            height: "1080".to_owned(),
            ..Shown::default()
        }
    }

    fn export() -> Reviewed {
        Reviewed {
            id: 3,
            link: 2,
            title: "Film".to_owned(),
            number: 1,
            path: "Exports/film.mp4".to_owned(),
            timeline: Some("Montage".to_owned()),
            at: 0,
            width: 1280,
            height: 720,
            rate: (25, 1),
            frames: 1_000,
            start_frame: Some(90_000),
            drop_frame: false,
            comments: 1,
            drawings: 0,
            project_version: None,
            changed_since: false,
        }
    }

    fn comment(id: i64, frame: u32) -> Comment {
        Comment {
            id,
            parent: None,
            team: false,
            name: "Lou".to_owned(),
            text: "Trop sombre".to_owned(),
            frame,
            drawing: None,
            at: 0,
            done: false,
        }
    }

    fn drawn(id: i64, frame: u32) -> Comment {
        let stroke = Stroke {
            tool: Tool::Pen,
            color: Ink::Red,
            points: vec![[1, 1]],
        };
        Comment {
            drawing: Some(Drawing {
                strokes: vec![stroke],
            }),
            ..comment(id, frame)
        }
    }

    /// What Resolve shows once these markers are there.
    fn put(shown: &mut Shown, new: Vec<NewMarker>) {
        for new in new {
            if new.instead.is_some() {
                shown.markers.retain(|marker| marker.custom != new.instead);
            }
            shown.markers.push(Marker {
                frame: new.frame,
                color: new.color,
                name: new.name,
                note: new.note,
                custom: Some(new.custom),
            });
        }
    }

    fn markers(shown: &Shown, comments: &[Comment]) -> Vec<NewMarker> {
        Plan::new(shown, &export(), comments, 0)
            .markers(&BTreeSet::new(), "")
            .0
    }

    #[test]
    fn the_place_comes_from_the_time_code() {
        let at = |start_frame, start: &Start| {
            let export = Reviewed {
                start_frame,
                ..export()
            };
            offset(&shown(), &export, start)
        };
        assert_eq!(at(Some(90_000), &Start::File), Ok(0));
        // The export of a part of the timeline.
        assert_eq!(at(Some(90_250), &Start::File), Ok(250));
        assert_eq!(at(None, &Start::File), Err(Refusal::StartNeeded));
        assert_eq!(at(None, &Start::Timeline), Ok(0));
        let typed = |text: &str| at(None, &Start::At(text.to_owned()));
        assert_eq!(typed("01:00:10:00"), Ok(250));
        assert_eq!(typed(" 1:0:10:5 "), Ok(255));
        for bad in [
            "",
            "01:00:10",
            "01:00:10:25",
            "01:60:00:00",
            "a:0:0:0",
            "-1:0:0:0",
            "1:2:3:4:5",
        ] {
            assert_eq!(typed(bad), Err(Refusal::BadStart), "{bad}");
        }
    }

    #[test]
    fn another_rate_is_refused_whatever_the_start() {
        let with = |rate: &str, fraction, start: &Start| {
            let shown = Shown {
                rate: rate.to_owned(),
                ..shown()
            };
            let export = Reviewed {
                rate: fraction,
                ..export()
            };
            offset(&shown, &export, start).err()
        };
        assert_eq!(with("23.976", (24_000, 1_001), &Start::File), None);
        assert_eq!(with("29.97", (30_000, 1_001), &Start::File), None);
        assert_eq!(with("59.94", (60_000, 1_001), &Start::File), None);
        for start in [Start::File, Start::Timeline] {
            assert_eq!(
                with("24", (24_000, 1_001), &start),
                Some(Refusal::OtherRate)
            );
            assert_eq!(with("25", (50, 1), &start), Some(Refusal::OtherRate));
            assert_eq!(with("", (25, 1), &start), Some(Refusal::UnknownRate));
            assert_eq!(with("NaN", (25, 1), &start), Some(Refusal::UnknownRate));
        }
    }

    #[test]
    fn a_time_code_that_skips_numbers() {
        assert_eq!(frames_of("01:00:00;00", 30, true), Some(107_892));
        assert_eq!(frames_of("00:01:00;02", 30, true), Some(1_800));
        assert_eq!(frames_of("00:01:00;01", 30, true), None);
        assert_eq!(frames_of("00:10:00;00", 30, true), Some(17_982));
        assert_eq!(frames_of("00:01:00;04", 60, true), Some(3_600));
        assert_eq!(frames_of("01:00:00:00", 30, false), Some(108_000));
        // Counted in another way than the timeline: a person has to say.
        let export = Reviewed {
            drop_frame: true,
            rate: (30_000, 1_001),
            ..export()
        };
        let with = |rate: &str, drop_frame, start: &Start| {
            let shown = Shown {
                rate: rate.to_owned(),
                drop_frame,
                ..shown()
            };
            offset(&shown, &export, start)
        };
        assert_eq!(
            with("29.97", false, &Start::File),
            Err(Refusal::StartNeeded)
        );
        assert_eq!(with("29.97", false, &Start::Timeline), Ok(0));
        assert_eq!(with("29.97", true, &Start::File), Ok(0));
        assert_eq!(with("29.97 DF", false, &Start::File), Ok(0));
    }

    #[test]
    fn what_changed_since_is_told() {
        assert_eq!(doubts(&shown(), &export()), []);
        let other = Reviewed {
            timeline: None,
            frames: 999,
            changed_since: true,
            ..export()
        };
        assert_eq!(
            doubts(&shown(), &other),
            [Doubt::Name, Doubt::Length, Doubt::Project]
        );
    }

    #[test]
    fn the_newest_export_of_the_timeline_is_proposed() {
        let one = |id, at, timeline: Option<&str>| Reviewed {
            id,
            at,
            timeline: timeline.map(str::to_owned),
            ..export()
        };
        let all = [
            one(1, 10, Some("Montage")),
            one(2, 30, Some("Montage")),
            one(3, 20, Some("Montage")),
            one(4, 99, Some("Teaser")),
            one(5, 99, None),
        ];
        assert_eq!(suggested(&shown(), &all), Some(2));
        assert_eq!(suggested(&shown(), &all[3..]), None);
    }

    #[test]
    fn a_second_time_adds_nothing() {
        let mut shown = shown();
        let comments = [comment(1, 10), comment(2, 10), comment(3, 1_000)];
        let new = markers(&shown, &comments);
        // One marker for each frame; the last comment is after the end.
        let places: Vec<_> = new.iter().map(|one| one.frame).collect();
        assert_eq!(places, [10, 11]);
        put(&mut shown, new);
        assert_eq!(markers(&shown, &comments), []);
        let counts = Plan::new(&shown, &export(), &comments, 0).counts();
        let expected = Counts {
            comments: 2,
            comments_there: 2,
            outside: 1,
            ..Counts::default()
        };
        assert_eq!(counts, expected);
    }

    #[test]
    fn an_answer_and_a_comment_that_is_done_change_the_marker() {
        let mut shown = shown();
        let mut comments = vec![comment(1, 10)];
        let new = markers(&shown, &comments);
        put(&mut shown, new);
        // Someone moved it: it stays where it is.
        shown.markers[0].frame = 40;
        comments.push(Comment {
            parent: Some(1),
            name: "Paul".to_owned(),
            text: "Corrigé".to_owned(),
            ..comment(2, 10)
        });
        comments[0].done = true;
        let counts = Plan::new(&shown, &export(), &comments, 0).counts();
        assert_eq!((counts.comments_there, counts.updates), (1, 1));
        let new = markers(&shown, &comments);
        assert_eq!(new.len(), 1);
        assert_eq!((new[0].frame, new[0].color.as_str()), (40, "Green"));
        assert_eq!(new[0].note, "Trop sombre\n\nPaul : Corrigé");
        assert_eq!(new[0].instead, shown.markers[0].custom);
        put(&mut shown, new);
        assert_eq!(markers(&shown, &comments), []);
    }

    #[test]
    fn a_marker_that_someone_changed_is_theirs() {
        let mut shown = shown();
        let mut comments = [comment(1, 10)];
        let new = markers(&shown, &comments);
        put(&mut shown, new);
        shown.markers[0].note.push_str(" (vu)");
        comments[0].done = true;
        assert_eq!(markers(&shown, &comments), []);
        let counts = Plan::new(&shown, &export(), &comments, 0).counts();
        assert_eq!((counts.comments_there, counts.updates), (1, 0));
    }

    #[test]
    fn a_frame_that_is_taken_gives_the_next_one() {
        let mut shown = shown();
        let theirs = |frame| Marker {
            frame,
            ..Marker::default()
        };
        shown.markers = (10..13).map(theirs).collect();
        assert_eq!(markers(&shown, &[comment(1, 10)])[0].frame, 13);
        // Not beyond a second, nor after the end.
        shown.markers = (10..35).map(theirs).collect();
        let comments = [comment(1, 10)];
        let plan = Plan::new(&shown, &export(), &comments, 0);
        assert_eq!(plan.markers(&BTreeSet::new(), ""), (Vec::new(), 1));
        shown.markers = vec![theirs(999)];
        let comments = [comment(1, 999)];
        let plan = Plan::new(&shown, &export(), &comments, 0);
        assert_eq!(plan.markers(&BTreeSet::new(), ""), (Vec::new(), 1));
    }

    #[test]
    fn a_drawing_stays_until_the_next_one_or_the_end() {
        let shown = shown();
        let comments = [drawn(1, 100), drawn(2, 100), drawn(3, 120), drawn(4, 980)];
        let plan = Plan::new(&shown, &export(), &comments, 0);
        let pictures = plan.pictures(|name| name.into());
        let places: Vec<_> = pictures
            .iter()
            .map(|(id, one)| (*id, one.start, one.length))
            .collect();
        assert_eq!(
            places,
            [(1, 100, 20), (2, 100, 20), (3, 120, 50), (4, 980, 20)]
        );
        assert_eq!(pictures[0].1.path.to_str(), Some("comment-1-1920x1080.png"));
    }

    #[test]
    fn a_drawing_that_is_there_is_not_added_again() {
        let mut shown = shown();
        shown.pictures.push(Picture {
            name: "comment-1-1280x720.png".to_owned(),
            start: 5,
            end: 9,
            ours: false,
        });
        let comments = [drawn(1, 100), drawn(11, 200)];
        let plan = Plan::new(&shown, &export(), &comments, 0);
        let new: Vec<_> = plan.pictures(|name| name.into());
        assert_eq!(new.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [11]);
        assert_eq!(plan.drawings_there(), [1].into());
        assert_eq!(plan.counts().drawings_there, 1);
    }

    #[test]
    fn without_its_drawing_a_marker_says_where_to_see_it() {
        let shown = shown();
        let comments = [drawn(1, 100), comment(2, 200)];
        let plan = Plan::new(&shown, &export(), &comments, 0);
        let page = "https://banc.example/review/#team-2";
        let (new, _) = plan.markers(&BTreeSet::new(), page);
        assert_eq!(new[0].note, format!("Trop sombre\n\n{page}/1"));
        assert_eq!(new[1].note, "Trop sombre");
        let (new, _) = plan.markers(&[1].into(), page);
        assert_eq!(new[0].note, "Trop sombre");
        // An export of another shape: no picture would fall in place.
        let square = Reviewed {
            width: 1080,
            height: 1080,
            ..export()
        };
        let plan = Plan::new(&shown, &square, &comments, 0);
        assert!(plan.pictures(|name| name.into()).is_empty());
        assert!(plan.counts().other_shape);
    }

    #[test]
    fn what_people_typed_is_only_text() {
        let shown = shown();
        let typed = Comment {
            name: "L\u{202e}ou\n\u{1b}[31m".to_owned(),
            text: "un\r\n\u{7}deux\u{202e} \u{2066}\t$(x) {y}".to_owned(),
            ..comment(1, 0)
        };
        let long = Comment {
            text: "é".repeat(5_000),
            ..drawn(2, 50)
        };
        let comments = [typed, long];
        let plan = Plan::new(&shown, &export(), &comments, 0);
        let (new, _) = plan.markers(&BTreeSet::new(), "https://banc.example/a");
        assert_eq!(new[0].note, "un\ndeux $(x) {y}");
        assert!(!new[0]
            .name
            .contains(|c: char| c.is_control() || c == '\u{202e}'));
        assert_eq!(new[1].note.chars().count(), LONGEST_NOTE);
        assert!(new[1].note.ends_with("…\n\nhttps://banc.example/a/2"));
    }
}
