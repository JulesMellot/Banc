//! The programs of `dev/direct-links.sh`: a server with its relay, two
//! services that tell an address, and workstations behind routers. The links
//! are those of the product (`Discovery`, `Links`), and carry a tunnel as the
//! one of the shared library does.
//!
//! Development tool, not shipped.

use std::io::Write;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use banc_link::{Discovery, Links};
use banc_proto::direct::Outside;
use iroh::dns::{BoxIter, DnsError, DnsResolver, Resolver, TxtRecordData};
use iroh::endpoint::{presets, Connection};
use iroh::tls::CaTlsConfig;
use iroh::{Endpoint, EndpointAddr, RelayUrl, SecretKey};
use iroh_relay::server as relay;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio_rustls::rustls;

/// The two services, and the addresses that the script gives them.
const SERVICES: [(&str, Ipv4Addr); 2] = [
    ("one.example", Ipv4Addr::new(203, 0, 113, 53)),
    ("two.example", Ipv4Addr::new(203, 0, 113, 54)),
];
/// The proxy in front of the server: the only way in.
const PUBLIC_RELAY: &str = "http://203.0.113.20";
const ECHO: &str = "127.0.0.1:5432";
const SERVER: u8 = 1;
/// Stands for the services of the server, which are told of each call.
const CALLS: &[u8] = b"example/calls";
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Use {
    Library,
    Other,
}

/// How long the rate is measured.
const RATE: Duration = Duration::from_secs(4);

type Answer<T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<BoxIter<T>, DnsError>> + Send>>;

#[derive(Debug)]
struct Names;

impl Resolver for Names {
    fn lookup_ipv4(&self, host: String) -> Answer<Ipv4Addr> {
        let host = host.trim_end_matches('.');
        let found = SERVICES.iter().find(|(name, _)| *name == host);
        let found = found.map(|(_, ip)| *ip);
        Box::pin(async move { Ok(Box::new(found.into_iter()) as BoxIter<_>) })
    }
    fn lookup_ipv6(&self, _: String) -> Answer<Ipv6Addr> {
        Box::pin(async { Ok(Box::new(std::iter::empty()) as BoxIter<_>) })
    }
    fn lookup_txt(&self, _: String) -> Answer<TxtRecordData> {
        Box::pin(async { Ok(Box::new(std::iter::empty()) as BoxIter<_>) })
    }
    fn clear_cache(&self) {}
    fn reset(&self) -> Box<dyn Resolver> {
        Box::new(Self)
    }
}

fn say(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{text}");
    let _ = out.flush();
}

fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    // As the agent.
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            match args[..] {
                ["cert", dir] => cert(Path::new(dir)),
                ["service", dir] => service(Path::new(dir)).await,
                ["server", dir, asks] => server(Path::new(dir), asks == "on").await,
                ["station", dir, key, to, secs, asks] => {
                    let secs = Duration::from_secs(secs.parse()?);
                    let (key, to) = (key.parse()?, to.parse()?);
                    station(Path::new(dir), key, to, secs, asks == "on").await
                }
                _ => bail!("see dev/direct-links.sh"),
            }
        })
}

fn cert(dir: &Path) -> anyhow::Result<()> {
    let names: Vec<_> = SERVICES.map(|(name, _)| name.to_owned()).into();
    let made = rcgen::generate_simple_self_signed(names)?;
    std::fs::write(dir.join("cert.der"), made.cert.der())?;
    std::fs::write(dir.join("key.der"), made.signing_key.serialize_der())?;
    Ok(())
}

async fn service(dir: &Path) -> anyhow::Result<()> {
    let cert = std::fs::read(dir.join("cert.der"))?;
    let key = std::fs::read(dir.join("key.der"))?;
    let tls = rustls::ServerConfig::builder_with_provider(iroh::tls::default_provider())
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.into()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(key).into(),
        )?;
    let port = banc_proto::direct::PORT;
    let mut quic = relay::QuicConfig::new(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)));
    quic.server_config = Some(tls);
    let mut config = relay::ServerConfig::default();
    config.quic = Some(quic);
    let _server = relay::Server::spawn(config).await?;
    // It must only be asked for addresses: this would be something else.
    let https = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 443)).await?;
    loop {
        let (_, from) = https.accept().await?;
        say(&format!("HTTPS from {from}"));
    }
}

