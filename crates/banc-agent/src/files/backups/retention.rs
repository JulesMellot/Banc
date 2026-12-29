//! Which backups a depot keeps.
//!
//! The rule counts days, weeks and months that have a backup, not their age:
//! after a year without any, the old ones are all still there. The dates are
//! those of the depot's clock. Whoever holds the server can send nonsense, at
//! most [`RECENT`] times a day: it takes the place of the recent backups,
//! then of the last days, and needs a year to reach the oldest month.

use std::collections::HashSet;

use banc_backup::dates::civil;

pub const RECENT: usize = 10;
const DAYS: usize = 14;
const WEEKS: usize = 8;
const MONTHS: usize = 12;

/// Whether each backup stays, from their dates, oldest first.
pub fn keep(received: &[i64]) -> Vec<bool> {
    let mut stays = vec![false; received.len()];
    for (stays, _) in stays.iter_mut().rev().zip(0..RECENT) {
        *stays = true;
    }
    let day = |at: i64| at.div_euclid(24 * 3600);
    last_of(received, &mut stays, DAYS, day);
    // 1970 began on a Thursday; weeks begin on Monday.
    last_of(received, &mut stays, WEEKS, |at| {
        (day(at) + 3).div_euclid(7)
    });
    last_of(received, &mut stays, MONTHS, |at| {
        let (year, month, _) = civil(day(at));
        year * 12 + month
    });
    stays
}

/// The last backup of each of the `count` most recent periods.
fn last_of(received: &[i64], stays: &mut [bool], count: usize, period: impl Fn(i64) -> i64) {
    let mut seen = HashSet::new();
    for (at, stays) in received.iter().zip(stays).rev() {
        if seen.len() == count {
            return;
        }
        *stays |= seen.insert(period(*at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 24 * 3600;
    /// Friday 15 January 2027, 08:00 UTC.
    const NOW: i64 = 1_800_000_000;

    fn kept(received: &[i64]) -> Vec<i64> {
        let stays = keep(received);
        received
            .iter()
            .zip(stays)
            .filter_map(|(at, stays)| stays.then_some((NOW - at).div_euclid(DAY)))
            .rev()
            .collect()
    }

    #[test]
    fn two_years_of_nights() {
        let nights: Vec<i64> = (0..730).rev().map(|ago| NOW - ago * DAY).collect();
        let days = kept(&nights);
        assert_eq!(days[..14], (0..14).collect::<Vec<_>>());
        // The Sundays of the weeks before, then the last days of the months.
        assert_eq!(days[14..20], [15, 19, 26, 33, 40, 46]);
        assert_eq!(*days.last().unwrap(), 321, "28 February 2026");
        assert!(days.len() <= DAYS + WEEKS + MONTHS);
    }

    #[test]
    fn several_in_a_day_leave_the_last_one() {
        let mut received: Vec<i64> = (0..5).map(|i| NOW - 3 * DAY + i * 60).collect();
        received.extend((0..RECENT as i64).map(|i| NOW + i * 60));
        let stays = keep(&received);
        assert_eq!(stays[..5], [false, false, false, false, true]);
        assert!(stays[5..].iter().all(|stays| *stays));
    }

    #[test]
    fn age_alone_removes_nothing() {
        let old: Vec<i64> = (0..10).map(|i| NOW - (3000 - i) * DAY).collect();
        assert!(keep(&old).into_iter().all(|stays| stays));
        assert!(keep(&[]).is_empty());
    }
}
