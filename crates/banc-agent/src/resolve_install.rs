//! Brings Resolve to the version of the signed manifest.
//!
//! The installer is downloaded in advance, behind the packages, and a person
//! says when to install it. Nothing starts while Resolve is open. The
//! version found afterwards decides whether it worked, never the exit code
//! alone. A failure is written to disk before the installer even starts, so
//! that a crash cannot start it in a loop: after one, a person decides.
//!
//! Everything lives in `<state>/resolve/<hash>/`, a folder that only the
//! system can change. The hash is checked when the file arrives, and again
//! right before each launch.

use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use banc_platform::{disk_image, fs, machine};
use banc_proto::diagnostics::{classify, Fault};
use banc_proto::local::UpdatePhase;
use banc_proto::machine::{Os, ResolveInstall};
use banc_proto::manifest::{
    is_installer_name, PackageBuild, PackageFile, PackageKind, RequiredResolve,
};
use banc_proto::packages::{InstallerPhase, Request, ResolveInstaller};
use iroh::Endpoint;
use serde::{Deserialize, Serialize};
use tokio::sync::{watch, Notify};

use crate::install::InstallError;
use crate::state::Enrolled;
use crate::sync::{ask, connect, network, SyncError};
use crate::{lock, Shared};

const DIR: &str = "resolve";
const PARTIAL: &str = "download.part";
const PREPARED: &str = "prepared";
const ATTEMPT_FILE: &str = "resolve-installer.json";
/// How often Resolve is looked at once a person agreed.
const RESOLVE_POLL: Duration = Duration::from_secs(10);
/// How long the version may take to appear after the installer ended.
const SETTLE: Duration = Duration::from_secs(60);
/// Free space needed next to the file, in times its size: the archive is
/// unpacked, then installed.
const ROOM: u64 = 3;
/// Windows Installer's codes for a restart, begun or to come.
const RESTART_CODES: [i32; 2] = [1641, 3010];

/// Starts a verified installer without any window and gives the code it
/// ended with. Replaced in tests.
pub type Launcher =
    Arc<dyn Fn(PackageKind, &Path, &[String]) -> Result<i32, InstallError> + Send + Sync>;

/// What the installer shares with the rest of the agent.
pub struct Board {
    /// What the applied manifest says of Resolve. `None` until it is known.
    wanted: watch::Sender<Option<Wanted>>,
    wake: Notify,
    /// A person clicked.
    asked: AtomicBool,
    state: Mutex<Option<ResolveInstaller>>,
    percent: AtomicU8,
    /// The next version is here, or its installer.
    ready: AtomicBool,
    installing: AtomicBool,
    /// Held while packages are being worked on, and during the installation.
    pub(crate) work: tokio::sync::Mutex<()>,
    /// The Resolve found last time.
    seen: Mutex<Option<Option<ResolveInstall>>>,
    launch: Launcher,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Wanted {
    now: Option<RequiredResolve>,
    /// Only downloaded in advance: a click never installs it.
    next: Option<RequiredResolve>,
}

impl Board {
    pub fn new(launch: Launcher) -> Self {
        Self {
            wanted: watch::Sender::new(None),
            wake: Notify::new(),
            asked: AtomicBool::new(false),
            state: Mutex::new(None),
            percent: AtomicU8::new(0),
            ready: AtomicBool::new(false),
            installing: AtomicBool::new(false),
            work: tokio::sync::Mutex::new(()),
            seen: Mutex::new(None),
            launch,
        }
    }

    /// Nothing is known any more: another team, maybe.
    pub(crate) fn reset(&self) {
        self.wanted.send_replace(None);
        *lock(&self.state) = None;
    }

    pub(crate) fn want(&self, now: Option<RequiredResolve>, next: Option<RequiredResolve>) {
        let wanted = Some(Wanted { now, next });
        self.wanted.send_if_modified(|current| {
            let changed = *current != wanted;
            *current = wanted;
            changed
        });
    }

    /// Whether this Resolve is the next version before its time: it would
    /// upgrade the shared library.
    pub(crate) fn is_ahead(&self, installed: &str) -> bool {
        let accepts = |wanted: &Option<RequiredResolve>| {
            wanted
                .as_ref()
                .is_some_and(|wanted| wanted.accepts(installed))
        };
        self.wanted
            .borrow()
            .as_ref()
            .is_some_and(|wanted| accepts(&wanted.next) && !accepts(&wanted.now))
    }