struct Machine {
    endpoint: Endpoint,
    discovery: Arc<Discovery>,
    links: Arc<Links<Use>>,
    _busy: watch::Sender<bool>,
}

async fn machine(
    dir: &Path,
    key: u8,
    port: u16,
    relay: RelayUrl,
    asks: bool,
) -> anyhow::Result<Machine> {
    let ca = std::fs::read(dir.join("cert.der"))?;
    let mut discovery =
        Discovery::new(Some(relay)).with_names(DnsResolver::custom(Names), |_| true);
    if key == SERVER {
        discovery = discovery.called();
    }
    let endpoint = discovery
        .configure(Endpoint::builder(presets::Minimal))
        .ca_tls_config(CaTlsConfig::custom_roots([ca.into()]))
        .secret_key(SecretKey::from_bytes(&[key; 32]))
        .alpns(vec![banc_tunnel::ALPN.to_vec(), CALLS.to_vec()])
        .clear_ip_transports()
        .bind_addr((Ipv4Addr::UNSPECIFIED, port))?
        .bind()
        .await?;
    if asks {
        let hosts = SERVICES.iter().map(|(name, _)| name.parse());
        discovery.set_hosts(hosts.collect::<Result<_, _>>()?);
    }
    let (busy, needed) = watch::channel(true);
    let (discovery, links) = (Arc::new(discovery), Arc::<Links<Use>>::default());
    tokio::spawn({
        let (endpoint, discovery, links) = (endpoint.clone(), discovery.clone(), links.clone());
        async move { discovery.keep(&endpoint, &links, needed).await }
    });
    tokio::spawn({
        let (endpoint, mut outside) = (endpoint.clone(), discovery.subscribe());
        async move {
            while outside.changed().await.is_ok() {
                let relays: Vec<_> = endpoint.addr().relay_urls().cloned().collect();
                let now = *outside.borrow_and_update();
                say(&format!("outside {now:?}, own relay {relays:?}"));
            }
        }
    });
    Ok(Machine {
        endpoint,
        discovery,
        links,
        _busy: busy,
    })
}

impl Machine {
    /// Carries the tunnels of the others to the echo of this machine.
    fn serve(&self) {
        let (endpoint, links) = (self.endpoint.clone(), self.links.clone());
        let discovery = self.discovery.clone();
        tokio::spawn(async move {
            while let Some(incoming) = endpoint.accept().await {
                let Ok(connection) = incoming.await else {
                    continue;
                };
                links.follow(Use::Other, false, &connection);
                let discovery = discovery.clone();
                tokio::spawn(async move {
                    if connection.alpn() == CALLS {
                        while connection.accept_uni().await.is_ok() {
                            discovery.expect_call();
                        }
                        return;
                    }
                    let connect = || async {
                        let tcp = banc_tunnel::exit::direct(ECHO).await?;
                        Ok(Box::new(tcp) as Box<dyn banc_tunnel::exit::Database>)
                    };
                    banc_tunnel::exit::serve(&connection, connect, || Some(()), |_| {}).await;
                });
            }
        });
    }
}

async fn echo() -> anyhow::Result<()> {
    let listener = TcpListener::bind(ECHO).await?;
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut from, mut to) = tcp.split();
                let _ = tokio::io::copy(&mut from, &mut to).await;
            });
        }
    });
    Ok(())
}

async fn server(dir: &Path, asks: bool) -> anyhow::Result<()> {
    let mut config = relay::ServerConfig::default();
    config.relay = Some(relay::RelayConfig::new((Ipv4Addr::UNSPECIFIED, 8080)));
    let _relay = relay::Server::spawn(config).await?;
    echo().await?;
    let relay = "http://127.0.0.1:8080".parse()?;
    let machine = machine(dir, SERVER, 443, relay, asks).await?;
    machine.serve();
    std::future::pending().await
}

