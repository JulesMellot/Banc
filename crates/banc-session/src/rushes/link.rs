//! The clips that were made from the proxies of a camera get their originals,
//! as soon as those are on a workstation with the project open.
//!
//! It goes with the import: same program, same turn, same pause between two
//! calls. [`Bridge::link_originals`] proves each change. If one of them left a
//! timeline otherwise than it was, no other clip is touched on this version of
//! Resolve until a person says so. A clip that a person deleted, or gave
//! another file, stays as they left it. See `docs/ingest.md`.

use banc_proto::folders::Layout;
use banc_proto::proxies::{key_of_original, key_of_proxy};
use banc_resolve::links::{LinkOriginals, Linked, Linking, OnProxy};

use super::import::{at, hold, Import, Link, Tried, SECONDS_PER_CALL, VAIN_CALLS};
use super::*;

/// Clips given to Resolve in one call. It may take fewer.
const CLIPS_PER_CALL: usize = 50;
/// A clip that Resolve does not have after this long was deleted by a person.
/// Before that, this Resolve may only not see yet what a colleague added. In
/// seconds.
const GONE: u32 = 24 * 3600;
/// The same, when a person asks.
const GONE_WHEN_ASKED: u32 = 600;

/// Why a clip stays on its proxy, although its original is here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kept {
    /// The framing or the sound of a timeline may change: a person decides.
    Doubt,
    /// It is not the same take, or not all of it.
    Different,
    /// A person gave the clip a proxy or a sound.
    Attached,
    /// Resolve does not read the original.
    Unreadable,
    /// Resolve did nothing.
    Refused,
}

/// How things are with the clips on their proxies.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Links {
    /// Clips to change, for the progress. Zero once it is over.
    pub total: usize,
    pub tried: usize,
    /// Originals that got their clips, the last time there were some.
    pub linked: usize,
    /// Proxies whose original is not here.
    pub waiting: usize,
    /// Originals, by what keeps them out.
    pub kept: BTreeMap<Kept, Names>,
    /// Originals of clips that were graded on their proxy, since a person last
    /// asked: they may look otherwise.
    pub graded: Names,
    /// A timeline was not as before.
    pub stopped: bool,
}

/// What one proxy of the team is in Resolve.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    /// These clips are on it. Identifier and path of each.
    On(Vec<(String, String)>),
    /// It has its original, by Banc or by a person.
    Linked,
    /// No clip has one or the other.
    Nowhere,
}

/// A clip to change, with the number of its [`Link`].
struct Change {
    link: usize,
    clip: OnProxy,
}

fn find(clips: &[(String, &Rush)], layout: Layout, link: &Link) -> Found {
    let is = |path: &str, other: &str| path.to_lowercase() == other.to_lowercase();
    let on: Vec<_> = clips
        .iter()
        .filter(|(path, _)| is(path, &link.proxy))
        .map(|(_, clip)| (clip.id.clone(), clip.path.clone()))
        .collect();
    if !on.is_empty() {
        return Found::On(on);
    }
    let key = key_of_proxy(layout, &link.proxy);
    let is_original = |path: &str| {
        link.original.as_ref().is_some_and(|one| is(path, one))
            || key.is_some() && key_of_original(layout, path) == key
    };
    if clips.iter().any(|(path, _)| is_original(path)) {
        Found::Linked
    } else {
        Found::Nowhere
    }
}

fn why_kept(outcome: Linked) -> Option<Kept> {
    match outcome {
        Linked::Doubt => Some(Kept::Doubt),
        Linked::Different => Some(Kept::Different),
        Linked::Attached => Some(Kept::Attached),
        Linked::Unreadable => Some(Kept::Unreadable),
        Linked::Refused => Some(Kept::Refused),
        // Looked at again the next time.
        Linked::Linked
        | Linked::Already
        | Linked::Changed
        | Linked::FileMissing
        | Linked::Undone
        | Linked::NotUndone
        | Linked::Unchecked => None,
    }
}

/// What to link, and for whom.
pub(super) struct Order<'a> {
    /// Of the project, on the server.
    pub(super) number: i64,
    pub(super) links: &'a [Link],
    pub(super) by_person: bool,
    /// They accept what [`Kept::Doubt`] says.
    pub(super) agreed: bool,
}