    pub(crate) fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Relaxed)
    }

    /// For the report to the server.
    pub(crate) fn state(&self) -> Option<ResolveInstaller> {
        *lock(&self.state)
    }

    /// For the window.
    pub(crate) fn detailed(&self) -> Option<ResolveInstaller> {
        self.state().map(|mut state| {
            if state.phase == InstallerPhase::Downloading {
                state.percent = Some(self.percent.load(Ordering::Relaxed));
            }
            state
        })
    }

    pub(crate) fn is_installing(&self) -> bool {
        self.installing.load(Ordering::Relaxed)
    }

    /// Whether another Resolve is there since the last look.
    pub(crate) fn has_changed(&self, resolve: &Option<ResolveInstall>) -> bool {
        let before = lock(&self.seen).replace(resolve.clone());
        let changed = before.is_some_and(|before| before != *resolve);
        if changed {
            self.wake.notify_one();
        }
        changed
    }
}

/// What to do about the version installed here.
#[derive(Debug, PartialEq, Eq)]
enum Aim<'a> {
    /// Nothing asked, or it fits.
    Rest,
    NoInstaller,
    Newer,
    Reach(&'a PackageBuild),
}

fn aim<'a>(
    wanted: Option<&'a RequiredResolve>,
    installed: Option<&str>,
    os: Os,
    arch: &str,
) -> Aim<'a> {
    let Some(wanted) = wanted else {
        return Aim::Rest;
    };
    if installed.is_some_and(|installed| wanted.accepts(installed)) {
        return Aim::Rest;
    }
    let goes_back = installed.is_some_and(|installed| wanted.is_older_than(installed));
    match wanted.build_for(os, arch) {
        None => Aim::NoInstaller,
        Some(_) if goes_back && !wanted.allow_downgrade => Aim::Newer,
        Some(build) => Aim::Reach(build),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// A person has to decide.
    Stay,
    Download,
    Offer,
    WaitForResolve,
    Install,
}

#[derive(Debug, Clone, Copy)]
struct Situation {
    failed: bool,
    /// The file is here, verified when it arrived.
    whole: bool,
    agreed: bool,
    resolve_open: bool,
}

fn next(now: Situation) -> Next {
    match now {
        Situation { failed: true, .. } => Next::Stay,
        Situation { whole: false, .. } => Next::Download,
        Situation { agreed: false, .. } => Next::Offer,
        Situation {
            resolve_open: true, ..
        } => Next::WaitForResolve,
        _ => Next::Install,
    }
}

/// The last attempt, if it failed. It only counts for exactly what it tried:
/// a new version, file or argument gets its own chance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Attempt {
    version: String,
    build: PackageBuild,
    fault: Fault,
    number: Option<i32>,
    /// The installer was started: a person may open it instead.
    launched: bool,
}

impl Attempt {
    fn load(state_dir: &Path, wanted: &RequiredResolve, build: &PackageBuild) -> Option<Self> {
        let text = std::fs::read(state_dir.join(ATTEMPT_FILE)).ok()?;
        serde_json::from_slice::<Self>(&text)
            .ok()
            .filter(|attempt| attempt.version == wanted.version && attempt.build == *build)
    }

    fn save(&self, state_dir: &Path) -> std::io::Result<()> {
        fs::write_private(&state_dir.join(ATTEMPT_FILE), &serde_json::to_vec(self)?)
    }

    fn report(&self) -> ResolveInstaller {
        ResolveInstaller {
            fault: Some(self.fault),
            number: self.number,
            by_hand: self.launched,
            ..ResolveInstaller::new(InstallerPhase::Failed)
        }
    }
}