/// Opens one TCP connection through the tunnel, as Resolve does, uses it for
/// `lasts`, and tells each change of way. `to` 0: only answers.
async fn station(dir: &Path, key: u8, to: u8, lasts: Duration, asks: bool) -> anyhow::Result<()> {
    let relay: RelayUrl = PUBLIC_RELAY.parse()?;
    let machine = machine(dir, key, 0, relay.clone(), asks).await?;
    echo().await?;
    machine.serve();
    if to == 0 {
        tokio::time::sleep(lasts).await;
        return Ok(());
    }
    let to = EndpointAddr::new(SecretKey::from_bytes(&[to; 32]).public()).with_relay_url(relay);
    // The agent has this connection long before that of the library.
    let services = machine.endpoint.connect(to.clone(), CALLS).await?;
    machine.links.follow(Use::Other, true, &services);
    tokio::spawn({
        let mut calls = machine.discovery.calls();
        async move {
            while calls.changed().await.is_ok() {
                if let Ok(mut stream) = services.open_uni().await {
                    let _ = stream.write_all(b"!").await;
                }
            }
        }
    });
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let local = listener.local_addr()?;
    let (endpoint, links) = (machine.endpoint.clone(), machine.links.clone());
    tokio::spawn(async move {
        let dial = move || {
            let (endpoint, links, to) = (endpoint.clone(), links.clone(), to.clone());
            async move {
                let connection: Connection = endpoint
                    .connect(to, banc_tunnel::ALPN)
                    .await
                    .map_err(|error| error.to_string())?;
                links.follow(Use::Library, true, &connection);
                Ok(connection)
            }
        };
        let report = Arc::new(|result: Result<(), banc_tunnel::entry::Failure>| {
            if let Err(error) = result {
                say(&format!("TUNNEL {error}"));
            }
        });
        banc_tunnel::entry::serve(&listener, None, dial, report).await;
    });

    let mut tcp = TcpStream::connect(local).await?;
    tcp.set_nodelay(true)?;
    let started = Instant::now();
    let (mut worst, mut direct) = (Duration::ZERO, None);
    while started.elapsed() < lasts {
        let trip = ping(&mut tcp).await.context("the connection was cut")?;
        worst = worst.max(trip);
        if trip > Duration::from_secs(1) {
            let at = started.elapsed().as_secs_f64();
            say(&format!("{at:.1} nothing for {} ms", trip.as_millis()));
        }
        let ways = machine
            .links
            .list(Outside::Open, false, |_| Outside::Unknown);
        let mut library = ways.iter().filter(|link| link.kind == Use::Library);
        let now = library.any(|link| !link.way.relayed);
        if direct != Some(now) {
            direct = Some(now);
            say(&format!(
                "{:.1} {}, {} ms",
                started.elapsed().as_secs_f64(),
                name(now),
                trip.as_millis()
            ));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut trips = Vec::new();
    for _ in 0..20 {
        trips.push(ping(&mut tcp).await?);
    }
    trips.sort();
    let trip = trips[trips.len() / 2].as_secs_f64() * 1e3;
    let rate = rate(tcp).await?;
    say(&format!(
        "END {} {trip:.1} ms, {rate:.0} Mbit/s, longest silence {} ms, outside {:?}",
        name(direct == Some(true)),
        worst.as_millis(),
        machine.discovery.outside()
    ));
    Ok(())
}

fn name(direct: bool) -> &'static str {
    if direct {
        "direct"
    } else {
        "relayed"
    }
}

async fn ping(tcp: &mut TcpStream) -> anyhow::Result<Duration> {
    let asked = Instant::now();
    tcp.write_all(b"ping").await?;
    tcp.read_exact(&mut [0; 4]).await?;
    Ok(asked.elapsed())
}

/// What comes back from the echo.
async fn rate(tcp: TcpStream) -> anyhow::Result<f64> {
    let (mut from, mut to) = tcp.into_split();
    let sending = tokio::spawn(async move {
        let block = vec![7; 64 * 1024];
        while to.write_all(&block).await.is_ok() {}
    });
    let started = Instant::now();
    let (mut received, mut buffer) = (0, vec![0; 64 * 1024]);
    while let Some(left) = RATE.checked_sub(started.elapsed()) {
        match tokio::time::timeout(left, from.read(&mut buffer)).await {
            Ok(read) => received += read?,
            Err(_) => break,
        }
    }
    sending.abort();
    Ok(received as f64 * 8.0 / started.elapsed().as_secs_f64() / 1e6)
}
