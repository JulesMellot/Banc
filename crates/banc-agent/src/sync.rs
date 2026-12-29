//! Brings the workstation to what the signed manifest asks for.
//!
//! Wakes up when the server announces a manifest, when the connection comes
//! back, and, while packages are unfinished, every [`crate::PACKAGE_RETRY`].
//! At rest nothing here runs. The server is not trusted: the manifest must
//! carry the admin's signature and each file must match the hash it signs.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use banc_proto::control;
use banc_proto::keys::PublicKey;
use banc_proto::machine::Os;
use banc_proto::manifest::{
    Manifest, Package, PackageBuild, PackageFile, PackageKind, SignedManifest,
};
use banc_proto::packages::{short_error, Answer, Request, WorkstationReport, ALPN, MAX_MANIFEST};
use banc_proto::switchover::{self, Notice, Standing, Step};
use iroh::endpoint::{Connection, Endpoint, RecvStream};
use serde::{Deserialize, Serialize};

use crate::install::{self, InstallError};
use crate::packages::{self, Action, Detections, LocalPackage, LocalState, Machine};
use crate::state::Enrolled;
use crate::{control as server, lock, Shared};

const STATE_FILE: &str = "packages.json";
const DOWNLOADS_DIR: &str = "downloads";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// A package that failed is tried again after this time, or with a new
/// manifest.
const FAILURE_PAUSE: Duration = Duration::from_secs(3600);
/// Between two looks at a clock that is late.
const LONGEST_WAIT: Duration = Duration::from_secs(3600);

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("the server is unreachable: {0}")]
    Network(String),
    #[error("the server does not have this file")]
    FileMissing,
    #[error("the file received does not match the signed manifest")]
    HashMismatch,
    #[error("not enough free space")]
    NoSpace,
    #[error("{0}")]
    Install(#[from] InstallError),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("the package state is unreadable: {0}")]
    State(#[from] serde_json::Error),
}

impl SyncError {
    pub(crate) fn fault(&self) -> &'static str {
        match self {
            Self::Network(_) => "network",
            Self::FileMissing => "missing",
            Self::HashMismatch => "hash_mismatch",
            Self::NoSpace => "space",
            Self::State(_) => "state",
            Self::Io(_) | Self::Install(InstallError::Io(_)) => "io",
            Self::Install(InstallError::Conflict(_)) => "conflict",
            Self::Install(InstallError::Archive(_)) => "archive",
            Self::Install(InstallError::NoFont) => "font",
            Self::Install(InstallError::Installer(_)) => "installer",
            Self::Install(InstallError::Killed) => "killed",
            Self::Install(InstallError::TimedOut) => "timeout",
            Self::Install(InstallError::NotInstallable) => "unsupported",
        }
    }

    pub(crate) fn number(&self) -> Option<i32> {
        match self {
            Self::Io(e) | Self::Install(InstallError::Io(e)) => e.raw_os_error(),
            Self::Install(InstallError::Installer(code)) => Some(*code),
            _ => None,
        }
    }
}

pub(crate) fn network(error: impl std::fmt::Display) -> SyncError {
    SyncError::Network(error.to_string())
}

/// What the agent remembers about packages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    /// The key the manifest below was checked against.
    pub admin_key: PublicKey,
    /// The last manifest accepted, kept to work without the server.
    pub manifest: Option<SignedManifest>,
    /// What Banc installed here.
    pub local: LocalState,
    /// The last word of the server on the dated change of the manifest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<Notice>,
}

impl Stored {
    fn empty(admin_key: PublicKey) -> Self {
        Self {
            admin_key,
            manifest: None,
            local: LocalState::new(),
            notice: None,
        }
    }

    /// The state for this team. After joining a team with another admin
    /// key, its manifest counts for nothing; what Banc installed stays known.
    fn for_team(mut self, admin_key: PublicKey) -> Self {
        if self.admin_key != admin_key {
            self.admin_key = admin_key;
            self.manifest = None;
            self.notice = None;
        }
        self
    }

    /// The manifest applied here, checked again: the file on disk is not
    /// trusted more than the network.
    fn applied(&self) -> Option<Manifest> {
        self.manifest
            .as_ref()
            .and_then(|signed| signed.open(&self.admin_key, None).ok())
    }
}

fn load(dir: &Path, admin_key: PublicKey) -> Result<Stored, SyncError> {
    match std::fs::read(dir.join(STATE_FILE)) {
        Ok(text) => Ok(serde_json::from_slice::<Stored>(&text)?.for_team(admin_key)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Stored::empty(admin_key)),
        Err(error) => Err(error.into()),
    }
}