fn forget_attempt(state_dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(state_dir.join(ATTEMPT_FILE)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// How an installation ended.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Done { restart: bool },
    Failed { fault: Fault, number: Option<i32> },
}

/// The version found decides. The exit code only explains a failure.
fn judge(outcome: &Result<i32, InstallError>, fits: bool) -> Verdict {
    let code = match outcome {
        Ok(code) | Err(InstallError::Installer(code)) => Some(*code),
        Err(_) => None,
    };
    let restart = code.is_some_and(|code| RESTART_CODES.contains(&code));
    if fits {
        return Verdict::Done { restart };
    }
    let (fault, number) = match outcome {
        _ if restart => (Fault::Restart, code),
        Ok(_) => (Fault::OtherVersion, None),
        Err(InstallError::Installer(code)) => (Fault::Installer, Some(*code)),
        Err(InstallError::Killed) => (Fault::Killed, None),
        Err(InstallError::TimedOut) => (Fault::Timeout, None),
        Err(InstallError::Archive(_)) => (Fault::Archive, None),
        Err(InstallError::Io(error)) => (Fault::Io, error.raw_os_error()),
        Err(_) => (Fault::Unsupported, None),
    };
    Verdict::Failed { fault, number }
}

/// What the task keeps between two looks.
#[derive(Default)]
struct Memory {
    wanted: Option<Wanted>,
    agreed: bool,
    restart: bool,
}

/// Runs for as long as the machine is enrolled. At rest it only waits.
pub async fn run(endpoint: &Endpoint, enrolled: &Enrolled, shared: &Arc<Shared>) {
    let Ok(os) = Os::from_str(machine::OS) else {
        return std::future::pending().await;
    };
    let board = &shared.resolve;
    let mut changes = board.wanted.subscribe();
    let mut memory = Memory::default();
    loop {
        let wanted = changes.borrow_and_update().clone();
        if memory.wanted != wanted {
            memory = Memory {
                wanted: wanted.clone(),
                ..Memory::default()
            };
        }
        let mut pause = None;
        if let Some(wanted) = &wanted {
            let look = step(endpoint, enrolled, shared, os, wanted, &mut memory);
            // A download stops for any news, and carries on from there.
            tokio::select! {
                again = look => pause = again,
                () = interrupted(shared, &mut changes) => pause = Some(Duration::ZERO),
            }
        }
        let later = async {
            match pause {
                Some(pause) => tokio::time::sleep(pause).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            _ = changes.changed() => {}
            () = board.wake.notified() => {}
            () = later => {}
        }
    }
}

/// Completes when a download has to look around again. Never in the middle
/// of an installation, which goes to its end.
async fn interrupted(shared: &Shared, changes: &mut watch::Receiver<Option<Wanted>>) {
    loop {
        tokio::select! {
            _ = changes.changed() => {}
            () = shared.resolve.wake.notified() => {}
        }
        if !shared.resolve.is_installing() {
            return;
        }
    }
}

fn set(shared: &Shared, state: Option<ResolveInstaller>) {
    *lock(&shared.resolve.state) = state;
    shared.report.send_if_modified(|report| {
        report.as_mut().is_some_and(|report| {
            let changed = report.resolve_installer != state;
            report.resolve_installer = state;
            changed
        })
    });
}

fn set_ready(shared: &Shared, ready: bool) {
    shared.resolve.ready.store(ready, Ordering::Relaxed);
    shared.report.send_if_modified(|report| {
        let standing = report
            .as_mut()
            .and_then(|report| report.switchover.as_mut());
        standing.is_some_and(|standing| std::mem::replace(&mut standing.ready, ready) != ready)
    });
}

fn set_phase(shared: &Shared, phase: InstallerPhase) {
    set(shared, Some(ResolveInstaller::new(phase)));
}

/// One look. Answers when to look again without any news.
async fn step(
    endpoint: &Endpoint,
    enrolled: &Enrolled,
    shared: &Arc<Shared>,
    os: Os,
    wanted: &Wanted,
    memory: &mut Memory,
) -> Option<Duration> {
    let board = &shared.resolve;
    let asked = board.asked.swap(false, Ordering::Relaxed);
    let installed = shared.inventory().resolve.map(|install| install.version);
    let phase = match aim(wanted.now.as_ref(), installed.as_deref(), os, machine::ARCH) {
        Aim::Rest => memory.restart.then_some(InstallerPhase::RestartNeeded),
        Aim::NoInstaller => Some(InstallerPhase::NoInstaller),
        Aim::Newer => Some(InstallerPhase::Newer),
        Aim::Reach(build) => {
            let target = Target {
                wanted: wanted.now.as_ref()?,
                build,
                file: build.file.as_ref()?,
                dir: shared.state_dir.join(DIR),
                ahead: false,
            };
            // The version to have now comes first.
            set_ready(shared, false);
            return target
                .pursue(endpoint, enrolled, shared, memory, asked)
                .await;
        }
    };
    memory.agreed = false;
    set(shared, phase.map(ResolveInstaller::new));
    let next = wanted.next.as_ref();
    let aimed = aim(next, installed.as_deref(), os, machine::ARCH);
    if let (Some(next), Aim::Reach(build)) = (next, &aimed) {
        let target = Target {
            wanted: next,
            build,
            file: build.file.as_ref()?,
            dir: shared.state_dir.join(DIR),
            ahead: true,
        };
        return target.prepare_ahead(endpoint, enrolled, shared).await;
    }
    set_ready(shared, aimed == Aim::Rest);
    // A person may still have the installer open.
    let clean =
        clean(&shared.state_dir.join(DIR), None).and_then(|()| forget_attempt(&shared.state_dir));
    clean
        .inspect_err(|error| tracing::debug!(name: "installer_in_use", "removing the installer of Resolve: {error}"))
        .is_err()
        .then_some(shared.package_retry)
}

/// Removes the installers, except the one of the manifest.
fn clean(dir: &Path, keep: Option<&str>) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        if keep.is_some_and(|keep| entry.file_name() == keep) {
            continue;
        }
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            disk_image::close_leftover(&path.join(crate::install::VOLUME));
            std::fs::remove_dir_all(&path)?;
        } else {
            std::fs::remove_file(&path)?;
        }
        tracing::info!(name: "resolve_installer_removed", "installer of Resolve removed");
    }
    match keep {
        Some(_) => Ok(()),
        None => std::fs::remove_dir(dir),
    }
}

