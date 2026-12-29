//! State shared by the HTTP API, the control channel and the relay.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock};

use banc_proto::enroll::ServerInfo;
use rusqlite::{Connection, OpenFlags};
use tokio::sync::watch;

use crate::auth::AuthError;
use crate::backup::Backups;
use crate::cache::Cache;
use crate::client_address::Network;
use crate::collaborators::Board as Collaborators;
use crate::control::Registry;
use crate::depots::Depots;
use crate::invite_page::InvitePage;
use crate::library::Library;
use crate::presence::Present;
use crate::renders::Board;
use crate::review::Review;
use crate::switchover::Switchover;
use crate::throttle::Throttle;
use crate::webhook::Webhook;

/// Current time in Unix seconds. Replaced in tests.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub fn system_clock() -> Clock {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| {
                i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
            })
    })
}

pub struct AppState {
    db: Mutex<Connection>,
    long_read: Mutex<()>,
    clock: Clock,
    /// Base URL written into invitation links, and how agents reach the
    /// server over iroh.
    public: RwLock<Public>,
    /// The relay is served at the public address.
    relay_follows_public_url: bool,
    /// One-time token that allows creating the first admin, `None` once an
    /// admin exists.
    pub setup: Mutex<Option<SetupToken>>,
    /// Open control connections.
    pub connections: Registry,
    /// Named in the welcome, see [`banc_proto::direct`].
    pub discovery_hosts: Vec<String>,
    /// Told to a browser and to the depot of its video, for a direct link
    /// between them. Empty: every video goes through the server.
    pub browser_hosts: Vec<String>,
    /// Who has which project open in Resolve.
    pub present: Present,
    /// Who can reach whose Resolve.
    pub collaborators: Collaborators,
    /// Who offers to render, and who is at it.
    pub renders: Board,
    pub backups: Backups,
    /// The change of the version of Resolve.
    pub switchover: Switchover,
    /// Where the news of the team also go.
    pub webhook: Webhook,
    /// Built web admin, served on every path outside the API.
    pub admin_ui: Option<PathBuf>,
    /// Local address of the relay, once it has started.
    pub relay_addr: OnceLock<SocketAddr>,
    /// Where the content of the package files is kept.
    pub packages_dir: PathBuf,
    /// Package files on their way.
    pub uploads: crate::uploads::Uploads,
    pub depots: Depots,
    /// Who watches an export through a link.
    pub review: Review,
    /// The files that wait for the depot. Without a quota there is none.
    pub cache: Option<Cache>,
    /// The shared library. Without it there is no tunnel.
    pub library: Option<Library>,
    /// Version of the latest manifest: connected agents follow it.
    pub manifest_version: watch::Sender<u64>,
    /// The page an invitation links to, if there is one.
    pub invite_page: Option<InvitePage>,
    /// Failed admin sign-ins.
    pub throttle: Throttle,
    /// Proxies whose `X-Forwarded-For` is believed.
    pub trusted_proxies: Vec<Network>,
}

struct Public {
    url: Option<String>,
    info: ServerInfo,
}

/// The first-admin token and the file it was written to.
pub struct SetupToken {
    pub hash: [u8; 32],
    pub file: Option<PathBuf>,
}

impl AppState {
    pub fn new(
        db: Connection,
        clock: Clock,
        public_url: Option<String>,
        server_info: ServerInfo,
        relay_follows_public_url: bool,
        admin_ui: Option<PathBuf>,
        packages_dir: PathBuf,
    ) -> Result<Self, AuthError> {
        let latest = crate::store::latest_manifest(&db)
            .ok()
            .flatten()
            .map_or(0, |manifest| manifest.version);
        let started = clock();
        Ok(Self {
            db: Mutex::new(db),
            long_read: Mutex::new(()),
            clock,
            public: RwLock::new(Public {
                url: public_url,
                info: server_info,
            }),
            relay_follows_public_url,
            setup: Mutex::new(None),
            connections: Registry::new(),
            discovery_hosts: Vec::new(),
            browser_hosts: Vec::new(),
            present: Present::default(),
            collaborators: Collaborators::default(),
            renders: Board::default(),
            backups: Backups::default(),
            switchover: Switchover::new(started),
            webhook: Webhook::default(),
            admin_ui,
            relay_addr: OnceLock::new(),
            uploads: crate::uploads::Uploads::new(packages_dir.clone()),
            packages_dir,
            depots: Depots::default(),
            review: Review::new(&crate::auth::random_bytes()?),
            cache: None,
            library: None,
            manifest_version: watch::Sender::new(latest),
            invite_page: None,
            throttle: Throttle::new()?,
            trusted_proxies: Vec::new(),
        })
    }

    /// The machines in the shared library, or in one of its projects a
    /// moment ago.
    pub(crate) fn in_library(&self, now: i64) -> Vec<i64> {
        let mut machines = self.collaborators.inside();
        machines.extend(self.present.machines(now));
        machines
    }

    /// The server's public address, `None` until it is known.
    pub fn public_url(&self) -> Option<String> {
        self.public
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .url
            .clone()
    }

    pub fn server_info(&self) -> ServerInfo {
        self.public
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .info
            .clone()
    }

    /// Starts using a public address learned while running.
    pub fn adopt_public_url(&self, url: String) {
        let mut public = self
            .public
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.relay_follows_public_url {
            public.info.relay_url = Some(url.clone());
        }
        public.url = Some(url);
    }

    pub fn now(&self) -> i64 {
        (self.clock)()
    }

    /// The database. A thread that panicked while holding it leaves SQLite
    /// in a consistent state (transactions roll back on drop), so the lock
    /// is taken back.
    pub fn db(&self) -> MutexGuard<'_, Connection> {
        self.db
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// For a read that takes long: through a connection of its own, so that
    /// nobody waits for it, and one at a time. Blocks.
    pub fn read_apart<T>(
        &self,
        work: impl FnOnce(&Connection) -> crate::store::Result<T>,
    ) -> crate::store::Result<T> {
        let _turn = self
            .long_read
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let file = self
            .db()
            .path()
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        let Some(file) = file else {
            // A database in memory, in tests.
            return work(&self.db());
        };
        let own = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        own.busy_timeout(std::time::Duration::from_secs(5))?;
        work(&own)
    }

    pub fn setup(&self) -> MutexGuard<'_, Option<SetupToken>> {
        self.setup
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
