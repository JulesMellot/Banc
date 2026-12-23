//! Who fetches what, when several machines have the same file.
//!
//! Pure rules, without network, disk or clock: the caller gives the time.
//!
//! The first source takes everything that is missing, in one request, so a
//! file with a single source costs one request. A source with nothing to do
//! takes over the end of another one's range, in proportion to their speeds,
//! so that both finish together. A source that gave nothing for
//! [`WINDOW`] loses its whole range to the first one free: a slow machine
//! never holds the end of a file.
//!
//! A range belongs to one source at a time, and a group leaves the table
//! right before it is written ([`Shares::take`]): two sources never write the
//! same place.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use bao_tree::{ChunkNum, ChunkRanges};

use crate::store::{boundaries, from_boundaries};
use crate::transfer::MAX_BOUNDARIES;
use crate::BLOCK_SIZE;

/// Chunks of 1 KiB in a group, the unit of a transfer.
const GROUP: u64 = BLOCK_SIZE.bytes() as u64 / 1024;
/// Under this, a range is not worth sharing: 1 MiB, in chunks.
const WORTH: u64 = 1024;
/// A speed is the average over this time, and a source silent for as long
/// is stalled.
const WINDOW: Duration = Duration::from_secs(2);
/// How long a source that stalled only gets what nobody else has.
const PROBATION: Duration = Duration::from_secs(15);
/// What the machines of the local network must give together for the others
/// to be left alone, in chunks per second: 1 MiB/s.
const ENOUGH: f64 = 1024.0;

/// How a source is reached, nearest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    /// On the same local network.
    Near,
    /// Directly, through the Internet.
    Direct,
    /// The files the VPS keeps itself.
    Cache,
    /// Through the team's relay, whose bandwidth is that of the VPS.
    Relayed,
}

pub type SourceId = u32;

#[derive(Debug)]
struct Source {
    /// Unknown while it connects.
    reach: Option<Reach>,
    /// What it was asked, and did not give yet.
    holds: ChunkRanges,
    speed: Speed,
    joined: Instant,
    /// Chunks received in all, to tell a source worth another connection.
    given: u64,
}

impl Source {
    fn is_new(&self, now: Instant) -> bool {
        now.duration_since(self.joined) < WINDOW
    }

    /// The speed of the moment, or the last known one of an idle source.
    fn speed(&self, now: Instant) -> Option<f64> {
        if self.holds.is_empty() {
            self.speed.last
        } else {
            self.speed.at(now)
        }
    }
}

/// Chunks per second over the last [`WINDOW`].
#[derive(Debug, Clone, Copy)]
struct Speed {
    since: Instant,
    chunks: u64,
    last: Option<f64>,
}

impl Speed {
    fn add(&mut self, chunks: u64, now: Instant) {
        self.chunks += chunks;
        if now.duration_since(self.since) >= WINDOW {
            self.last = self.at(now);
            self.since = now;
            self.chunks = 0;
        }
    }

    /// The source has nothing to do any more, or starts something else.
    fn settle(&mut self, now: Instant) {
        let elapsed = now.duration_since(self.since);
        self.last = match self.last {
            None if self.chunks > 0 && !elapsed.is_zero() => {
                Some(self.chunks as f64 / elapsed.as_secs_f64())
            }
            _ => self.at(now),
        };
        self.since = now;
        self.chunks = 0;
    }

    fn at(&self, now: Instant) -> Option<f64> {
        let elapsed = now.duration_since(self.since);
        if elapsed >= WINDOW {
            Some(self.chunks as f64 / elapsed.as_secs_f64())
        } else {
            self.last
        }
    }
}

/// The missing ranges of one file, and the sources that fetch them.
#[derive(Debug)]
pub struct Shares {
    /// Asked to nobody yet.
    free: ChunkRanges,
    sources: BTreeMap<SourceId, Source>,
    next: SourceId,
    received: Received,
}

/// Bytes received by each way, whoever sent them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Received {
    pub direct: u64,
    pub cache: u64,
    pub relayed: u64,
}