/// The version to reach on this machine, and with what.
struct Target<'a> {
    wanted: &'a RequiredResolve,
    build: &'a PackageBuild,
    file: &'a PackageFile,
    /// The folder of the installers.
    dir: PathBuf,
    /// Not the version to have yet: nothing is shown nor installed.
    ahead: bool,
}

impl Target<'_> {
    /// The folder of this installer.
    fn own_dir(&self) -> PathBuf {
        self.dir.join(&self.file.blake3)
    }

    async fn pursue(
        &self,
        endpoint: &Endpoint,
        enrolled: &Enrolled,
        shared: &Arc<Shared>,
        memory: &mut Memory,
        asked: bool,
    ) -> Option<Duration> {
        memory.restart = false;
        if let Err(error) = self.make_folder() {
            return self.fail(shared, &error.into(), false);
        }
        let mut attempt = Attempt::load(&shared.state_dir, self.wanted, self.build);
        let whole = self.own_dir().join(&self.file.name).is_file();
        if asked {
            // After a download that failed, a person only asked for the file.
            memory.agreed = whole && attempt.as_ref().is_none_or(|attempt| attempt.launched);
            if let Err(error) = forget_attempt(&shared.state_dir) {
                return self.fail(shared, &error.into(), false);
            }
            attempt = None;
        }
        let now = Situation {
            failed: attempt.is_some(),
            whole,
            agreed: memory.agreed,
            resolve_open: whole && memory.agreed && busy(shared),
        };
        match next(now) {
            Next::Stay => {
                memory.agreed = false;
                set(shared, attempt.map(|attempt| attempt.report()));
                None
            }
            Next::Offer => {
                set_phase(shared, InstallerPhase::Ready);
                None
            }
            Next::WaitForResolve => {
                set_phase(shared, InstallerPhase::WaitingForResolve);
                Some(RESOLVE_POLL.min(shared.package_retry))
            }
            Next::Download => {
                set_phase(shared, InstallerPhase::Downloading);
                match self.download(endpoint, enrolled, shared).await {
                    Ok(()) => {
                        tracing::info!(name: "resolve_installer_ready", version = %self.wanted.version, "installer of Resolve ready");
                        Some(Duration::ZERO)
                    }
                    // It comes back by itself, and the rest is kept.
                    Err(SyncError::Network(reason)) => {
                        tracing::info!(name: "resolve_installer_delayed", fault = "network", "installer of Resolve delayed: {reason}");
                        Some(shared.package_retry)
                    }
                    Err(error) => self.fail(shared, &error, false),
                }
            }
            Next::Install => self.install(shared, memory).await,
        }
    }

    /// Brings the installer here before its day. What goes wrong is told
    /// that day, to the person who can do something about it.
    async fn prepare_ahead(
        &self,
        endpoint: &Endpoint,
        enrolled: &Enrolled,
        shared: &Shared,
    ) -> Option<Duration> {
        if let Err(error) = self.make_folder() {
            return self.fail(shared, &error.into(), false);
        }
        let whole = self.own_dir().join(&self.file.name).is_file();
        set_ready(shared, whole);
        if whole || Attempt::load(&shared.state_dir, self.wanted, self.build).is_some() {
            return None;
        }
        match self.download(endpoint, enrolled, shared).await {
            Ok(()) => {
                tracing::info!(name: "resolve_installer_ready", version = %self.wanted.version, "installer of the next Resolve ready");
                set_ready(shared, true);
                None
            }
            Err(SyncError::Network(reason)) => {
                tracing::info!(name: "resolve_installer_delayed", fault = "network", "installer of the next Resolve delayed: {reason}");
                Some(shared.package_retry)
            }
            Err(error) => self.fail(shared, &error, false),
        }
    }

    /// The folder must be the one the service made, not one that a local
    /// user prepared: what is inside runs with the rights of the system.
    fn make_folder(&self) -> std::io::Result<()> {
        if !fs::is_protected_dir(&self.dir)? {
            fs::create_protected_dir(&self.dir)?;
        }
        clean(&self.dir, Some(&self.file.blake3))?;
        let own = self.own_dir();
        if !fs::is_protected_dir(&own)? {
            fs::create_protected_dir(&own)?;
        }
        Ok(())
    }

    /// Records a failure, says it once, and waits for a person.
    fn fail(&self, shared: &Shared, error: &SyncError, launched: bool) -> Option<Duration> {
        let fault = classify(error.fault()).unwrap_or(Fault::Other);
        tracing::error!(name: "resolve_install_failed", fault = error.fault(), number = error.number(), "Resolve not installed: {error}");
        self.record(shared, fault, error.number(), launched);
        None
    }

    fn record(&self, shared: &Shared, fault: Fault, number: Option<i32>, launched: bool) {
        let attempt = Attempt {
            version: self.wanted.version.clone(),
            build: self.build.clone(),
            fault,
            number,
            launched,
        };
        if let Err(error) = attempt.save(&shared.state_dir) {
            tracing::error!(name: "storage_failed", fault = "io", "recording the failure: {error}");
        }
        if !self.ahead {
            set(shared, Some(attempt.report()));
        }
    }

    /// Continues where it stopped, and leaves the line to the packages as
    /// soon as there is something to do for them.
    async fn download(
        &self,
        endpoint: &Endpoint,
        enrolled: &Enrolled,
        shared: &Shared,
    ) -> Result<(), SyncError> {
        let (own, size) = (self.own_dir(), self.file.size);
        let partial = own.join(PARTIAL);
        let mut have = std::fs::metadata(&partial).map_or(0, |found| found.len());
        if have > size {
            std::fs::remove_file(&partial)?;
            have = 0;
        }
        let progress = |have: u64| {
            let percent = have.saturating_mul(100) / size.max(1);
            let percent = u8::try_from(percent).unwrap_or(100);
            shared.resolve.percent.store(percent, Ordering::Relaxed);
        };
        progress(have);
        let needed = size
            .saturating_mul(ROOM)
            .saturating_add(size.saturating_sub(have));
        if fs::available_space(&own)? < needed {
            return Err(SyncError::NoSpace);
        }
        drop(shared.resolve.work.lock().await);
        let mut hasher = blake3::Hasher::new();
        if have > 0 {
            let path = partial.clone();
            hasher = blocking(move || hash_of(&mut std::fs::File::open(path)?)).await?;
        }
        if have < size {
            let connection = connect(endpoint, enrolled).await?;
            let request = Request::File {
                blake3: self.file.blake3.clone(),
                from: have,
            };
            let Some((coming, mut recv)) = ask(&connection, &request).await? else {
                return Err(SyncError::FileMissing);
            };
            if have > 0 && coming == size {
                // An older server only knows how to send it whole.
                have = 0;
                hasher = blake3::Hasher::new();
            }
            if coming != size - have {
                return Err(SyncError::HashMismatch);
            }
            tracing::info!(name: "resolve_installer_downloading", version = %self.wanted.version, bytes = coming, "downloading the installer of Resolve");
            let mut output = std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&partial)?;
            output.set_len(have)?;
            output.seek(std::io::SeekFrom::End(0))?;
            fs::avoid_cache(&output);
            let mut buffer = vec![0; 64 * 1024];
            while have < size {
                drop(shared.resolve.work.lock().await);
                let left = usize::try_from(size - have).unwrap_or(buffer.len());
                let wanted = buffer.len().min(left);
                let read = recv.read(&mut buffer[..wanted]).await.map_err(network)?;
                let Some(read) = read.filter(|read| *read > 0) else {
                    return Err(network("the transfer stopped early"));
                };
                output.write_all(&buffer[..read])?;
                hasher.update(&buffer[..read]);
                have += read as u64;
                progress(have);
            }
            output.sync_all()?;
            connection.close(0u32.into(), b"done");
        }
        if hasher.finalize().to_hex().as_str() != self.file.blake3 {
            std::fs::remove_file(&partial)?;
            return Err(SyncError::HashMismatch);
        }
        std::fs::rename(&partial, own.join(&self.file.name))?;
        Ok(())
    }

    /// Runs the installer. Resolve was closed a moment ago, and the version
    /// installed is not the right one.
    async fn install(&self, shared: &Arc<Shared>, memory: &mut Memory) -> Option<Duration> {
        let board = &shared.resolve;
        let _turn = board.work.lock().await;
        // The click still counts if something interrupts the wait above.
        if busy(shared) {
            return Some(Duration::ZERO);
        }
        let _guard = Installing::start(shared);
        memory.agreed = false;
        set_phase(shared, InstallerPhase::Installing);
        // Before anything runs: whatever happens next, it does not happen
        // again without a person.
        let interrupted = Attempt {
            version: self.wanted.version.clone(),
            build: self.build.clone(),
            fault: Fault::Interrupted,
            number: None,
            launched: true,
        };
        if let Err(error) = interrupted.save(&shared.state_dir) {
            return self.fail(shared, &error.into(), false);
        }
        tracing::warn!(name: "resolve_installing", version = %self.wanted.version, "installing Resolve");
        let (own, build, launch) = (self.own_dir(), self.build.clone(), board.launch.clone());
        let seen = shared.clone();
        let ran = blocking(move || {
            let ready = prepare(&own, &build)?;
            // Checking and unpacking gigabytes takes a while.
            if busy(&seen) {
                return Ok(None);
            }
            Ok(Some(launch(build.kind, &ready.path, &build.args)))
        })
        .await;
        let outcome = match ran {
            Ok(Some(outcome)) => outcome,
            Ok(None) => {
                memory.agreed = true;
                return match forget_attempt(&shared.state_dir) {
                    Ok(()) => Some(Duration::ZERO),
                    Err(error) => self.fail(shared, &error.into(), false),
                };
            }
            // Nothing was started.
            Err(error) => return self.fail(shared, &error, false),
        };
        let fits = self.appears(shared, outcome.is_ok()).await;
        // Another version means another state for the projects.
        shared.package_wake.notify_one();
        match judge(&outcome, fits) {
            Verdict::Done { restart } => {
                if let Err(error) = &outcome {
                    tracing::warn!(name: "resolve_installed", fault = "installer", "the installer of Resolve complained: {error}");
                }
                tracing::warn!(name: "resolve_installed", version = %self.wanted.version, restart, "Resolve installed");
                memory.restart = restart;
                Some(Duration::ZERO)
            }
            Verdict::Failed { fault, number } => {
                tracing::error!(name: "resolve_install_failed", fault = fault_name(fault), number, "Resolve not installed: {outcome:?}");
                self.record(shared, fault, number, true);
                None
            }
        }
    }

    /// Whether the right version is there. An installer that succeeded may
    /// leave its last steps to another program.
    async fn appears(&self, shared: &Shared, succeeded: bool) -> bool {
        let settle = SETTLE.min(shared.package_retry);
        let start = Instant::now();
        loop {
            let installed = shared.inventory().resolve;
            if installed.is_some_and(|found| self.wanted.accepts(&found.version)) {
                return true;
            }
            if !succeeded || start.elapsed() >= settle {
                return false;
            }
            tokio::time::sleep(settle / 10).await;
        }
    }
}

