//! How fast this machine sends files outside its local network.
//!
//! The person at the workstation shares its Internet connection with Banc:
//! what leaves the local network is held to half of what the line can send,
//! relayed or not, for the whole machine and not for each receiver.
//!
//! The line is measured on the files being sent, never with a test of its
//! own: an upload starts without a limit, and after [`RAMP`] the machine
//! counts what really leaves for [`MEASURE`]. This happens again every
//! [`AGAIN`] of sending, since a laptop changes networks. A receiver slower
//! than the line gives too low a figure, hence [`FLOOR`]. Nothing runs when
//! nothing is sent.
//!
//! Who goes first on that line, see [`place`]: the proxies before the rushes,
//! and for each the depot before the other workstations, which then take the
//! file from the depot. Each place gets what those ahead of it leave of the
//! pace, by what they really took during the last second: one slow receiver
//! ahead holds nobody back, and a fast one leaves a trickle to the others.
//! They never stop: a receiver gives up on a machine that sends nothing. So
//! the pace is only passed for a second when someone ahead speeds up, and by
//! [`TRICKLE`] for each file that waits. During the measure, everyone sends
//! freely: only a full line tells its speed.
//!
//! A depot has neither a pace nor an order: nobody works on it, and all its
//! line serves the team.
//!
//! While Resolve renders, nothing leaves a workstation at all, its local
//! network included: the disk and the processor are for the render. The
//! requests are refused rather than held, and the uploads under way are cut:
//! a receiver finds another source only when it is told. The proofs that a
//! file is there are still answered. The session helper says it through the
//! local endpoint, again every minute, and it ends by itself.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{ready, Context, Poll};
use std::time::Duration;

use banc_blobs::shares::Reach;
use banc_blobs::transfer::Turn;
use banc_proto::local::BUSY_LIMIT;
use iroh::endpoint::{Connection, SendStream};
use tokio::io::AsyncWrite;
use tokio::time::{Instant, Sleep};

use super::sources::reach;
use crate::{lock, Mutex};

/// A connection needs this long to reach its speed.
const RAMP: Duration = Duration::from_secs(1);
const MEASURE: Duration = Duration::from_secs(3);
const AGAIN: Duration = Duration::from_secs(300);
/// A measure goes on from one file to the next within this time.
const IDLE: Duration = Duration::from_secs(2);
/// Never held under this, in bytes per second: 256 KiB/s.
const FLOOR: f64 = 256.0 * 1024.0;
/// Sent between two looks at the pace.
const STEP: usize = 64 * 1024;
/// How much a late write may catch up.
const SLACK: Duration = Duration::from_millis(50);
/// What a file still sends each [`TRICKLE_EVERY`], whoever goes first.
/// A receiver takes the range of a machine that is silent for 2 seconds.
const TRICKLE: usize = 16 * 1024;
const TRICKLE_EVERY: Duration = Duration::from_secs(1);
/// Over which the speed of a place is known.
const WINDOW: Duration = Duration::from_secs(1);
/// The same, for the speed that a person reads.
const SHOWN: Duration = Duration::from_secs(5);

#[derive(Debug)]
enum Phase {
    /// Since when, from when the bytes count, and how many left since.
    Measuring {
        since: Option<Instant>,
        counted: Option<Instant>,
        sent: u64,
    },
    /// In bytes per second.
    Capped { rate: f64, until: Instant },
}

const UNKNOWN: Phase = Phase::Measuring {
    since: None,
    counted: None,
    sent: 0,
};

/// What the files of one place really send.
#[derive(Debug, Default, Clone, Copy)]
struct Used {
    /// Start of the window, the bytes in it, and those of the one before.
    from: Option<Instant>,
    bytes: u64,
    before: u64,
}

impl Used {
    fn turn(&mut self, now: Instant, window: Duration) {
        let from = *self.from.get_or_insert(now);
        let elapsed = now.saturating_duration_since(from);
        if elapsed >= 2 * window {
            *self = Self {
                from: Some(now),
                ..Self::default()
            };
        } else if elapsed >= window {
            self.before = std::mem::take(&mut self.bytes);
            self.from = Some(from + window);
        }
    }

    fn add(&mut self, now: Instant, window: Duration, bytes: usize) {
        self.turn(now, window);
        self.bytes += bytes as u64;
    }

