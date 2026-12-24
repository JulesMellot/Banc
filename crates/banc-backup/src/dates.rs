//! Dates in the names of the backups, `20270115T080000Z`: a person looks for
//! the right one in a list.

const DAY: i64 = 24 * 3600;

/// The year, month and day of a number of days since 1970, by Howard
/// Hinnant's `civil_from_days`.
pub fn civil(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

pub fn format(at: i64) -> String {
    let (year, month, day) = civil(at.div_euclid(DAY));
    let time = at.rem_euclid(DAY);
    let (hour, minute, second) = (time / 3600, time / 60 % 60, time % 60);
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z")
}

/// `None` for anything that [`format`] would not write.
pub fn parse(text: &str) -> Option<i64> {
    let number = |range: std::ops::Range<usize>| -> Option<i64> { text.get(range)?.parse().ok() };
    let (year, month, day) = (number(0..4)?, number(4..6)?, number(6..8)?);
    // The day of the year 0 month 3 count, the reverse of `civil`.
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let shifted = if month > 2 { month - 3 } else { month + 9 };
    let of_year = (153 * shifted + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    let at = days * DAY + number(9..11)? * 3600 + number(11..13)? * 60 + number(13..15)?;
    (format(at) == text).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_back() {
        for (at, text) in [
            (0, "19700101T000000Z"),
            (951_782_400, "20000229T000000Z"),
            (1_800_000_000, "20270115T080000Z"),
            (1_835_481_599, "20280229T235959Z"),
            (4_107_542_400, "21000301T000000Z"),
        ] {
            assert_eq!(format(at), text);
            assert_eq!(parse(text), Some(at));
        }
        for text in [
            "",
            "20270115T080000",
            "20270230T080000Z",
            "20271301T000000Z",
            "20270115 080000Z",
            "é0270115T080000Z",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
