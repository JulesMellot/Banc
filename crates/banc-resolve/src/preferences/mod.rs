//! Resolve's own preferences: the Banc volume in Media Storage, with its
//! path on the other system, and scripting open to this machine.
//!
//! The files belong to a person. They are read at any time, and written
//! only with Resolve closed, after a copy, when both have the expected
//! format. See `docs/resolve-preferences.md`.

mod format;

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use banc_platform::paths::{self, PathError, Scope};
use banc_platform::{fs, machine, volume};
use serde::Serialize;

pub use format::{FormatError, System};

const CONFIG: &str = "config.dat";
const VOLUMES: &str = ".config.data";
/// Far more than Resolve writes: a few kilobytes were seen.
const MAX_SIZE: u64 = 4 << 20;
/// Resolve may start again right after it closes.
const ATTEMPTS: usize = 10;
/// Time left to a Resolve that has just closed.
const SETTLE: Duration = Duration::from_secs(2);

/// What the workstation provides, replaced in tests.
pub struct Settings {
    /// Resolve's preferences folder and its format. `None`: not known on
    /// this system, where Banc writes nothing.
    pub target: Option<(System, PathBuf)>,
    /// The Banc volume. Nothing is set before it exists.
    pub volume: PathBuf,
    /// Banc's folder for this user: copies, locks and confirmation.
    pub state: PathBuf,
    pub resolve_installed: Box<dyn Fn() -> bool + Send>,
    pub resolve_running: Box<dyn Fn() -> bool + Send>,
    /// Returns when Resolve has closed, without polling.
    pub wait_for_exit: Box<dyn Fn() -> io::Result<()> + Send>,
    pub settle: Duration,
}

/// Where the preferences stand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Outcome {
    /// Everything is there. `changed`: Banc has just written it.
    Ready {
        changed: bool,
    },
    /// Nothing to set yet: no Banc volume.
    VolumeMissing,
    ResolveMissing,
    /// Resolve writes its files the first time it runs.
    NeverStarted,
    /// Something to write, once Resolve is closed.
    ResolveOpen,
    /// Banc wrote nothing: a person must make the settings in Resolve.
    Manual {
        reason: Reason,
        /// The location to add, and its Mapped Mount.
        root: &'static str,
        mapped: &'static str,
        /// For the local log only.
        #[serde(skip)]
        detail: String,
    },
    /// The person said they made them.
    Confirmed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Files not known on this system.
    Unsupported,
    UnknownFormat,
    Conflict,
    ReadOnly,
    NoBackup,
    Io,
}

impl Reason {
    pub fn code(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::UnknownFormat => "unknown_format",
            Self::Conflict => "conflict",
            Self::ReadOnly => "read_only",
            Self::NoBackup => "no_backup",
            Self::Io => "io",
        }
    }
}

/// Why nothing was written.
struct Refusal(Reason, String);

impl From<FormatError> for Refusal {
    fn from(error: FormatError) -> Self {
        let reason = match error {
            FormatError::Unknown(_) => Reason::UnknownFormat,
            FormatError::Conflict => Reason::Conflict,
        };
        Self(reason, error.to_string())
    }
}

/// Both files, as they are and as they should be.
#[derive(PartialEq, Eq)]
struct Plan {
    config: (Vec<u8>, Vec<u8>),
    volumes: (Vec<u8>, Vec<u8>),
}

impl Plan {
    fn is_done(&self) -> bool {
        self.config.0 == self.config.1 && self.volumes.0 == self.volumes.1
    }
}

pub struct Preferences(Settings);

impl Preferences {
    /// This user's Resolve. Only in the user session.
    pub fn new() -> Result<Self, PathError> {
        let target = System::of(machine::OS).zip(paths::resolve_preferences()?);
        Ok(Self::with(Settings {
            target,
            volume: volume::path().to_owned(),
            state: paths::state_dir(Scope::User)?,
            resolve_installed: Box::new(|| crate::installed().is_some()),
            resolve_running: Box::new(machine::resolve_running),
            wait_for_exit: Box::new(machine::wait_for_resolve_exit),
            settle: SETTLE,
        }))
    }

    pub fn with(settings: Settings) -> Self {
        Self(settings)
    }