fn save(dir: &Path, stored: &Stored) -> Result<(), SyncError> {
    let json = serde_json::to_vec_pretty(stored)?;
    banc_platform::fs::write_private(&dir.join(STATE_FILE), &json)?;
    Ok(())
}

/// Takes the newest acceptable manifest. A refused one changes nothing: the
/// workstation keeps applying the last good manifest, and says why.
pub fn accept(stored: &mut Stored, signed: SignedManifest) -> Result<bool, String> {
    let current = stored.applied().map(|manifest| manifest.version);
    match signed.open(&stored.admin_key, current) {
        Ok(manifest) => {
            let new = current != Some(manifest.version);
            stored.manifest = Some(signed);
            if new {
                tracing::info!(name: "manifest_accepted", version = manifest.version, "new manifest accepted");
            }
            Ok(new)
        }
        Err(error) => {
            use banc_proto::manifest::ManifestError;
            let fault = match error {
                ManifestError::BadSignature => "bad_signature",
                ManifestError::Malformed(_) => "bad_manifest",
                ManifestError::Older { .. } => "older",
            };
            tracing::error!(name: "manifest_refused", fault, "manifest refused: {error}");
            Err(error.to_string())
        }
    }
}

/// What the package work keeps between two passes.
#[derive(Default)]
struct Attempts {
    failures: HashMap<String, (String, Instant)>,
    /// What the detection rules found last time.
    found: Detections,
    /// The date of a change that only this clock holds back.
    date_in: Option<Duration>,
}

impl Attempts {
    fn paused(&self, id: &str) -> bool {
        self.failures
            .get(id)
            .is_some_and(|(_, at)| at.elapsed() < FAILURE_PAUSE)
    }

    /// Forgets the failure of a package whose place changed since: a person
    /// may just have removed what was in the way.
    fn after_look(&mut self, found: &Detections) {
        let before = std::mem::replace(&mut self.found, found.clone());
        self.failures
            .retain(|id, _| found.get(id) == before.get(id));
    }

    fn errors(&self) -> HashMap<String, String> {
        self.failures
            .iter()
            .map(|(id, (error, _))| (id.clone(), error.clone()))
            .collect()
    }
}

/// Runs for as long as the machine is enrolled.
pub async fn run(endpoint: &Endpoint, enrolled: &Enrolled, shared: &Arc<Shared>) {
    let mut attempts = Attempts::default();
    shared.resolve.reset();
    loop {
        let unfinished = match pass(endpoint, enrolled, shared, &mut attempts).await {
            Ok(unfinished) => unfinished,
            Err(error) => {
                tracing::info!(name: "sync_failed", fault = error.fault(), number = error.number(), "packages: {error}");
                true
            }
        };
        let retry = unfinished.then_some(shared.package_retry);
        // The clock may be put right meanwhile.
        let date = attempts.date_in.map(|date| date.min(LONGEST_WAIT));
        match retry.into_iter().chain(date).min() {
            Some(pause) => tokio::select! {
                () = shared.package_wake.notified() => {}
                () = tokio::time::sleep(pause) => {}
            },
            None => shared.package_wake.notified().await,
        }
    }
}

/// Looks for the packages that someone else installed. Without a manifest,
/// nothing is looked for any more.
async fn detect(
    manifest: Option<&Manifest>,
    os: Os,
    local: &LocalState,
    shared: &Arc<Shared>,
) -> Result<Detections, SyncError> {
    let wanted = manifest
        .map(|manifest| packages::to_detect(manifest, os, banc_platform::machine::ARCH, local))
        .unwrap_or_default();
    if wanted.is_empty() {
        return Ok(shared.detect.look(wanted));
    }
    let shared = shared.clone();
    tokio::task::spawn_blocking(move || shared.detect.look(wanted))
        .await
        .map_err(|error| std::io::Error::other(error.to_string()).into())
}