impl Shares {
    pub(crate) fn new(missing: ChunkRanges) -> Self {
        Self {
            free: missing,
            sources: BTreeMap::new(),
            next: 0,
            received: Received::default(),
        }
    }

    pub fn join(&mut self, now: Instant) -> SourceId {
        let id = self.next;
        self.next += 1;
        self.sources.insert(
            id,
            Source {
                reach: None,
                holds: ChunkRanges::empty(),
                speed: Speed {
                    since: now,
                    chunks: 0,
                    last: None,
                },
                joined: now,
                given: 0,
            },
        );
        id
    }

    /// Gives back everything it held.
    pub fn leave(&mut self, id: SourceId, now: Instant) {
        self.release(id, now);
        self.sources.remove(&id);
    }

    pub fn release(&mut self, id: SourceId, now: Instant) {
        if let Some(source) = self.sources.get_mut(&id) {
            if !source.holds.is_empty() {
                source.speed.settle(now);
                self.free |= std::mem::replace(&mut source.holds, ChunkRanges::empty());
            }
        }
    }

    pub fn set_reach(&mut self, id: SourceId, reach: Option<Reach>) {
        if let Some(source) = self.sources.get_mut(&id) {
            source.reach = reach;
        }
    }

    /// Nobody holds anything any more, and nothing is left to ask.
    pub fn is_done(&self) -> bool {
        self.free.is_empty() && self.sources.values().all(|s| s.holds.is_empty())
    }

    /// Sources that transfer directly, or may still turn out to. One that
    /// takes long to connect no longer counts.
    pub fn direct(&self, now: Instant) -> usize {
        self.sources
            .values()
            .filter(|s| match s.reach {
                None => s.is_new(now),
                Some(reach) => reach <= Reach::Direct,
            })
            .count()
    }

    /// Whether the file uses the bandwidth of the VPS at the moment, from
    /// its cache or through its relay.
    pub fn on_vps(&self) -> bool {
        self.sources
            .values()
            .any(|s| s.reach > Some(Reach::Direct) && !s.holds.is_empty())
    }

    /// Whether this source waits for the VPS: if it turned out to be direct,
    /// it would do better.
    pub fn is_waiting_for_vps(&self, id: SourceId) -> bool {
        self.on_vps() && self.is_empty_handed(id)
    }

    /// Whether this source has its turn: the local network first, then the
    /// other direct machines, then the cache of the VPS, then one relayed
    /// machine at a time.
    pub fn may_work(&self, id: SourceId, now: Instant) -> bool {
        let Some(me) = self.sources.get(&id) else {
            return false;
        };
        let others = || self.sources.iter().filter(|(other, _)| **other != id);
        match me.reach {
            None => false,
            Some(Reach::Near) => true,
            Some(Reach::Direct) => {
                let mut near = others()
                    .filter(|(_, s)| s.reach == Some(Reach::Near))
                    .peekable();
                if near.peek().is_none() {
                    return true;
                }
                // A speed not measured yet is taken for a good one.
                let given: f64 = near.map(|(_, s)| s.speed(now).unwrap_or(ENOUGH)).sum();
                given < ENOUGH
            }
            Some(mine @ (Reach::Cache | Reach::Relayed)) => {
                let busy = !me.holds.is_empty();
                !others().any(|(_, s)| match s.reach {
                    Some(theirs) if theirs == mine => !busy && !s.holds.is_empty(),
                    Some(theirs) => theirs < mine,
                    // It may be direct: worth waiting for, not stopping for.
                    None => !busy && s.is_new(now),
                })
            }
        }
    }

    /// Whether to go on with the current request.
    pub fn may_go_on(&self, id: SourceId, now: Instant) -> bool {
        self.sources
            .get(&id)
            .is_some_and(|source| !source.holds.is_empty())
            && self.may_work(id, now)
    }

