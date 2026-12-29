use std::io::{self, Write};
use std::os::fd::{AsFd, BorrowedFd};

use rustix::termios::{self, LocalModes, OptionalActions, SpecialCodeIndex, Termios};

use super::HiddenError;

const CTRL_C: u8 = 3;

pub(super) fn read_hidden(prompt: &str) -> Result<String, HiddenError> {
    ask(io::stdin().as_fd(), &mut io::stderr(), prompt)
}

fn ask(input: BorrowedFd, output: &mut impl Write, prompt: &str) -> Result<String, HiddenError> {
    if !termios::isatty(input) {
        return Err(HiddenError::NoTerminal);
    }
    // Hidden before the question: nothing typed after it can be seen.
    let hidden = Hidden::start(input)?;
    output.write_all(prompt.as_bytes())?;
    output.flush()?;
    let line = read_line(input);
    drop(hidden);
    // The Enter key was not shown either.
    output.write_all(b"\n")?;
    line
}

/// The terminal shows nothing while this lives.
struct Hidden<'a> {
    input: BorrowedFd<'a>,
    before: Termios,
}

impl<'a> Hidden<'a> {
    fn start(input: BorrowedFd<'a>) -> io::Result<Self> {
        let before = termios::tcgetattr(input)?;
        let mut modes = before.clone();
        modes.local_modes.remove(LocalModes::ECHO);
        // Killed by Ctrl+C, this program would leave a terminal that shows
        // nothing: the key ends the line instead, and the caller sees it.
        modes.local_modes.remove(LocalModes::ISIG);
        modes.special_codes[SpecialCodeIndex::VEOL] = CTRL_C;
        termios::tcsetattr(input, OptionalActions::Flush, &modes)?;
        Ok(Self { input, before })
    }
}

impl Drop for Hidden<'_> {
    fn drop(&mut self) {
        let _ = termios::tcsetattr(self.input, OptionalActions::Now, &self.before);
    }
}

fn read_line(input: BorrowedFd) -> Result<String, HiddenError> {
    let mut line = Vec::new();
    // Not through `Stdin`, whose buffer would keep the password.
    let mut byte = [0];
    loop {
        if rustix::io::retry_on_intr(|| rustix::io::read(input, &mut byte))
            .map_err(io::Error::from)?
            == 0
        {
            return Err(HiddenError::Cancelled);
        }
        match byte[0] {
            CTRL_C => return Err(HiddenError::Cancelled),
            b'\n' => break,
            other => line.push(other),
        }
    }
    // An arrow key, for example, would be a part of the password that nobody
    // knows of.
    String::from_utf8(line)
        .ok()
        .filter(|line| !line.chars().any(char::is_control))
        .ok_or(HiddenError::NotText)
}

#[cfg(test)]
mod tests {
    use std::os::fd::OwnedFd;
    use std::sync::mpsc;

    use rustix::fs::{Mode, OFlags};
    use rustix::pty::{grantpt, openpt, ptsname, unlockpt, OpenptFlags};

    use super::*;

    /// The side of the person, and the side of the program.
    fn terminal() -> (OwnedFd, OwnedFd) {
        let person = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&person).unwrap();
        unlockpt(&person).unwrap();
        let name = ptsname(&person, Vec::new()).unwrap();
        let flags = OFlags::RDWR | OFlags::NOCTTY;
        let program = rustix::fs::open(name, flags, Mode::empty()).unwrap();
        (person, program)
    }

    /// Tells when the question is asked.
    struct Asked(mpsc::Sender<()>);

    impl Write for Asked {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let _ = self.0.send(());
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn type_in(keys: &[u8]) -> Result<String, HiddenError> {
        let (person, program) = terminal();
        let (tx, asked) = mpsc::channel();
        let answer = std::thread::scope(|scope| {
            let answer = scope.spawn(|| ask(program.as_fd(), &mut Asked(tx), "Password: "));
            asked.recv().unwrap();
            let modes = termios::tcgetattr(&program).unwrap();
            assert!(!modes.local_modes.contains(LocalModes::ECHO));
            rustix::io::write(&person, keys).unwrap();
            answer.join().unwrap()
        });
        let modes = termios::tcgetattr(&program).unwrap();
        assert!(modes
            .local_modes
            .contains(LocalModes::ECHO | LocalModes::ISIG));
        assert_ne!(modes.special_codes[SpecialCodeIndex::VEOL], CTRL_C);
        // What the person sees: only what is written now, no key typed.
        rustix::io::write(&program, b"after").unwrap();
        let mut seen = [0; 64];
        let n = rustix::io::read(&person, &mut seen).unwrap();
        assert_eq!(&seen[..n], b"after");
        answer
    }

    #[test]
    fn a_line_is_read_and_never_shown() {
        let typed = type_in("mot de passe été\r".as_bytes()).unwrap();
        assert_eq!(typed, "mot de passe été");
        // Backspace corrects.
        assert_eq!(type_in(b"abd\x7fc\n").unwrap(), "abc");
        assert_eq!(type_in(b"\n").unwrap(), "");
    }

    #[test]
    fn cancelled_from_the_keyboard() {
        for keys in [&b"\x03"[..], b"secret\x03", b"\x04"] {
            assert!(matches!(type_in(keys), Err(HiddenError::Cancelled)));
        }
    }

    #[test]
    fn special_keys_are_refused() {
        // The left arrow.
        assert!(matches!(
            type_in(b"secret\x1b[D\n"),
            Err(HiddenError::NotText)
        ));
    }

    #[test]
    fn refused_without_a_terminal() {
        let file = tempfile::tempfile().unwrap();
        let mut output = Vec::new();
        let answer = ask(file.as_fd(), &mut output, "Password: ");
        assert!(matches!(answer, Err(HiddenError::NoTerminal)));
        assert!(output.is_empty());
    }
}
