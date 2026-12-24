//! Resolve brought to the version of the manifest, with an installer that
//! only pretends.

use std::sync::Mutex;

use banc_agent::install::InstallError;
use banc_proto::diagnostics::Fault;
use banc_proto::packages::{InstallerPhase, ResolveInstaller};

use super::*;

/// The arguments and the content of what was started.
type Launch = (Vec<String>, Vec<u8>);
type Outcome = Box<dyn Fn(&Mutex<Option<String>>) -> Result<i32, InstallError> + Send + Sync>;

/// A workstation whose Resolve can change.
#[derive(Clone)]
pub(super) struct Station {
    pub(super) installed: Arc<Mutex<Option<String>>>,
    open: Arc<AtomicBool>,
    /// Resolve opens as soon as the installer is out of its archive.
    opens_late: Arc<AtomicBool>,
    outcome: Arc<Mutex<Outcome>>,
    launched: Arc<Mutex<Vec<Launch>>>,
}

impl Station {
    pub(super) fn new(installed: Option<&str>) -> Self {
        Self {
            installed: Arc::new(Mutex::new(installed.map(str::to_owned))),
            open: Arc::default(),
            opens_late: Arc::default(),
            outcome: Arc::new(Mutex::new(Box::new(|installed| {
                *installed.lock().unwrap() = Some("21.1.0".to_owned());
                Ok(0)
            }))),
            launched: Arc::default(),
        }
    }

    fn outcome(
        &self,
        outcome: impl Fn(&Mutex<Option<String>>) -> Result<i32, InstallError> + Send + Sync + 'static,
    ) {
        *self.outcome.lock().unwrap() = Box::new(outcome);
    }

    pub(super) fn launches(&self) -> usize {
        self.launched.lock().unwrap().len()
    }

    fn start(&self, dir: &Path) -> Agent {
        Agent::run(self.config(dir))
    }

    pub(super) fn config(&self, dir: &Path) -> Config {
        let (open, installed, this) = (self.open.clone(), self.installed.clone(), self.clone());
        let (late, folder) = (self.opens_late.clone(), dir.join("state").join("resolve"));
        let unpacked = move || {
            std::fs::read_dir(&folder).is_ok_and(|mut entries| {
                entries.any(|own| own.is_ok_and(|own| own.path().join("prepared").is_dir()))
            })
        };
        let is_open =
            move || open.load(Ordering::SeqCst) || (late.load(Ordering::SeqCst) && unpacked());
        let mut config = config(dir, Arc::new(is_open), None);
        config.inventory = Arc::new(move || Inventory {
            resolve: installed
                .lock()
                .unwrap()
                .clone()
                .map(|version| ResolveInstall {
                    edition: None,
                    version,
                }),
            ..Inventory::default()
        });
        config.launcher = Arc::new(move |_, path, args| {
            let content = std::fs::read(path).unwrap();
            this.launched.lock().unwrap().push((args.to_vec(), content));
            (this.outcome.lock().unwrap())(&this.installed)
        });
        config
    }

    async fn joined(&self, server: &Server, dir: &Path) -> Agent {
        let agent = self.start(dir);
        let answer = agent.ask(&enroll_link(&server.invite(9))).await;
        assert!(matches!(answer, Response::Status(_)), "{answer:?}");
        agent.wait_connection(Connection::Connected).await;
        agent
    }
}

/// The kind of installer of this system, and a name for it.
fn installer() -> (PackageKind, &'static str) {
    match this_os() {
        Os::Macos => (PackageKind::Pkg, "Install Resolve.pkg"),
        Os::Windows => (PackageKind::Exe, "Resolve.exe"),
        Os::Linux => (PackageKind::Run, "Resolve.run"),
    }
}

fn build(file: PackageFile) -> PackageBuild {
    let (kind, _) = installer();
    let args = match kind {
        PackageKind::Pkg => Vec::new(),
        _ => vec!["--quiet".to_owned()],
    };
    PackageBuild {
        args,
        ..package("x", kind, None, file).builds.remove(0)
    }
}

impl Server {
    fn require(&self, version: u64, resolve: RequiredResolve) {
        let manifest = Manifest {
            version,
            resolve: Some(resolve),
            resolve_next: None,
            packages: Vec::new(),
            limits: Default::default(),
        };
        self.send(
            version,
            &SignedManifest::sign(&self.admin_key, &manifest).unwrap(),
        );
    }

    /// An archive as the publisher makes it, with a document next to the
    /// installer.
    pub(super) fn zipped_installer(&self) -> PackageBuild {
        let zip = archive(&[("Read me.pdf", b"text"), (installer().1, b"installer")]);
        build(self.store_file("Resolve_21.1.zip", &zip))
    }

    async fn wait_installer(&self, what: &str, done: impl Fn(&ResolveInstaller) -> bool) {
        self.wait_report(what, |report| {
            report.resolve_installer.as_ref().is_some_and(&done)
        })
        .await;
    }

