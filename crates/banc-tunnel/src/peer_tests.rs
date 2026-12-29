use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};

use iroh::endpoint::presets;
use iroh::{Endpoint, EndpointAddr, RelayMode};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;

use super::*;

async fn endpoint() -> Endpoint {
    Endpoint::builder(presets::Minimal)
        .alpns(vec![ALPN.to_vec()])
        .relay_mode(RelayMode::Disabled)
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")
        .unwrap()
        .bind()
        .await
        .unwrap()
}

type Dialing = std::pin::Pin<Box<dyn Future<Output = Result<Connection, String>> + Send>>;

/// A workstation that serves `expected`, and the way to it.
struct Pair {
    way: Arc<Way<Box<dyn Fn() -> Dialing + Send + Sync>>>,
    dialed: Arc<AtomicUsize>,
    _ends: (Endpoint, Endpoint),
}

impl Pair {
    async fn new(expected: RangeInclusive<u16>) -> Self {
        Self::called_from(Ipv4Addr::LOCALHOST, expected).await
    }

    async fn called_from(caller: Ipv4Addr, expected: RangeInclusive<u16>) -> Self {
        let (here, there) = (endpoint().await, endpoint().await);
        let mut addr = EndpointAddr::new(there.id());
        for socket in there.bound_sockets() {
            addr = addr.with_ip_addr(socket);
        }
        tokio::spawn({
            let there = there.clone();
            async move {
                while let Some(incoming) = there.accept().await {
                    let expected = expected.clone();
                    tokio::spawn(async move {
                        let connection = incoming.await.unwrap();
                        serve(&connection, caller, expected).await;
                    });
                }
            }
        });
        let dialed = Arc::new(AtomicUsize::new(0));
        let dial: Box<dyn Fn() -> Dialing + Send + Sync> = Box::new({
            let (here, dialed) = (here.clone(), dialed.clone());
            move || {
                dialed.fetch_add(1, Ordering::SeqCst);
                let (here, addr) = (here.clone(), addr.clone());
                Box::pin(async move { here.connect(addr, ALPN).await.map_err(|e| e.to_string()) })
            }
        });
        Self {
            way: Arc::new(Way::new(dial)),
            dialed,
            _ends: (here, there),
        }
    }

    /// A connection of Resolve to the colleague's `port`, and how it ended.
    async fn call(&self, port: u16) -> (TcpStream, tokio::task::JoinHandle<Result<(), Lost>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (client, accepted) = tokio::join!(TcpStream::connect(address), listener.accept());
        let (tcp, way) = (accepted.unwrap().0, self.way.clone());
        let carried = tokio::spawn(async move { way.carry(tcp, port).await });
        (client.unwrap(), carried)
    }
}

/// A Resolve that speaks first, then repeats what it hears.
async fn resolve() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            tokio::spawn(async move {
                tcp.write_all(b"hello").await.unwrap();
                let (mut read, mut write) = tcp.split();
                let _ = tokio::io::copy(&mut read, &mut write).await;
            });
        }
    });
    address
}

async fn assert_reset(tcp: &mut TcpStream) {
    let mut byte = [0];
    let read = tokio::time::timeout(Duration::from_secs(5), tcp.read(&mut byte));
    let error = read.await.expect("still open").unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset);
}

#[tokio::test]
async fn two_resolves_talk_whoever_speaks_first() {
    let port = resolve().await.port();
    let pair = Pair::new(port..=port).await;
    pair.way.prepare().await.unwrap();
    pair.way.prepare().await.unwrap();
    let mut open = Vec::new();
    for _ in 0..2 {
        let (mut tcp, carried) = pair.call(port).await;
        let mut bytes = [0; 5];
        tcp.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"hello");
        tcp.write_all(b"there").await.unwrap();
        tcp.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"there");
        open.push((tcp, carried));
    }
    assert_eq!(pair.dialed.load(Ordering::SeqCst), 1);
    for (tcp, carried) in open {
        drop(tcp);
        // Closed by the client: a normal end, or a cut one.
        let _ = carried.await.unwrap();
    }
}

#[tokio::test]
async fn nobody_there_is_a_reset_at_once() {
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let pair = Pair::new(port..=port).await;
    let (mut tcp, carried) = pair.call(port).await;
    assert_reset(&mut tcp).await;
    assert!(matches!(carried.await.unwrap(), Err(Lost::NobodyThere)));
}

#[tokio::test]
async fn a_port_outside_the_window_is_refused_even_if_a_program_listens() {
    let port = resolve().await.port();
    let pair = Pair::new(1..=1).await;
    let (mut tcp, carried) = pair.call(port).await;
    assert_reset(&mut tcp).await;
    assert!(matches!(carried.await.unwrap(), Err(Lost::Refused)));
}

#[tokio::test]
async fn a_workstation_that_is_gone_is_a_reset() {
    let way = Arc::new(Way::new(|| async { Err("gone".to_owned()) }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (client, accepted) = tokio::join!(TcpStream::connect(address), listener.accept());
    let result = way.carry(accepted.unwrap().0, 50059).await;
    assert!(matches!(result, Err(Lost::Unreachable(_))));
    assert_reset(&mut client.unwrap()).await;
}

/// The address from which a Resolve sees a colleague that stands for `caller`.
async fn seen_from(caller: Ipv4Addr) -> std::net::IpAddr {
    let resolve = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = resolve.local_addr().unwrap().port();
    let pair = Pair::called_from(caller, port..=port).await;
    let (_tcp, _carried) = pair.call(port).await;
    let accepted = tokio::time::timeout(Duration::from_secs(5), resolve.accept()).await;
    accepted.expect("nobody called").unwrap().1.ip()
}

#[tokio::test]
async fn a_colleague_calls_from_their_own_address() {
    let own = Ipv4Addr::new(127, 77, 0, 2);
    // macOS has it only once an administrator has added it.
    if banc_platform::loopback::is_present(own.into()) {
        assert_eq!(seen_from(own).await, own);
    }
}

#[tokio::test]
async fn a_colleague_whose_address_is_missing_is_connected_all_the_same() {
    // Of no machine: kept for documentation.
    let missing = Ipv4Addr::new(192, 0, 2, 1);
    assert_eq!(seen_from(missing).await, Ipv4Addr::LOCALHOST);
}
