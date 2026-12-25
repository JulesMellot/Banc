//! Slower sign-in after failures.
//!
//! Failures are counted per account name, per address, and per known browser,
//! in a table of fixed size: names and addresses invented by an attacker take
//! no more memory, and push nobody else's count out. Two names or two
//! addresses may share a slot; the only effect is a delay.
//!
//! Nothing is locked: a delay has a maximum, and a refused attempt does not
//! make it longer.

use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::auth::{self, AuthError};

/// The failure that starts the first delay: a person mistypes.
const FIRST_SLOW_FAILURE: u32 = 5;
/// Longest delay. At that pace a six-digit code resists for years.
pub const MAX_DELAY_SECS: i64 = 15 * 60;
/// Failures are forgotten after this long without a new one.
const FORGET_SECS: i64 = 3600;
/// Slots of each kind of key: failures on an account name never reach a
/// browser or a session by sharing a slot.
const SLOTS: usize = 4096;
const KINDS: usize = 6;
/// Attempts that may wait for a password check.
const QUEUE: usize = 8;

/// What failures are counted against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key<'a> {
    /// An account name as typed, whether it exists or not.
    Account(&'a str),
    Address(IpAddr),
    /// A browser that has already signed in, by the hash of its cookie.
    Browser(&'a [u8; 32]),
    /// An admin already signed in who confirms a change.
    Session(i64),
    /// The password of a review link, by its number.
    Link(i64),
    /// An address that tries such passwords. Apart from `Address`: a client in
    /// the office of an admin does not slow them down.
    Viewer(IpAddr),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Slot {
    failures: u32,
    last: i64,
    retry_at: i64,
}

/// An attempt let through. It counts as a failure until told otherwise, so
/// that simultaneous attempts do not share one count.
#[must_use]
pub struct Attempt(Vec<Counted>);

struct Counted {
    index: usize,
    before: Slot,
    after: Slot,
}

pub struct Throttle {
    slots: Mutex<Box<[Slot]>>,
    /// Decides which slot a key takes: nobody outside can aim at one.
    seed: [u8; 32],
    public: Lane,
    known: Lane,
    viewers: Lane,
}

impl Throttle {
    pub fn new() -> Result<Self, AuthError> {
        Ok(Self {
            slots: Mutex::new(vec![Slot::default(); SLOTS * KINDS].into_boxed_slice()),
            seed: auth::random_bytes()?,
            public: Lane::new(),
            known: Lane::new(),
            viewers: Lane::new(),
        })
    }

    fn slots(&self) -> MutexGuard<'_, Box<[Slot]>> {
        self.slots
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn index(&self, key: Key<'_>) -> usize {
        let mut hasher = blake3::Hasher::new_keyed(&self.seed);
        let kind = match key {
            Key::Account(name) => {
                hasher.update(name.as_bytes());
                0
            }
            Key::Address(ip) | Key::Viewer(ip) => {
                match ip {
                    IpAddr::V4(ip) => hasher.update(&ip.octets()),
                    // One subscriber holds a whole /64.
                    IpAddr::V6(ip) => hasher.update(&ip.octets()[..8]),
                };
                if matches!(key, Key::Address(_)) {
                    1
                } else {
                    5
                }
            }
            Key::Browser(hash) => {
                hasher.update(hash);
                2
            }
            Key::Session(admin) => {
                hasher.update(&admin.to_be_bytes());
                3
            }
            Key::Link(link) => {
                hasher.update(&link.to_be_bytes());
                4
            }
        };
        let hash = hasher.finalize();
        let [a, b, ..] = *hash.as_bytes();
        kind * SLOTS + usize::from(u16::from_be_bytes([a, b])) % SLOTS
    }

    /// Lets an attempt through, or gives the seconds to wait.
    pub fn begin(&self, keys: &[Key<'_>], now: i64) -> Result<Attempt, i64> {
        let mut slots = self.slots();
        let indexes: Vec<usize> = keys.iter().map(|key| self.index(*key)).collect();
        let wait = indexes
            .iter()
            // A clock set back must not leave a delay longer than the maximum.
            .map(|index| (slots[*index].retry_at - now).min(MAX_DELAY_SECS))
            .max()
            .unwrap_or(0);
        if wait > 0 {
            return Err(wait);
        }
        let counted = indexes
            .into_iter()
            .map(|index| {
                let before = slots[index];
                let after = failed(before, now);
                slots[index] = after;
                Counted {
                    index,
                    before,
                    after,
                }
            })
            .collect();
        Ok(Attempt(counted))
    }

    /// The attempt was no failure: it leaves no trace.
    pub fn cancel(&self, attempt: &Attempt) {
        let mut slots = self.slots();
        for counted in &attempt.0 {
            let slot = &mut slots[counted.index];
            if *slot == counted.after {
                *slot = counted.before;
            } else {
                slot.failures = slot.failures.saturating_sub(1);
            }
        }
    }

    /// Forgets the failures counted against a key, after a success.
    pub fn clear(&self, key: Key<'_>) {
        let index = self.index(key);
        self.slots()[index] = Slot::default();
    }

    /// Room to check one password, `None` when too many wait already. Known
    /// browsers do not queue behind strangers.
    pub async fn room(&self, known: bool) -> Option<OwnedSemaphorePermit> {
        let lane = if known { &self.known } else { &self.public };
        lane.enter().await
    }

    /// The same for the password of a review link: strangers with such a link
    /// do not take the place of the admins.
    pub async fn room_for_viewer(&self) -> Option<OwnedSemaphorePermit> {
        self.viewers.enter().await
    }
}

/// A check takes 19 MiB and a processor: one at a time in each lane.
struct Lane {
    queue: Semaphore,
    work: Arc<Semaphore>,
}

impl Lane {
    fn new() -> Self {
        Self {
            queue: Semaphore::new(QUEUE),
            work: Arc::new(Semaphore::new(1)),
        }
    }

    async fn enter(&self) -> Option<OwnedSemaphorePermit> {
        let _waiting = self.queue.try_acquire().ok()?;
        self.work.clone().acquire_owned().await.ok()
    }
}

fn failed(slot: Slot, now: i64) -> Slot {
    let failures = if now - slot.last >= FORGET_SECS {
        1
    } else {
        slot.failures.saturating_add(1)
    };
    Slot {
        failures,
        last: now,
        retry_at: now + delay(failures),
    }
}

/// 2 s, then twice as long each time.
fn delay(failures: u32) -> i64 {
    if failures < FIRST_SLOW_FAILURE {
        return 0;
    }
    let doublings = (failures - FIRST_SLOW_FAILURE).min(16);
    (2_i64 << doublings).min(MAX_DELAY_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;
    const JULES: Key<'_> = Key::Account("jules");

    fn throttle() -> Throttle {
        // A fixed seed: two keys of a test never share a slot by chance.
        Throttle {
            seed: [7; 32],
            ..Throttle::new().unwrap()
        }
    }

    /// Fails as soon as allowed, `count` times; returns the time after.
    fn fail(throttle: &Throttle, keys: &[Key<'_>], count: u32, mut now: i64) -> i64 {
        for _ in 0..count {
            while let Err(wait) = throttle.begin(keys, now) {
                now += wait;
            }
        }
        now
    }

    #[test]
    fn delays_grow_up_to_a_maximum() {
        let delays: Vec<i64> = (0..=16).map(delay).collect();
        assert_eq!(delays[..8], [0, 0, 0, 0, 0, 2, 4, 8]);
        assert_eq!(delays[16], MAX_DELAY_SECS);
        assert_eq!(delay(u32::MAX), MAX_DELAY_SECS);
    }

    #[test]
    fn never_a_permanent_lock() {
        let throttle = throttle();
        let now = fail(&throttle, &[JULES], 100, NOW);
        // Attempts refused meanwhile do not push the end back.
        for second in 0..MAX_DELAY_SECS {
            let wait = throttle.begin(&[JULES], now + second).err();
            assert_eq!(wait, Some(MAX_DELAY_SECS - second));
        }
        assert!(throttle.begin(&[JULES], now + MAX_DELAY_SECS).is_ok());
        // An hour of calm forgets everything.
        let later = now + MAX_DELAY_SECS + FORGET_SECS;
        for _ in 0..FIRST_SLOW_FAILURE {
            assert!(throttle.begin(&[JULES], later).is_ok());
        }
        assert!(throttle.begin(&[JULES], later).is_err());
    }

    #[test]
    fn a_known_browser_does_not_pay_for_the_others() {
        let throttle = throttle();
        let now = fail(&throttle, &[JULES], 50, NOW);
        assert!(throttle.begin(&[JULES], now).is_err());
        let browser = [1; 32];
        assert!(throttle.begin(&[Key::Browser(&browser)], now).is_ok());
        assert!(throttle.begin(&[Key::Account("lea")], now).is_ok());
    }

    #[test]
    fn an_address_is_slowed_whatever_the_name() {
        let throttle = throttle();
        let ip = |text: &str| Key::Address(text.parse().unwrap());
        for name in ["a", "b", "c", "d", "e"] {
            let keys = [Key::Account(name), ip("203.0.113.5")];
            assert!(throttle.begin(&keys, NOW).is_ok());
        }
        let new = Key::Account("f");
        assert_eq!(
            throttle.begin(&[new, ip("203.0.113.5")], NOW).err(),
            Some(2)
        );
        assert!(throttle.begin(&[new, ip("203.0.113.6")], NOW).is_ok());
        assert_eq!(
            throttle.index(ip("2001:db8::1")),
            throttle.index(ip("2001:db8::ffff:1"))
        );
        assert_ne!(
            throttle.index(ip("2001:db8::1")),
            throttle.index(ip("2001:db8:0:1::1"))
        );
    }

    #[test]
    fn a_link_does_not_slow_the_admins_down() {
        let throttle = throttle();
        let ip = "203.0.113.5".parse().unwrap();
        let now = fail(&throttle, &[Key::Link(1), Key::Viewer(ip)], 20, NOW);
        assert!(throttle.begin(&[Key::Link(1)], now).is_err());
        assert!(throttle.begin(&[Key::Viewer(ip)], now).is_err());
        for free in [Key::Address(ip), Key::Session(1), Key::Link(2)] {
            assert!(throttle.begin(&[free], now).is_ok(), "{free:?}");
        }
    }

    #[test]
    fn a_cancelled_attempt_leaves_no_trace() {
        let throttle = throttle();
        for _ in 0..20 {
            let attempt = throttle.begin(&[JULES], NOW).ok().unwrap();
            throttle.cancel(&attempt);
        }
        // Another failure in between stays counted.
        let attempt = throttle.begin(&[JULES], NOW).ok().unwrap();
        let _failure = throttle.begin(&[JULES], NOW).ok().unwrap();
        throttle.cancel(&attempt);
        assert_eq!(throttle.slots()[throttle.index(JULES)].failures, 1);
        throttle.clear(JULES);
        assert_eq!(throttle.slots()[throttle.index(JULES)], Slot::default());
    }

    #[tokio::test]
    async fn one_check_at_a_time_and_a_short_queue() {
        let throttle = Arc::new(throttle());
        let working = throttle.room(false).await.unwrap();
        let mut waiting = Vec::new();
        for _ in 0..QUEUE {
            let throttle = throttle.clone();
            waiting.push(tokio::spawn(async move { throttle.room(false).await }));
        }
        tokio::task::yield_now().await;
        // Full for strangers, not for a known browser.
        assert!(throttle.room(false).await.is_none());
        assert!(throttle.room(true).await.is_some());
        assert!(throttle.room_for_viewer().await.is_some());
        drop(working);
        for task in waiting {
            assert!(task.await.unwrap().is_some());
        }
    }
}