    /// In bytes per second, over the last window.
    fn rate(&mut self, now: Instant, window: Duration) -> f64 {
        self.turn(now, window);
        let elapsed = self
            .from
            .map_or(window, |from| now.saturating_duration_since(from));
        let past = elapsed.div_duration_f64(window).min(1.0);
        (self.before as f64 * (1.0 - past) + self.bytes as f64) / window.as_secs_f64()
    }
}

/// When a file goes on, and how much it sends then.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Next {
    at: Option<Instant>,
    step: usize,
}

const FREELY: Next = Next {
    at: None,
    step: STEP,
};

#[derive(Debug)]
struct Pace {
    phase: Phase,
    /// By place in the line: when the next bytes may leave.
    slots: [Option<Instant>; PLACES],
    used: [Used; PLACES],
    /// Uploads outside the local network, and when the last one ended.
    active: usize,
    idle: Option<Instant>,
}

impl Pace {
    fn start(&mut self, now: Instant) {
        let paused = self.idle.take().is_some_and(|idle| now - idle > IDLE);
        if paused && matches!(self.phase, Phase::Measuring { .. }) {
            self.phase = UNKNOWN;
        }
        self.active += 1;
    }

    fn stop(&mut self, now: Instant) {
        self.active = self.active.saturating_sub(1);
        if self.active == 0 {
            self.idle = Some(now);
        }
    }

    /// `asked` bytes were given to a connection, and `left` really went out
    /// since the last look, for a file at this place in the line.
    fn charge(&mut self, now: Instant, place: usize, asked: usize, left: u64) -> Next {
        self.used[place].add(now, WINDOW, asked);
        if matches!(self.phase, Phase::Capped { until, .. } if now >= until) {
            self.phase = UNKNOWN;
        }
        match &mut self.phase {
            Phase::Measuring {
                since,
                counted,
                sent,
            } => {
                let since = *since.get_or_insert(now);
                match *counted {
                    None if now - since >= RAMP => *counted = Some(now),
                    None => {}
                    Some(from) => {
                        *sent += left;
                        let elapsed = now - from;
                        if elapsed >= MEASURE {
                            let line = *sent as f64 / elapsed.as_secs_f64();
                            self.phase = Phase::Capped {
                                rate: (line / 2.0).max(FLOOR),
                                until: now + AGAIN,
                            };
                            self.slots = [None; PLACES];
                            tracing::debug!(line = line as u64, "measured the outbound rate");
                        }
                    }
                }
                FREELY
            }
            Phase::Capped { rate, .. } => {
                let ahead = self.used[..place].iter_mut();
                let ahead: f64 = ahead.map(|used| used.rate(now, WINDOW)).sum();
                let waits = ahead > 0.0;
                let rate = (*rate - ahead).max(TRICKLE as f64 / TRICKLE_EVERY.as_secs_f64());
                let from = self.slots[place].map_or(now, |slot| slot.max(now - SLACK));
                let mut slot = from + Duration::from_secs_f64(asked as f64 / rate);
                if waits {
                    // Several files wait here, and none may fall silent.
                    slot = slot.min(now + TRICKLE_EVERY);
                }
                self.slots[place] = Some(slot);
                Next {
                    at: (slot > now).then_some(slot),
                    step: if waits { TRICKLE } else { STEP },
                }
            }
        }
    }
}

const PLACES: usize = 4;

/// In the line: 0 goes first.
fn place(turn: Turn) -> usize {
    usize::from(!turn.first) * 2 + usize::from(!turn.depot)
}

/// The even places are those of a link to a depot.
fn is_depot(place: usize) -> bool {
    place.is_multiple_of(2)
}

/// The pace of the whole machine.
pub(super) struct Uplink {
    /// Not on a depot: nobody works on it, and it serves the whole team.
    limited: bool,
    pace: Mutex<Pace>,
    busy: Mutex<Option<Instant>>,
    /// What the depots take, by any way.
    to_depot: Mutex<Used>,
}

impl Uplink {
    pub fn new(limited: bool) -> Self {
        Self {
            limited,
            pace: Mutex::new(Pace {
                phase: UNKNOWN,
                slots: [None; PLACES],
                used: [Used::default(); PLACES],
                active: 0,
                idle: None,
            }),
            busy: Mutex::new(None),
            to_depot: Mutex::default(),
        }
    }

    /// What the depots take from this machine at this moment, in bytes per
    /// second.
    pub fn to_depot(&self) -> u64 {
        lock(&self.to_depot).rate(Instant::now(), SHOWN) as u64
    }