/// The name of a fault in the journal.
fn fault_name(fault: Fault) -> String {
    serde_json::to_value(fault)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Says that an installation runs, until it is dropped.
struct Installing<'a>(&'a Shared);

impl<'a> Installing<'a> {
    fn start(shared: &'a Shared) -> Self {
        Self::mark(shared, true);
        Self(shared)
    }

    fn mark(shared: &Shared, on: bool) {
        shared.resolve.installing.store(on, Ordering::Relaxed);
        if let Some(update) = &shared.update {
            update.hold(on);
        }
    }
}

impl Drop for Installing<'_> {
    fn drop(&mut self) {
        Self::mark(self.0, false);
    }
}

/// Resolve is open, or this agent is about to be replaced.
fn busy(shared: &Shared) -> bool {
    let update = shared.update.as_ref().map(|update| update.status().phase);
    update == Some(UpdatePhase::Installing) || (shared.resolve_open)()
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, SyncError> + Send + 'static,
) -> Result<T, SyncError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| std::io::Error::other(error.to_string()))?
}

fn hash_of(file: &mut std::fs::File) -> Result<blake3::Hasher, SyncError> {
    fs::avoid_cache(file);
    let mut hasher = blake3::Hasher::new();
    std::io::copy(file, &mut hasher)?;
    Ok(hasher)
}

