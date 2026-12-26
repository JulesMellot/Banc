#![cfg(test)]
//! With real endpoints on this machine, a relay as the one of the team, and
//! services of address discovery that answer over QUIC.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use banc_link::{Discovery, Links};
use banc_proto::direct::{Host, Outside, Why};
use iroh::dns::{BoxIter, DnsError, DnsResolver, Resolver, TxtRecordData};
use iroh::endpoint::presets;
use iroh::tls::CaTlsConfig;
use iroh::{Endpoint, EndpointAddr, RelayUrl, SecretKey};
use iroh_relay::server as relay;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio_rustls::rustls;

const ALPN: &[u8] = b"test/1";
type Answer<T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<BoxIter<T>, DnsError>> + Send>>;

/// Every name leads to this machine.
#[derive(Debug)]
struct Here;

impl Resolver for Here {
    fn lookup_ipv4(&self, _: String) -> Answer<Ipv4Addr> {
        Box::pin(async { Ok(Box::new(std::iter::once(Ipv4Addr::LOCALHOST)) as BoxIter<_>) })
    }
    fn lookup_ipv6(&self, name: String) -> Answer<Ipv6Addr> {
        panic!("{name} asked over IPv6")
    }
    fn lookup_txt(&self, _: String) -> Answer<TxtRecordData> {
        Box::pin(async { Ok(Box::new(std::iter::empty()) as BoxIter<_>) })
    }
    fn clear_cache(&self) {}
    fn reset(&self) -> Box<dyn Resolver> {
        Box::new(Here)
    }
}

struct Net {
    team: RelayUrl,
    ca: CaTlsConfig,
    hosts: Vec<Host>,
    _servers: Vec<relay::Server>,
}

/// The relay of the team, far away, and two services next door.
async fn net() -> Net {
    let mut team = relay::ServerConfig::default();
    team.relay = Some(relay::RelayConfig::new((Ipv4Addr::LOCALHOST, 0)));
    let team = relay::Server::spawn(team).await.unwrap();
    let far = far(team.http_addr().unwrap()).await;

    let names = ["one.example".to_owned(), "two.example".to_owned()];
    let key = rcgen::generate_simple_self_signed(names.clone()).unwrap();
    let mut servers = vec![team];
    let mut hosts = Vec::new();
    for name in names {
        let provider = iroh::tls::default_provider();
        let tls = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![key.cert.der().clone()],
                rustls::pki_types::PrivatePkcs8KeyDer::from(key.signing_key.serialize_der()).into(),
            )
            .unwrap();
        let mut quic = relay::QuicConfig::new(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)));
        quic.server_config = Some(tls);
        let mut config = relay::ServerConfig::default();
        config.quic = Some(quic);
        let server = relay::Server::spawn(config).await.unwrap();
        let port = server.quic_addr().unwrap().port();
        hosts.push(Host { name, port });
        servers.push(server);
    }
    Net {
        team: format!("http://{far}").parse().unwrap(),
        ca: CaTlsConfig::custom_roots([key.cert.der().clone()]),
        hosts,
        _servers: servers,
    }
}

/// Adds 60 ms each way, so that the services are always the faster ones.
async fn far(to: SocketAddr) -> SocketAddr {
    async fn slowly(
        mut from: tokio::net::tcp::OwnedReadHalf,
        mut to: tokio::net::tcp::OwnedWriteHalf,
    ) {
        let mut buffer = vec![0; 64 * 1024];
        while let Ok(read @ 1..) = from.read(&mut buffer).await {
            tokio::time::sleep(Duration::from_millis(60)).await;
            if to.write_all(&buffer[..read]).await.is_err() {
                return;
            }
        }
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((near, _)) = listener.accept().await {
            let far = TcpStream::connect(to).await.unwrap();
            let ((near_in, near_out), (far_in, far_out)) = (near.into_split(), far.into_split());
            tokio::spawn(slowly(near_in, far_out));
            tokio::spawn(slowly(far_in, near_out));
        }
    });
    address
}

async fn machine(net: &Net, allows: fn(IpAddr) -> bool) -> (Endpoint, Arc<Discovery>) {
    let discovery =
        Discovery::new(Some(net.team.clone())).with_names(DnsResolver::custom(Here), allows);
    let endpoint = discovery
        .configure(Endpoint::builder(presets::Minimal))
        .ca_tls_config(net.ca.clone())
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await
        .unwrap();
    (endpoint, Arc::new(discovery))
}

