//! `banc logs`: the last lines of the service, of its updates and of the
//! session helper, in the order of time.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

use banc_platform::machine;
use banc_platform::paths::{self, Scope};
use serde_json::json;

use crate::args::Options;
use crate::child;
use crate::out::{self, Exit};

/// Read at the end of each file. Enough for thousands of lines.
const TAIL: u64 = 2 << 20;
const POLL: Duration = Duration::from_millis(500);

/// What writes logs, and the name of its files: `<name>.<date>.log`.
const SOURCES: [(&str, &str, Scope); 3] = [
    ("service", "banc-agent", Scope::System),
    ("update", "banc-agent-update", Scope::System),
    ("helper", "banc-session", Scope::User),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub source: &'static str,
    /// As written: the dates of all the files compare as text.
    pub at: String,
    pub text: String,
}

struct Source {
    label: &'static str,
    prefix: &'static str,
    dir: PathBuf,
}

/// With `dir`, all of them are there: development and tests.
fn sources(dir: Option<&Path>) -> Vec<Source> {
    let found = SOURCES.iter().filter_map(|(label, prefix, scope)| {
        let dir = match dir {
            Some(dir) => dir.to_owned(),
            None => paths::log_dir(*scope).ok()?,
        };
        Some(Source { label, prefix, dir })
    });
    found.collect()
}

/// The files of a source, oldest first. None if it never wrote.
fn files_of(source: &Source) -> std::io::Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(&source.dir) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let date = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix(source.prefix))
            .and_then(|name| name.strip_prefix('.'))
            .and_then(|name| name.strip_suffix(".log"));
        if date.is_some() {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// The end of a file from `from`, whole lines only, and where it stops.
fn read_from(path: &Path, from: u64) -> std::io::Result<(String, u64)> {
    let mut file = std::fs::File::open(path)?;
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let end = bytes
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |at| at + 1);
    bytes.truncate(end);
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Ok((text, from + end as u64))
}

fn tail(path: &Path) -> std::io::Result<String> {
    let from = std::fs::metadata(path)?.len().saturating_sub(TAIL);
    let (text, _) = read_from(path, from)?;
    if from == 0 {
        return Ok(text);
    }
    // The first line is cut.
    Ok(text
        .split_once('\n')
        .map_or(String::new(), |(_, rest)| rest.to_owned()))
}

/// A line without a date goes on with the one before.
fn split(source: &'static str, text: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for line in text.lines() {
        let first = line.split(' ').next().unwrap_or_default();
        let is_date =
            first.len() >= 20 && first.as_bytes()[0].is_ascii_digit() && first.contains('T');
        match lines.last_mut() {
            Some(last) if !is_date => {
                last.text.push('\n');
                last.text.push_str(line);
            }
            _ => lines.push(Line {
                source,
                at: if is_date {
                    first.to_owned()
                } else {
                    String::new()
                },
                text: line.to_owned(),
            }),
        }
    }
    lines
}

fn merge(mut lines: Vec<Line>, last: usize) -> Vec<Line> {
    lines.sort_by(|a, b| a.at.cmp(&b.at));
    lines.split_off(lines.len().saturating_sub(last))
}

/// The last lines of all, and why some could not be read.
pub fn last(dir: Option<&Path>, number: usize) -> (Vec<Line>, Vec<String>) {
    let mut lines = Vec::new();
    let mut problems = Vec::new();
    for source in sources(dir) {
        let read = || -> std::io::Result<Vec<Line>> {
            let mut found: Vec<Line> = Vec::new();
            // From the newest file back, until there is enough.
            for file in files_of(&source)?.iter().rev() {
                let mut older = split(source.label, &tail(file)?);
                older.append(&mut found);
                found = older;
                if found.len() >= number {
                    break;
                }
            }
            Ok(found)
        };
        match read() {
            Ok(found) => lines.extend(found),
            Err(error) => problems.push(unreadable(&source, &error)),
        }
    }
    problems.dedup();
    (merge(lines, number), problems)
}

fn unreadable(source: &Source, error: &std::io::Error) -> String {
    let dir = source.dir.display();
    if error.kind() == ErrorKind::PermissionDenied {
        format!("{dir}: {}", with_rights())
    } else {
        format!("{dir}: {error}")
    }
}

/// How to run this command with the rights it lacks. With its path: `sudo`
/// has its own list of folders.
fn with_rights() -> String {
    let own = child::own_path().map_or_else(|_| "banc".to_owned(), |own| own.display().to_string());
    match machine::OS {
        "windows" => "run `banc logs` in a terminal opened as administrator".to_owned(),
        _ => format!("run: sudo \"{own}\" logs"),
    }
}

/// Whether the lines of the service can be read. The error says how.
pub fn can_read(dir: Option<&Path>) -> Result<(), String> {
    for source in sources(dir) {
        let read = || -> std::io::Result<()> {
            if let Some(file) = files_of(&source)?.last() {
                std::fs::File::open(file)?;
            }
            Ok(())
        };
        read().map_err(|error| unreadable(&source, &error))?;
    }
    Ok(())
}