/// An installer checked a moment ago.
#[derive(Debug)]
struct Prepared {
    path: PathBuf,
    /// Held open until the installer has ended: see [`fs::open_held`].
    _held: Vec<std::fs::File>,
}

/// Checks the file against the signed hash and takes the installer out of
/// its archive. Nothing here trusts an earlier check.
fn prepare(own: &Path, build: &PackageBuild) -> Result<Prepared, SyncError> {
    let file = build.file.as_ref().ok_or(InstallError::NotInstallable)?;
    let whole = own.join(&file.name);
    let mut held = fs::open_held(&whole)?;
    // Once the file is held: a folder above it cannot change place either.
    let parent = own.parent().ok_or(InstallError::NotInstallable)?;
    if !fs::is_protected_dir(parent)? || !fs::is_protected_dir(own)? {
        return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into());
    }
    if hash_of(&mut held)?.finalize().to_hex().as_str() != file.blake3 {
        drop(held);
        std::fs::remove_file(&whole)?;
        return Err(SyncError::HashMismatch);
    }
    let mut kept = Vec::new();
    let path = if is_installer_name(build.kind, &file.name) {
        whole
    } else {
        held.rewind()?;
        let unpacked = unpack(held.try_clone()?, build.kind, &own.join(PREPARED))?;
        kept.push(fs::open_held(&unpacked)?);
        unpacked
    };
    kept.push(held);
    if build.kind == PackageKind::Run {
        fs::set_installed_mode(&path, true)?;
    }
    Ok(Prepared { path, _held: kept })
}