/// One look at the manifest. Returns whether work remains.
async fn pass(
    endpoint: &Endpoint,
    enrolled: &Enrolled,
    shared: &Arc<Shared>,
    attempts: &mut Attempts,
) -> Result<bool, SyncError> {
    // The installer of Resolve waits for the packages, and they for it.
    let _turn = shared.resolve.work.lock().await;
    let dir = &shared.state_dir;
    let mut stored = load(dir, enrolled.admin_key)?;
    apply_confirmations(&mut stored, shared);

    // The server may be away: the last manifest still applies.
    let connection = connect(endpoint, enrolled).await.inspect_err(|error| {
        tracing::warn!(name: "manifest_fetch_failed", fault = error.fault(), "package connection failed: {error}");
    });
    let mut refused = None;
    let mut reachable = false;
    if let Ok(connection) = &connection {
        match fetch_manifest(connection).await {
            Ok(Some(signed)) => {
                reachable = true;
                match accept(&mut stored, signed) {
                    Ok(true) => {
                        attempts.failures.clear();
                    }
                    Ok(false) => {}
                    Err(reason) => {
                        refused = Some(short_error(&reason));
                    }
                }
            }
            Ok(None) => reachable = true,
            Err(error) => {
                tracing::info!(name: "manifest_fetch_failed", fault = error.fault(), number = error.number(), "fetching the manifest: {error}")
            }
        }
    }
    let mut manifest = stored.applied();
    if manifest.as_ref().is_some_and(|m| m.resolve_next.is_some()) {
        // On a connection of its own: an older server cuts it.
        match fetch_notice(endpoint, enrolled).await {
            Ok(notice) => stored.notice = notice,
            Err(error) => {
                tracing::info!(name: "manifest_fetch_failed", fault = error.fault(), number = error.number(), "asking about the change of version: {error}");
            }
        }
    } else {
        stored.notice = None;
    }
    save(dir, &stored)?;

    let installed = shared.inventory().resolve.map(|install| install.version);
    attempts.date_in = None;
    let mut standing = None;
    let mut next = None;
    if let Some(manifest) = &mut manifest {
        let found = switchover::in_force(manifest, stored.notice.as_ref(), now());
        attempts.date_in = found.again_in.map(Duration::from_secs);
        standing = found.standing;
        next = found.next;
        // From here on, the manifest says what counts at this moment.
        manifest.resolve = found.now;
        if shared.is_camera() {
            // No Resolve is asked of them, now or at a change of version.
            manifest.resolve = None;
            (standing, next) = (None, None);
        }
    }

    let Ok(os) = Os::from_str(banc_platform::machine::OS) else {
        return Ok(false);
    };
    let found = detect(manifest.as_ref(), os, &stored.local, shared).await?;
    attempts.after_look(&found);
    if reachable || manifest.is_some() {
        let resolve = manifest.as_ref().and_then(|found| found.resolve.clone());
        shared.resolve.want(resolve, next);
    }
    let Some(manifest) = manifest else {
        publish(
            shared,
            WorkstationReport {
                refused,
                ..WorkstationReport::default()
            },
        );
        return Ok(!reachable);
    };

    let machine = Machine {
        os,
        arch: banc_platform::machine::ARCH,
        resolve: installed.as_deref(),
        found: &found,
    };
    let report = |stored: &Stored, attempts: &Attempts| {
        let mut report = packages::report(&manifest, machine, &stored.local, &attempts.errors());
        report.refused.clone_from(&refused);
        report.switchover = standing_of(standing.as_ref(), report.resolve_mismatch, &stored.notice);
        report
    };
    publish(shared, report(&stored, attempts));

    let planned = packages::plan(&manifest, machine, &stored.local);
    let resolve_open = (shared.resolve_open)();
    for action in planned.runnable(resolve_open) {
        if matches!(action, Action::Manual { .. }) || attempts.paused(action.id()) {
            continue;
        }
        let id = action.id().to_owned();
        let done = perform(
            action,
            &manifest,
            machine,
            &mut stored,
            shared,
            connection.as_ref().ok(),
        )
        .await;
        match done {
            Ok(()) => {
                attempts.failures.remove(&id);
            }
            // The network comes back by itself: nothing to hold against the package.
            Err(SyncError::Network(reason)) => {
                tracing::info!(name: "package_delayed", item = banc_proto::diagnostics::item_tag(id.as_bytes()), package = %id, "package delayed: {reason}");
            }
            Err(error) => {
                tracing::error!(name: "package_failed", fault = error.fault(), number = error.number(), item = banc_proto::diagnostics::item_tag(id.as_bytes()), package = %id, "package not installed: {error}");
                attempts
                    .failures
                    .insert(id, (error.to_string(), Instant::now()));
            }
        }
        save(dir, &stored)?;
        publish(shared, report(&stored, attempts));
    }
    if let Ok(connection) = connection {
        connection.close(0u32.into(), b"done");
    }

    // Manual packages wait for a person, who wakes this work up.
    let remaining = packages::plan(&manifest, machine, &stored.local);
    Ok(remaining
        .actions
        .iter()
        .any(|action| !matches!(action, Action::Manual { .. })))
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
        .unwrap_or_default()
}

