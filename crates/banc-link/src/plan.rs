//! When to try for a direct path again. Pure decisions.

use std::time::Duration;

/// While someone waits for the link: Resolve is open, or a file travels.
/// Close together at first, since most falls are short.
const BUSY: [u64; 12] = [1, 2, 3, 5, 5, 5, 10, 10, 20, 30, 60, 60];
/// Nobody uses the link: enough for a direct one to be there when needed. The
/// last one is for a router that takes 30 seconds to forget a bad start.
const QUIET: [u64; 3] = [2, 10, 40];

/// The tries since the last thing that gave hope: a new link, a fall to the
/// relay, another network, someone who needs it. Their number is bounded, so
/// that a network where nothing works is not probed without end.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Tries {
    made: usize,
    busy: bool,
}

impl Tries {
    /// How long to wait before the next one. `None`: no more.
    pub fn wait(self) -> Option<Duration> {
        let waits: &[u64] = if self.busy { &BUSY } else { &QUIET };
        waits.get(self.made).copied().map(Duration::from_secs)
    }

    pub fn made(&mut self) {
        self.made += 1;
    }

    pub fn start_again(&mut self) {
        self.made = 0;
    }

    /// Someone who starts to need the link is worth all the tries.
    pub fn set_busy(&mut self, busy: bool) {
        if busy && !self.busy {
            self.made = 0;
        }
        self.busy = busy;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(mut tries: Tries) -> Vec<u64> {
        let mut waits = Vec::new();
        while let Some(wait) = tries.wait() {
            waits.push(wait.as_secs());
            tries.made();
        }
        waits
    }

    #[test]
    fn tries_are_close_then_rare_then_none() {
        let mut busy = Tries::default();
        busy.set_busy(true);
        assert_eq!(all(busy), BUSY);
        assert_eq!(all(Tries::default()), QUIET);
        assert!(BUSY.iter().take(6).all(|wait| *wait <= 5));
    }

    #[test]
    fn a_link_that_becomes_of_use_is_tried_again() {
        let mut tries = Tries::default();
        while tries.wait().is_some() {
            tries.made();
        }
        tries.set_busy(true);
        assert_eq!(tries.wait(), Some(Duration::from_secs(1)));
        tries.made();
        tries.set_busy(true);
        assert_eq!(tries.wait(), Some(Duration::from_secs(2)), "said twice");
        // Not started again by the end of the use.
        for _ in 0..5 {
            tries.made();
        }
        tries.set_busy(false);
        assert_eq!(tries.wait(), None);
        tries.start_again();
        assert_eq!(tries.wait(), Some(Duration::from_secs(2)));
    }
}