fn keep(endpoint: &Endpoint, discovery: &Arc<Discovery>) -> (Arc<Links<()>>, watch::Sender<bool>) {
    let links = Arc::new(Links::default());
    let (busy, needed) = watch::channel(true);
    let (endpoint, discovery, open) = (endpoint.clone(), discovery.clone(), links.clone());
    tokio::spawn(async move { discovery.keep(&endpoint, &open, needed).await });
    (links, busy)
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(20), "{what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn relays(endpoint: &Endpoint) -> Vec<RelayUrl> {
    endpoint.addr().relay_urls().cloned().collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_tells_the_address_and_never_becomes_the_relay() {
    let net = net().await;
    let (endpoint, discovery) = machine(&net, |_| true).await;
    let _kept = keep(&endpoint, &discovery);
    assert_eq!(discovery.outside(), Outside::Off);
    let port = endpoint
        .bound_sockets()
        .iter()
        .find(|address| address.is_ipv4())
        .unwrap()
        .port();
    let own = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let known = |endpoint: &Endpoint| endpoint.addr().ip_addrs().any(|address| *address == own);
    for _ in 0..3 {
        discovery.set_hosts(net.hosts.clone());
        until("the address", || discovery.outside() == Outside::Open).await;
        assert!(known(&endpoint), "{:?}", endpoint.addr());
        // The services answer sooner than the relay of the team.
        assert_eq!(relays(&endpoint), std::slice::from_ref(&net.team));
        // Longer than a question: nothing changes afterwards either.
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(relays(&endpoint), std::slice::from_ref(&net.team));
        discovery.set_hosts(Vec::new());
        until("off", || discovery.outside() == Outside::Off).await;
    }
}

/// The command for the admin has no relay, which iroh does not expect.
#[tokio::test]
async fn a_check_needs_no_relay() {
    let net = net().await;
    let alone = Discovery::default().with_names(DnsResolver::custom(Here), |_| true);
    let builder = Endpoint::builder(presets::Minimal).ca_tls_config(net.ca.clone());
    let checked = alone.check(builder, &net.hosts).await.unwrap();
    assert_eq!(checked.outside, Outside::Open);
    assert_eq!((checked.seen.len(), checked.same_port), (1, Some(true)));
}

/// It would otherwise be called before it sends, which spoils the way in on
/// a host without a firewall: see `dev/direct-links.sh`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_server_only_shows_its_address_after_a_call() {
    let net = net().await;
    let (endpoint, discovery) = machine(&net, |_| true).await;
    let discovery = Arc::new(Arc::into_inner(discovery).unwrap().called());
    let _kept = keep(&endpoint, &discovery);
    let port = endpoint.bound_sockets()[0].port();
    let own = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let shown = || endpoint.addr().ip_addrs().any(|address| *address == own);
    let first = SecretKey::from_bytes(&[9; 32]).public();
    assert!(discovery.admits(Some(first)));
    discovery.set_hosts(net.hosts.clone());
    // iroh gives the first answer to everyone.
    assert!(!discovery.admits(Some(first)));
    until("the address", || discovery.outside() == Outside::Open).await;
    until("a first machine", || discovery.admits(Some(first))).await;
    until("the answer forgotten", || !shown()).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(!shown(), "{:?}", endpoint.addr());
    let caller = SecretKey::from_bytes(&[7; 32]).public();
    let other = SecretKey::from_bytes(&[8; 32]).public();
    assert!(discovery.admits(Some(other)));
    discovery.expect_call(caller);
    until("the address shown", shown).await;
    // It would learn the address before the server sent to it.
    assert!(!discovery.admits(Some(other)));
    assert!(discovery.admits(Some(caller)) && discovery.admits(None));
    until("the address hidden", || !shown()).await;
    until("the others admitted", || discovery.admits(Some(other))).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_inside_a_network_is_not_asked() {
    let net = net().await;
    let (endpoint, discovery) = machine(&net, banc_proto::direct::is_public).await;
    let _kept = keep(&endpoint, &discovery);
    discovery.set_hosts(net.hosts.clone());
    // "No answer from a name", not "asked and silent".
    until("a question", || discovery.outside() == Outside::Unknown).await;
    assert_eq!(relays(&endpoint), std::slice::from_ref(&net.team));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_says_how_it_travels() {
    let net = net().await;
    let (one, first) = machine(&net, |_| true).await;
    let (two, _second) = machine(&net, |_| true).await;
    two.online().await;
    let accepted = tokio::spawn({
        let two = two.clone();
        async move { two.accept().await.unwrap().await.unwrap() }
    });
    let to = EndpointAddr::new(two.id()).with_relay_url(net.team.clone());
    let (links, _busy) = keep(&one, &first);
    let connection = one.connect(to, ALPN).await.unwrap();
    links.follow((), false, &connection);
    let _other = accepted.await.unwrap();
    let list = || links.list(Outside::Open, false, |_| Outside::Blocked);
    let opened = list();
    assert_eq!((opened.len(), opened[0].remote), (1, two.id()));
    if opened[0].way.relayed {
        assert_eq!(opened[0].way.why, Some(Why::BlockedThere));
    }
    // On one machine, iroh finds the direct path alone.
    until("a direct path", || !list()[0].way.relayed).await;
    assert_eq!(list()[0].way.why, None);
    assert!(list()[0].way.latency_ms.is_some_and(|ms| ms < 60));
    // Following a connection does not keep it open.
    drop(connection);
    until("the end", || list().is_empty()).await;
}