    /// Sends nothing for this long.
    pub fn set_busy(&self, time: Duration) {
        if !self.limited {
            return;
        }
        let before = self.is_busy();
        let until = (!time.is_zero()).then(|| Instant::now() + time.min(BUSY_LIMIT));
        *lock(&self.busy) = until;
        match (before, until.is_some()) {
            (false, true) => {
                tracing::info!(name: "uploads_paused", "nothing is sent to the others while Resolve renders");
            }
            (true, false) => {
                tracing::info!(name: "uploads_resumed", "files are sent to the others again");
            }
            _ => {}
        }
    }

    pub fn is_busy(&self) -> bool {
        lock(&self.busy).is_some_and(|until| Instant::now() < until)
    }

    fn charge(&self, now: Instant, place: usize, asked: usize, left: impl Fn() -> u64) -> Next {
        if self.limited {
            lock(&self.pace).charge(now, place, asked, left())
        } else {
            FREELY
        }
    }

    pub fn paced<'a>(
        &'a self,
        connection: &'a Connection,
        counter: Arc<Counter>,
        (light, turn): (bool, Turn),
        send: &'a mut SendStream,
    ) -> Paced<'a> {
        Paced {
            uplink: self,
            light,
            place: place(turn),
            connection,
            counter,
            send,
            pending: 0,
            step: TRICKLE,
            far: false,
            looked: None,
            wait: None,
        }
    }
}

/// What a connection had sent at the last look, shared by its streams.
#[derive(Default)]
pub(super) struct Counter(AtomicU64);

impl Counter {
    fn advance(&self, connection: &Connection) -> u64 {
        let sent = connection.stats().udp_tx.bytes;
        sent.saturating_sub(self.0.swap(sent, Ordering::Relaxed))
    }
}

/// A stream that sends at the pace of the machine, or freely on the local
/// network. The path is looked at every second: iroh may change it.
pub(super) struct Paced<'a> {
    uplink: &'a Uplink,
    /// Goes on during a render.
    light: bool,
    /// See [`place`].
    place: usize,
    connection: &'a Connection,
    counter: Arc<Counter>,
    send: &'a mut SendStream,
    /// Given to the connection, and not charged yet.
    pending: usize,
    /// How much to send before the next look at the pace.
    step: usize,
    far: bool,
    looked: Option<Instant>,
    wait: Option<Pin<Box<Sleep>>>,
}

impl Paced<'_> {
    fn charge(&mut self) -> Option<Instant> {
        let now = Instant::now();
        if self
            .looked
            .is_none_or(|looked| now - looked >= Duration::from_secs(1))
        {
            self.looked = Some(now);
            self.set_far(reach(self.connection) != Some(Reach::Near), now);
        }
        let asked = std::mem::take(&mut self.pending);
        if is_depot(self.place) && !self.light {
            lock(&self.uplink.to_depot).add(now, SHOWN, asked);
        }
        let next = if self.far {
            let left = || self.counter.advance(self.connection);
            self.uplink.charge(now, self.place, asked, left)
        } else {
            FREELY
        };
        self.step = next.step;
        next.at
    }

    fn set_far(&mut self, far: bool, now: Instant) {
        if far == self.far {
            return;
        }
        self.far = far;
        if !self.uplink.limited {
            return;
        }
        let mut pace = lock(&self.uplink.pace);
        if far {
            pace.start(now);
            // What went to the local network does not count.
            self.counter.advance(self.connection);
        } else {
            pace.stop(now);
        }
    }
}

impl Drop for Paced<'_> {
    fn drop(&mut self) {
        if self.pending > 0 {
            self.charge();
        }
        self.set_far(false, Instant::now());
    }
}