/// Takes the only installer out of an archive, whatever it comes with.
fn unpack(archive: std::fs::File, kind: PackageKind, to: &Path) -> Result<PathBuf, SyncError> {
    let bad = |reason: String| InstallError::Archive(reason);
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(archive))
        .map_err(|error| bad(error.to_string()))?;
    let mut found = Vec::new();
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|error| bad(error.to_string()))?;
        let Some(path) = entry.enclosed_name().filter(|_| entry.is_file()) else {
            continue;
        };
        let name = path.file_name().map(|name| name.to_string_lossy());
        let Some(name) = name.filter(|_| !crate::install::is_archive_noise(&path)) else {
            continue;
        };
        if is_installer_name(kind, &name) && banc_proto::manifest::is_file_name(&name) {
            found.push((index, name.into_owned(), entry.size()));
        }
    }
    let [(index, name, size)] = found.as_slice() else {
        return Err(bad(format!("{} installers inside", found.len())).into());
    };
    fs::create_protected_dir(to)?;
    if fs::available_space(to)? < size.saturating_mul(ROOM - 1) {
        return Err(SyncError::NoSpace);
    }
    let mut entry = archive
        .by_index(*index)
        .map_err(|error| bad(error.to_string()))?;
    let path = to.join(name);
    let mut output = std::fs::File::create(&path)?;
    fs::avoid_cache(&output);
    std::io::copy(&mut entry, &mut output)?;
    output.sync_all()?;
    Ok(path)
}

/// Why the installer cannot be opened by hand.
#[derive(Debug, thiserror::Error)]
pub enum ByHandError {
    #[error("there is no installer to open")]
    Nothing,
    #[error("an installation is running")]
    Busy,
    #[error("{0}")]
    Unusable(#[from] SyncError),
}

impl ByHandError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Nothing => "installer_missing",
            Self::Busy => "installer_busy",
            Self::Unusable(_) => "installer_unusable",
        }
    }
}

impl Shared {
    /// A person wants the version of the manifest.
    pub fn install_resolve(&self) {
        let shown = self.resolve.state();
        // Shown at once, without waiting for the task to get there.
        match shown {
            Some(state) if state.phase == InstallerPhase::Ready || state.by_hand => {
                set_phase(self, InstallerPhase::WaitingForResolve);
            }
            Some(state) if state.phase == InstallerPhase::Failed => {
                self.resolve.percent.store(0, Ordering::Relaxed);
                set_phase(self, InstallerPhase::Downloading);
            }
            _ => return,
        }
        self.resolve.asked.store(true, Ordering::Relaxed);
        self.resolve.wake.notify_one();
    }