    /// Sets what is missing if Resolve is closed. Blocks: files and one or
    /// two short system commands.
    pub fn check(&self) -> Outcome {
        // Nor one whose disk is unplugged.
        if !volume::is_present(&self.0.volume) {
            return Outcome::VolumeMissing;
        }
        if !(self.0.resolve_installed)() {
            return Outcome::ResolveMissing;
        }
        let result = match &self.0.target {
            Some((system, folder)) => self.set(*system, folder),
            None => Err(Refusal(
                Reason::Unsupported,
                "preferences not known on this system".to_owned(),
            )),
        };
        result.unwrap_or_else(|Refusal(reason, detail)| {
            if self.confirmed().is_some_and(|code| code == reason.code()) {
                return Outcome::Confirmed;
            }
            let windows = matches!(self.0.target, Some((System::Windows, _)));
            let (root, mapped) = if windows {
                (volume::WINDOWS_PATH, volume::UNIX_PATH)
            } else {
                (volume::UNIX_PATH, volume::WINDOWS_PATH)
            };
            Outcome::Manual {
                reason,
                root,
                mapped,
                detail,
            }
        })
    }

    /// Like [`Self::check`], then waits for Resolve to close if it must.
    /// `report` gets the first state, and the last one if it waited. Only
    /// one process of the user waits.
    pub fn check_and_wait(&self, mut report: impl FnMut(&Outcome)) {
        let first = self.check();
        report(&first);
        if first != Outcome::ResolveOpen {
            return;
        }
        let Ok(waiting) = self.lock_file("resolve-preferences-wait.lock") else {
            return;
        };
        if waiting.try_lock().is_err() {
            return;
        }
        for _ in 0..ATTEMPTS {
            if (self.0.wait_for_exit)().is_err() {
                return;
            }
            std::thread::sleep(self.0.settle);
            let outcome = self.check();
            if outcome != Outcome::ResolveOpen {
                report(&outcome);
                return;
            }
        }
    }

    /// A person made the settings by hand: not asked again for the same
    /// reason.
    pub fn confirm(&self) -> io::Result<Outcome> {
        let outcome = self.check();
        let Outcome::Manual { reason, .. } = outcome else {
            return Ok(outcome);
        };
        fs::write_private(&self.confirmation(), reason.code().as_bytes())?;
        Ok(Outcome::Confirmed)
    }

    fn confirmation(&self) -> PathBuf {
        self.0.state.join("resolve-preferences-confirmed")
    }

    fn confirmed(&self) -> Option<String> {
        std::fs::read_to_string(self.confirmation()).ok()
    }

    fn set(&self, system: System, folder: &Path) -> Result<Outcome, Refusal> {
        let running = &self.0.resolve_running;
        let Some(plan) = read(system, folder)? else {
            // The files appear when this first Resolve closes.
            return Ok(if running() {
                Outcome::ResolveOpen
            } else {
                Outcome::NeverStarted
            });
        };
        if plan.is_done() {
            return Ok(Outcome::Ready { changed: false });
        }
        if running() {
            return Ok(Outcome::ResolveOpen);
        }
        let no_backup = |error: io::Error| Refusal(Reason::NoBackup, format!("backup: {error}"));
        let lock = self
            .lock_file("resolve-preferences.lock")
            .map_err(no_backup)?;
        lock.lock().map_err(no_backup)?;

        // Another Banc process may have just done it.
        let Some(plan) = read(system, folder)? else {
            return Ok(Outcome::NeverStarted);
        };
        if plan.is_done() {
            return Ok(Outcome::Ready { changed: false });
        }
        self.back_up(&plan).map_err(no_backup)?;
        // Last look before writing.
        if running() || read(system, folder)?.as_ref() != Some(&plan) {
            return Ok(Outcome::ResolveOpen);
        }
        write(folder, &plan)?;
        Ok(Outcome::Ready { changed: true })
    }

    fn lock_file(&self, name: &str) -> io::Result<File> {
        std::fs::create_dir_all(&self.0.state)?;
        File::create(self.0.state.join(name))
    }

    /// A new folder each time: a copy is never replaced.
    fn back_up(&self, plan: &Plan) -> io::Result<()> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let folder = self.0.state.join("resolve-preferences");
        std::fs::create_dir_all(&folder)?;
        let folder = folder.join(now.as_millis().to_string());
        std::fs::create_dir(&folder)?;
        for (name, content) in [(CONFIG, &plan.config.0), (VOLUMES, &plan.volumes.0)] {
            let copy = folder.join(name);
            fs::write_private(&copy, content)?;
            if std::fs::read(&copy)? != *content {
                return Err(io::Error::other("the copy is different"));
            }
        }
        Ok(())
    }
}