/// What to say of the change. Nothing once it is over for this workstation.
fn standing_of(
    standing: Option<&Standing>,
    mismatch: bool,
    notice: &Option<Notice>,
) -> Option<Standing> {
    let mut standing = standing
        .filter(|standing| mismatch || standing.step != Step::Done)?
        .clone();
    standing.clock_off |= notice
        .as_ref()
        .is_some_and(|notice| notice.now.abs_diff(now()) > switchover::CLOCK_SKEW.unsigned_abs());
    Some(standing)
}

fn publish(shared: &Shared, mut report: WorkstationReport) {
    report.resolve_installer = shared.resolve.state();
    if let Some(standing) = &mut report.switchover {
        standing.ready = shared.resolve.is_ready();
    }
    shared.report.send_if_modified(|current| {
        let changed = current.as_ref() != Some(&report);
        *current = Some(report);
        changed
    });
}

/// Records the manual packages a person confirmed, if the manifest still
/// asks for them.
fn apply_confirmations(stored: &mut Stored, shared: &Shared) {
    let confirmed = std::mem::take(&mut *lock(&shared.confirmed));
    let Some(manifest) = stored.applied() else {
        return;
    };
    for id in confirmed {
        let package = manifest.packages.iter().find(|package| package.id == id);
        let manual = package.filter(|package| {
            package
                .builds
                .iter()
                .any(|build| build.kind == PackageKind::Manual)
        });
        if let Some(package) = manual {
            tracing::info!(name: "manual_confirmed", item = banc_proto::diagnostics::item_tag(id.as_bytes()), package = %id, version = %package.version, "manual package confirmed");
            stored.local.insert(
                id,
                LocalPackage {
                    version: package.version.clone(),
                    installed_from: None,
                    kind: Some(PackageKind::Manual),
                    files: Vec::new(),
                },
            );
        }
    }
}

async fn perform(
    action: &Action,
    manifest: &Manifest,
    machine: Machine<'_>,
    stored: &mut Stored,
    shared: &Arc<Shared>,
    connection: Option<&Connection>,
) -> Result<(), SyncError> {
    if let Action::Remove { id } = action {
        return remove(id, stored, shared).await;
    }
    let id = action.id();
    let package = manifest.packages.iter().find(|package| package.id == id);
    let found = package.and_then(|package| {
        let build = package.build_for(machine.os, machine.arch)?;
        Some((package, build, build.file.as_ref()?))
    });
    let Some((package, build, file)) = found else {
        return Err(InstallError::NotInstallable.into());
    };
    let connection = connection.ok_or_else(|| network("no connection"))?;
    let downloads = shared.state_dir.join(DOWNLOADS_DIR);
    // Private: an installer runs from here with the service's rights.
    banc_platform::fs::create_private_dir(&downloads)?;
    let path = download(connection, file, &downloads).await?;
    let installed = put_in_place(package, build, file, &path, stored, shared).await;
    let _ = std::fs::remove_file(&path);
    installed
}

async fn put_in_place(
    package: &Package,
    build: &PackageBuild,
    file: &PackageFile,
    path: &Path,
    stored: &mut Stored,
    shared: &Arc<Shared>,
) -> Result<(), SyncError> {
    let owned = stored
        .local
        .get(&package.id)
        .map(|local| local.files.clone())
        .unwrap_or_default();
    let work = shared.state_dir.join(DOWNLOADS_DIR);
    let places = shared.places.clone();
    let (task_build, task_path, name) = (build.clone(), path.to_path_buf(), file.name.clone());
    tracing::info!(name: "package_installing", item = banc_proto::diagnostics::item_tag(package.id.as_bytes()), package = %package.id, version = %package.version, "installing");
    let files = tokio::task::spawn_blocking(move || {
        install::install(&task_build, &task_path, &name, &work, &owned, &places)
    })
    .await
    .map_err(|error| std::io::Error::other(error.to_string()))??;
    tracing::info!(name: "package_installed", item = banc_proto::diagnostics::item_tag(package.id.as_bytes()), package = %package.id, version = %package.version, "installed");
    stored.local.insert(
        package.id.clone(),
        LocalPackage {
            version: package.version.clone(),
            installed_from: Some(file.blake3.clone()),
            kind: Some(build.kind),
            files,
        },
    );
    Ok(())
}

