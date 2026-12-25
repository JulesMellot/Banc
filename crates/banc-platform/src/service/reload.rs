//! Makes launchd read the property list of the service again.
//!
//! launchd keeps the list it read when the job was loaded: a corrected file
//! counts only once the job leaves and comes back. That is done here by a job
//! of its own, since the service cannot bring itself back.
//!
//! A service that does not come back is far worse than a slow one. So nothing
//! is taken out before everything that can be known beforehand is known, the
//! previous list is tried if launchd refuses the new one, and an error means
//! "start me again": launchd does, until the service is there. Works on a
//! trait, so that every refusal of launchd is tested without a Mac.

use std::io;
use std::time::Duration;

/// Seconds that a job is given to leave. launchd kills its process well
/// before that.
const LEAVE: u32 = 600;
/// Starts tried with each list.
const STARTS: u32 = 15;
const SECOND: Duration = Duration::from_secs(1);

const SLOW: &str = "<key>ProcessType</key>\n\t<string>Background</string>";
const FULL: &str = "<key>ProcessType</key>\n\t<string>Standard</string>";

/// launchd and the property list of the service.
pub trait Launchd {
    /// What launchd says of the job, `None` if it does not have it.
    fn print(&self) -> io::Result<Option<String>>;
    fn bootout(&self) -> io::Result<()>;
    fn bootstrap(&self) -> io::Result<()>;
    /// An administrator, or the settings of macOS, turned the service off:
    /// taken out, it could not come back.
    fn is_disabled(&self) -> bool;
    /// `None` if the service is not installed any more.
    fn list(&self) -> io::Result<Option<String>>;
    fn write_list(&self, text: &str) -> io::Result<()>;
    fn wait(&self, time: Duration);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reloaded {
    /// The service runs with the corrected list.
    Done,
    /// There was nothing to do.
    NotNeeded,
    /// launchd did not let the service go: it still runs, as before.
    Kept,
    /// launchd refused the corrected list: the service runs with the old one.
    WentBack,
}

/// The value of `name = value` in what `launchctl print` writes.
fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|line| line.trim().split_once(" = "))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

fn is_slow(job: &str) -> bool {
    field(job, "spawn type").is_some_and(|kind| kind.starts_with("background"))
}

/// The property list to write instead of `current`, one of the versions that
/// asked for `Background`. `None` when there is nothing to change.
pub fn without_background(current: &str) -> Option<String> {
    current.contains(SLOW).then(|| current.replace(SLOW, FULL))
}

/// Whether launchd runs the service with a type that its file no longer asks
/// for. In doubt, no.
pub fn is_needed(launchd: &impl Launchd) -> bool {
    let corrected = matches!(launchd.list(), Ok(Some(list)) if list.contains(FULL));
    let slow = || matches!(launchd.print(), Ok(Some(job)) if is_slow(&job));
    corrected && slow() && !launchd.is_disabled()
}

/// Takes the service out and brings it back. Can be started again after a cut
/// at any place. An error means that the service is not there yet.
pub fn reload(launchd: &impl Launchd) -> io::Result<Reloaded> {
    let Some(list) = launchd.list()? else {
        return Ok(Reloaded::NotNeeded);
    };
    if let Some(job) = launchd.print()? {
        if !is_needed(launchd) {
            return Ok(Reloaded::NotNeeded);
        }
        let before = field(&job, "pid").map(str::to_owned);
        let asked = launchd.bootout();
        if let Some(job) = wait_until_gone(launchd)? {
            // Refused, and the same process long after: launchd did nothing.
            // Anything else may be a job on its way out, to be brought back.
            let same = before.is_some() && field(&job, "pid") == before.as_deref();
            return match asked {
                Err(_) if same => Ok(Reloaded::Kept),
                Err(error) => Err(error),
                Ok(()) => Err(io::Error::other("the service is still leaving")),
            };
        }
    }
    bring_back(launchd, &list)
}

/// Gives what launchd says of a job that did not leave.
fn wait_until_gone(launchd: &impl Launchd) -> io::Result<Option<String>> {
    let mut job = launchd.print()?;
    for _ in 0..LEAVE {
        if job.is_none() {
            break;
        }
        launchd.wait(SECOND);
        job = launchd.print()?;
    }
    Ok(job)
}

