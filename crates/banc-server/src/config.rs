//! Server configuration, read from a TOML file.
//!
//! The commented example is in `packaging/server/banc-server.toml`.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use banc_proto::invite::normalize_server;

use crate::client_address::Network;

use serde::Deserialize;

/// Name of the SQLite file in `data_dir`.
const DATABASE_FILE: &str = "banc.sqlite";
/// Folder of the package files in `data_dir`.
const PACKAGES_DIR: &str = "packages";
/// Folder of the file cache in `data_dir`.
const CACHE_DIR: &str = "cache";
/// Name of the server's iroh key in `data_dir`.
const SERVER_KEY_FILE: &str = "server.key";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Server data folder (SQLite database, server key, packages, file
    /// cache).
    pub data_dir: PathBuf,
    /// Address at which workstations and admins reach the server, written
    /// into invitation links. `https://`, or `http://localhost` in
    /// development. When absent, the server learns it from the request that
    /// creates the first admin.
    #[serde(default)]
    pub public_url: Option<String>,
    /// Page that helps a person install Banc and join. An invitation links to
    /// it as long as it answers. When absent, invitations are `banc://` links,
    /// which do nothing on a computer without Banc.
    #[serde(default)]
    pub invite_page: Option<String>,
    #[serde(default)]
    pub http: HttpConfig,
    #[serde(default)]
    pub iroh: IrohConfig,
    #[serde(default)]
    pub relay: RelayConfig,
    #[serde(default)]
    pub review: ReviewConfig,
    #[serde(default)]
    pub collaboration: CollaborationConfig,
    #[serde(default)]
    pub cache: CacheConfig,
    #[serde(default)]
    pub logs: LogsConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HttpConfig {
    /// API and web admin. TLS is terminated in front of the server.
    pub listen: SocketAddr,
    /// Folder of the built web admin (`ui/dist`). When absent, the server
    /// only serves the API.
    pub admin_ui: Option<PathBuf>,
    /// Proxies in front of the server, as addresses or networks. Only their
    /// `X-Forwarded-For` header is believed.
    pub trusted_proxies: Vec<Network>,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            listen: SocketAddr::from(([127, 0, 0, 1], 8080)),
            admin_ui: None,
            trusted_proxies: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct IrohConfig {
    /// UDP address of the server's iroh endpoint.
    pub listen: SocketAddr,
    /// Public addresses of that endpoint, given to agents so that they can
    /// try a direct connection before the relay. Empty: relay only.
    pub public_addrs: Vec<SocketAddr>,
    /// The services that tell a machine its public address, for the server
    /// and the whole team: empty for the default ones, "off" for none, or
    /// names separated by commas. See [`banc_proto::direct`].
    pub address_discovery: String,
}

impl Default for IrohConfig {
    fn default() -> Self {
        Self {
            listen: SocketAddr::from(([0, 0, 0, 0], 443)),
            public_addrs: Vec::new(),
            address_discovery: String::new(),
        }
    }
}

/// The links to watch an export in a browser.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ReviewConfig {
    /// The services that tell a browser and a depot their public address
    /// (STUN), for a video that does not go through the server: empty for two
    /// public ones, "off" for none, or names separated by commas. With
    /// another `iroh.address_discovery` than the default, empty is "off". See
    /// [`banc_proto::direct::for_browsers`].
    pub address_discovery: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RelayConfig {
    /// Runs the team's iroh relay in the server process.
    pub enabled: bool,
    /// HTTP address of the relay. TLS is terminated in front of it.
    pub listen: SocketAddr,
    /// Public URL of the relay. Default: `public_url`.
    pub url: Option<String>,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            listen: SocketAddr::from(([127, 0, 0, 1], 3340)),
            url: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CollaborationConfig {
    /// The PostgreSQL of the shared library, `host:port`, as this server
    /// reaches it. The only place the workstations' tunnels lead to. When
    /// absent, there is no tunnel.
    pub postgres: Option<String>,
    /// Socket file of the relay that runs beside the database and gives each
    /// machine its own address there (`banc_tunnel::relay`). While it does
    /// not exist, or without this key, the machines reach the database at
    /// `postgres`, all from the address of this server: one person at a time
    /// in a project.
    pub relay: Option<PathBuf>,
    /// File that holds the password of the library, written by the database's
    /// container. The library is offered to the workstations once this file
    /// exists, even if that is after the server started. When absent, the
    /// library is offered at once, and its password is not handed out.
    pub password_file: Option<PathBuf>,
    /// Folder where the database's container leaves its backups. The latest
    /// goes into the backup of the server. Needs `password_file`, which says
    /// whether the library is turned on.
    pub backups_dir: Option<PathBuf>,
    /// File this server writes to ask the database's container for a backup
    /// at once, before a change of the version of Resolve. Without it, the
    /// change waits for the hourly backup. Needs `backups_dir`.
    pub dump_request: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CacheConfig {
    /// Space for the proxies and media that wait for the depot, in GB (10^9
    /// bytes). 0: no cache.
    pub quota_gb: u32,
    /// A file nobody asked for during this many days leaves, once the depot
    /// has it.
    pub expire_days: u32,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            quota_gb: 0,
            expire_days: 30,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LogsConfig {
    /// Log folder. When absent: the usual location for the OS.
    pub dir: Option<PathBuf>,
    pub level: LogLevel,
    /// Number of days of logs kept.
    pub keep_days: u16,
}

impl Default for LogsConfig {
    fn default() -> Self {
        Self {
            dir: None,
            level: LogLevel::Info,
            keep_days: 30,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl From<LogLevel> for tracing::Level {
    fn from(level: LogLevel) -> Self {
        match level {
            LogLevel::Error => Self::ERROR,
            LogLevel::Warn => Self::WARN,
            LogLevel::Info => Self::INFO,
            LogLevel::Debug => Self::DEBUG,
            LogLevel::Trace => Self::TRACE,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read the configuration {path}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("unreadable configuration: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("configuration refused: {0}")]
    Invalid(&'static str),
}

impl Config {
    /// Reads and checks the file. Relative paths start from the configuration
    /// file's folder.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        let base = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        Self::parse(&text, base)
    }

    /// Checks a TOML text. `base` is the starting point for relative paths.
    pub fn parse(text: &str, base: &Path) -> Result<Self, ConfigError> {
        let mut config: Self = toml::from_str(text)?;
        if config.data_dir.as_os_str().is_empty() {
            return Err(ConfigError::Invalid("data_dir is empty"));
        }
        if config.logs.keep_days == 0 {
            return Err(ConfigError::Invalid("logs.keep_days must be at least 1"));
        }
        if config.cache.expire_days == 0 {
            return Err(ConfigError::Invalid("cache.expire_days must be at least 1"));
        }
        if matches!(&config.logs.dir, Some(dir) if dir.as_os_str().is_empty()) {
            return Err(ConfigError::Invalid("logs.dir is empty"));
        }
        config.public_url = config
            .public_url
            .as_deref()
            .map(normalize_server)
            .transpose()
            .map_err(|_| ConfigError::Invalid("public_url must be an https:// address"))?;
        config.invite_page = config
            .invite_page
            .as_deref()
            .map(page_address)
            .transpose()?;
        if let Some(url) = &config.relay.url {
            let url = normalize_server(url)
                .map_err(|_| ConfigError::Invalid("relay.url must be an https:// address"))?;
            config.relay.url = Some(url);
        }
        if matches!(&config.http.admin_ui, Some(dir) if dir.as_os_str().is_empty()) {
            return Err(ConfigError::Invalid("http.admin_ui is empty"));
        }
        if matches!(&config.collaboration.postgres, Some(address) if !is_host_port(address)) {
            return Err(ConfigError::Invalid(
                "collaboration.postgres must be host:port",
            ));
        }
        if let Some(socket) = &config.collaboration.relay {
            if config.collaboration.postgres.is_none() || socket.as_os_str().is_empty() {
                return Err(ConfigError::Invalid(
                    "collaboration.relay needs a path, and collaboration.postgres",
                ));
            }
            config.collaboration.relay = Some(base.join(socket));
        }
        if let Some(file) = &config.collaboration.password_file {
            if config.collaboration.postgres.is_none() || file.as_os_str().is_empty() {
                return Err(ConfigError::Invalid(
                    "collaboration.password_file needs a path, and collaboration.postgres",
                ));
            }
            config.collaboration.password_file = Some(base.join(file));
        }
        if let Some(dir) = &config.collaboration.backups_dir {
            if config.collaboration.password_file.is_none() || dir.as_os_str().is_empty() {
                return Err(ConfigError::Invalid(
                    "collaboration.backups_dir needs a path, and collaboration.password_file",
                ));
            }
            config.collaboration.backups_dir = Some(base.join(dir));
        }
        if let Some(file) = &config.collaboration.dump_request {
            if config.collaboration.backups_dir.is_none() || file.as_os_str().is_empty() {
                return Err(ConfigError::Invalid(
                    "collaboration.dump_request needs a path, and collaboration.backups_dir",
                ));
            }
            config.collaboration.dump_request = Some(base.join(file));
        }
        config.data_dir = base.join(&config.data_dir);
        config.logs.dir = config.logs.dir.map(|dir| base.join(dir));
        config.http.admin_ui = config.http.admin_ui.map(|dir| base.join(dir));
        Ok(config)
    }

    pub fn database_path(&self) -> PathBuf {
        self.data_dir.join(DATABASE_FILE)
    }

    /// Where the content of the package files is kept.
    pub fn packages_dir(&self) -> PathBuf {
        self.data_dir.join(PACKAGES_DIR)
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.data_dir.join(CACHE_DIR)
    }

    pub fn server_key_path(&self) -> PathBuf {
        self.data_dir.join(SERVER_KEY_FILE)
    }

    /// Public URL of the relay, `None` when it is disabled or when the
    /// public address is not known yet.
    pub fn relay_url(&self) -> Option<String> {
        if !self.relay.enabled {
            return None;
        }
        self.relay.url.clone().or_else(|| self.public_url.clone())
    }
}

/// The address of the page, with the slash at its end that its host would
/// otherwise add with a redirect.
fn page_address(url: &str) -> Result<String, ConfigError> {
    normalize_server(url)
        .map(|url| format!("{url}/"))
        .map_err(|_| ConfigError::Invalid("invite_page must be an https:// address"))
}

/// `localhost:5432`, `10.0.0.2:5432`, `[::1]:5432`. The name itself is only
/// looked up when a tunnel opens: the database may start after the server.
fn is_host_port(text: &str) -> bool {
    if let Ok(address) = text.parse::<SocketAddr>() {
        return address.port() != 0;
    }
    let Some((host, port)) = text.rsplit_once(':') else {
        return false;
    };
    let named = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    named && port.parse::<u16>().is_ok_and(|port| port != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str =
        "data_dir = \"/var/lib/banc\"\npublic_url = \"https://banc.example.com\"\n";

    fn parse(text: &str) -> Result<Config, ConfigError> {
        Config::parse(text, Path::new("/etc/banc"))
    }

    #[test]
    fn minimal_config() {
        let config = parse(MINIMAL).unwrap();
        assert_eq!(config.data_dir, PathBuf::from("/var/lib/banc"));
        assert_eq!(
            config.public_url.as_deref(),
            Some("https://banc.example.com")
        );
        assert_eq!(config.logs, LogsConfig::default());
        assert_eq!(config.http, HttpConfig::default());
        assert_eq!(config.iroh, IrohConfig::default());
        assert_eq!(config.relay, RelayConfig::default());
        assert_eq!(
            config.database_path(),
            PathBuf::from("/var/lib/banc/banc.sqlite")
        );
        assert_eq!(
            config.server_key_path(),
            PathBuf::from("/var/lib/banc/server.key")
        );
        assert_eq!(
            config.relay_url().as_deref(),
            Some("https://banc.example.com")
        );
    }

    #[test]
    fn page_of_the_invitations() {
        assert_eq!(parse(MINIMAL).unwrap().invite_page, None);
        let with = |page: &str| parse(&format!("{MINIMAL}invite_page = \"{page}\"\n"));
        for page in [
            "https://example.github.io/Banc",
            "https://example.github.io/Banc/",
        ] {
            let page = with(page).unwrap().invite_page;
            assert_eq!(page.as_deref(), Some("https://example.github.io/Banc/"));
        }
        for page in [
            "",
            "example.github.io",
            "http://example.com/",
            "https://a/#b",
        ] {
            assert!(with(page).is_err(), "{page}");
        }
    }

    #[test]
    fn network_sections() {
        let config = parse(&format!(
            r#"{MINIMAL}
            [http]
            listen = "0.0.0.0:9000"
            admin_ui = "admin"
            trusted_proxies = ["172.16.0.0/12", "10.0.0.2"]

            [iroh]
            listen = "0.0.0.0:7842"
            public_addrs = ["203.0.113.5:7842"]

            [relay]
            listen = "127.0.0.1:3341"
            url = "https://relay.example.com/"
            "#
        ))
        .unwrap();
        assert_eq!(config.http.listen, "0.0.0.0:9000".parse().unwrap());
        assert_eq!(config.http.admin_ui, Some(PathBuf::from("/etc/banc/admin")));
        assert_eq!(config.http.trusted_proxies.len(), 2);
        let open = format!("{MINIMAL}[http]\ntrusted_proxies = [\"0.0.0.0/0\"]\n");
        assert!(parse(&open).is_err());
        assert_eq!(
            config.iroh.public_addrs,
            ["203.0.113.5:7842".parse().unwrap()]
        );
        assert_eq!(
            config.relay_url().as_deref(),
            Some("https://relay.example.com")
        );

        let disabled = parse(&format!("{MINIMAL}\n[relay]\nenabled = false")).unwrap();
        assert_eq!(disabled.relay_url(), None);
    }

    #[test]
    fn collaboration_database() {
        assert_eq!(parse(MINIMAL).unwrap().collaboration.postgres, None);
        let with = |address: &str| {
            parse(&format!(
                "{MINIMAL}\n[collaboration]\npostgres = \"{address}\""
            ))
        };
        for good in [
            "127.0.0.1:5432",
            "postgres:5432",
            "banc_db.internal:6543",
            "[::1]:5432",
        ] {
            let config = with(good).unwrap();
            assert_eq!(config.collaboration.postgres.as_deref(), Some(good));
        }
        for bad in [
            "",
            "postgres",
            ":5432",
            "postgres:",
            "postgres:0",
            "postgres:99999",
            "::1:5432",
            "postgres://banc:secret@postgres:5432",
        ] {
            assert!(matches!(with(bad), Err(ConfigError::Invalid(_))), "{bad}");
        }
        let config = with("db:5432\"\npassword_file = \"secret/password").unwrap();
        assert_eq!(
            config.collaboration.password_file,
            Some(PathBuf::from("/etc/banc/secret/password"))
        );
        let config = with(
            "db:5432\"\npassword_file = \"/p\"\nbackups_dir = \"b\"\ndump_request = \"asked/now",
        )
        .unwrap();
        assert_eq!(
            config.collaboration.dump_request,
            Some(PathBuf::from("/etc/banc/asked/now"))
        );
        for bad in [
            "password_file = \"/p\"",
            "relay = \"/r\"",
            "postgres = \"db:5432\"\nrelay = \"\"",
            "postgres = \"db:5432\"\npassword_file = \"\"",
            "postgres = \"db:5432\"\npassword_file = \"/p\"\ndump_request = \"/r\"",
            "postgres = \"db:5432\"\npassword_file = \"/p\"\nbackups_dir = \"/b\"\ndump_request = \"\"",
        ] {
            let config = parse(&format!("{MINIMAL}\n[collaboration]\n{bad}"));
            assert!(matches!(config, Err(ConfigError::Invalid(_))), "{bad}");
        }
    }

    #[test]
    fn public_url_checked() {
        let with_url = |url: &str| parse(&format!("data_dir = \"/d\"\npublic_url = \"{url}\""));
        assert!(matches!(
            with_url("banc.example.com"),
            Err(ConfigError::Invalid(_))
        ));
        assert!(matches!(
            with_url("http://banc.example.com"),
            Err(ConfigError::Invalid(_))
        ));
        assert_eq!(
            with_url("http://localhost:8080/")
                .unwrap()
                .public_url
                .as_deref(),
            Some("http://localhost:8080")
        );
        let learned = parse("data_dir = \"/d\"").unwrap();
        assert_eq!(learned.public_url, None);
        assert_eq!(learned.relay_url(), None);
        let bad_relay = format!("{MINIMAL}\n[relay]\nurl = \"ftp://x\"");
        assert!(matches!(parse(&bad_relay), Err(ConfigError::Invalid(_))));
    }

    #[test]
    fn full_config() {
        let config = parse(
            r#"
            data_dir = "/var/lib/banc"
            public_url = "https://banc.example.com"

            [logs]
            dir = "/var/log/banc"
            level = "debug"
            keep_days = 7
            "#,
        )
        .unwrap();
        assert_eq!(config.logs.dir, Some(PathBuf::from("/var/log/banc")));
        assert_eq!(config.logs.level, LogLevel::Debug);
        assert_eq!(config.logs.keep_days, 7);
    }

    #[test]
    fn relative_paths_from_the_file_folder() {
        let config = parse(
            "data_dir = \"data\"\npublic_url = \"https://b.example\"\n[logs]\ndir = \"logs\"",
        )
        .unwrap();
        assert_eq!(config.data_dir, PathBuf::from("/etc/banc/data"));
        assert_eq!(config.logs.dir, Some(PathBuf::from("/etc/banc/logs")));
    }

    #[test]
    fn unknown_key_refused() {
        let err =
            parse("data_dir = \"/d\"\npublic_url = \"https://b.example\"\nport = 443").unwrap_err();
        assert!(matches!(err, ConfigError::Parse(_)), "{err:?}");
        let err =
            parse("data_dir = \"/d\"\npublic_url = \"https://b.example\"\n[logs]\nlvl = \"info\"")
                .unwrap_err();
        assert!(matches!(err, ConfigError::Parse(_)), "{err:?}");
    }

    #[test]
    fn data_dir_required() {
        assert!(matches!(parse(""), Err(ConfigError::Parse(_))));
        assert!(matches!(
            parse("data_dir = \"\"\npublic_url = \"https://b.example\"\n"),
            Err(ConfigError::Invalid(_))
        ));
    }

    #[test]
    fn log_values_checked() {
        let invalid = |logs: &str| {
            parse(&format!(
                "data_dir = \"/d\"\npublic_url = \"https://b.example\"\n[logs]\n{logs}"
            ))
        };
        assert!(matches!(
            invalid("keep_days = 0"),
            Err(ConfigError::Invalid(_))
        ));
        assert!(matches!(
            invalid(r#"dir = """#),
            Err(ConfigError::Invalid(_))
        ));
        assert!(matches!(
            invalid(r#"level = "chatty""#),
            Err(ConfigError::Parse(_))
        ));
    }

    #[test]
    fn no_cache_without_a_quota() {
        let base = "data_dir = \"/d\"\n";
        assert_eq!(parse(base).unwrap().cache.quota_gb, 0);
        let cache = parse(&format!("{base}[cache]\nquota_gb = 40"))
            .unwrap()
            .cache;
        assert_eq!((cache.quota_gb, cache.expire_days), (40, 30));
        let never = parse(&format!("{base}[cache]\nquota_gb = 40\nexpire_days = 0"));
        assert!(matches!(never, Err(ConfigError::Invalid(_))));
    }

    #[test]
    fn log_levels() {
        let level = |name: &str| {
            let text = format!(
                "data_dir = \"/d\"\npublic_url = \"https://b.example\"\n[logs]\nlevel = \"{name}\""
            );
            tracing::Level::from(parse(&text).unwrap().logs.level)
        };
        assert_eq!(level("error"), tracing::Level::ERROR);
        assert_eq!(level("warn"), tracing::Level::WARN);
        assert_eq!(level("info"), tracing::Level::INFO);
        assert_eq!(level("debug"), tracing::Level::DEBUG);
        assert_eq!(level("trace"), tracing::Level::TRACE);
    }

    #[test]
    fn missing_file() {
        let err = Config::load(Path::new("/missing/path/banc-server.toml")).unwrap_err();
        assert!(matches!(err, ConfigError::Read { .. }), "{err:?}");
    }

    #[test]
    fn repository_examples_are_valid() {
        let packaged = include_str!("../../../packaging/server/banc-server.toml");
        parse(packaged).unwrap();
        let dev = include_str!("../../../dev/server.toml");
        parse(dev).unwrap();
    }
}