pub fn run(
    options: &Options,
    number: usize,
    follow: bool,
    dir: Option<&Path>,
) -> anyhow::Result<Exit> {
    // Before the last lines are read: one may come twice, none is lost.
    let mut places = follow.then(|| Places::now(dir));
    let (lines, problems) = last(dir, number);
    for line in &lines {
        print(options, line)?;
    }
    for problem in &problems {
        out::complain(&format!("cannot read {problem}"));
    }
    if lines.is_empty() && problems.is_empty() {
        out::complain("no log yet");
    }
    if let Some(places) = &mut places {
        loop {
            std::thread::sleep(POLL);
            for line in merge(places.news(), usize::MAX) {
                print(options, &line)?;
            }
        }
    }
    Ok(Exit::good_if(problems.is_empty()))
}

fn print(options: &Options, line: &Line) -> anyhow::Result<()> {
    if options.json {
        let line = json!({ "source": line.source, "at": line.at, "text": line.text });
        return out::line(&line.to_string());
    }
    out::line(&text(line))
}

pub fn text(line: &Line) -> String {
    format!("{:<8}{}", line.source, line.text)
}

/// How far each source was read, to follow them.
struct Places {
    sources: Vec<Source>,
    read: BTreeMap<PathBuf, u64>,
}

impl Places {
    fn now(dir: Option<&Path>) -> Self {
        let sources = sources(dir);
        let files = sources.iter().filter_map(|source| files_of(source).ok());
        let read = files.flatten().map(|file| {
            let size = std::fs::metadata(&file).map_or(0, |found| found.len());
            (file, size)
        });
        Self {
            read: read.collect(),
            sources,
        }
    }

    /// What was written since. A new file, at midnight, is read whole.
    fn news(&mut self) -> Vec<Line> {
        let mut lines = Vec::new();
        for source in &self.sources {
            let Some(file) = files_of(source).ok().and_then(|mut files| files.pop()) else {
                continue;
            };
            let from = self.read.get(&file).copied().unwrap_or(0);
            if std::fs::metadata(&file).is_ok_and(|found| found.len() <= from) {
                continue;
            }
            if let Ok((text, to)) = read_from(&file, from) {
                lines.extend(split(source.label, &text));
                self.read.insert(file, to);
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn write(dir: &Path, name: &str, text: &str) {
        let mut file = std::fs::File::options()
            .append(true)
            .create(true)
            .open(dir.join(name))
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn texts(lines: &[Line]) -> Vec<String> {
        lines.iter().map(text).collect()
    }

    #[test]
    fn the_last_lines_of_all_in_order() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert_eq!(last(Some(dir), 10), (Vec::new(), Vec::new()));
        write(
            dir,
            "banc-agent.2026-12-23.log",
            "2026-12-23T10:00:00.000000Z  INFO old\n",
        );
        write(
            dir,
            "banc-agent.2026-12-24.log",
            "2026-12-24T10:00:00.000000Z  INFO one\n2026-12-24T10:00:02.000000Z ERROR three\n  because\n",
        );
        write(
            dir,
            "banc-session.2026-12-24.log",
            "2026-12-24T10:00:01.000000Z  INFO two\n",
        );
        write(
            dir,
            "banc-agent-update.2026-12-24.log",
            "2026-12-24T10:00:03.000000Z  INFO four\nhalf a li",
        );
        write(
            dir,
            "banc-agent.txt",
            "2026-12-24T10:00:09.000000Z  INFO not a log\n",
        );
        let (lines, problems) = last(Some(dir), 4);
        assert!(problems.is_empty());
        assert_eq!(
            texts(&lines),
            [
                "service 2026-12-24T10:00:00.000000Z  INFO one",
                "helper  2026-12-24T10:00:01.000000Z  INFO two",
                "service 2026-12-24T10:00:02.000000Z ERROR three\n  because",
                "update  2026-12-24T10:00:03.000000Z  INFO four",
            ]
        );
        assert_eq!(last(Some(dir), 100).0.len(), 5);
        assert_eq!(last(Some(dir), 0).0.len(), 0);
    }

    #[test]
    fn only_the_end_of_a_large_file_is_read() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("banc-agent.2026-12-24.log");
        let line = format!("2026-12-24T10:00:00.000000Z  INFO {}\n", "x".repeat(1000));
        std::fs::write(&file, line.repeat(3000)).unwrap();
        let text = tail(&file).unwrap();
        assert!(text.len() as u64 <= TAIL);
        assert!(text.starts_with("2026-") && text.ends_with("x\n"));
    }

    #[test]
    fn follows_what_is_added_and_the_next_day() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        write(
            dir,
            "banc-agent.2026-12-24.log",
            "2026-12-24T10:00:00.000000Z  INFO before\n",
        );
        let mut places = Places::now(Some(dir));
        assert!(places.news().is_empty());
        write(
            dir,
            "banc-agent.2026-12-24.log",
            "2026-12-24T10:00:01.000000Z  INFO aft",
        );
        assert!(places.news().is_empty(), "not half a line");
        write(dir, "banc-agent.2026-12-24.log", "er\n");
        assert_eq!(
            texts(&places.news()),
            ["service 2026-12-24T10:00:01.000000Z  INFO after"]
        );
        write(
            dir,
            "banc-agent.2026-12-25.log",
            "2026-12-25T00:00:00.000000Z  INFO midnight\n",
        );
        assert_eq!(places.news().len(), 1);
        assert!(places.news().is_empty());
    }

    #[test]
    fn a_missing_right_comes_with_the_way_to_get_it() {
        let source = Source {
            label: "service",
            prefix: "banc-agent",
            dir: "/var/log/banc".into(),
        };
        let text = unreadable(&source, &ErrorKind::PermissionDenied.into());
        assert!(
            text.contains("sudo") || text.contains("administrator"),
            "{text}"
        );
    }
}
