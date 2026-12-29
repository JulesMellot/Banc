//! `banc-session review`: what people said of an export, in the timeline open
//! in Resolve. Only when a person asks, and first it only looks.
//!
//! A comment becomes a marker, and a drawing a picture on a track that Banc
//! adds. The picture is a file of the project like any other, so it reaches
//! the other workstations by itself. If Resolve does not take a picture, the
//! marker says where to see the drawing. See `docs/projects.md`.

mod picture;
mod plan;

use std::collections::BTreeSet;
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use banc_platform::volume::is_present;
use banc_proto::folders::Layout;
use banc_proto::local::VolumeState;
use banc_proto::project::{self, valid_name, Reply, LOCAL_DIR};
use banc_proto::review::{Comment, Drawing, Reviewed};
use banc_resolve::review::{
    AddReview, Adding, Clearing, NewMarker, NewPicture, RemoveReview, ReviewLook, Shown,
};
use banc_resolve::rushes::Place;
use serde::Serialize;

use crate::folders;
use crate::presence::team_library;
use crate::versions::{is_synchronized, linked, reason, Desk};

pub use plan::{Counts, Doubt, Refusal, Start};

/// One call of the bridge for so many of them: Resolve answers nobody
/// meanwhile, and a call has a limit.
const PICTURES_AT_ONCE: usize = 20;
const MARKERS_AT_ONCE: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Changes nothing.
    Look(Choice),
    Add {
        choice: Choice,
        /// The timeline that was shown to the person, by its identifier.
        timeline: Option<String>,
    },
    Remove {
        timeline: Option<String>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    /// Without it, the newest export of the open timeline.
    pub export: Option<i64>,
    pub start: Start,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Answer {
    Found(Box<Found>),
    Added {
        timeline: String,
        /// Markers, new or brought up to date.
        comments: usize,
        drawings: usize,
        /// Drawings that Resolve did not take: their marker has the address.
        by_address: usize,
        /// Comments without a marker: no free frame, or Resolve refused.
        left: usize,
        /// Outside the timeline.
        outside: usize,
    },
    Removed {
        timeline: String,
        /// Tracks and pictures that someone changed, which stay.
        kept: usize,
        /// What Resolve did not take away.
        left: usize,
    },
    /// Like those of `banc-session open`.
    Blocked {
        reason: &'static str,
        detail: Vec<String>,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Found {
    /// The open timeline.
    pub timeline: String,
    pub timeline_id: String,
    /// What Banc added to it before, whatever the export.
    pub markers: usize,
    pub pictures: usize,
    /// The drawings show: they would be in a render of the person.
    pub drawings_on: bool,
    /// The exports that someone commented on, newest first.
    pub exports: Vec<Export>,
    /// The one that was chosen, or that is proposed.
    pub chosen: Option<i64>,
    pub doubts: Vec<Doubt>,
    /// Why nothing can be added, with the chosen export.
    pub refused: Option<Refusal>,
    pub counts: Option<Counts>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Export {
    pub id: i64,
    pub title: String,
    pub number: i64,
    /// Name of the file.
    pub file: String,
    pub timeline: Option<String>,
    pub at: i64,
    pub comments: u32,
    pub drawings: u32,
    /// The version of the project when it came out.
    pub version: Option<u32>,
}

impl From<&Reviewed> for Export {
    fn from(export: &Reviewed) -> Self {
        let file = export.path.rsplit('/').next().unwrap_or(&export.path);
        Self {
            id: export.id,
            title: export.title.clone(),
            number: export.number,
            file: file.to_owned(),
            timeline: export.timeline.clone(),
            at: export.at,
            comments: export.comments,
            drawings: export.drawings,
            version: export.project_version,
        }
    }
}

fn blocked(reason: &'static str) -> Answer {
    let detail = Vec::new();
    Answer::Blocked { reason, detail }
}

fn failed(code: String) -> Answer {
    Answer::Blocked {
        reason: "error",
        detail: vec![code],
    }
}

/// With its disk unplugged, a project is not one that is not here.
pub fn unplugged(volume: VolumeState) -> Option<Answer> {
    (volume == VolumeState::Missing).then(|| failed("volume_missing".to_owned()))
}

pub fn answer(desk: &mut dyn Desk, volume: &Path, name: &str, step: Step) -> Answer {
    // The error is what blocks.
    let done = match step {
        Step::Look(choice) => look(desk, volume, name, &choice),
        Step::Add { choice, timeline } => add(desk, volume, name, &choice, timeline),
        Step::Remove { timeline } => remove(desk, volume, name, timeline),
    };
    done.unwrap_or_else(|blocked| blocked)
}

/// The folder of the project, and its project of Resolve.
fn enter(volume: &Path, name: &str) -> Result<(PathBuf, Place), Answer> {
    // The name is a folder here.
    let folder = valid_name(name).then(|| volume.join(name));
    let folder = folder.filter(|folder| is_synchronized(folder));
    let folder = folder.ok_or_else(|| blocked("not_synchronized"))?;
    let project = linked(&folder).ok_or_else(|| blocked("never_opened"))?;
    let place = Place {
        library: team_library(),
        project: project.id,
    };
    Ok((folder, place))
}

fn shown(desk: &mut dyn Desk, place: &Place, wanted: Option<&str>) -> Result<Shown, Answer> {
    let look = desk.bridge().look_at_review(place);
    let shown = match look.map_err(|error| blocked(reason(&error)))? {
        ReviewLook::Found(shown) => *shown,
        ReviewLook::NoTimeline => return Err(blocked("no_timeline")),
        ReviewLook::OtherLibrary => return Err(blocked("library_not_selected")),
        ReviewLook::OtherProject => return Err(blocked("other_project")),
    };
    if wanted.is_some_and(|wanted| wanted != shown.id) {
        return Err(blocked("other_timeline"));
    }
    Ok(shown)
}

/// The exports that someone commented on, and the address of the server.
fn exports(desk: &mut dyn Desk, project: i64) -> Result<(Vec<Reviewed>, String), String> {
    let (mut all, mut after) = (Vec::<Reviewed>::new(), 0);
    loop {
        let request = project::Request::Reviews { project, after };
        let Reply::Reviews {
            reviews,
            more,
            address,
        } = desk.server(request)?
        else {
            return Err("bad_request".to_owned());
        };
        let last = reviews.last().map(|one| one.id);
        all.extend(reviews);
        match last {
            // Also ends on a server that would repeat itself.
            Some(last) if more && last > after => after = last,
            _ => return Ok((all, address.unwrap_or_default())),
        }
    }
}

fn comments(desk: &mut dyn Desk, project: i64, review: i64) -> Result<Vec<Comment>, String> {
    let (mut all, mut after) = (Vec::<Comment>::new(), 0);
    loop {
        let request = project::Request::ReviewComments {
            project,
            review,
            after,
        };
        let Reply::ReviewComments { comments, more } = desk.server(request)? else {
            return Err("bad_request".to_owned());
        };
        let last = comments.last().map(|one| one.id);
        // The strokes come from a browser that nobody knows, and the server
        // is not believed either.
        all.extend(comments.into_iter().map(|mut comment| {
            comment.drawing = comment.drawing.filter(Drawing::is_valid);
            comment
        }));
        match last {
            Some(last) if more && last > after => after = last,
            _ => return Ok(all),
        }
    }
}

fn look(desk: &mut dyn Desk, volume: &Path, name: &str, choice: &Choice) -> Result<Answer, Answer> {
    let (_, place) = enter(volume, name)?;
    let shown = shown(desk, &place, None)?;
    let project = desk.find(name).map_err(failed)?;
    let (mut exports, _) = exports(desk, project).map_err(failed)?;
    exports.sort_by_key(|one| std::cmp::Reverse((one.at, one.id)));
    let chosen = choice.export.or_else(|| plan::suggested(&shown, &exports));
    let export = chosen.and_then(|id| exports.iter().find(|one| one.id == id));
    let (mut refused, mut counts, mut doubts) = (None, None, Vec::new());
    if let Some(export) = export {
        doubts = plan::doubts(&shown, export);
        match plan::offset(&shown, export, &choice.start) {
            Ok(offset) => {
                let comments = comments(desk, project, export.id).map_err(failed)?;
                let plan = plan::Plan::new(&shown, export, &comments, offset);
                counts = Some(plan.counts());
            }
            Err(refusal) => refused = Some(refusal),
        }
    }
    let ours = shown.markers.iter().filter(|one| one.custom.is_some());
    Ok(Answer::Found(Box::new(Found {
        markers: ours.count(),
        pictures: shown.pictures.len(),
        drawings_on: shown.tracks.iter().any(|track| track.enabled),
        chosen: export.map(|one| one.id),
        exports: exports.iter().map(Export::from).collect(),
        timeline: shown.name,
        timeline_id: shown.id,
        doubts,
        refused,
        counts,
    })))
}

/// For the clips, from the first level of the Media Pool.
fn bins(layout: Layout) -> Vec<String> {
    layout.bins(&layout.review_pictures())
}

fn add(
    desk: &mut dyn Desk,
    volume: &Path,
    name: &str,
    choice: &Choice,
    timeline: Option<String>,
) -> Result<Answer, Answer> {
    let (folder, place) = enter(volume, name)?;
    let layout = folders::layout(&folder);
    // The pictures of an archived project would never reach the team.
    let project = desk.find_open(name).map_err(failed)?;
    let shown = shown(desk, &place, timeline.as_deref())?;
    let (exports, address) = exports(desk, project).map_err(failed)?;
    let chosen = choice.export.or_else(|| plan::suggested(&shown, &exports));
    let export = chosen.and_then(|id| exports.iter().find(|one| one.id == id));
    let export = export.ok_or_else(|| blocked("no_export"))?;
    let offset = plan::offset(&shown, export, &choice.start).map_err(|refusal| match refusal {
        Refusal::OtherRate => blocked("other_rate"),
        Refusal::UnknownRate => blocked("unknown_rate"),
        Refusal::StartNeeded => blocked("start_needed"),
        Refusal::BadStart => blocked("bad_start"),
    })?;
    let comments = comments(desk, project, export.id).map_err(failed)?;
    let plan = plan::Plan::new(&shown, export, &comments, offset);
    let mut work = Work {
        desk,
        order: AddReview {
            place,
            timeline: shown.id.clone(),
            bins: bins(layout),
            pictures: Vec::new(),
            markers: Vec::new(),
        },
    };

    // The pictures first: a marker then says where to see what is missing.
    let pictures = folder.join(layout.review_pictures());
    let new = plan.pictures(|name| pictures.join(name));
    if let Some(size) = plan.size {
        draw(&folder, volume, &new, &comments, size).map_err(|error| {
            tracing::warn!(name: "review_disk", "writing the pictures of the drawings: {error}");
            failed("project_disk".to_owned())
        })?;
    }
    let mut there = plan.drawings_there();
    let mut drawings = 0;
    for some in new.chunks(PICTURES_AT_ONCE) {
        let placed = work.pictures(some.iter().map(|(_, picture)| picture.clone()).collect())?;
        let placed = some.iter().zip(placed).filter(|(_, placed)| *placed);
        let placed: BTreeSet<_> = placed.map(|((id, _), _)| *id).collect();
        // A Resolve that takes none is not asked again and again.
        let vain = placed.is_empty();
        drawings += placed.len();
        there.extend(placed);
        if vain {
            break;
        }
    }

    let page = match address.trim_end_matches('/') {
        "" => String::new(),
        address => format!("{address}/review/#team-{}", export.link),
    };
    let (markers, crowded) = plan.markers(&there, &page);
    let (mut put, mut left) = (0, crowded);
    for some in markers.chunks(MARKERS_AT_ONCE) {
        let placed = work.markers(some.to_vec())?;
        let count = placed.iter().filter(|placed| **placed).count();
        put += count;
        left += some.len() - count;
        if count == 0 {
            left = crowded + markers.len() - put;
            break;
        }
    }
    if put == 0 && !markers.is_empty() {
        // Resolve gives a timeline to one person at a time.
        return Err(blocked("timeline_held"));
    }
    let counts = plan.counts();
    tracing::info!(
        name: "review_added",
        number = put,
        "{put} comments and {drawings} drawings of an export are in the timeline"
    );
    Ok(Answer::Added {
        timeline: shown.name.clone(),
        comments: put,
        drawings,
        by_address: counts.drawings - there.len(),
        left,
        outside: counts.outside,
    })
}

/// The calls that add something to the timeline.
struct Work<'a> {
    desk: &'a mut dyn Desk,
    /// Without what to add.
    order: AddReview,
}

impl Work<'_> {
    fn pictures(&mut self, pictures: Vec<NewPicture>) -> Result<Vec<bool>, Answer> {
        let order = AddReview {
            pictures,
            ..self.order.clone()
        };
        self.add(&order).map(|(pictures, _)| pictures)
    }

    fn markers(&mut self, markers: Vec<NewMarker>) -> Result<Vec<bool>, Answer> {
        let order = AddReview {
            markers,
            ..self.order.clone()
        };
        self.add(&order).map(|(_, markers)| markers)
    }

    fn add(&mut self, order: &AddReview) -> Result<(Vec<bool>, Vec<bool>), Answer> {
        let added = self.desk.bridge().add_review(order);
        match added.map_err(|error| blocked(reason(&error)))? {
            Adding::Added { pictures, markers } => Ok((pictures, markers)),
            Adding::Undone => Err(moved("timeline_undone")),
            Adding::NotUndone => Err(moved("timeline_changed")),
            Adding::NoTimeline => Err(blocked("no_timeline")),
            Adding::OtherTimeline => Err(blocked("other_timeline")),
            Adding::OtherLibrary => Err(blocked("library_not_selected")),
            Adding::OtherProject => Err(blocked("other_project")),
        }
    }
}

fn moved(reason: &'static str) -> Answer {
    tracing::error!(name: "review_moved", fault = reason, "a timeline was not as before after a review: {reason}");
    blocked(reason)
}

/// Writes the pictures that are not on this workstation yet.
fn draw(
    folder: &Path,
    volume: &Path,
    pictures: &[(i64, NewPicture)],
    comments: &[Comment],
    (width, height): (u32, u32),
) -> std::io::Result<()> {
    for (id, new) in pictures {
        // The one of someone else, or of a first try.
        if new.path.is_file() {
            continue;
        }
        let drawing = comments.iter().find(|one| one.id == *id);
        let Some(drawing) = drawing.and_then(|one| one.drawing.as_ref()) else {
            continue;
        };
        if !is_present(volume) {
            return Err(std::io::ErrorKind::NotFound.into());
        }
        if let Some(parent) = new.path.parent() {
            fs::create_dir_all(parent)?;
        }
        // Its name only once it is whole: the synchronization would take it.
        let temporary = folder.join(LOCAL_DIR).join("review.tmp");
        let output = BufWriter::new(fs::File::create(&temporary)?);
        let done = picture::write(drawing, width, height, output)
            .and_then(|()| fs::rename(&temporary, &new.path));
        if done.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        done?;
    }
    Ok(())
}

fn remove(
    desk: &mut dyn Desk,
    volume: &Path,
    name: &str,
    timeline: Option<String>,
) -> Result<Answer, Answer> {
    let (folder, place) = enter(volume, name)?;
    let shown = shown(desk, &place, timeline.as_deref())?;
    let order = RemoveReview {
        place,
        timeline: shown.id,
        bins: bins(folders::layout(&folder)),
    };
    let cleared = desk.bridge().remove_review(&order);
    match cleared.map_err(|error| blocked(reason(&error)))? {
        Clearing::Removed { kept, left } => {
            tracing::info!(name: "review_removed", "the comments of an export are out of the timeline");
            Ok(Answer::Removed {
                timeline: shown.name,
                kept,
                left,
            })
        }
        Clearing::NotUndone => Err(moved("timeline_changed")),
        Clearing::NoTimeline => Err(blocked("no_timeline")),
        Clearing::OtherTimeline => Err(blocked("other_timeline")),
        Clearing::OtherLibrary => Err(blocked("library_not_selected")),
        Clearing::OtherProject => Err(blocked("other_project")),
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