/// `None`: neither file exists.
fn read(system: System, folder: &Path) -> Result<Option<Plan>, Refusal> {
    let config = read_file(&folder.join(CONFIG))?;
    let volumes = read_file(&folder.join(VOLUMES))?;
    match (config, volumes) {
        (Some(config), Some(volumes)) => {
            let new_config = format::config(system, &config)?;
            let new_volumes = format::volumes(system, &volumes)?;
            Ok(Some(Plan {
                config: (config, new_config),
                volumes: (volumes, new_volumes),
            }))
        }
        (None, None) => Ok(None),
        _ => Err(Refusal(
            Reason::UnknownFormat,
            "only one of the two files exists".to_owned(),
        )),
    }
}

fn read_file(path: &Path) -> Result<Option<Vec<u8>>, Refusal> {
    let failed = |error: io::Error| Refusal(Reason::Io, format!("{}: {error}", path.display()));
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(failed(error)),
    };
    // Replacing a link would leave the real file as it was.
    if !metadata.is_file() || metadata.len() > MAX_SIZE {
        return Err(Refusal(
            Reason::UnknownFormat,
            format!("{} is not a plain preference file", path.display()),
        ));
    }
    if metadata.permissions().readonly() {
        return Err(Refusal(
            Reason::ReadOnly,
            format!("{} is read-only", path.display()),
        ));
    }
    std::fs::read(path).map(Some).map_err(failed)
}

