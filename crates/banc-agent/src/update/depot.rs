//! The image's immutable agent supervises one worker. The worker alone knows
//! the team, the supervisor alone chooses which signed executable to run.
//! A trial never becomes the startup version until it has contacted the team.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

use anyhow::{ensure, Context};
use banc_platform::fs::write_private;
use banc_proto::keys::PublicKey;
use banc_proto::services::{DepotJob, DepotPhase, DepotReport, Reply, Request};
use banc_proto::update::{self, ReleaseFile, SignedRelease, Version};
use serde::{Deserialize, Serialize};
use tokio::time::{sleep, Instant};

use crate::{control::Link, lock, Shared};

const CHANNEL: &str = "BANC_DEPOT_CHANNEL";
const TRIAL: Duration = Duration::from_secs(120);

/// Only a supervised depot with an open store and a working authenticated
/// connection can acknowledge startup. Each worker has its own temporary dir.
pub(crate) async fn follow(shared: &Shared, link: &Link) {
    let Some(dir) = std::env::var_os(CHANNEL).map(PathBuf::from) else {
        return std::future::pending().await;
    };
    loop {
        if let Err(error) = exchange(shared, link, &dir).await {
            tracing::debug!("depot update poll: {error:#}");
        }
        sleep(Duration::from_secs(5)).await;
    }
}

async fn exchange(shared: &Shared, link: &Link, dir: &Path) -> anyhow::Result<()> {
    let files = lock(&shared.files)
        .clone()
        .context("depot store unavailable")?;
    let report: Option<DepotReport> = serde_json::from_slice(&fs::read(dir.join("report"))?)?;
    if let Some(DepotReport {
        job,
        phase: DepotPhase::Restarting,
    }) = report
    {
        ensure!(
            job.target == banc_proto::VERSION.parse::<Version>()?,
            "unexpected trial version"
        );
    }
    let Reply::DepotUpdate { job } = link.request(Request::DepotUpdate { report }).await? else {
        return Ok(());
    };
    let connected = dir.join("connected");
    let bytes = serde_json::to_vec(&job)?;
    if fs::read(&connected).ok().as_ref() != Some(&bytes) {
        write_private(&connected, &bytes)?;
    }
    if let Some(report) = report {
        if report.phase == DepotPhase::Waiting && job == Some(report.job) && files.is_calm() {
            let restarting = DepotReport {
                phase: DepotPhase::Restarting,
                ..report
            };
            let Reply::DepotUpdate { job: confirmed } = link
                .request(Request::DepotUpdate {
                    report: Some(restarting),
                })
                .await?
            else {
                return Ok(());
            };
            if confirmed != job || !files.is_calm() {
                return Ok(());
            }
            write_private(&dir.join("ready"), b"")?;
            banc_platform::signal::request_shutdown();
        }
    }
    Ok(())
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    active: Option<Version>,
    report: Option<DepotReport>,
}

impl State {
    fn save(&self, root: &Path) -> anyhow::Result<()> {
        write_private(&root.join("state.json"), &serde_json::to_vec(self)?)?;
        Ok(())
    }

    fn set(&mut self, root: &Path, job: DepotJob, phase: DepotPhase) -> anyhow::Result<()> {
        self.report = Some(DepotReport { job, phase });
        self.save(root)
    }
}

fn platform() -> String {
    format!("depot-linux-{}", std::env::consts::ARCH)
}

fn agent(signed: &SignedRelease, key: &PublicKey, target: Version) -> anyhow::Result<ReleaseFile> {
    let release = signed.open(key)?;
    ensure!(release.version == target, "wrong release version");
    let [file] = release
        .files(&platform())
        .context("no depot for this architecture")?
    else {
        anyhow::bail!("expected exactly one depot agent");
    };
    ensure!(
        file.path == "banc-agent" && file.executable,
        "invalid depot program"
    );
    Ok(file.clone())
}

async fn stage(root: &Path, target: Version, site: &str, key: &PublicKey) -> anyhow::Result<()> {
    let client = super::http_client()?;
    let base = format!("{site}/download/v{target}");
    let signed = super::description_at(&client, &format!("{base}/update.json"))
        .await?
        .context("release not published")?;
    let file = agent(&signed, key, target)?;
    let temp = tempfile::tempdir_in(root)?;
    super::download(
        &client,
        &format!("{base}/{}", file.asset),
        &temp.path().join("banc-agent"),
        &file,
    )
    .await?;
    write_private(
        &temp.path().join("update.json"),
        &serde_json::to_vec(&signed)?,
    )?;
    let dest = root.join(target.to_string());
    if dest.exists() {
        fs::remove_dir_all(&dest)?;
    }
    fs::rename(temp.path(), dest)?;
    Ok(())
}