impl AsyncWrite for Paced<'_> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if !this.light && this.uplink.is_busy() {
            return Poll::Ready(Err(io::Error::other("Resolve renders")));
        }
        if let Some(wait) = &mut this.wait {
            ready!(wait.as_mut().poll(cx));
            this.wait = None;
        }
        let step = this.step;
        let some = &bytes[..bytes.len().min(step)];
        let written = ready!(AsyncWrite::poll_write(Pin::new(&mut *this.send), cx, some))?;
        this.pending += written;
        if this.pending >= step {
            this.wait = this
                .charge()
                .map(|slot| Box::pin(tokio::time::sleep_until(slot)));
        }
        Poll::Ready(Ok(written))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        AsyncWrite::poll_flush(Pin::new(&mut *self.get_mut().send), cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        AsyncWrite::poll_shutdown(Pin::new(&mut *self.get_mut().send), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1_000_000;

    #[test]
    fn the_proxies_go_first_and_the_depot_before_the_others() {
        let turn = |first, depot| place(Turn { first, depot });
        let line = [
            turn(true, true),
            turn(true, false),
            turn(false, true),
            turn(false, false),
        ];
        assert_eq!(line, [0, 1, 2, 3]);
    }

    #[test]
    fn the_speed_shown_is_the_one_of_now() {
        let (mut used, start) = (Used::default(), Instant::now());
        let at = |second: u64| start + Duration::from_secs(second);
        for second in 0..20 {
            used.add(at(second), SHOWN, MB as usize);
        }
        assert!(close(used.rate(at(20), SHOWN), MB));
        assert_eq!(used.rate(at(40), SHOWN), 0.0, "nothing leaves any more");
        let to = |depot| is_depot(place(Turn { first: true, depot }));
        assert!(to(true) && !to(false));
    }

    const PACE: u64 = 5 * MB;

    /// What each file sends in a minute, in bytes per second, by its place in
    /// the line and the speed of its receiver.
    fn share(files: &[(usize, u64)]) -> Vec<u64> {
        let mut pace = Uplink::new(true).pace.into_inner().unwrap();
        let start = Instant::now();
        pace.phase = Phase::Capped {
            rate: PACE as f64,
            until: start + AGAIN,
        };
        let time = Duration::from_secs(60);
        let mut sent = vec![0; files.len()];
        let mut next = vec![(start, TRICKLE); files.len()];
        loop {
            let first = (0..files.len()).min_by_key(|file| next[*file].0).unwrap();
            let (now, step) = next[first];
            if now >= start + time {
                return sent.into_iter().map(|bytes: u64| bytes / 60).collect();
            }
            let (place, speed) = files[first];
            let now = now + Duration::from_secs_f64(step as f64 / speed as f64);
            sent[first] += step as u64;
            let after = pace.charge(now, place, step, step as u64);
            let at = after.at.unwrap_or(now);
            assert!(at <= now + TRICKLE_EVERY, "never silent");
            next[first] = (at, after.step);
        }
    }

    #[test]
    fn a_slow_receiver_ahead_does_not_hold_the_others() {
        // An editor on a phone takes a proxy, and the depot a rush.
        let sent = share(&[(1, 100_000), (2, 50 * MB)]);
        assert!(close(sent[0] as f64, 100_000), "{sent:?}");
        assert!(close(sent[1] as f64, PACE - 100_000), "{sent:?}");
        // Several of them, at several places.
        let sent = share(&[(0, 200_000), (1, MB), (2, 50 * MB), (3, 50 * MB)]);
        assert!(close(sent[2] as f64, PACE - MB - 200_000), "{sent:?}");
        assert!(sent[3] < 100_000, "{sent:?}");
    }

    #[test]
    fn a_fast_receiver_ahead_leaves_a_trickle() {
        let files = [(0, 50 * MB), (1, 50 * MB), (2, 50 * MB), (3, 50 * MB)];
        for behind in 1..files.len() {
            let sent = share(&[files[0], files[behind]]);
            assert!(close(sent[0] as f64, PACE), "{sent:?}");
            assert!(sent[1] < PACE / 25, "{sent:?}");
        }
        // Ten files that wait still say something, and take little.
        let mut many = vec![files[0]];
        many.extend([files[3]; 10]);
        let sent = share(&many);
        assert!(close(sent[0] as f64, PACE), "{sent:?}");
        assert!(sent[1..].iter().all(|sent| *sent >= 10_000), "{sent:?}");
        assert!(sent[1..].iter().sum::<u64>() < PACE / 10, "{sent:?}");
    }

    #[test]
    fn a_depot_holds_nobody_back() {
        let depot = Uplink::new(false);
        let now = Instant::now();
        for second in 0..20 {
            let now = now + Duration::from_secs(second);
            for place in 0..PLACES {
                let next = depot.charge(now, place, STEP, || 10 * MB);
                assert_eq!(next, FREELY, "{place}");
            }
        }
    }

    #[test]
    fn a_free_line_serves_whoever_comes() {
        for place in 0..PLACES {
            let sent = share(&[(place, 50 * MB)]);
            assert!(close(sent[0] as f64, PACE), "{place}: {sent:?}");
        }
        let sent = share(&[(2, 50 * MB), (2, 50 * MB)]);
        assert!(close((sent[0] + sent[1]) as f64, PACE), "{sent:?}");
    }

    /// A line of a given speed, and what the pace lets through.
    struct Line {
        pace: Pace,
        now: Instant,
        speed: f64,
    }

    impl Line {
        fn new(speed: u64) -> Self {
            let uplink = Uplink::new(true);
            let mut pace = uplink.pace.into_inner().unwrap();
            let now = Instant::now();
            pace.start(now);
            Self {
                pace,
                now,
                speed: speed as f64,
            }
        }

        /// Sends for this long, and gives the average rate.
        fn send(&mut self, time: Duration) -> f64 {
            let (start, mut sent) = (self.now, 0u64);
            while self.now - start < time {
                self.now += Duration::from_secs_f64(STEP as f64 / self.speed);
                sent += STEP as u64;
                if let Some(slot) = self.pace.charge(self.now, 0, STEP, STEP as u64).at {
                    self.now = self.now.max(slot);
                }
            }
            sent as f64 / (self.now - start).as_secs_f64()
        }
    }

    fn close(rate: f64, expected: u64) -> bool {
        (rate / expected as f64 - 1.0).abs() < 0.05
    }

    #[test]
    fn half_of_the_line_once_it_is_measured() {
        let mut line = Line::new(10 * MB);
        assert!(close(line.send(RAMP + MEASURE), 10 * MB));
        line.send(Duration::from_millis(100));
        assert!(close(line.send(Duration::from_secs(60)), 5 * MB));
    }

    #[test]
    fn measured_again_when_the_network_changes() {
        let mut line = Line::new(10 * MB);
        line.send(Duration::from_secs(10));
        line.speed = 40.0 * MB as f64;
        line.send(AGAIN);
        assert!(close(line.send(Duration::from_secs(30)), 20 * MB));
    }

    #[test]
    fn a_poor_measure_never_stops_a_transfer() {
        let mut line = Line::new(20_000);
        line.send(Duration::from_secs(20));
        line.speed = 10.0 * MB as f64;
        assert!(close(line.send(Duration::from_secs(60)), FLOOR as u64));
    }

    #[test]
    fn a_measure_follows_small_files_but_not_a_pause() {
        let mut line = Line::new(10 * MB);
        for _ in 0..10 {
            line.send(Duration::from_millis(500));
            line.pace.stop(line.now);
            line.now += Duration::from_millis(50);
            line.pace.start(line.now);
        }
        assert!(matches!(line.pace.phase, Phase::Capped { .. }));

        let mut line = Line::new(10 * MB);
        line.send(Duration::from_secs(2));
        line.pace.stop(line.now);
        line.now += Duration::from_secs(60);
        line.pace.start(line.now);
        line.send(Duration::from_secs(2));
        assert!(matches!(line.pace.phase, Phase::Measuring { .. }));
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_ends_by_itself_and_never_concerns_a_depot() {
        let uplink = Uplink::new(true);
        assert!(!uplink.is_busy());
        uplink.set_busy(Duration::from_secs(3600));
        assert!(uplink.is_busy());
        tokio::time::advance(BUSY_LIMIT - Duration::from_secs(1)).await;
        assert!(uplink.is_busy(), "said again every minute");
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(!uplink.is_busy(), "whatever was asked");
        uplink.set_busy(BUSY_LIMIT);
        uplink.set_busy(Duration::ZERO);
        assert!(!uplink.is_busy());

        let depot = Uplink::new(false);
        depot.set_busy(BUSY_LIMIT);
        assert!(!depot.is_busy());
    }

    #[test]
    fn two_receivers_share_the_same_limit() {
        let mut line = Line::new(10 * MB);
        line.send(Duration::from_secs(5));
        let start = line.now;
        // Both ask at the same moment, over and over.
        let mut slots = [start; 2];
        let mut sent = 0;
        while slots[0] < start + Duration::from_secs(10) {
            for slot in &mut slots {
                sent += STEP as u64;
                if let Some(next) = line.pace.charge(*slot, 0, STEP, STEP as u64).at {
                    *slot = next;
                }
            }
        }
        assert!(close(
            sent as f64 / (slots[0] - start).as_secs_f64(),
            5 * MB
        ));
    }
}
