//! The comments and the drawings of a review, in the fake Resolve.

use std::collections::BTreeMap;

use banc_proto::review::is_picture;
use serde::{Deserialize, Serialize};

use super::rushes::Elsewhere;
use super::{Bin, Item, PoolClip, Project, World};
use crate::bridge::{BridgeError, TrackKind};
use crate::review::{
    AddReview, Adding, Clearing, Marker, NewMarker, NewPicture, Picture, RemoveReview, ReviewLook,
    Shown, Track, MARK, MOST_TRACKS, TRACK,
};
use crate::rushes::Place;

/// What a timeline has besides its items.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Montage {
    /// Its first frame, where the items count from.
    pub start: i64,
    /// By their frame from the start of the timeline.
    pub markers: BTreeMap<String, Mark>,
    /// The video tracks. Fewer than the items use: the others have the name
    /// Resolve gives them.
    pub tracks: Vec<VideoTrack>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub color: String,
    pub name: String,
    pub note: String,
    pub duration: i64,
    #[serde(rename = "customData")]
    pub custom: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoTrack {
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewFault {
    /// Resolve adds no track.
    NoTrack,
    /// It puts a picture a frame too late.
    Misplaced,
    /// It makes the first clip of the timeline longer.
    MovesAClip,
    /// It takes no marker: someone else holds the timeline.
    NoMarker,
    /// It does not turn a track off.
    StaysOn,
}

/// The name of the picture of a drawing, for a clip that is one.
pub(super) fn picture(clip: &PoolClip) -> Option<String> {
    let path = clip.path.as_ref()?.replace('\\', "/").to_lowercase();
    // From the folder of the graphics, whatever its name in the project.
    let (at, _) = path.rmatch_indices('/').nth(2)?;
    is_picture(&path[at + 1..]).then(|| path[path.rfind('/').unwrap_or(0) + 1..].to_owned())
}

/// The open timeline, and what is around it.
struct Open<'a> {
    items: &'a mut Vec<Item>,
    montage: &'a mut Montage,
    /// The pictures of the Media Pool, by clip.
    pictures: BTreeMap<String, String>,
}

impl Open<'_> {
    fn picture_of(&self, item: &Item) -> Option<&String> {
        self.pictures.get(item.clip.as_ref()?)
    }

    /// The items of a video track: pictures, then the others.
    fn split(&self, track: usize) -> (Vec<&Item>, Vec<&Item>) {
        self.items
            .iter()
            .filter(|item| item.track == TrackKind::Video && item.track_index as usize == track)
            .partition(|item| self.picture_of(item).is_some())
    }

    fn is_ours(&self, track: usize) -> bool {
        let (pictures, others) = self.split(track);
        let named = self.montage.tracks[track - 1].name == TRACK;
        !pictures.is_empty() && (named || others.is_empty())
    }

    fn ours(&self) -> Vec<usize> {
        let tracks = 1..=self.montage.tracks.len();
        tracks.filter(|track| self.is_ours(*track)).collect()
    }

    fn place(&mut self, clip: &str, picture: &NewPicture) {
        let start = self.montage.start + picture.start;
        let end = start + picture.length;
        let free = self.ours().into_iter().find(|track| {
            let (pictures, others) = self.split(*track);
            others.is_empty() && pictures.iter().all(|i| i.end <= start || end <= i.start)
        });
        let track = free.unwrap_or_else(|| {
            self.montage.tracks.push(VideoTrack {
                name: TRACK.to_owned(),
                enabled: true,
            });
            self.montage.tracks.len()
        });
        self.items.push(Item {
            track: TrackKind::Video,
            track_index: track as u32,
            start,
            end,
            source_start: Some(0),
            source_end: Some(picture.length - 1),
            clip: Some(clip.to_owned()),
        });
    }

    fn delete_track(&mut self, track: usize) {
        self.montage.tracks.remove(track - 1);
        let video = self.items.iter_mut();
        for item in video.filter(|item| item.track == TrackKind::Video) {
            item.track_index -= u32::from(item.track_index as usize > track);
        }
    }

    fn mark(&mut self, new: &NewMarker) -> bool {
        let markers = &mut self.montage.markers;
        let mut old = None;
        if let Some(instead) = &new.instead {
            let found = markers.iter().find(|(_, one)| one.custom == *instead);
            let Some(place) = found.map(|(place, _)| place.clone()) else {
                return false;
            };
            old = markers.remove(&place).map(|mark| (place, mark));
        }
        let place = new.frame.to_string();
        if markers.contains_key(&place) {
            markers.extend(old);
            return false;
        }
        let mark = Mark {
            color: new.color.clone(),
            name: new.name.clone(),
            note: new.note.clone(),
            duration: 1,
            custom: new.custom.clone(),
        };
        markers.insert(place, mark);
        true
    }
}