async fn remove(id: &str, stored: &mut Stored, shared: &Arc<Shared>) -> Result<(), SyncError> {
    let Some(local) = stored.local.get(id).cloned() else {
        return Ok(());
    };
    if local.files.is_empty() {
        // An installer's files are known to its vendor only.
        tracing::warn!(name: "package_retained", item = banc_proto::diagnostics::item_tag(id.as_bytes()), package = %id, "dropped from the manifest: left installed");
    } else {
        let places = shared.places.clone();
        let (kind, files) = (local.kind, local.files);
        tokio::task::spawn_blocking(move || install::remove(kind, &files, &places))
            .await
            .map_err(|error| std::io::Error::other(error.to_string()))??;
        tracing::info!(name: "package_removed", item = banc_proto::diagnostics::item_tag(id.as_bytes()), package = %id, "removed");
    }
    stored.local.remove(id);
    Ok(())
}

pub(crate) async fn connect(
    endpoint: &Endpoint,
    enrolled: &Enrolled,
) -> Result<Connection, SyncError> {
    let addr = server::server_addr(enrolled);
    tokio::time::timeout(CONNECT_TIMEOUT, endpoint.connect(addr, ALPN))
        .await
        .map_err(|_| network("timed out"))?
        .map_err(network)
}

/// Sends a request. `None` when the server does not have what was asked.
pub(crate) async fn ask(
    connection: &Connection,
    request: &Request,
) -> Result<Option<(u64, RecvStream)>, SyncError> {
    let (mut send, mut recv) = connection.open_bi().await.map_err(network)?;
    control::write_frame(&mut send, request)
        .await
        .map_err(network)?;
    send.finish().map_err(network)?;
    let answer = control::read_frame::<_, Answer>(&mut recv)
        .await
        .map_err(network)?;
    match answer {
        Some(Answer::Found { size }) => Ok(Some((size, recv))),
        Some(Answer::NotFound) => Ok(None),
        None => Err(network("no answer")),
    }
}

async fn fetch_manifest(connection: &Connection) -> Result<Option<SignedManifest>, SyncError> {
    let Some((size, mut recv)) = ask(connection, &Request::Manifest).await? else {
        return Ok(None);
    };
    if size > MAX_MANIFEST {
        return Err(network("manifest too large"));
    }
    let mut body = vec![0; usize::try_from(size).map_err(network)?];
    recv.read_exact(&mut body).await.map_err(network)?;
    Ok(Some(serde_json::from_slice(&body)?))
}

/// The largest word of the server on a change of version.
const MAX_NOTICE: u64 = 16 * 1024;

async fn fetch_notice(
    endpoint: &Endpoint,
    enrolled: &Enrolled,
) -> Result<Option<Notice>, SyncError> {
    let connection = connect(endpoint, enrolled).await?;
    let Some((size, mut recv)) = ask(&connection, &Request::Switchover).await? else {
        return Ok(None);
    };
    if size > MAX_NOTICE {
        return Err(network("answer too large"));
    }
    let mut body = vec![0; usize::try_from(size).map_err(network)?];
    recv.read_exact(&mut body).await.map_err(network)?;
    connection.close(0u32.into(), b"done");
    Ok(Some(serde_json::from_slice(&body)?))
}

/// Downloads a file. It only gets its real name, which installers rely on,
/// once its hash matches the signed manifest; anything else is deleted.
async fn download(
    connection: &Connection,
    file: &PackageFile,
    dir: &Path,
) -> Result<PathBuf, SyncError> {
    let request = Request::File {
        blake3: file.blake3.clone(),
        from: 0,
    };
    let Some((size, mut recv)) = ask(connection, &request).await? else {
        return Err(SyncError::FileMissing);
    };
    if size != file.size {
        return Err(SyncError::HashMismatch);
    }
    let partial = dir.join(format!("{}.part", file.blake3));
    let result = receive(&mut recv, size, &partial, &file.blake3).await;
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
        return Err(result.err().unwrap_or(SyncError::HashMismatch));
    }
    let path = dir.join(&file.name);
    std::fs::rename(&partial, &path)?;
    Ok(path)
}

