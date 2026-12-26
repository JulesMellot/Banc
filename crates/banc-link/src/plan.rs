//! When to try for a direct path again. Pure decisions.

use std::time::Duration;

/// While someone waits for the link: Resolve is open, or a file travels.
/// Close together at first, since most falls are short.
const BUSY: [u64; 12] = [1, 2, 3, 5, 5, 5, 10, 10, 20, 30, 60, 60];
/// Nobody uses the link: enough for a direct one to be there when needed.
const QUIET: [u64; 3] = [2, 10, 40];
/// Then once after the longest time that a host or a router keeps the trace of
/// a bad start: two minutes. Each try renews it.
const FORGOTTEN: Duration = Duration::from_secs(150);
/// And from time to time, for whatever blocked the way to be over.
const RARE_BUSY: Duration = Duration::from_secs(15 * 60);
const RARE_QUIET: Duration = Duration::from_secs(30 * 60);

/// What the server sent to a machine that called keeps its way in open for 30
/// seconds.
pub const FRESH: Duration = Duration::from_secs(20);
/// For a machine that knows its address to call when asked.
const ANSWERS: Duration = Duration::from_millis(2500);
/// For a machine that just arrived, which has to learn its address first.
const LEARNS: Duration = Duration::from_secs(8);

/// Whether the server still waits for the call of a machine, relayed `since`
/// that long, after it `waited` already.
pub fn worth_waiting(since: Duration, waited: Duration) -> bool {
    waited < ANSWERS || (since < LEARNS && waited < LEARNS)
}

/// The tries since the last thing that gave hope: a new link, a fall to the
/// relay, another network, someone who needs it. They get rare, so that a
/// network where nothing works is hardly ever probed, and never stop, so that
/// no link stays relayed for a reason that is gone.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Tries {
    made: usize,
    busy: bool,
}

impl Tries {
    fn close(self) -> &'static [u64] {
        if self.busy {
            &BUSY
        } else {
            &QUIET
        }
    }

    /// How long to wait before the next one.
    pub fn wait(self) -> Duration {
        match self.close().get(self.made) {
            Some(secs) => Duration::from_secs(*secs),
            None if self.made == self.close().len() => FORGOTTEN,
            None if self.busy => RARE_BUSY,
            None => RARE_QUIET,
        }
    }

    /// Whether the next one is among the first, close together.
    pub fn are_close(self) -> bool {
        self.made < self.close().len()
    }

    pub fn count(self) -> usize {
        self.made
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

    fn first(mut tries: Tries, count: usize) -> Vec<u64> {
        let mut waits = Vec::new();
        for _ in 0..count {
            waits.push(tries.wait().as_secs());
            tries.made();
        }
        waits
    }

    #[test]
    fn tries_are_close_then_rare_and_never_end() {
        let mut busy = Tries::default();
        busy.set_busy(true);
        let waits = first(busy, 16);
        assert_eq!(waits[..12], BUSY);
        assert_eq!(waits[12..], [150, 900, 900, 900]);
        assert_eq!(first(Tries::default(), 6), [2, 10, 40, 150, 1800, 1800]);
        assert!(BUSY.iter().take(6).all(|wait| *wait <= 5));
    }

    #[test]
    fn a_link_that_becomes_of_use_is_tried_again() {
        let mut tries = Tries::default();
        while tries.are_close() {
            tries.made();
        }
        tries.set_busy(true);
        assert_eq!(tries.wait(), Duration::from_secs(1));
        tries.made();
        tries.set_busy(true);
        assert_eq!(tries.wait(), Duration::from_secs(2), "said twice");
        // Not started again by the end of the use.
        for _ in 0..5 {
            tries.made();
        }
        tries.set_busy(false);
        assert!(!tries.are_close());
        tries.start_again();
        assert_eq!(tries.wait(), Duration::from_secs(2));
    }

    #[test]
    fn who_the_server_waits_for() {
        let secs = Duration::from_secs;
        assert!(worth_waiting(secs(1), secs(5)), "it just arrived");
        assert!(!worth_waiting(secs(9), secs(8)), "it cannot call");
        assert!(worth_waiting(secs(600), secs(1)), "it was just asked");
        assert!(!worth_waiting(secs(600), secs(3)), "an older agent");
    }
}
