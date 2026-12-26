//! Starts and stops the server's parts: HTTP API, iroh endpoint with the
//! control channel, relay.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;

use anyhow::Context;
use banc_proto::direct::{self, Host};
use banc_proto::enroll::ServerInfo;
use banc_proto::keys::{PublicKey, SecretKey};
use banc_proto::{control, packages as delivery};
use iroh::endpoint::{presets, IncomingAddr};
use iroh::protocol::{IncomingFilterOutcome, Router as IrohRouter};
use iroh::{Endpoint, RelayUrl};
use tokio::sync::watch;

use crate::auth;
use crate::backup::{self, Backups};
use crate::cache::{self, Cache, OffersProtocol, SourceProtocol};
use crate::config::Config;
use crate::control::ControlProtocol;
use crate::invite_page::InvitePage;
use crate::library::{self, Library};
use crate::packages::PackagesProtocol;
use crate::review::Review;
use crate::state::{AppState, Clock, SetupToken};
use crate::tunnel::TunnelProtocol;
use crate::{api, db, relay, renders, store, switchover, webhook};

const VERSION: &str = banc_proto::VERSION;
/// File where the first-admin token is written, in `data_dir`.
const SETUP_TOKEN_FILE: &str = "setup-token";

/// A started server.
pub struct Running {
    pub state: Arc<AppState>,
    pub http_addr: SocketAddr,
    pub endpoint_id: PublicKey,
    /// Local address of the relay, `None` when it is disabled.
    pub relay_addr: Option<SocketAddr>,
    http: tokio::task::JoinHandle<std::io::Result<()>>,
    http_stop: tokio::sync::oneshot::Sender<()>,
    iroh: IrohRouter,
    relay: Option<iroh_relay::server::Server>,
    library: tokio::task::JoinHandle<()>,
    renders: tokio::task::JoinHandle<()>,
    backups: tokio::task::JoinHandle<()>,
    switchover: tokio::task::JoinHandle<()>,
    cache: tokio::task::JoinHandle<()>,
    webhook: tokio::task::JoinHandle<()>,
    reached: tokio::task::JoinHandle<()>,
}