    /// The installer, checked again, for a person to open it.
    pub async fn resolve_installer(&self) -> Result<PathBuf, ByHandError> {
        let _turn = self
            .resolve
            .work
            .try_lock()
            .map_err(|_| ByHandError::Busy)?;
        let offered = self.resolve.state().is_some_and(|state| state.by_hand);
        let wanted = self.resolve.wanted.borrow().clone();
        let wanted = wanted.and_then(|wanted| wanted.now);
        let (Some(wanted), Ok(os), true) = (wanted, Os::from_str(machine::OS), offered) else {
            return Err(ByHandError::Nothing);
        };
        let build = wanted
            .build_for(os, machine::ARCH)
            .cloned()
            .ok_or(ByHandError::Nothing)?;
        let file = build.file.as_ref().ok_or(ByHandError::Nothing)?;
        let own = self.state_dir.join(DIR).join(&file.blake3);
        let path = blocking(move || Ok(prepare(&own, &build)?.path)).await?;
        tracing::warn!(name: "resolve_installer_opened", version = %wanted.version, "a person opens the installer of Resolve");
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(name: &str, content: &[u8]) -> PackageBuild {
        PackageBuild {
            os: Os::Linux,
            arch: None,
            kind: PackageKind::Run,
            file: Some(PackageFile {
                blake3: blake3::hash(content).to_hex().to_string(),
                size: content.len() as u64,
                name: name.to_owned(),
            }),
            place: None,
            args: vec!["-i".to_owned()],
            instructions: None,
            detect: Vec::new(),
        }
    }

    fn wanted(version: &str, allow_downgrade: bool) -> RequiredResolve {
        RequiredResolve {
            version: version.to_owned(),
            builds: vec![build("Resolve.run", b"x")],
            allow_downgrade,
        }
    }

    #[test]
    fn only_the_version_of_the_manifest_is_aimed_at() {
        let on_linux = |wanted: Option<&RequiredResolve>, installed| match aim(
            wanted,
            installed,
            Os::Linux,
            "x86_64",
        ) {
            Aim::Rest => "rest",
            Aim::NoInstaller => "none",
            Aim::Newer => "newer",
            Aim::Reach(_) => "reach",
        };
        assert_eq!(on_linux(None, None), "rest", "the team chose nothing");
        let asked = wanted("21.1", false);
        for (installed, expected) in [
            (None, "reach"),
            (Some("21.0.4"), "reach"),
            (Some("21.1"), "rest"),
            (Some("21.1.3"), "rest"),
            (Some("21.2"), "newer"),
            (Some("beta"), "newer"),
        ] {
            assert_eq!(on_linux(Some(&asked), installed), expected, "{installed:?}");
        }
        let back = wanted("21.1", true);
        assert_eq!(on_linux(Some(&back), Some("21.2")), "reach");
        assert_eq!(on_linux(Some(&back), Some("21.1.3")), "rest");
        assert_eq!(
            aim(Some(&asked), None, Os::Macos, "aarch64"),
            Aim::NoInstaller
        );
    }

    #[test]
    fn nothing_runs_without_a_file_a_person_and_a_closed_resolve() {
        let ready = Situation {
            failed: false,
            whole: true,
            agreed: true,
            resolve_open: false,
        };
        assert_eq!(next(ready), Next::Install);
        for (now, expected) in [
            (
                Situation {
                    failed: true,
                    ..ready
                },
                Next::Stay,
            ),
            (
                Situation {
                    whole: false,
                    ..ready
                },
                Next::Download,
            ),
            (
                Situation {
                    agreed: false,
                    ..ready
                },
                Next::Offer,
            ),
            (
                Situation {
                    resolve_open: true,
                    ..ready
                },
                Next::WaitForResolve,
            ),
        ] {
            assert_eq!(next(now), expected, "{now:?}");
        }
    }

    #[test]
    fn the_version_decides_and_the_code_explains() {
        let failed = |fault, number| Verdict::Failed { fault, number };
        let code = |code| Err(InstallError::Installer(code));
        assert_eq!(judge(&Ok(0), true), Verdict::Done { restart: false });
        assert_eq!(judge(&Ok(3010), true), Verdict::Done { restart: true });
        assert_eq!(judge(&code(3010), true), Verdict::Done { restart: true });
        assert_eq!(judge(&code(5), true), Verdict::Done { restart: false });
        assert_eq!(judge(&Ok(0), false), failed(Fault::OtherVersion, None));
        let restart = failed(Fault::Restart, Some(1641));
        assert_eq!(judge(&code(1641), false), restart);
        let installer = failed(Fault::Installer, Some(5));
        assert_eq!(judge(&code(5), false), installer);
        let timeout = judge(&Err(InstallError::TimedOut), false);
        assert_eq!(timeout, failed(Fault::Timeout, None));
    }

    #[test]
    fn an_attempt_counts_for_exactly_what_it_tried() {
        let tmp = tempfile::tempdir().unwrap();
        let asked = wanted("21.1", false);
        let tried = build("Resolve.run", b"x");
        assert_eq!(Attempt::load(tmp.path(), &asked, &tried), None);
        let attempt = Attempt {
            version: "21.1".to_owned(),
            build: tried.clone(),
            fault: Fault::Interrupted,
            number: None,
            launched: true,
        };
        attempt.save(tmp.path()).unwrap();
        assert_eq!(
            Attempt::load(tmp.path(), &asked, &tried),
            Some(attempt.clone())
        );
        let later = wanted("21.2", false);
        assert_eq!(Attempt::load(tmp.path(), &later, &tried), None);
        let mut other = tried.clone();
        other.args.push("-y".to_owned());
        assert_eq!(Attempt::load(tmp.path(), &asked, &other), None);
        forget_attempt(tmp.path()).unwrap();
        forget_attempt(tmp.path()).unwrap();
        assert_eq!(Attempt::load(tmp.path(), &asked, &tried), None);
    }

    fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, content) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(content).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn an_archive_must_hold_exactly_one_installer() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("resolve");
        let own = folder.join("hash");
        fs::create_protected_dir(&folder).unwrap();
        let prepare_zip = |entries: &[(&str, &[u8])]| {
            fs::create_protected_dir(&own).unwrap();
            let content = zip(entries);
            std::fs::write(own.join("a.zip"), &content).unwrap();
            prepare(&own, &build("a.zip", &content))
        };
        let good = prepare_zip(&[
            ("Linux/Resolve.run", b"installer"),
            ("Linux/Install.pdf", b"text"),
            ("__MACOSX/Linux/._Resolve.run", b"noise"),
        ])
        .unwrap();
        assert_eq!(good.path, own.join(PREPARED).join("Resolve.run"));
        assert_eq!(std::fs::read(&good.path).unwrap(), b"installer");
        drop(good);
        for entries in [
            &[("Install.pdf", b"text".as_slice())][..],
            &[("a.run", b"1".as_slice()), ("b.run", b"2".as_slice())],
            &[("../Resolve.run", b"1".as_slice())],
            &[("Resolve.exe", b"1".as_slice())],
        ] {
            let error = prepare_zip(entries).unwrap_err();
            assert_eq!(error.fault(), "archive", "{entries:?}");
        }
    }
}