/// How the clips of one [`Link`] end.
#[derive(Debug, Clone, Copy)]
struct Progress {
    left: usize,
    linked: bool,
}

impl Scene<'_> {
    /// Gives the clips their originals, and keeps `state` up to date.
    /// `Ok(false)` if a person stopped it.
    pub(super) fn link(
        &mut self,
        desk: &mut dyn Desk,
        order: &Order,
        state: &mut State,
    ) -> Result<bool, Answer> {
        let mut tried = self.shelf.tried();
        // Another machine did it, or the file is gone.
        let is_known = |proxy: &str| order.links.iter().any(|link| link.proxy == proxy);
        tried.links.retain(|proxy, _| is_known(proxy));
        let is_open = |link: &Link| {
            link.original.is_some() && !tried.links.contains_key(&link.proxy) && !tried.stopped
        };
        let mut changes = Vec::new();
        if order.links.iter().any(is_open) || order.by_person && !order.links.is_empty() {
            if !desk.is_present(self.volume) {
                return Err(error("volume_missing"));
            }
            let clips = self.clips(desk)?;
            let layout = folders::layout(&self.volume.join(self.name));
            let named: Vec<_> = clips
                .iter()
                .filter_map(|clip| Some((inside(&clip.path, self.volume, self.name)?, clip)))
                .collect();
            let gone = if order.by_person {
                GONE_WHEN_ASKED
            } else {
                GONE
            };
            let mut settled = Vec::new();
            for (place, link) in order.links.iter().enumerate() {
                match find(&named, layout, link) {
                    Found::Linked => settled.push(link.proxy.clone()),
                    Found::Nowhere if link.age >= gone => settled.push(link.proxy.clone()),
                    Found::On(clips) if is_open(link) => {
                        changes.extend(self.changes(place, link, clips));
                    }
                    Found::Nowhere | Found::On(_) => {}
                }
            }
            tell(desk, order.number, &settled)?;
        }
        self.remember(order.links, &tried, state)?;
        if changes.is_empty() {
            return Ok(true);
        }
        self.change(desk, order, changes, tried, state)
    }

    pub(super) fn clips(&self, desk: &mut dyn Desk) -> Result<Vec<Rush>, Answer> {
        match desk.bridge().rushes(&self.place) {
            Ok(Listed::Clips { clips }) => Ok(clips),
            Ok(Listed::OtherLibrary) => Err(blocked(OTHER_LIBRARY)),
            Ok(Listed::OtherProject) => Err(blocked(OTHER_PROJECT)),
            Err(error) => Err(unanswered(&error)),
        }
    }

    fn changes(&self, place: usize, link: &Link, clips: Vec<(String, String)>) -> Vec<Change> {
        let local = self.volume.join(self.name);
        let Some(original) = &link.original else {
            return Vec::new();
        };
        let (original, proxy) = (at(&local, original), at(&local, &link.proxy));
        let change = |(id, from)| Change {
            link: place,
            clip: OnProxy {
                id,
                from,
                original: original.clone(),
                proxy: proxy.clone(),
            },
        };
        clips.into_iter().map(change).collect()
    }

    /// Writes what is not tried again, and what the window shows.
    fn remember(&self, links: &[Link], tried: &Tried, state: &mut State) -> Result<(), Answer> {
        if *tried != self.shelf.tried() {
            let saved = self.shelf.save_tried(tried);
            saved.map_err(|_| error("project_disk"))?;
        }
        let mut kept: BTreeMap<Kept, Names> = BTreeMap::new();
        for link in links {
            if let Some(why) = tried.links.get(&link.proxy) {
                add_name(kept.entry(*why).or_default(), shown(link));
            }
        }
        let before = state.import.as_ref().map(|import| import.links.clone());
        let now = Links {
            waiting: links.iter().filter(|link| link.original.is_none()).count(),
            kept,
            stopped: tried.stopped,
            ..before.clone().unwrap_or_default()
        };
        if before.unwrap_or_default() != now {
            state.import.get_or_insert_with(Import::default).links = now;
            self.save(state)?;
        }
        Ok(())
    }

    fn change(
        &mut self,
        desk: &mut dyn Desk,
        order: &Order,
        mut changes: Vec<Change>,
        mut tried: Tried,
        state: &mut State,
    ) -> Result<bool, Answer> {
        let mut links: BTreeMap<usize, Progress> = BTreeMap::new();
        for change in &changes {
            let new = Progress {
                left: 0,
                linked: true,
            };
            links.entry(change.link).or_insert(new).left += 1;
        }
        let import = state.import.get_or_insert_with(Import::default);
        import.end = None;
        import.links.total = changes.len();
        (import.links.tried, import.links.linked) = (0, 0);
        let mut vain = 0;
        while !changes.is_empty() {
            self.save(state)?;
            // The person has Resolve back for a moment.
            desk.pause();
            hold(desk, order.number)?;
            if !desk.is_present(self.volume) {
                return Err(error("volume_missing"));
            }
            if self.shelf.stop_file().exists() {
                return Ok(false);
            }
            let asked = changes.iter().take(CLIPS_PER_CALL);
            let request = LinkOriginals {
                place: self.place.clone(),
                clips: asked.map(|change| change.clip.clone()).collect(),
                quiet: !order.by_person,
                agreed: order.agreed,
                seconds: SECONDS_PER_CALL,
            };
            let (outcomes, graded) = match desk.bridge().link_originals(&request) {
                Ok(Linking::Tried { outcomes, graded }) => (outcomes, graded),
                Ok(Linking::Selecting) => return Err(blocked("selecting")),
                Ok(Linking::OtherLibrary) => return Err(blocked(OTHER_LIBRARY)),
                Ok(Linking::OtherProject) => return Err(blocked(OTHER_PROJECT)),
                Err(error) => return Err(unanswered(&error)),
            };
            vain = if outcomes.is_empty() { vain + 1 } else { 0 };
            if vain >= VAIN_CALLS {
                return Err(blocked("interrupted"));
            }
            let import = state.import.get_or_insert_with(Import::default);
            // A bin that a colleague holds, or a Resolve that knows no way.
            let refuses = !outcomes.is_empty()
                && import.links.linked == 0
                && outcomes.iter().all(|one| *one == Linked::Refused);
            if refuses {
                return Err(blocked("originals_refused"));
            }
            let count = outcomes.len().min(changes.len());
            let stops = outcomes.iter().any(|one| one.stops());
            let unchecked = outcomes.contains(&Linked::Unchecked);
            let mut settled = Vec::new();
            for (change, outcome) in changes.drain(..count).zip(outcomes) {
                let link = &order.links[change.link];
                if let Some(why) = why_kept(outcome) {
                    tried.links.insert(link.proxy.clone(), why);
                }
                if graded.contains(&change.clip.id) {
                    add_name(&mut import.links.graded, shown(link));
                }
                let Some(progress) = links.get_mut(&change.link) else {
                    continue;
                };
                progress.left -= 1;
                progress.linked &= matches!(outcome, Linked::Linked | Linked::Already);
                if progress.left == 0 && progress.linked {
                    settled.push(link.proxy.clone());
                }
            }
            import.links.tried += count;
            import.links.linked += settled.len();
            if stops {
                self.stop_links(desk, &mut tried);
            }
            // First what must not be tried again.
            self.remember(order.links, &tried, state)?;
            self.save(state)?;
            tell(desk, order.number, &settled)?;
            if stops {
                break;
            }
            if unchecked {
                return Err(blocked("interrupted"));
            }
        }
        Ok(true)
    }

    /// No other clip on this version of Resolve, until a person says so.
    fn stop_links(&self, desk: &mut dyn Desk, tried: &mut Tried) {
        let seen = desk.bridge().observe(&Watch::default());
        tried.version = seen.map_or_else(|_| String::new(), |seen| seen.resolve.version);
        (tried.stopped, tried.told) = (true, false);
        tracing::error!(name: "originals_stopped", "a timeline was not as before once a clip had its original: no other clip gets its own on this version of Resolve");
    }
}

/// The name that people know, if it is here.
fn shown(link: &Link) -> &str {
    link.original.as_ref().unwrap_or(&link.proxy)
}

/// These clips are not on their proxies any more, for the whole team.
fn tell(desk: &mut dyn Desk, number: i64, proxies: &[String]) -> Result<(), Answer> {
    if proxies.is_empty() {
        return Ok(());
    }
    desk.replaced(number, proxies).map_err(|code| error(&code))
}

#[cfg(test)]
#[path = "link_tests.rs"]
mod tests;