/// Verify again after a restart. No path from the server or the state file
/// is executed, only a versioned agent checked against the embedded key.
fn verified(root: &Path, version: Version, key: &PublicKey) -> anyhow::Result<PathBuf> {
    let dir = root.join(version.to_string());
    let signed = serde_json::from_slice(&fs::read(dir.join("update.json"))?)?;
    let file = agent(&signed, key, version)?;
    let path = dir.join("banc-agent");
    ensure!(fs::symlink_metadata(&path)?.is_file(), "invalid agent");
    let mut hash = blake3::Hasher::new();
    hash.update_reader(fs::File::open(&path)?)?;
    ensure!(
        hash.finalize().to_hex().as_str() == file.blake3,
        "damaged agent"
    );
    Ok(path)
}

struct Worker {
    child: Child,
    dir: tempfile::TempDir,
}

impl Worker {
    fn launch(program: &Path, data: &Path, state: &State, runtime: &Path) -> anyhow::Result<Self> {
        let dir = tempfile::tempdir_in(runtime)?;
        write_private(
            &dir.path().join("report"),
            &serde_json::to_vec(&state.report)?,
        )?;
        let child = Command::new(program)
            .env(CHANNEL, dir.path())
            .arg("--state-dir")
            .arg(data)
            .arg("--log-dir")
            .arg(data.join("logs"))
            .arg("--stderr")
            .spawn()?;
        Ok(Self { child, dir })
    }

    fn tell(&self, state: &State) -> anyhow::Result<()> {
        write_private(
            &self.dir.path().join("report"),
            &serde_json::to_vec(&state.report)?,
        )?;
        Ok(())
    }

    async fn exited(&mut self) -> anyhow::Result<u32> {
        loop {
            if let Some(exit) = self.child.try_wait()? {
                return Ok(exit.code().unwrap_or(1) as u32);
            }
            sleep(Duration::from_secs(1)).await;
        }
    }