/// Starts everything. Listening addresses with port 0 get a free port,
/// for tests.
pub async fn start(config: &Config, clock: Clock) -> anyhow::Result<Running> {
    backup::restore::apply(config).context("restoring a backup")?;
    let database = config.database_path();
    let conn = db::open(&database)
        .with_context(|| format!("opening the database {}", database.display()))?;
    let secret = load_or_create_key(&config.server_key_path())?;
    let endpoint_id = secret.public();

    // The relay starts first: the endpoint connects to it.
    let relay_listener = if config.relay.enabled {
        Some(config.relay.listen)
    } else {
        None
    };

    // The configuration wins over an address learned earlier.
    let public_url = match &config.public_url {
        Some(url) => Some(url.clone()),
        None => store::public_url(&conn)?,
    };
    let relay_follows_public_url = config.relay.enabled && config.relay.url.is_none();
    let relay_url = config.relay_url().or_else(|| {
        relay_follows_public_url
            .then(|| public_url.clone())
            .flatten()
    });
    let server_info = ServerInfo {
        version: VERSION.to_owned(),
        endpoint_id,
        relay_url,
        direct_addrs: config.iroh.public_addrs.clone(),
    };
    let mut state = AppState::new(
        conn,
        clock,
        public_url,
        server_info,
        relay_follows_public_url,
        config.http.admin_ui.clone(),
        config.packages_dir(),
    )?;
    state.trusted_proxies = config.http.trusted_proxies.clone();
    state.invite_page = config.invite_page.clone().map(InvitePage::new);
    state.library = Library::new(&config.collaboration);
    let cache = Cache::open(config, &state.db()).context("opening the file cache")?;
    state.cache = cache;
    state
        .uploads
        .clean()
        .context("cleaning the package store")?;
    state.backups = Backups::new(config);
    let hosts =
        direct::setting(&config.iroh.address_discovery).context("iroh.address_discovery")?;
    state.discovery_hosts = hosts.iter().map(Host::to_string).collect();
    let hosts_for_browsers = direct::for_browsers(
        &config.iroh.address_discovery,
        &config.review.address_discovery,
    );
    state.browser_hosts = (hosts_for_browsers
        .context("review.address_discovery")?
        .iter())
    .map(Host::to_string)
    .collect();
    state.review = Review::new(&secret.to_bytes());
    let state = Arc::new(state);
    prepare_setup(&state, &config.data_dir)?;

    let relay = match relay_listener {
        Some(listen) => Some(
            relay::spawn(listen, state.clone(), endpoint_id)
                .await
                .context("starting the relay")?,
        ),
        None => None,
    };
    let relay_addr = relay.as_ref().and_then(|relay| relay.http_addr());
    if let Some(addr) = relay_addr {
        // Set once, on a state nobody else holds yet.
        let _ = state.relay_addr.set(addr);
    }

    // The server reaches its own relay locally; agents use the public URL.
    // Both lead to the same relay process.
    let own_relay = relay_addr
        .map(|addr| RelayUrl::from_str(&local_relay_url(addr)).context("local relay address"))
        .transpose()?;
    let discovery = state.connections.discovery.clone();
    if let Some(relay) = &own_relay {
        discovery.set_relay(relay.clone());
    }
    let endpoint = discovery
        .configure(Endpoint::builder(presets::Minimal))
        .secret_key(secret)
        .alpns(vec![control::ALPN.to_vec(), delivery::ALPN.to_vec()])
        .clear_ip_transports()
        .bind_addr(config.iroh.listen)
        .context("iroh address")?
        .bind()
        .await
        .context("starting the iroh endpoint")?;
    discovery.set_hosts(hosts);
    let links = state.connections.links.clone();
    let reached = tokio::spawn({
        let endpoint = endpoint.clone();
        // A machine that needs a direct path is behind each link.
        let (_busy, always) = watch::channel(true);
        async move { discovery.keep(&endpoint, &links, always).await }
    });
    state.depots.connect(&endpoint, own_relay);
    let admitted = state.connections.discovery.clone();
    let mut protocols = IrohRouter::builder(endpoint)
        .incoming_filter(Arc::new(move |incoming| {
            let from = match incoming.remote_addr() {
                IncomingAddr::Relay { endpoint_id, .. } => Some(endpoint_id),
                _ => None,
            };
            if admitted.admits(from) {
                IncomingFilterOutcome::Accept
            } else {
                IncomingFilterOutcome::Ignore
            }
        }))
        .accept(control::ALPN, ControlProtocol::new(state.clone()))
        .accept(delivery::ALPN, PackagesProtocol::new(state.clone()));
    if state.library.is_some() {
        let tunnel = TunnelProtocol::new(state.clone());
        protocols = protocols
            .accept(banc_tunnel::ALPN, tunnel.clone())
            .accept(banc_tunnel::ALPN_OWN_ADDRESS, tunnel);
    }
    if state.cache.is_some() {
        protocols = protocols
            .accept(banc_proto::cache::ALPN, OffersProtocol::new(state.clone()))
            .accept(
                banc_blobs::transfer::ALPN,
                SourceProtocol::new(state.clone()),
            );
    }
    let iroh = protocols.spawn();
    let library = tokio::spawn(library::wait(state.clone()));
    let renders = tokio::spawn(renders::watch(state.clone()));
    let backups = tokio::spawn(backup::run(state.clone()));
    let switchover = tokio::spawn(switchover::run(state.clone()));
    let cache = tokio::spawn(cache::watch(state.clone()));
    let webhook = tokio::spawn(webhook::run(state.clone()));

    let listener = tokio::net::TcpListener::bind(config.http.listen)
        .await
        .with_context(|| format!("listening on {}", config.http.listen))?;
    let http_addr = listener.local_addr()?;
    let (http_stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let app = api::router(state.clone()).into_make_service_with_connect_info::<SocketAddr>();
    let http = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
    });

    tracing::info!(name: "listening",
        http = %http_addr,
        iroh = ?iroh.endpoint().bound_sockets(),
        relay = ?relay_addr,
        endpoint_id = %endpoint_id,
        "server listening"
    );
    Ok(Running {
        state,
        http_addr,
        endpoint_id,
        relay_addr,
        http,
        http_stop,
        iroh,
        relay,
        library,
        renders,
        backups,
        switchover,
        cache,
        webhook,
        reached,
    })
}

