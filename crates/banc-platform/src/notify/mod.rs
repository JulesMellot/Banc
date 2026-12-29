//! Notifications of the system, shown by the session helper: the service has
//! no user session.
//!
//! The texts hold names of files and projects, which are data. They travel as
//! arguments of a program or in a structure of the system, and are never
//! glued into a script, a command line or XML.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as os;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as os;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as os;

#[cfg(all(windows, feature = "tray"))]
pub(crate) use os::set_window;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// The system took it.
    Yes,
    /// The system does not say. The person must find it elsewhere too.
    Unknown,
}

/// Shows a notification. Takes the time of a small program: not on a thread
/// that others wait for.
pub fn show(title: &str, text: &str) -> std::io::Result<Shown> {
    os::show(&one_line(title), &one_line(text))
}

/// No line break, nor any other control character: some systems stop at them.
fn one_line(text: &str) -> String {
    let plain = |c: char| if c.is_control() { ' ' } else { c };
    text.chars().map(plain).collect()
}

/// Runs a program to its end, without waiting for it forever.
#[cfg(not(windows))]
fn run(mut command: std::process::Command) -> std::io::Result<()> {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    const LIMIT: Duration = Duration::from_secs(10);

    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    loop {
        match child.try_wait()? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => return Err(std::io::Error::other(status.to_string())),
            None if start.elapsed() > LIMIT => {
                child.kill()?;
                child.wait()?;
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// The arguments of `osascript`. The script is always the same, and the texts
/// are its arguments.
#[cfg(any(test, target_os = "macos"))]
fn apple_script<'a>(title: &'a str, text: &'a str) -> [&'a str; 8] {
    [
        "-e",
        "on run argv",
        "-e",
        "display notification (item 2 of argv) with title (item 1 of argv)",
        "-e",
        "end run",
        // Never starts with a dash: the options end here.
        title,
        text,
    ]
}

/// The arguments of `notify-send`. Its text may hold a little markup, so that
/// `<` and `&` are escaped.
#[cfg(any(test, target_os = "linux"))]
fn notify_send(title: &str, text: &str) -> [String; 4] {
    let text = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    [
        "--app-name=Banc".to_owned(),
        "--".to_owned(),
        title.to_owned(),
        text,
    ]
}

/// A text in a field of a structure of Windows, with its final zero. Cut
/// between two characters if it is too long.
#[cfg(any(test, windows))]
fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut field = [0; N];
    let fits = text.encode_utf16().count() < N;
    let room = if fits { N } else { N.saturating_sub(1) };
    let mut length = 0;
    for c in text.chars() {
        if length + c.len_utf16() >= room {
            break;
        }
        length += c.encode_utf16(&mut field[length..]).len();
    }
    if !fits && length + 1 < N {
        field[length] = u16::try_from(u32::from('…')).unwrap_or_default();
    }
    field
}

#[cfg(test)]
mod tests {
    use super::*;

    const NASTY: &str = r#"a" & (do shell script "id") & "$(id) `id` '; id #\ <b>&"#;

    #[test]
    fn a_name_is_an_argument_and_never_a_piece_of_script() {
        let arguments = apple_script("Title", NASTY);
        assert_eq!(arguments[6..], ["Title", NASTY]);
        assert!(!arguments[..6].iter().any(|part| part.contains("id\"")));
        let arguments = notify_send("--help", "-x <b> &amp;");
        assert_eq!(arguments[1..], ["--", "--help", "-x &lt;b&gt; &amp;amp;"]);
    }

    #[test]
    fn line_breaks_and_zeros_become_spaces() {
        assert_eq!(one_line("a\nb\r\0c\td"), "a b  c d");
    }

    #[test]
    fn a_long_text_is_cut_between_two_characters() {
        let read = |field: &[u16]| {
            let end = field.iter().position(|unit| *unit == 0).unwrap();
            String::from_utf16(&field[..end]).unwrap()
        };
        assert_eq!(read(&wide::<8>("1234567")), "1234567");
        assert_eq!(read(&wide::<8>("12345678")), "123456…");
        // Two units each, and never half of one.
        assert_eq!(read(&wide::<8>("🎬🎬🎬🎬")), "🎬🎬🎬…");
        assert_eq!(read(&wide::<8>("a🎬🎬🎬🎬")), "a🎬🎬…");
        assert_eq!(read(&wide::<8>("")), "");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_gets_the_texts_whole() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("said");
        let mut command = std::process::Command::new("sh");
        command
            .args(["-c", r#"printf '%s|' "$@" > "$0""#])
            .arg(&file)
            .args(notify_send("Title", NASTY));
        run(command).unwrap();
        let said = std::fs::read_to_string(file).unwrap();
        let expected = notify_send("Title", NASTY).join("|");
        assert_eq!(said, format!("{expected}|"));
        assert!(run(std::process::Command::new("false")).is_err());
    }
}