    async fn connected(&mut self, timeout: Duration) -> anyhow::Result<()> {
        let deadline = Instant::now() + timeout;
        loop {
            ensure!(self.child.try_wait()?.is_none(), "new agent exited");
            if self.dir.path().join("connected").exists() {
                return Ok(());
            }
            ensure!(Instant::now() < deadline, "new agent did not reconnect");
            sleep(Duration::from_secs(1)).await;
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// The supervisor has no agent log of its own. Docker collects stderr.
fn warn(message: &str) {
    let _ = writeln!(std::io::stderr(), "banc-depot: {message}");
}

pub async fn supervise(data: &Path) -> anyhow::Result<u32> {
    // tini forwards TERM to the whole process group. Let the worker finish
    // its normal shutdown before the supervisor returns its exit status.
    tokio::spawn(async {
        let _ = banc_platform::signal::shutdown().await;
    });
    run(
        data,
        Path::new("/run/banc"),
        std::env::current_exe()?,
        banc_proto::VERSION.parse()?,
        update::release_key()?,
        super::SITE,
    )
    .await
}

async fn run(
    data: &Path,
    runtime: &Path,
    bundled: PathBuf,
    image: Version,
    key: PublicKey,
    site: &str,
) -> anyhow::Result<u32> {
    use DepotPhase::*;
    let root = data.join("updates");
    fs::create_dir_all(&root)?;
    let mut state: State = match fs::read(root.join("state.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => State::default(),
        Err(e) => return Err(e.into()),
    };
    // A power cut during a trial leaves the previous version selected.
    if let Some(DepotReport {
        job,
        phase: Restarting,
    }) = state.report
    {
        state.set(&root, job, RolledBack)?;
    }
    let mut current = image;
    let mut program = bundled.clone();
    if let Some(active) = state.active.filter(|v| *v > image) {
        match verified(&root, active, &key) {
            Ok(path) => {
                current = active;
                program = path;
            }
            Err(error) => warn(&format!("ignoring damaged update: {error:#}")),
        }
    }
    // The operator may have replaced the whole image during a download.
    if let Some(DepotReport {
        job,
        phase: Waiting | Downloading,
    }) = state.report
    {
        if job.target <= current {
            state.set(
                &root,
                job,
                if job.target == current {
                    Installed
                } else {
                    Failed
                },
            )?;
        }
    }
    let mut worker = match Worker::launch(&program, data, &state, runtime) {
        Ok(worker) => worker,
        Err(error) if current != image => {
            warn(&format!("cannot start saved agent: {error:#}"));
            current = image;
            program = bundled;
            Worker::launch(&program, data, &state, runtime)?
        }
        Err(error) => return Err(error),
    };
    loop {
        sleep(Duration::from_secs(1)).await;
        if let Some(exit) = worker.child.try_wait()? {
            if !exit.success() || !worker.dir.path().join("ready").exists() {
                return Ok(exit.code().unwrap_or(1) as u32);
            }
            let report = state.report.context("missing pending update")?;
            ensure!(
                report.phase == Waiting && report.job.target > current,
                "invalid update request"
            );
            let job = report.job;
            state.set(&root, job, Restarting)?;
            let trial = async {
                let path = verified(&root, job.target, &key)?;
                let mut next = Worker::launch(&path, data, &state, runtime)?;
                next.connected(TRIAL).await?;
                anyhow::Ok((next, path))
            }
            .await;
            match trial {
                Ok((next, path)) => {
                    let previous = state.active.replace(job.target);
                    state.set(&root, job, Installed)?;
                    worker = next;
                    worker.tell(&state)?;
                    program = path;
                    current = job.target;
                    if let Some(old) = previous.filter(|v| *v != current) {
                        let _ = fs::remove_dir_all(root.join(old.to_string()));
                    }
                }
                Err(error) => {
                    warn(&format!("restoring {current}: {error:#}"));
                    state.set(&root, job, RolledBack)?;
                    worker = Worker::launch(&program, data, &state, runtime)?;
                }
            }
            continue;
        }
        let Ok(bytes) = fs::read(worker.dir.path().join("connected")) else {
            continue;
        };
        let Some(job) = serde_json::from_slice::<Option<DepotJob>>(&bytes)? else {
            continue;
        };
        if state
            .report
            .is_some_and(|r| r.job == job && !matches!(r.phase, Downloading))
        {
            continue;
        }
        let phase = if job.target == current {
            Installed
        } else if update::should_install(current, job.target, None) {
            state.set(&root, job, Downloading)?;
            worker.tell(&state)?;
            let result = tokio::select! {
                result = stage(&root, job.target, site, &key) => result,
                exit = worker.exited() => return exit,
            };
            match result {
                Ok(()) => Waiting,
                Err(error) => {
                    warn(&format!("download failed: {error:#}"));
                    Failed
                }
            }
        } else {
            Failed
        };
        state.set(&root, job, phase)?;
        worker.tell(&state)?;
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{release_file, site};
    use super::*;
    use banc_proto::keys::SecretKey;
    use banc_proto::update::Release;
    use std::collections::{BTreeMap, HashMap};

    fn publish(program: &[u8], key: &SecretKey, platform: String) -> String {
        let file = release_file(program);
        let asset = file.asset.clone();
        let release = Release {
            version: "2.0.0".parse().unwrap(),
            platforms: BTreeMap::from([(platform, vec![file])]),
        };
        let signed = SignedRelease::sign(key, &release).unwrap();
        site(HashMap::from([
            (
                "/download/v2.0.0/update.json".into(),
                serde_json::to_vec(&signed).unwrap(),
            ),
            (format!("/download/v2.0.0/{asset}"), program.to_vec()),
        ]))
    }

    #[tokio::test]
    async fn only_a_signed_depot_for_this_cpu_can_run() {
        let root = tempfile::tempdir().unwrap();
        let secret = SecretKey::from_bytes(&[8; 32]);
        let key = secret.public();
        let version = "2.0.0".parse().unwrap();
        let wrong = publish(b"agent", &secret, "linux-x86_64".into());
        assert!(stage(root.path(), version, &wrong, &key).await.is_err());
        let url = publish(b"agent", &secret, platform());
        assert!(stage(
            root.path(),
            version,
            &url,
            &SecretKey::from_bytes(&[9; 32]).public()
        )
        .await
        .is_err());
        stage(root.path(), version, &url, &key).await.unwrap();
        let path = verified(root.path(), version, &key).unwrap();
        fs::write(path, b"tampered").unwrap();
        assert!(verified(root.path(), version, &key).is_err());
    }

    // Exercise the real child process boundary and persistence with two tiny
    // stand-ins for the agent, a local release site and a disposable key.
    async fn trial(program: &[u8], expected: DepotPhase) {
        if !Path::new("/bin/sh").is_file() {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let data = root.path();
        let bundled = data.join("bundled");
        fs::write(
            &bundled,
            br#"#!/bin/sh
set -eu
cd "$BANC_DEPOT_CHANNEL"
if grep -q rolled_back report; then touch "$2/restored"; exit 0; fi
echo '{"id":7,"target":"2.0.0"}' > connected
until grep -q waiting report; do sleep 0.1; done
touch ready
"#,
        )
        .unwrap();
        banc_platform::fs::set_installed_mode(&bundled, true).unwrap();
        let secret = SecretKey::from_bytes(&[7; 32]);
        let url = publish(program, &secret, platform());
        let result = tokio::time::timeout(
            Duration::from_secs(20),
            run(
                data,
                data,
                bundled,
                "1.0.0".parse().unwrap(),
                secret.public(),
                &url,
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(result, 0);
        let state: State =
            serde_json::from_slice(&fs::read(data.join("updates/state.json")).unwrap()).unwrap();
        assert_eq!(state.report.unwrap().phase, expected);
        assert_eq!(state.active.is_some(), expected == DepotPhase::Installed);
        assert_eq!(
            data.join("restored").exists(),
            expected == DepotPhase::RolledBack
        );
    }

    #[tokio::test]
    async fn failed_trial_relaunches_old_agent() {
        trial(b"#!/bin/sh\nexit 1\n", DepotPhase::RolledBack).await;
    }

    #[tokio::test]
    async fn commits_only_after_reconnection() {
        trial(
            br#"#!/bin/sh
cd "$BANC_DEPOT_CHANNEL"
echo null > connected
until grep -q installed report; do sleep 0.1; done
"#,
            DepotPhase::Installed,
        )
        .await;
    }
}