async fn receive(
    recv: &mut RecvStream,
    size: u64,
    path: &Path,
    blake3: &str,
) -> Result<(), SyncError> {
    let mut output = std::fs::File::create(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut remaining = size;
    let mut buffer = vec![0; 64 * 1024];
    while remaining > 0 {
        let wanted = buffer
            .len()
            .min(usize::try_from(remaining).unwrap_or(buffer.len()));
        let read = recv.read(&mut buffer[..wanted]).await.map_err(network)?;
        let Some(read) = read.filter(|read| *read > 0) else {
            return Err(network("the transfer stopped early"));
        };
        hasher.update(&buffer[..read]);
        output.write_all(&buffer[..read])?;
        remaining -= read as u64;
    }
    output.sync_all()?;
    if hasher.finalize().to_hex().as_str() == blake3 {
        Ok(())
    } else {
        Err(SyncError::HashMismatch)
    }
}

#[cfg(test)]
mod tests {
    use banc_proto::keys::SecretKey;
    use banc_proto::packages::Found;

    use super::*;

    fn key(seed: u8) -> SecretKey {
        SecretKey::from_bytes(&[seed; 32])
    }

    fn signed(version: u64, seed: u8) -> SignedManifest {
        let manifest = Manifest {
            version,
            resolve: None,
            resolve_next: None,
            packages: Vec::new(),
            limits: banc_proto::manifest::Limits::default(),
        };
        SignedManifest::sign(&key(seed), &manifest).unwrap()
    }

    #[test]
    fn a_newer_manifest_replaces_the_current_one() {
        let mut stored = Stored::empty(key(1).public());
        assert_eq!(accept(&mut stored, signed(1, 1)), Ok(true));
        assert_eq!(accept(&mut stored, signed(1, 1)), Ok(false), "same one");
        assert_eq!(accept(&mut stored, signed(2, 1)), Ok(true));
        assert_eq!(stored.applied().unwrap().version, 2);
    }

    #[test]
    fn a_refused_manifest_changes_nothing() {
        let mut stored = Stored::empty(key(1).public());
        accept(&mut stored, signed(5, 1)).unwrap();
        assert!(accept(&mut stored, signed(6, 2)).is_err(), "another key");
        assert!(accept(&mut stored, signed(4, 1)).is_err(), "older");
        let mut changed = signed(7, 1);
        changed.payload = changed.payload.replace("\"version\":7", "\"version\":8");
        assert!(accept(&mut stored, changed).is_err(), "changed on the way");
        assert_eq!(stored.applied().unwrap().version, 5);
    }

    #[test]
    fn a_manifest_changed_on_disk_is_not_applied() {
        let mut stored = Stored::empty(key(1).public());
        accept(&mut stored, signed(5, 1)).unwrap();
        if let Some(manifest) = &mut stored.manifest {
            manifest.payload = manifest
                .payload
                .replace("\"packages\":[]", "\"packages\":[ ]");
        }
        assert_eq!(stored.applied(), None);
    }

    #[test]
    fn another_team_starts_from_its_own_manifests() {
        let mut stored = Stored::empty(key(1).public());
        accept(&mut stored, signed(9, 1)).unwrap();
        stored.local.insert(
            "font".to_owned(),
            LocalPackage {
                version: "1".to_owned(),
                installed_from: Some("ab".repeat(32)),
                kind: Some(PackageKind::Font),
                files: Vec::new(),
            },
        );
        let mut next = stored.for_team(key(2).public());
        assert_eq!(next.manifest, None);
        assert!(next.local.contains_key("font"), "still known as Banc's");
        assert_eq!(accept(&mut next, signed(1, 2)), Ok(true));
    }

    #[test]
    fn the_state_survives_a_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let mut stored = Stored::empty(key(1).public());
        accept(&mut stored, signed(3, 1)).unwrap();
        save(tmp.path(), &stored).unwrap();
        assert_eq!(load(tmp.path(), key(1).public()).unwrap(), stored);
    }

    #[test]
    fn a_failure_waits_before_another_attempt() {
        let mut attempts = Attempts::default();
        assert!(!attempts.paused("font"));
        attempts
            .failures
            .insert("font".to_owned(), ("broken".to_owned(), Instant::now()));
        assert!(attempts.paused("font"));
        assert_eq!(attempts.errors()["font"], "broken");

        // Until something moves where it goes.
        let found = |found| Detections::from([("font".to_owned(), found)]);
        attempts.found = found(Found::OtherVersion);
        attempts.after_look(&found(Found::OtherVersion));
        assert!(attempts.paused("font"));
        attempts.after_look(&found(Found::Missing));
        assert!(!attempts.paused("font"));
    }
}