/// Both files or none: the first is put back if the second fails.
fn write(folder: &Path, plan: &Plan) -> Result<(), Refusal> {
    let replace = |name: &str, (old, new): &(Vec<u8>, Vec<u8>)| {
        if old == new {
            return Ok(());
        }
        fs::replace(&folder.join(name), new)
            .map_err(|error| Refusal(Reason::Io, format!("writing {name}: {error}")))
    };
    replace(CONFIG, &plan.config)?;
    replace(VOLUMES, &plan.volumes).map_err(|Refusal(reason, detail)| {
        let (old, new) = &plan.config;
        match replace(CONFIG, &(new.clone(), old.clone())) {
            Ok(()) => Refusal(reason, detail),
            Err(Refusal(_, again)) => Refusal(reason, format!("{detail}, then {again}")),
        }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::format::tests::{MAC_CONFIG, MAC_VOLUMES, PC_CONFIG, PC_VOLUMES};
    use super::*;

    struct Station {
        _tmp: tempfile::TempDir,
        folder: PathBuf,
        state: PathBuf,
        volume: PathBuf,
        running: Arc<AtomicBool>,
        waits: Arc<AtomicUsize>,
    }

    impl Station {
        fn new(config: &str, volumes: &str) -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let folder = tmp.path().join("DaVinci Resolve");
            let volume = tmp.path().join("Banc");
            std::fs::create_dir(&folder).unwrap();
            std::fs::create_dir(&volume).unwrap();
            std::fs::write(folder.join(CONFIG), config).unwrap();
            std::fs::write(folder.join(VOLUMES), volumes).unwrap();
            Self {
                folder,
                state: tmp.path().join("state"),
                volume,
                running: Arc::default(),
                waits: Arc::default(),
                _tmp: tmp,
            }
        }

        fn settings(&self, system: Option<System>) -> Settings {
            let running = Arc::clone(&self.running);
            let closes = Arc::clone(&self.running);
            let waits = Arc::clone(&self.waits);
            Settings {
                target: system.map(|system| (system, self.folder.clone())),
                volume: self.volume.clone(),
                state: self.state.clone(),
                resolve_installed: Box::new(|| true),
                resolve_running: Box::new(move || running.load(Ordering::Relaxed)),
                wait_for_exit: Box::new(move || {
                    waits.fetch_add(1, Ordering::Relaxed);
                    closes.store(false, Ordering::Relaxed);
                    Ok(())
                }),
                settle: Duration::ZERO,
            }
        }

        fn mac(&self) -> Preferences {
            Preferences::with(self.settings(Some(System::MacOs)))
        }

        fn files(&self) -> (String, String) {
            let read = |name| std::fs::read_to_string(self.folder.join(name)).unwrap();
            (read(CONFIG), read(VOLUMES))
        }

        fn backups(&self) -> Vec<PathBuf> {
            std::fs::read_dir(self.state.join("resolve-preferences"))
                .map(|entries| entries.map(|entry| entry.unwrap().path()).collect())
                .unwrap_or_default()
        }

        /// Refused for this reason, the files as they were and nothing else
        /// in their folder.
        #[track_caller]
        fn refused(&self, expected: Reason) {
            let before = self.files();
            let Outcome::Manual { reason, detail, .. } = self.mac().check() else {
                panic!("not refused");
            };
            assert_eq!(reason, expected, "{detail}");
            assert_eq!(self.files(), before);
            assert_eq!(std::fs::read_dir(&self.folder).unwrap().count(), 2);
        }
    }

    #[test]
    fn an_unknown_format_in_either_file_writes_neither() {
        Station::new(MAC_CONFIG, "IoFsNum = 4\n").refused(Reason::UnknownFormat);
        Station::new("<xml/>", MAC_VOLUMES).refused(Reason::UnknownFormat);
    }

    #[test]
    fn a_missing_file_is_an_unknown_format() {
        let station = Station::new(MAC_CONFIG, MAC_VOLUMES);
        std::fs::remove_file(station.folder.join(VOLUMES)).unwrap();
        let outcome = station.mac().check();
        assert!(
            matches!(
                outcome,
                Outcome::Manual {
                    reason: Reason::UnknownFormat,
                    ..
                }
            ),
            "{outcome:?}"
        );
        assert!(!station.folder.join(VOLUMES).exists());
    }

    #[test]
    fn a_mapping_made_by_someone_is_kept() {
        let taken = MAC_CONFIG.replacen("MappedRoot = ", "MappedRoot = B:\\", 1);
        Station::new(&taken, MAC_VOLUMES).refused(Reason::Conflict);
    }

    #[test]
    fn without_a_backup_nothing_is_written() {
        let station = Station::new(MAC_CONFIG, MAC_VOLUMES);
        std::fs::write(&station.state, "a file instead of the folder").unwrap();
        station.refused(Reason::NoBackup);

        let station = Station::new(MAC_CONFIG, MAC_VOLUMES);
        std::fs::create_dir(&station.state).unwrap();
        std::fs::write(station.state.join("resolve-preferences"), "x").unwrap();
        station.refused(Reason::NoBackup);
    }

    #[test]
    fn a_file_locked_by_its_owner_stays() {
        let station = Station::new(MAC_CONFIG, MAC_VOLUMES);
        let path = station.folder.join(CONFIG);
        let writable = path.metadata().unwrap().permissions();
        let mut locked = writable.clone();
        locked.set_readonly(true);
        std::fs::set_permissions(&path, locked).unwrap();
        station.refused(Reason::ReadOnly);
        // Windows cannot delete the folder otherwise.
        std::fs::set_permissions(&path, writable).unwrap();
    }

    #[test]
    fn an_open_resolve_writes_nothing() {
        let station = Station::new(MAC_CONFIG, MAC_VOLUMES);
        let before = station.files();
        station.running.store(true, Ordering::Relaxed);
        assert_eq!(station.mac().check(), Outcome::ResolveOpen);
        assert_eq!(station.files(), before);
        assert!(station.backups().is_empty());
    }

    #[test]
    fn a_resolve_opened_during_the_backup_writes_nothing() {
        let station = Station::new(MAC_CONFIG, MAC_VOLUMES);
        let before = station.files();
        let mut settings = station.settings(Some(System::MacOs));
        let asked = AtomicUsize::new(0);
        settings.resolve_running = Box::new(move || asked.fetch_add(1, Ordering::Relaxed) > 0);
        assert_eq!(Preferences::with(settings).check(), Outcome::ResolveOpen);
        assert_eq!(station.files(), before);
    }

    #[test]
    fn a_file_changed_during_the_backup_is_kept() {
        let station = Station::new(MAC_CONFIG, MAC_VOLUMES);
        let path = station.folder.join(CONFIG);
        let theirs = format!("{MAC_CONFIG}New = 1\n");
        let mut settings = station.settings(Some(System::MacOs));
        let asked = AtomicUsize::new(0);
        let content = theirs.clone();
        settings.resolve_running = Box::new(move || {
            if asked.fetch_add(1, Ordering::Relaxed) > 0 {
                std::fs::write(&path, &content).unwrap();
            }
            false
        });
        assert_eq!(Preferences::with(settings).check(), Outcome::ResolveOpen);
        assert_eq!(station.files().0, theirs);
    }

    #[test]
    fn the_first_file_is_put_back_if_the_second_fails() {
        let station = Station::new(MAC_CONFIG, MAC_VOLUMES);
        let plan = Plan {
            config: (MAC_CONFIG.into(), b"new".to_vec()),
            volumes: (MAC_VOLUMES.into(), b"new".to_vec()),
        };
        std::fs::remove_file(station.folder.join(VOLUMES)).unwrap();
        assert!(write(&station.folder, &plan).is_err());
        let config = std::fs::read_to_string(station.folder.join(CONFIG)).unwrap();
        assert_eq!(config, MAC_CONFIG);
    }

    #[test]
    fn linux_is_guided_until_a_person_confirms() {
        let station = Station::new(MAC_CONFIG, MAC_VOLUMES);
        let before = station.files();
        let linux = Preferences::with(station.settings(None));
        let outcome = serde_json::to_value(linux.check()).unwrap();
        assert_eq!(
            outcome,
            serde_json::json!({
                "state": "manual",
                "reason": "unsupported",
                "root": "/Volumes/Banc",
                "mapped": "B:\\",
            })
        );
        assert_eq!(linux.confirm().unwrap(), Outcome::Confirmed);
        assert_eq!(linux.check(), Outcome::Confirmed);
        assert_eq!(station.files(), before);
        assert!(station.backups().is_empty());
        // Another reason is asked again.
        std::fs::write(station.folder.join(CONFIG), "x").unwrap();
        station.refused(Reason::UnknownFormat);
    }

    #[test]
    fn nothing_before_the_volume_or_resolve() {
        let station = Station::new(MAC_CONFIG, MAC_VOLUMES);
        let before = station.files();
        let mut settings = station.settings(Some(System::MacOs));
        settings.resolve_installed = Box::new(|| false);
        assert_eq!(Preferences::with(settings).check(), Outcome::ResolveMissing);
        std::fs::remove_dir(&station.volume).unwrap();
        assert_eq!(station.mac().check(), Outcome::VolumeMissing);
        assert_eq!(station.files(), before);
    }

    #[test]
    fn a_resolve_never_started() {
        let station = Station::new(MAC_CONFIG, MAC_VOLUMES);
        std::fs::remove_dir_all(&station.folder).unwrap();
        assert_eq!(station.mac().check(), Outcome::NeverStarted);
        station.running.store(true, Ordering::Relaxed);
        assert_eq!(station.mac().check(), Outcome::ResolveOpen);
        assert!(!station.folder.exists());
    }

    #[test]
    fn written_once_with_a_copy() {
        let station = Station::new(MAC_CONFIG, MAC_VOLUMES);
        assert_eq!(station.mac().check(), Outcome::Ready { changed: true });
        let after = station.files();
        assert!(after.0.contains("Site.1.FS.3.Root = /Volumes/Banc\n"));
        assert!(after.1.contains("IoFsMappedMount_2 = B:\\\n"));
        assert_eq!(std::fs::read_dir(&station.folder).unwrap().count(), 2);

        let backups = station.backups();
        assert_eq!(backups.len(), 1);
        let copy = |name| std::fs::read_to_string(backups[0].join(name)).unwrap();
        assert_eq!(copy(CONFIG), MAC_CONFIG);
        assert_eq!(copy(VOLUMES), MAC_VOLUMES);

        // Right already: not even with Resolve open is there anything to say.
        let date = |name| station.folder.join(name).metadata().unwrap().modified();
        let dates = (date(CONFIG).unwrap(), date(VOLUMES).unwrap());
        station.running.store(true, Ordering::Relaxed);
        assert_eq!(station.mac().check(), Outcome::Ready { changed: false });
        assert_eq!((date(CONFIG).unwrap(), date(VOLUMES).unwrap()), dates);
        assert_eq!(station.backups().len(), 1);
    }

    #[test]
    fn written_on_windows() {
        let station = Station::new(PC_CONFIG, PC_VOLUMES);
        let windows = Preferences::with(station.settings(Some(System::Windows)));
        assert_eq!(windows.check(), Outcome::Ready { changed: true });
        assert!(station.files().0.contains("Site.1.FS.3.Root = B:\\\n"));
        assert!(station.files().1.contains("IoFsDirectIO_2 = 1\n"));
    }

    #[test]
    fn waits_for_resolve_to_close_then_writes() {
        let station = Station::new(MAC_CONFIG, MAC_VOLUMES);
        station.running.store(true, Ordering::Relaxed);
        let mut seen = Vec::new();
        station.mac().check_and_wait(|o| seen.push(o.clone()));
        assert_eq!(
            seen,
            [Outcome::ResolveOpen, Outcome::Ready { changed: true }]
        );
        assert_eq!(station.waits.load(Ordering::Relaxed), 1);
        // Nothing left to do: no wait.
        station.running.store(true, Ordering::Relaxed);
        station.mac().check_and_wait(|_| {});
        assert_eq!(station.waits.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn only_one_process_waits() {
        let station = Station::new(MAC_CONFIG, MAC_VOLUMES);
        station.running.store(true, Ordering::Relaxed);
        let first = station
            .mac()
            .lock_file("resolve-preferences-wait.lock")
            .unwrap();
        first.lock().unwrap();
        let mut seen = Vec::new();
        station.mac().check_and_wait(|o| seen.push(o.clone()));
        assert_eq!(seen, [Outcome::ResolveOpen]);
        assert_eq!(station.waits.load(Ordering::Relaxed), 0);
    }
}