    async fn wait_phase(&self, phase: InstallerPhase) {
        self.wait_installer(&format!("{phase:?}"), |state| state.phase == phase)
            .await;
    }

    async fn wait_right_version(&self) {
        self.wait_report("the right version", |report| {
            !report.resolve_mismatch && report.resolve_installer.is_none()
        })
        .await;
    }
}

pub(super) fn required(builds: Vec<PackageBuild>) -> RequiredResolve {
    RequiredResolve {
        version: "21.1".to_owned(),
        builds,
        allow_downgrade: false,
    }
}

async fn gone(path: &Path) {
    for _ in 0..200 {
        if !path.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{} is still there", path.display());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resolve_is_installed_after_a_click_once_it_is_closed() {
    let (server, dir) = (Server::start().await, tempfile::tempdir().unwrap());
    let station = Station::new(Some("20.3.1"));
    station.open.store(true, Ordering::SeqCst);
    let agent = station.joined(&server, dir.path()).await;
    server.require(1, required(vec![server.zipped_installer()]));

    server.wait_phase(InstallerPhase::Ready).await;
    assert!(server.report().unwrap().resolve_mismatch);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(station.launches(), 0, "nobody clicked");

    agent.ask(&Request::InstallResolve).await;
    server.wait_phase(InstallerPhase::WaitingForResolve).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(station.launches(), 0, "Resolve is open");

    station.open.store(false, Ordering::SeqCst);
    server.wait_right_version().await;
    let launched = station.launched.lock().unwrap().clone();
    let args = server.zipped_installer().args;
    assert_eq!(launched, [(args, b"installer".to_vec())]);
    let state = dir.path().join("state");
    gone(&state.join("resolve")).await;
    gone(&state.join("resolve-installer.json")).await;
    agent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resolve_opened_during_the_preparation_is_waited_for() {
    let (server, dir) = (Server::start().await, tempfile::tempdir().unwrap());
    let station = Station::new(Some("20.3.1"));
    station.opens_late.store(true, Ordering::SeqCst);
    let agent = station.joined(&server, dir.path()).await;
    server.require(1, required(vec![server.zipped_installer()]));
    server.wait_phase(InstallerPhase::Ready).await;

    agent.ask(&Request::InstallResolve).await;
    let state = dir.path().join("state");
    let prepared = state
        .join("resolve")
        .join(&server.zipped_installer().file.unwrap().blake3)
        .join("prepared");
    for _ in 0..100 {
        if prepared.is_dir() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(prepared.is_dir());
    server.wait_phase(InstallerPhase::WaitingForResolve).await;
    gone(&state.join("resolve-installer.json")).await;
    assert_eq!(station.launches(), 0, "Resolve is open");

    // The click still counts.
    station.opens_late.store(false, Ordering::SeqCst);
    server.wait_right_version().await;
    assert_eq!(station.launches(), 1);
    agent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failure_waits_for_a_person_even_after_a_restart() {
    let (server, dir) = (Server::start().await, tempfile::tempdir().unwrap());
    let station = Station::new(None);
    station.outcome(|_| Err(InstallError::Installer(1603)));
    let agent = station.joined(&server, dir.path()).await;
    server.require(1, required(vec![server.zipped_installer()]));
    server.wait_phase(InstallerPhase::Ready).await;
    let early = agent.ask(&Request::ResolveInstaller).await;
    assert_eq!(error_code(&early), "installer_missing");

    agent.ask(&Request::InstallResolve).await;
    let failed = |state: &ResolveInstaller| {
        state.phase == InstallerPhase::Failed
            && (state.fault, state.number) == (Some(Fault::Installer), Some(1603))
            && state.by_hand
    };
    server.wait_installer("the failure", failed).await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(station.launches(), 1, "no loop");

    // Another manifest that asks for the same thing is no new chance.
    server.require(2, required(vec![server.zipped_installer()]));
    agent.stop().await;
    let agent = station.start(dir.path());
    agent.wait_connection(Connection::Connected).await;
    server
        .wait_report("the second manifest", |report| {
            report.manifest_version == Some(2) && report.resolve_installer.is_some()
        })
        .await;
    server.wait_installer("still failed", failed).await;
    assert_eq!(station.launches(), 1);

    let mut answer = agent.ask(&Request::ResolveInstaller).await;
    for _ in 0..50 {
        if error_code(&answer) != "installer_busy" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        answer = agent.ask(&Request::ResolveInstaller).await;
    }
    let Response::ResolveInstaller { path } = answer else {
        panic!("a path expected: {answer:?}");
    };
    assert_eq!(path.file_name().unwrap(), installer().1);
    assert_eq!(std::fs::read(&path).unwrap(), b"installer");

    // The person went through its windows. The window reads the status.
    *station.installed.lock().unwrap() = Some("21.1.2".to_owned());
    agent.ask(&Request::Status).await;
    server.wait_right_version().await;
    gone(&dir.path().join("state").join("resolve")).await;
    agent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_installation_cut_by_a_crash_is_not_started_again() {
    let (server, dir) = (Server::start().await, tempfile::tempdir().unwrap());
    let station = Station::new(Some("20.3"));
    station.outcome(|_| {
        std::thread::sleep(Duration::from_millis(600));
        Ok(0)
    });
    let agent = station.joined(&server, dir.path()).await;
    server.require(1, required(vec![server.zipped_installer()]));
    server.wait_phase(InstallerPhase::Ready).await;
    agent.ask(&Request::InstallResolve).await;
    for _ in 0..200 {
        if station.launches() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    agent.task.abort();
    let _ = agent.task.await;

    let other = tempfile::tempdir().unwrap();
    let moved = other.path().join("station");
    std::fs::create_dir(&moved).unwrap();
    // As after a restart of the computer: same state, another socket.
    // Windows refuses while the thread of the cut installer, which a real
    // crash would have ended too, still holds its file.
    let (from, to) = (dir.path().join("state"), moved.join("state"));
    for _ in 0..100 {
        if std::fs::rename(&from, &to).is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(to.is_dir(), "the state is still held");
    let agent = station.start(&moved);
    server
        .wait_installer("the interruption", |state| {
            state.phase == InstallerPhase::Failed && state.fault == Some(Fault::Interrupted)
        })
        .await;
    assert_eq!(station.launches(), 1);

    // The person tries again, and the installer asks for a restart.
    station.outcome(|installed| {
        *installed.lock().unwrap() = Some("21.1".to_owned());
        Ok(3010)
    });
    agent.ask(&Request::InstallResolve).await;
    server.wait_phase(InstallerPhase::RestartNeeded).await;
    assert_eq!(station.launches(), 2);
    agent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_newer_resolve_only_goes_back_if_the_admin_says_so() {
    let (server, dir) = (Server::start().await, tempfile::tempdir().unwrap());
    let station = Station::new(Some("22.0"));
    let agent = station.joined(&server, dir.path()).await;
    server.require(1, required(Vec::new()));
    server.wait_phase(InstallerPhase::NoInstaller).await;

    server.require(2, required(vec![server.zipped_installer()]));
    server.wait_phase(InstallerPhase::Newer).await;
    agent.ask(&Request::InstallResolve).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(station.launches(), 0);
    assert!(!dir.path().join("state").join("resolve").exists());

    let back = RequiredResolve {
        allow_downgrade: true,
        ..required(vec![server.zipped_installer()])
    };
    server.require(3, back);
    server.wait_phase(InstallerPhase::Ready).await;
    agent.ask(&Request::InstallResolve).await;
    server.wait_right_version().await;
    assert_eq!(station.launches(), 1);
    agent.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_download_carries_on_and_a_damaged_file_never_runs() {
    let (server, dir) = (Server::start().await, tempfile::tempdir().unwrap());
    let station = Station::new(Some("20.3"));
    // The agent empties this folder once, when it learns that the team asks
    // for nothing yet: what follows must come after that.
    let folder = dir.path().join("state").join("resolve");
    banc_platform::fs::ensure_private_dir(&dir.path().join("state")).unwrap();
    banc_platform::fs::create_protected_dir(&folder).unwrap();
    let agent = station.joined(&server, dir.path()).await;
    gone(&folder).await;
    let content: Vec<u8> = (0..300_000_u32).map(|n| (n % 251) as u8).collect();
    let file = server.store_file(installer().1, &content);
    let own = folder.join(&file.blake3);
    banc_platform::fs::create_protected_dir(&folder).unwrap();
    banc_platform::fs::create_protected_dir(&own).unwrap();
    // Cut after 200,000 bytes, one of which the disk changed since: only a
    // download that carries on can stumble on it.
    let mut start = content[..200_000].to_vec();
    start[7] ^= 1;
    std::fs::write(own.join("download.part"), start).unwrap();

    server.require(1, required(vec![build(file.clone())]));
    let mismatch = |state: &ResolveInstaller| {
        state.phase == InstallerPhase::Failed
            && state.fault == Some(Fault::HashMismatch)
            && !state.by_hand
    };
    server.wait_installer("a damaged download", mismatch).await;
    assert!(!own.join("download.part").exists());
    agent.ask(&Request::InstallResolve).await;
    server.wait_phase(InstallerPhase::Ready).await;
    assert_eq!(std::fs::read(own.join(&file.name)).unwrap(), content);

    // Someone changes the file after its check.
    std::fs::write(own.join(&file.name), b"evil").unwrap();
    agent.ask(&Request::InstallResolve).await;
    server.wait_installer("a changed file", mismatch).await;
    assert_eq!(station.launches(), 0);
    assert!(!own.join(&file.name).exists());

    // Dropped from the manifest: nothing stays.
    server.require(2, required(Vec::new()));
    server.wait_phase(InstallerPhase::NoInstaller).await;
    gone(&folder).await;
    agent.stop().await;
}