impl Bin {
    fn below(&mut self, names: &[String]) -> &mut Bin {
        let Some((name, rest)) = names.split_first() else {
            return self;
        };
        let known = self.bins.iter().position(|bin| bin.name == *name);
        let index = known.unwrap_or_else(|| {
            self.bins.push(Bin {
                name: name.clone(),
                ..Bin::default()
            });
            self.bins.len() - 1
        });
        self.bins[index].below(rest)
    }

    fn forget(&mut self, gone: &dyn Fn(&PoolClip) -> bool) {
        self.clips.retain(|clip| !gone(clip));
        self.bins.iter_mut().for_each(|bin| bin.forget(gone));
    }

    /// Without the last bin of this path, if it is empty.
    fn drop_empty(&mut self, names: &[String]) {
        let Some((name, rest)) = names.split_first() else {
            return;
        };
        if rest.is_empty() {
            let empty = |bin: &Bin| bin.clips.is_empty() && bin.bins.is_empty();
            self.bins.retain(|bin| bin.name != *name || !empty(bin));
        } else if let Some(bin) = self.bins.iter_mut().find(|bin| bin.name == *name) {
            bin.drop_empty(rest);
        }
    }
}

impl Project {
    fn pictures(&self) -> BTreeMap<String, String> {
        let clips = self.root.all_clips().into_iter();
        clips
            .filter_map(|clip| Some((clip.id.clone(), picture(clip)?)))
            .collect()
    }

    fn open(&mut self, timeline: &str) -> Option<Open<'_>> {
        let pictures = self.pictures();
        let found = self.timelines.iter_mut().find(|one| one.id == timeline)?;
        let montage = self.montages.entry(found.id.clone()).or_default();
        let video = found.items.iter().filter(|i| i.track == TrackKind::Video);
        let used = video.map(|item| item.track_index).max().unwrap_or(0) as usize;
        while montage.tracks.len() < used {
            montage.tracks.push(VideoTrack {
                name: format!("Video {}", montage.tracks.len() + 1),
                enabled: true,
            });
        }
        Some(Open {
            items: &mut found.items,
            montage,
            pictures,
        })
    }

    pub(super) fn review_shown(&self) -> Option<String> {
        let open = self.current_timeline.as_ref()?;
        let tracks = &self.montages.get(open)?.tracks;
        let shown = tracks.iter().any(|one| one.name == TRACK && one.enabled);
        let timeline = self.timelines.iter().find(|one| one.id == *open)?;
        shown.then(|| timeline.name.clone())
    }

    /// Before a render of Banc's.
    pub(super) fn hide_review(&mut self) {
        let timelines: Vec<_> = self.timelines.iter().map(|one| one.id.clone()).collect();
        if self.pictures().is_empty() {
            return;
        }
        for timeline in timelines {
            let Some(open) = self.open(&timeline) else {
                continue;
            };
            for track in 1..=open.montage.tracks.len() {
                let (pictures, others) = open.split(track);
                if pictures.is_empty() {
                    continue;
                }
                if others.is_empty() {
                    open.montage.tracks[track - 1].enabled = false;
                    continue;
                }
                let pictures = open.pictures.clone();
                let on = |item: &Item| item.track_index as usize == track;
                open.items.retain(|item| {
                    !on(item)
                        || item
                            .clip
                            .as_ref()
                            .is_none_or(|id| !pictures.contains_key(id))
                });
            }
        }
    }
}

macro_rules! entered {
    ($world:expr, $place:expr, $answer:ident) => {
        match $world.enter($place)? {
            Ok(project) => project,
            Err(Elsewhere::Library) => return Ok($answer::OtherLibrary),
            Err(Elsewhere::Project) => return Ok($answer::OtherProject),
        }
    };
}

impl World {
    pub(super) fn look_at_review(&mut self, place: &Place) -> Result<ReviewLook, BridgeError> {
        // Only looks: the names given to the tracks on the way are not kept.
        let mut world = self.clone();
        let project = entered!(world, place, ReviewLook);
        let setting = |project: &Project, name: &str| {
            let found = project.settings.get(name);
            found.cloned().unwrap_or_default()
        };
        let mut shown = Shown {
            rate: setting(project, "timelineFrameRate"),
            drop_frame: setting(project, "timelineDropFrameTimecode") == "1",
            width: setting(project, "timelineResolutionWidth"),
            height: setting(project, "timelineResolutionHeight"),
            ..Shown::default()
        };
        let current = project.current_timeline.clone();
        let named = |one: &&super::Timeline| Some(&one.id) == current.as_ref();
        let Some(timeline) = project.timelines.iter().find(named) else {
            return Ok(ReviewLook::NoTimeline);
        };
        (shown.id, shown.name) = (timeline.id.clone(), timeline.name.clone());
        let id = shown.id.clone();
        let Some(open) = project.open(&id) else {
            return Ok(ReviewLook::NoTimeline);
        };
        shown.start = open.montage.start;
        let end = open.items.iter().map(|item| item.end).max();
        shown.frames = end.unwrap_or(shown.start) - shown.start;
        shown.markers = open
            .montage
            .markers
            .iter()
            .map(|(place, mark)| Marker {
                frame: place.parse().unwrap_or_default(),
                color: mark.color.clone(),
                name: mark.name.clone(),
                note: mark.note.clone(),
                custom: Some(mark.custom.clone()).filter(|custom| custom.starts_with(MARK)),
            })
            .collect();
        shown.markers.sort_by_key(|marker| marker.frame);
        for track in 1..=open.montage.tracks.len() {
            let ours = open.is_ours(track);
            let (pictures, others) = open.split(track);
            shown.pictures.extend(pictures.iter().map(|item| Picture {
                name: open.picture_of(item).cloned().unwrap_or_default(),
                start: item.start - shown.start,
                end: item.end - shown.start,
                ours,
            }));
            if ours {
                shown.tracks.push(Track {
                    enabled: open.montage.tracks[track - 1].enabled,
                    others: others.len(),
                });
            }
        }
        Ok(ReviewLook::Found(Box::new(shown)))
    }

