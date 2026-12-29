//! Bytes that leave at an even rate: the packets of one viewer, and what all
//! the viewers of a depot take together.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

/// How much a late sender may catch up.
const SLACK: Duration = Duration::from_millis(1);

pub struct Pace {
    /// Bytes per second.
    rate: f64,
    slot: Mutex<Option<Instant>>,
}

impl Pace {
    pub fn new(rate: u64) -> Self {
        Self {
            rate: rate as f64,
            slot: Mutex::default(),
        }
    }

    /// Takes the place of these bytes, and tells when they may leave.
    pub fn take(&self, bytes: usize, now: Instant) -> Instant {
        let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        let from = slot.map_or(now, |slot| slot.max(now.checked_sub(SLACK).unwrap_or(now)));
        *slot = Some(from + Duration::from_secs_f64(bytes as f64 / self.rate));
        from
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_shares_one_rate() {
        let pace = Pace::new(1000);
        let now = Instant::now();
        let after = |ms| now + Duration::from_millis(ms);
        assert_eq!(pace.take(500, now), now);
        assert_eq!(pace.take(500, now), after(500));
        assert_eq!(pace.take(500, now), after(1000));
        // After a silence, only a little is caught up.
        let late = after(60_000);
        assert_eq!(pace.take(500, late), late - SLACK);
        assert_eq!(
            pace.take(500, late),
            late - SLACK + Duration::from_millis(500)
        );
    }
}