fn bring_back(launchd: &impl Launchd, list: &str) -> io::Result<Reloaded> {
    if start(launchd).is_ok() {
        return Ok(Reloaded::Done);
    }
    // The list that launchd accepted before. If it is refused too, the next
    // attempt begins with the corrected one again.
    launchd.write_list(&list.replace(FULL, SLOW))?;
    let back = start(launchd);
    if back.is_err() {
        launchd.write_list(&list.replace(SLOW, FULL))?;
    }
    back.map(|()| Reloaded::WentBack)
}

/// A start right after a stop can be refused: tried again for a while.
fn start(launchd: &impl Launchd) -> io::Result<()> {
    let mut last = Ok(());
    for _ in 0..STARTS {
        // Whatever it answered: only the job counts.
        if matches!(launchd.print(), Ok(Some(_))) {
            return Ok(());
        }
        last = launchd.bootstrap();
        if matches!(launchd.print(), Ok(Some(_))) {
            return Ok(());
        }
        launchd.wait(SECOND);
    }
    last.and(Err(io::Error::other("the service did not start")))
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    /// launchd as it was seen to behave, and worse.
    struct Fake {
        /// The type and the process of the job.
        job: RefCell<Option<(&'static str, u32)>>,
        list: RefCell<Option<String>>,
        /// Seconds that a job takes to leave.
        leaving: Cell<u32>,
        left_in: Cell<Option<u32>>,
        ignores_bootout: bool,
        disabled: bool,
        /// Starts refused, whatever the list.
        refusals: Cell<u32>,
        refuses_corrected: bool,
        bootouts: Cell<u32>,
        cannot_answer: bool,
    }

    fn list(kind: &str) -> String {
        format!("<dict>\n\t<key>ProcessType</key>\n\t<string>{kind}</string>\n</dict>\n")
    }

    /// A Mac just updated: the file is right, launchd has the old one.
    fn updated() -> Fake {
        Fake {
            job: RefCell::new(Some(("background (5)", 100))),
            list: RefCell::new(Some(list("Standard"))),
            leaving: Cell::new(3),
            left_in: Cell::new(None),
            ignores_bootout: false,
            disabled: false,
            refusals: Cell::new(0),
            refuses_corrected: false,
            bootouts: Cell::new(0),
            cannot_answer: false,
        }
    }

    impl Fake {
        fn kind(&self) -> Option<&'static str> {
            self.job.borrow().map(|(kind, _)| kind)
        }
    }

    impl Launchd for Fake {
        fn print(&self) -> io::Result<Option<String>> {
            if self.cannot_answer {
                return Err(io::Error::other("no launchctl"));
            }
            Ok(self.job.borrow().map(|(kind, pid)| {
                if self.left_in.get().is_some() {
                    return format!("system/com.banc.agent = {{\n\tspawn type = {kind}\n}}\n");
                }
                format!("system/com.banc.agent = {{\n\tstate = running\n\tpid = {pid}\n\tspawn type = {kind}\n\truns = 1\n}}\n")
            }))
        }
        fn bootout(&self) -> io::Result<()> {
            self.bootouts.set(self.bootouts.get() + 1);
            if self.ignores_bootout {
                return Err(io::Error::other("not permitted"));
            }
            // The agent stops at once, its job leaves later.
            if self.left_in.get().is_none() {
                self.left_in.set(Some(self.leaving.get()));
            }
            Ok(())
        }
        fn bootstrap(&self) -> io::Result<()> {
            let text = self.list.borrow().clone().unwrap();
            let corrected = text.contains(FULL);
            if self.refusals.get() > 0 {
                self.refusals.set(self.refusals.get() - 1);
                return Err(io::Error::other("5: Input/output error"));
            }
            if self.job.borrow().is_some() || (corrected && self.refuses_corrected) {
                return Err(io::Error::other("refused"));
            }
            let kind = if corrected {
                "daemon (3)"
            } else {
                "background (5)"
            };
            *self.job.borrow_mut() = Some((kind, 200));
            Ok(())
        }
        fn is_disabled(&self) -> bool {
            self.disabled
        }
        fn list(&self) -> io::Result<Option<String>> {
            Ok(self.list.borrow().clone())
        }
        fn write_list(&self, text: &str) -> io::Result<()> {
            *self.list.borrow_mut() = Some(text.to_owned());
            Ok(())
        }
        fn wait(&self, _: Duration) {
            match self.left_in.get() {
                Some(0) => {
                    *self.job.borrow_mut() = None;
                    self.left_in.set(None);
                }
                Some(left) => self.left_in.set(Some(left - 1)),
                None => {}
            }
        }
    }

    #[test]
    fn the_old_type_leaves_without_a_restart() {
        let mac = updated();
        assert!(is_needed(&mac));
        assert_eq!(reload(&mac).unwrap(), Reloaded::Done);
        assert_eq!(mac.kind(), Some("daemon (3)"));
        assert!(!is_needed(&mac), "once");
        assert_eq!(reload(&mac).unwrap(), Reloaded::NotNeeded);
        assert_eq!(mac.bootouts.get(), 1);
    }

    #[test]
    fn refused_starts_are_tried_again() {
        let mac = updated();
        mac.refusals.set(STARTS - 1);
        assert_eq!(reload(&mac).unwrap(), Reloaded::Done);
        assert_eq!(mac.kind(), Some("daemon (3)"));
    }

    #[test]
    fn a_refused_list_goes_back_to_the_old_one() {
        let mac = Fake {
            refuses_corrected: true,
            ..updated()
        };
        assert_eq!(reload(&mac).unwrap(), Reloaded::WentBack);
        assert_eq!(mac.kind(), Some("background (5)"));
        assert_eq!(*mac.list.borrow(), Some(list("Background")));
    }

    #[test]
    fn launchd_starts_this_again_until_the_service_is_back() {
        let mac = updated();
        mac.refusals.set(5 * STARTS);
        assert!(reload(&mac).is_err());
        assert_eq!(mac.kind(), None);
        assert_eq!(*mac.list.borrow(), Some(list("Standard")));
        let done = (0..3).find_map(|_| reload(&mac).ok());
        assert!(done.is_some());
        assert!(mac.kind().is_some());
    }

    #[test]
    fn a_cut_after_the_stop_is_repaired() {
        let mac = updated();
        *mac.job.borrow_mut() = None;
        assert_eq!(reload(&mac).unwrap(), Reloaded::Done);
        assert_eq!(mac.kind(), Some("daemon (3)"));
        assert_eq!(mac.bootouts.get(), 0);
    }

    #[test]
    fn a_job_that_does_not_leave() {
        // launchd refused: the service was never cut.
        let mac = Fake {
            ignores_bootout: true,
            ..updated()
        };
        assert_eq!(reload(&mac).unwrap(), Reloaded::Kept);
        assert_eq!(mac.kind(), Some("background (5)"));

        // Very slow to leave: this must be started again, not give up.
        let mac = updated();
        mac.leaving.set(LEAVE + 20);
        assert!(reload(&mac).is_err());
        assert_eq!(reload(&mac).unwrap(), Reloaded::Done);
        assert_eq!(mac.kind(), Some("daemon (3)"));
    }

    #[test]
    fn nothing_is_touched_in_doubt() {
        let not_corrected = updated();
        *not_corrected.list.borrow_mut() = Some(list("Background"));
        let removed = updated();
        *removed.list.borrow_mut() = None;
        let other_words = updated();
        *other_words.job.borrow_mut() = Some(("something new", 100));
        let disabled = Fake {
            disabled: true,
            ..updated()
        };
        for mac in [not_corrected, removed, other_words, disabled] {
            assert!(!is_needed(&mac));
            assert_eq!(reload(&mac).unwrap(), Reloaded::NotNeeded);
            assert_eq!(mac.bootouts.get(), 0);
        }
        let silent = Fake {
            cannot_answer: true,
            ..updated()
        };
        assert!(!is_needed(&silent));
        assert!(reload(&silent).is_err());
        assert_eq!(silent.bootouts.get(), 0);
    }

    #[test]
    fn an_uninstalled_service_does_not_come_back() {
        let mac = updated();
        *mac.job.borrow_mut() = None;
        *mac.list.borrow_mut() = None;
        assert_eq!(reload(&mac).unwrap(), Reloaded::NotNeeded);
        assert_eq!(mac.kind(), None);
    }
}