impl Running {
    /// Addresses of the iroh endpoint, for tests that connect directly.
    pub fn iroh_addrs(&self) -> Vec<SocketAddr> {
        self.iroh.endpoint().bound_sockets()
    }

    pub async fn shutdown(self) -> anyhow::Result<()> {
        let _ = self.http_stop.send(());
        self.library.abort();
        self.renders.abort();
        self.backups.abort();
        self.switchover.abort();
        self.cache.abort();
        self.webhook.abort();
        self.reached.abort();
        self.state.connections.close_all();
        self.iroh
            .shutdown()
            .await
            .map_err(|e| anyhow::anyhow!("stopping the iroh endpoint: {e}"))?;
        if let Some(relay) = self.relay {
            relay
                .shutdown()
                .await
                .map_err(|e| anyhow::anyhow!("stopping the relay: {e}"))?;
        }
        self.http
            .await
            .context("HTTP task")?
            .context("HTTP server")?;
        Ok(())
    }
}

/// Where the server reaches its own relay. A relay listening on every
/// interface, as in a container, is reached over the loopback.
fn local_relay_url(addr: SocketAddr) -> String {
    let ip = match addr.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    format!("http://{}", SocketAddr::new(ip, addr.port()))
}

/// The server's iroh key, created at the first start. The VPS has no
/// keychain: the key lives in a file readable by the server's account only.
fn load_or_create_key(path: &Path) -> anyhow::Result<SecretKey> {
    match std::fs::read_to_string(path) {
        Ok(text) => SecretKey::from_str(text.trim())
            .map_err(|e| anyhow::anyhow!("server key {} unreadable: {e}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let bytes: [u8; 32] = auth::random_bytes()?;
            let key = SecretKey::from_bytes(&bytes);
            let text = data_encoding::HEXLOWER.encode(&key.to_bytes());
            banc_platform::fs::write_private(path, text.as_bytes())
                .with_context(|| format!("writing the server key {}", path.display()))?;
            tracing::info!(name: "server_key_created", file = %path.display(), "server key created");
            Ok(key)
        }
        Err(error) => {
            Err(error).with_context(|| format!("reading the server key {}", path.display()))
        }
    }
}

/// Without an admin, writes a one-time token for creating the first one.
/// The token goes to a file readable by the server's account only, never
/// to the logs.
fn prepare_setup(state: &AppState, data_dir: &Path) -> anyhow::Result<()> {
    if store::admin_count(&state.db())? > 0 {
        return Ok(());
    }
    let bytes: [u8; 24] = auth::random_bytes()?;
    let token = data_encoding::BASE32_NOPAD
        .encode(&bytes)
        .to_ascii_lowercase();
    let file = data_dir.join(SETUP_TOKEN_FILE);
    banc_platform::fs::write_private(&file, format!("{token}\n").as_bytes())
        .with_context(|| format!("writing {}", file.display()))?;
    *state.setup() = Some(SetupToken {
        hash: auth::token_hash(token.as_bytes()),
        file: Some(file.clone()),
    });
    tracing::warn!(name: "setup_required",
        file = %file.display(),
        url = state.public_url().as_deref().unwrap_or("not known yet"),
        "no admin yet: open the web admin and enter the token from this file"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_relay_address() {
        for (listen, url) in [
            ("127.0.0.1:3340", "http://127.0.0.1:3340"),
            ("0.0.0.0:3340", "http://127.0.0.1:3340"),
            ("[::]:3340", "http://[::1]:3340"),
            ("10.0.0.2:3340", "http://10.0.0.2:3340"),
        ] {
            assert_eq!(local_relay_url(listen.parse().unwrap()), url, "{listen}");
        }
    }
}