    /// What to ask this source now, or `None` to wait.
    pub fn claim(&mut self, id: SourceId, now: Instant) -> Option<ChunkRanges> {
        if !self.may_work(id, now) {
            return None;
        }
        let wanted = if self.free.is_empty() {
            self.split(id, now)?
        } else {
            // One request names a limited number of ranges.
            let all = boundaries(&self.free);
            let some = from_boundaries(&all[..all.len().min(MAX_BOUNDARIES)]);
            self.free -= some.clone();
            some
        };
        let me = self.sources.get_mut(&id)?;
        // What went by without a request says nothing of its speed.
        me.speed.since = now;
        me.speed.chunks = 0;
        me.holds = wanted.clone();
        Some(wanted)
    }

    /// Takes the end of the range that would finish last.
    fn split(&mut self, id: SourceId, now: Instant) -> Option<ChunkRanges> {
        let me = self.sources.get(&id)?;
        let mine = me
            .speed
            .last
            .filter(|speed| *speed > 0.0 || now.duration_since(me.speed.since) < PROBATION);
        let left = |source: &Source| chunks(&source.holds);
        let (_, last) = self
            .sources
            .iter_mut()
            .filter(|(other, s)| **other != id && !s.holds.is_empty())
            .max_by(|(_, a), (_, b)| {
                let time = |s: &Source| left(s) as f64 / s.speed.at(now).unwrap_or(ENOUGH);
                time(a).total_cmp(&time(b))
            })?;
        let total = left(last);
        let part = share(total, last.speed.at(now), mine)?;
        let cut = cut_at(&last.holds, total - part);
        let tail = &last.holds & &ChunkRanges::from(ChunkNum(cut)..);
        last.holds -= tail.clone();
        if last.holds.is_empty() {
            last.speed.settle(now);
        }
        (!tail.is_empty()).then_some(tail)
    }

    /// A verified group arrived from this source: whether it still has to
    /// be written. After this the group is nobody's.
    pub fn take(&mut self, id: SourceId, group: &ChunkRanges, now: Instant) -> bool {
        let Some(source) = self.sources.get_mut(&id) else {
            return false;
        };
        if !group.is_subset(&source.holds) {
            return false;
        }
        source.holds -= group.clone();
        let count = chunks(group);
        source.given += count;
        let way = match source.reach {
            Some(Reach::Relayed) => &mut self.received.relayed,
            Some(Reach::Cache) => &mut self.received.cache,
            _ => &mut self.received.direct,
        };
        *way += count * 1024;
        source.speed.add(count, now);
        if source.holds.is_empty() {
            source.speed.settle(now);
        }
        true
    }

    /// To the next KiB.
    pub fn received(&self) -> Received {
        self.received
    }

    /// Chunks this source gave since it joined.
    pub fn given(&self, id: SourceId) -> u64 {
        self.sources.get(&id).map_or(0, |s| s.given)
    }

    /// Whether this source gave everything it was asked.
    pub fn is_empty_handed(&self, id: SourceId) -> bool {
        self.sources.get(&id).is_none_or(|s| s.holds.is_empty())
    }
}

/// How much of a range of `left` chunks to take from a source that gives
/// `theirs` chunks per second. A speed not measured yet is `None`.
fn share(left: u64, theirs: Option<f64>, mine: Option<f64>) -> Option<u64> {
    let part = match (theirs, mine) {
        (Some(theirs), _) if theirs <= 0.0 => 1.0,
        (Some(theirs), Some(mine)) => mine / (mine + theirs),
        _ => 0.5,
    };
    // It stalled too: no better than the other one.
    if mine.is_some_and(|mine| mine <= 0.0) {
        return None;
    }
    let part = (left as f64 * part) as u64;
    if left >= 2 * WORTH {
        return (part >= WORTH).then_some(part);
    }
    // The last megabytes: whole, and only from a source that is late.
    let theirs = theirs?;
    let late = left as f64 / theirs > WINDOW.as_secs_f64();
    let faster = mine.is_none_or(|mine| mine > 2.0 * theirs);
    (late && faster).then_some(left)
}

/// Known pairs only: the ranges here are always closed.
fn chunks(ranges: &ChunkRanges) -> u64 {
    boundaries(ranges)
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[start, end]| end - start)
        .sum()
}

