//! What the person reads, and what a script gets back. Plain ASCII: an old
//! Windows console shows nothing else for sure.

use std::io::{IsTerminal, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// Documented in `banc --help`: scripts rely on these numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Good = 0,
    Failed = 1,
    Usage = 2,
    /// Nothing was done, because nobody agreed.
    Declined = 3,
}

impl From<Exit> for ExitCode {
    fn from(exit: Exit) -> Self {
        Self::from(exit as u8)
    }
}

impl Exit {
    pub fn good_if(good: bool) -> Self {
        if good {
            Self::Good
        } else {
            Self::Failed
        }
    }
}

pub fn line(text: &str) -> anyhow::Result<()> {
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "{text}")?;
    stdout.flush()?;
    Ok(())
}

pub fn json(value: &serde_json::Value) -> anyhow::Result<()> {
    line(&serde_json::to_string_pretty(value)?)
}

/// On standard error, so that the output of a script stays clean.
pub fn complain(text: &str) {
    let _ = writeln!(std::io::stderr(), "banc: {text}");
}

pub fn is_broken_pipe(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::BrokenPipe)
    })
}

/// Whether the person agrees. Without a terminal nobody can: only `--yes`.
pub fn agrees(question: &str, yes: bool) -> anyhow::Result<bool> {
    if yes {
        return Ok(true);
    }
    let mut stderr = std::io::stderr();
    if !std::io::stdin().is_terminal() {
        writeln!(
            stderr,
            "{question} Nothing was done: nobody is there to answer. Add --yes to agree."
        )?;
        return Ok(false);
    }
    write!(stderr, "{question} [y/N] ")?;
    stderr.flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    let agreed = is_yes(&answer);
    if !agreed {
        writeln!(stderr, "Nothing was done.")?;
    }
    Ok(agreed)
}

fn is_yes(answer: &str) -> bool {
    matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

/// How far something is: one line that moves in a terminal, a line now and
/// then in a file or for a program that reads.
pub struct Progress {
    terminal: bool,
    width: usize,
    last: Option<Instant>,
}

const EVERY: Duration = Duration::from_secs(10);

impl Progress {
    pub fn new() -> Self {
        Self {
            terminal: std::io::stderr().is_terminal(),
            width: 0,
            last: None,
        }
    }

    pub fn show(&mut self, text: &str) {
        let mut stderr = std::io::stderr();
        if self.terminal {
            let text: String = text.chars().take(78).collect();
            let width = text.chars().count();
            let blank = " ".repeat(self.width.saturating_sub(width));
            let _ = write!(stderr, "\r{text}{blank}").and_then(|()| stderr.flush());
            self.width = width;
        } else if self.last.is_none_or(|last| last.elapsed() >= EVERY) {
            let _ = writeln!(stderr, "{text}");
            self.last = Some(Instant::now());
        }
    }

    /// Leaves the place to the result.
    pub fn end(&mut self) {
        if self.terminal && self.width > 0 {
            let blank = " ".repeat(self.width);
            let _ = write!(std::io::stderr(), "\r{blank}\r");
            self.width = 0;
        }
    }
}

pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    // 999.95 would be written 1000.0.
    while value >= 999.95 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// `1 file`, `2 files`.
pub fn count(number: usize, noun: &str) -> String {
    let s = if number == 1 { "" } else { "s" };
    format!("{number} {noun}{s}")
}

/// In UTC, like the logs.
pub fn date(at: i64) -> String {
    let (year, month, day) = banc_backup::dates::civil(at.div_euclid(86_400));
    let minutes = at.rem_euclid(86_400) / 60;
    let (hour, minute) = (minutes / 60, minutes % 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

/// Columns, the last one free.
pub fn table(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let width = |column: usize| {
        let cells = rows.iter().filter_map(|row| row.get(column));
        cells.map(|cell| cell.chars().count()).max().unwrap_or(0)
    };
    let widths: Vec<usize> = (0..columns).map(width).collect();
    let lines = rows.iter().map(|row| {
        let cells = row.iter().zip(&widths);
        let line: String = cells
            .map(|(cell, width)| {
                let blank = " ".repeat(width - cell.chars().count() + 2);
                format!("{cell}{blank}")
            })
            .collect();
        line.trim_end().to_owned()
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_dates_and_counts() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(999), "999 B");
        assert_eq!(size(1_500), "1.5 KB");
        assert_eq!(size(999_960), "1.0 MB");
        assert_eq!(size(2_000_000_000_000_000), "2000.0 TB");
        assert_eq!(date(1_800_000_000), "2027-01-15 08:00 UTC");
        assert_eq!(count(1, "file"), "1 file");
        assert_eq!(count(0, "file"), "0 files");
    }

    #[test]
    fn columns_are_aligned_without_blanks_at_the_end() {
        let row = |cells: [&str; 3]| cells.map(str::to_owned).to_vec();
        let text = table(&[row(["a", "bb", "c"]), row(["aaa", "\u{e9}", ""])]);
        assert_eq!(text, "a    bb  c\naaa  \u{e9}");
        assert_eq!(table(&[]), "");
    }

    #[test]
    fn only_a_clear_yes_agrees() {
        assert!(is_yes("y\n"));
        assert!(is_yes(" YES \r\n"));
        for answer in ["", "\n", "n", "yep", "o"] {
            assert!(!is_yes(answer), "{answer:?}");
        }
    }
}