    pub(super) fn add_review(&mut self, order: &AddReview) -> Result<Adding, BridgeError> {
        let (fault, locked) = (self.review_fault, self.bins_locked);
        let unreadable = self.unreadable.clone();
        let project = entered!(self, &order.place, Adding);
        match &project.current_timeline {
            None => return Ok(Adding::NoTimeline),
            Some(open) if *open != order.timeline => return Ok(Adding::OtherTimeline),
            Some(_) => {}
        }
        if fault == Some(ReviewFault::MovesAClip) && !order.pictures.is_empty() {
            return Ok(Adding::NotUndone);
        }
        let mut pictures = Vec::new();
        for wanted in &order.pictures {
            let path = wanted.path.to_string_lossy().into_owned();
            let name = path.replace('\\', "/");
            let name = name.rsplit('/').next().unwrap_or_default().to_owned();
            let known = project.pictures();
            let known = known.iter().find(|(_, one)| **one == name.to_lowercase());
            let known = known.map(|(clip, _)| clip.clone());
            let refused = matches!(fault, Some(ReviewFault::NoTrack | ReviewFault::Misplaced));
            if refused || known.is_none() && (locked || unreadable.contains(&name)) {
                pictures.push(false);
                continue;
            }
            let clip = known.unwrap_or_else(|| {
                let id = format!("review-{name}");
                project
                    .root
                    .below(&order.bins)
                    .add_clip(&id, &name, Some(&path));
                id
            });
            let full = {
                let Some(open) = project.open(&order.timeline) else {
                    return Ok(Adding::NoTimeline);
                };
                let start = open.montage.start + wanted.start;
                let ours = open.ours();
                ours.len() >= MOST_TRACKS
                    && ours.iter().all(|track| {
                        let (pictures, others) = open.split(*track);
                        let taken = |i: &&Item| i.start < start + wanted.length && start < i.end;
                        !others.is_empty() || pictures.iter().any(taken)
                    })
            };
            if let Some(mut open) = project.open(&order.timeline).filter(|_| !full) {
                open.place(&clip, wanted);
            }
            pictures.push(!full);
        }
        let Some(mut open) = project.open(&order.timeline) else {
            return Ok(Adding::NoTimeline);
        };
        let takes = fault != Some(ReviewFault::NoMarker);
        let markers = order.markers.iter().map(|one| takes && open.mark(one));
        let markers = markers.collect();
        Ok(Adding::Added { pictures, markers })
    }

    pub(super) fn remove_review(&mut self, order: &RemoveReview) -> Result<Clearing, BridgeError> {
        let project = entered!(self, &order.place, Clearing);
        match &project.current_timeline {
            None => return Ok(Clearing::NoTimeline),
            Some(open) if *open != order.timeline => return Ok(Clearing::OtherTimeline),
            Some(_) => {}
        }
        let Some(mut open) = project.open(&order.timeline) else {
            return Ok(Clearing::NoTimeline);
        };
        let ours = |mark: &Mark| mark.custom.starts_with(MARK);
        open.montage.markers.retain(|_, mark| !ours(mark));
        let mut kept = 0;
        for track in (1..=open.montage.tracks.len()).rev() {
            let (pictures, others) = open.split(track);
            let (count, mixed) = (pictures.len(), !others.is_empty());
            if !open.is_ours(track) {
                kept += count;
                continue;
            }
            let pictures = open.pictures.clone();
            open.items.retain(|item| {
                item.track != TrackKind::Video
                    || item.track_index as usize != track
                    || item
                        .clip
                        .as_ref()
                        .is_none_or(|id| !pictures.contains_key(id))
            });
            if mixed {
                kept += 1;
            } else {
                open.delete_track(track);
            }
        }
        let used: Vec<_> = project
            .timelines
            .iter()
            .flat_map(|one| &one.items)
            .filter_map(|item| item.clip.clone())
            .collect();
        project
            .root
            .forget(&|clip| picture(clip).is_some() && !used.contains(&clip.id));
        project.root.drop_empty(&order.bins);
        Ok(Clearing::Removed { kept, left: 0 })
    }
}