/// Where to cut so that at least `keep` chunks stay before, at the start of
/// a group.
fn cut_at(ranges: &ChunkRanges, mut keep: u64) -> u64 {
    if keep == 0 {
        return 0;
    }
    for [start, end] in boundaries(ranges).as_chunks::<2>().0 {
        let length = end - start;
        if keep <= length {
            return (start + keep).next_multiple_of(GROUP);
        }
        keep -= length;
    }
    u64::MAX
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1024;

    fn range(start: u64, end: u64) -> ChunkRanges {
        ChunkRanges::from(ChunkNum(start)..ChunkNum(end))
    }

    struct Table {
        shares: Shares,
        now: Instant,
    }

    impl Table {
        fn new(chunks: u64) -> Self {
            Self {
                shares: Shares::new(range(0, chunks)),
                now: Instant::now(),
            }
        }

        fn source(&mut self, reach: Reach) -> SourceId {
            let id = self.shares.join(self.now);
            self.shares.set_reach(id, Some(reach));
            id
        }

        fn claim(&mut self, id: SourceId) -> Option<ChunkRanges> {
            self.shares.claim(id, self.now)
        }

        /// The source gives the first `count` chunks it holds.
        fn give(&mut self, id: SourceId, count: u64) {
            let holds = &self.shares.sources[&id].holds;
            let start = boundaries(holds)[0];
            let group = range(start, start + count);
            assert!(self.shares.take(id, &group, self.now));
        }

        fn wait(&mut self, time: Duration) {
            self.now += time;
        }

        /// Every missing chunk is held once, or free.
        fn check(&self, missing: &ChunkRanges) {
            let mut seen = self.shares.free.clone();
            for source in self.shares.sources.values() {
                assert!((&seen & &source.holds).is_empty(), "held twice");
                seen |= source.holds.clone();
            }
            assert_eq!(&seen, missing);
        }
    }

    #[test]
    fn a_single_source_is_asked_everything_at_once() {
        let mut table = Table::new(500 * MIB);
        let one = table.source(Reach::Direct);
        assert_eq!(table.claim(one), Some(range(0, 500 * MIB)));
        assert_eq!(table.claim(one), None);
        table.give(one, 500 * MIB);
        assert!(table.shares.is_done());
    }

    #[test]
    fn a_second_source_takes_the_second_half_on_a_group() {
        let size = 100 * MIB + 7;
        let mut table = Table::new(size);
        let (one, two) = (table.source(Reach::Near), table.source(Reach::Near));
        table.claim(one);
        let tail = table.claim(two).unwrap();
        let cut = boundaries(&tail)[0];
        assert_eq!(cut % GROUP, 0);
        assert!(cut.abs_diff(size / 2) <= GROUP);
        assert_eq!(boundaries(&tail)[1], size);
        table.check(&range(0, size));
        // What was given to the other one is refused if it still arrives.
        assert!(!table.shares.take(one, &range(cut, cut + GROUP), table.now));
    }

    #[test]
    fn a_share_follows_the_speeds() {
        let mut table = Table::new(1000 * MIB);
        let (fast, slow) = (table.source(Reach::Near), table.source(Reach::Near));
        table.claim(slow);
        table.claim(fast);
        table.wait(WINDOW);
        table.give(slow, 10 * MIB);
        table.give(fast, 500 * MIB - GROUP);
        table.give(
            fast,
            boundaries(&table.shares.sources[&fast].holds)[1] - (1000 * MIB - GROUP),
        );
        let left = chunks(&table.shares.sources[&slow].holds);
        let taken = chunks(&table.claim(fast).unwrap());
        assert!(taken * 100 / left >= 97, "{taken} of {left}");
    }

    #[test]
    fn a_source_that_fails_gives_its_range_back() {
        let mut table = Table::new(100 * MIB);
        let (one, two) = (table.source(Reach::Near), table.source(Reach::Near));
        table.claim(one);
        table.claim(two);
        table.give(one, MIB);
        table.shares.leave(one, table.now);
        table.check(&range(MIB, 100 * MIB));
        assert!(!table.shares.is_done());
        assert!(!table.shares.take(one, &range(MIB, 2 * MIB), table.now));
        table.give(two, chunks(&table.shares.sources[&two].holds));
        let rest = table.claim(two).unwrap();
        assert_eq!(boundaries(&rest)[0], MIB);
    }

    #[test]
    fn a_silent_source_loses_everything_even_the_last_group() {
        for size in [GROUP, 200 * MIB] {
            let mut table = Table::new(size);
            let (dead, live) = (table.source(Reach::Near), table.source(Reach::Near));
            table.claim(dead);
            table.wait(WINDOW);
            assert_eq!(table.claim(live), Some(range(0, size)));
            assert!(!table.shares.may_go_on(dead, table.now));
            // And does not take it back at once.
            table.wait(WINDOW / 2);
            assert_eq!(table.claim(dead), None);
        }
    }

    #[test]
    fn the_last_megabyte_is_left_to_a_source_on_time() {
        let mut table = Table::new(20 * MIB);
        let (one, two) = (table.source(Reach::Near), table.source(Reach::Near));
        table.claim(one);
        table.wait(WINDOW);
        table.give(one, 19 * MIB);
        assert_eq!(table.claim(two), None);
    }

    #[test]
    fn the_relay_only_without_a_direct_source() {
        let mut table = Table::new(100 * MIB);
        let (relayed, second) = (table.source(Reach::Relayed), table.source(Reach::Relayed));
        assert!(table.claim(relayed).is_some());
        assert_eq!(table.claim(second), None, "one relayed source at a time");
        // A machine that connects does not stop it, a direct one does.
        let direct = table.shares.join(table.now);
        assert!(table.shares.may_go_on(relayed, table.now));
        table.shares.set_reach(direct, Some(Reach::Direct));
        assert!(!table.shares.may_go_on(relayed, table.now));
        table.shares.release(relayed, table.now);
        assert_eq!(table.claim(direct), Some(range(0, 100 * MIB)));
        assert_eq!(table.claim(relayed), None);
        // The direct one goes: back to the relay.
        table.shares.leave(direct, table.now);
        assert_eq!(table.claim(relayed), Some(range(0, 100 * MIB)));
    }

    #[test]
    fn the_cache_after_the_direct_sources_and_before_the_relay() {
        let mut table = Table::new(100 * MIB);
        let relayed = table.source(Reach::Relayed);
        assert!(table.claim(relayed).is_some());
        assert!(table.shares.on_vps());
        // The cache takes over from the relay.
        let cache = table.source(Reach::Cache);
        assert!(!table.shares.may_go_on(relayed, table.now));
        table.give(relayed, MIB);
        table.shares.release(relayed, table.now);
        assert_eq!(table.claim(relayed), None);
        assert!(table.claim(cache).is_some());
        assert!(table.shares.on_vps());
        assert_eq!(table.shares.direct(table.now), 0);
        assert!(table.shares.is_waiting_for_vps(relayed));
        // A direct machine takes over from the cache, however slow.
        for reach in [Reach::Near, Reach::Direct] {
            let direct = table.source(reach);
            assert!(!table.shares.may_go_on(cache, table.now), "{reach:?}");
            table.give(cache, MIB);
            table.shares.release(cache, table.now);
            table.claim(direct).unwrap();
            table.wait(WINDOW);
            table.give(direct, GROUP);
            assert_eq!(table.claim(cache), None);
            assert!(!table.shares.on_vps());
            // It goes: back to the cache, not to the relay.
            table.shares.leave(direct, table.now);
            assert_eq!(table.claim(relayed), None);
            assert!(table.claim(cache).is_some());
        }
        assert_eq!(
            table.shares.received(),
            Received {
                direct: 2 * GROUP * 1024,
                cache: 2 * MIB * 1024,
                relayed: MIB * 1024,
            }
        );
        // The cache fails: the relay is still there.
        table.shares.leave(cache, table.now);
        assert!(table.claim(relayed).is_some());
    }

    #[test]
    fn the_cache_waits_for_a_machine_that_connects() {
        let mut table = Table::new(MIB);
        let cache = table.source(Reach::Cache);
        let unknown = table.shares.join(table.now);
        assert_eq!(table.claim(cache), None);
        table.wait(WINDOW);
        assert!(table.claim(cache).is_some(), "not forever");
        table.shares.set_reach(unknown, Some(Reach::Direct));
        assert!(!table.shares.may_go_on(cache, table.now));
    }

    #[test]
    fn a_source_that_may_be_direct_is_waited_for() {
        let mut table = Table::new(MIB);
        let relayed = table.source(Reach::Relayed);
        let unknown = table.shares.join(table.now);
        assert_eq!(table.claim(relayed), None);
        table.shares.leave(unknown, table.now);
        assert!(table.claim(relayed).is_some());
    }

    #[test]
    fn the_local_network_alone_while_it_is_enough() {
        let mut table = Table::new(1000 * MIB);
        let far = table.source(Reach::Direct);
        table.claim(far);
        let near = table.source(Reach::Near);
        table.claim(near);
        assert!(!table.shares.may_go_on(far, table.now));
        table.shares.release(far, table.now);
        assert_eq!(table.claim(far), None);
        // Too slow: the other direct machines help.
        table.wait(WINDOW);
        table.give(near, MIB / 2);
        assert!(table.claim(far).is_some());
        table.check(&range_without(&table, 1000 * MIB));
    }

    fn range_without(table: &Table, size: u64) -> ChunkRanges {
        let near = &table.shares.sources[&1].holds;
        let given = boundaries(near)[0] - MIB / 2;
        range(0, size) - range(given, given + MIB / 2)
    }

    #[test]
    fn a_very_scattered_file_is_asked_in_several_requests() {
        let gaps = MAX_BOUNDARIES as u64;
        let mut missing = ChunkRanges::empty();
        for i in 0..gaps {
            missing |= range(2 * i * GROUP, (2 * i + 1) * GROUP);
        }
        let mut shares = Shares::new(missing.clone());
        let now = Instant::now();
        let id = shares.join(now);
        shares.set_reach(id, Some(Reach::Near));
        let first = shares.claim(id, now).unwrap();
        assert_eq!(boundaries(&first).len(), MAX_BOUNDARIES);
        assert!(shares.take(id, &first, now));
        assert_eq!(shares.claim(id, now), Some(missing - first));
    }

    /// Whatever the speeds and the failures, everything is given once and
    /// the table empties.
    #[test]
    fn any_mix_of_sources_finishes() {
        for seed in 0..50u64 {
            let mut table = Table::new(64 * MIB + 3);
            let mut missing = range(0, 64 * MIB + 3);
            let ids: Vec<_> = (0..4)
                .map(|i| {
                    table.source(if (seed + i) % 5 == 0 {
                        Reach::Direct
                    } else {
                        Reach::Near
                    })
                })
                .collect();
            for step in 0..100_000u64 {
                if table.shares.is_done() {
                    break;
                }
                table.wait(Duration::from_millis(100));
                for (at, id) in ids.iter().enumerate() {
                    let at = at as u64;
                    if at > 0 && step == 7 * at + seed {
                        table.shares.leave(*id, table.now);
                    }
                    if table.shares.is_empty_handed(*id) {
                        table.claim(*id);
                    }
                    // Source 0 is the slowest, and the only one to stay.
                    for _ in 0..=(at * 7 + seed % 3) {
                        let Some(holds) = table.shares.sources.get(id).map(|s| &s.holds) else {
                            break;
                        };
                        let Some(start) = boundaries(holds).first().copied() else {
                            break;
                        };
                        let group = range(start, (start + GROUP).min(64 * MIB + 3));
                        assert!(table.shares.take(*id, &group, table.now));
                        assert!(group.is_subset(&missing), "written twice");
                        missing -= group;
                    }
                }
                table.check(&missing);
            }
            assert!(missing.is_empty(), "seed {seed}");
        }
    }
}
