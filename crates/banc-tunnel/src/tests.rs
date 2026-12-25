use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iroh::endpoint::{presets, Connection};
use iroh::{Endpoint, EndpointAddr, RelayMode};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use super::*;
use crate::entry::Failure;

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

/// Both ends, with everything that was reported.
struct Tunnel {
    local: SocketAddr,
    entry: JoinHandle<()>,
    exit: Endpoint,
    accepted: Arc<Mutex<Vec<Connection>>>,
    dialed: Arc<AtomicUsize>,
    reports: Arc<Mutex<Vec<String>>>,
    _dialer: Endpoint,
}

impl Tunnel {
    async fn to(target: &str) -> Self {
        Self::guarded(target, Arc::new(AtomicUsize::new(usize::MAX))).await
    }

    /// Lets this many streams in, then none.
    async fn guarded(target: &str, passes: Arc<AtomicUsize>) -> Self {
        let exit = endpoint().await;
        let accepted = Arc::new(Mutex::new(Vec::new()));
        tokio::spawn({
            let (exit, accepted, target) = (exit.clone(), accepted.clone(), target.to_owned());
            async move {
                while let Some(incoming) = exit.accept().await {
                    let Ok(connection) = incoming.await else {
                        continue;
                    };
                    accepted.lock().unwrap().push(connection.clone());
                    let (target, passes) = (target.clone(), passes.clone());
                    tokio::spawn(async move {
                        let admit = || {
                            passes
                                .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                                    left.checked_sub(1)
                                })
                                .ok()
                        };
                        let connect = move || {
                            let target = target.clone();
                            async move {
                                let tcp = exit::direct(&target).await?;
                                Ok(Box::new(tcp) as Box<dyn exit::Database>)
                            }
                        };
                        exit::serve(&connection, connect, admit, |_| {}).await
                    });
                }
            }
        });

        let dialer = endpoint().await;
        let mut addr = EndpointAddr::new(exit.id());
        for socket in exit.bound_sockets() {
            addr = addr.with_ip_addr(socket);
        }
        let dialed = Arc::new(AtomicUsize::new(0));
        let dial = {
            let (dialer, dialed) = (dialer.clone(), dialed.clone());
            move || {
                dialed.fetch_add(1, Ordering::SeqCst);
                let (dialer, addr) = (dialer.clone(), addr.clone());
                async move {
                    dialer
                        .connect(addr, ALPN)
                        .await
                        .map_err(|error| error.to_string())
                }
            }
        };
        let reports = Arc::new(Mutex::new(Vec::new()));
        let report = {
            let reports = reports.clone();
            Arc::new(move |result: Result<(), Failure>| {
                let text = match result {
                    Ok(()) => "ok",
                    Err(Failure::Server(_)) => "server",
                    Err(Failure::Database) => "database",
                    Err(Failure::Busy) => "busy",
                    Err(Failure::Held) => "held",
                    Err(Failure::Cut(_)) => "cut",
                };
                reports.lock().unwrap().push(text.to_owned());
            })
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let local = listener.local_addr().unwrap();
        let entry = tokio::spawn(async move { entry::serve(&listener, None, dial, report).await });
        Self {
            local,
            entry,
            exit,
            accepted,
            dialed,
            reports,
            _dialer: dialer,
        }
    }

    async fn connect(&self) -> TcpStream {
        TcpStream::connect(self.local).await.unwrap()
    }

    fn reports(&self) -> Vec<String> {
        self.reports.lock().unwrap().clone()
    }
}

/// Sends back what it receives, until the end of the data.
async fn echo() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut read, mut write) = tcp.split();
                let _ = tokio::io::copy(&mut read, &mut write).await;
            });
        }
    });
    address
}

async fn exchange(tcp: &mut TcpStream, message: &[u8]) {
    tcp.write_all(message).await.unwrap();
    let mut answer = vec![0; message.len()];
    tcp.read_exact(&mut answer).await.unwrap();
    assert_eq!(answer, message);
}

/// The connection was ended by the other side, cleanly or not.
async fn assert_ended(tcp: &mut TcpStream) {
    let mut byte = [0];
    let read = tokio::time::timeout(Duration::from_secs(5), tcp.read(&mut byte))
        .await
        .expect("still open");
    assert!(matches!(read, Ok(0) | Err(_)), "{read:?}");
}

#[test]
fn status_bytes() {
    for status in [
        Status::Connected,
        Status::DatabaseUnreachable,
        Status::Busy,
        Status::Held,
    ] {
        assert_eq!(Status::from_byte(status as u8), Some(status));
    }
    assert_eq!(Status::from_byte(b'N'), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connections_share_one_tunnel_and_keep_their_bytes_apart() {
    let tunnel = Tunnel::to(&echo().await.to_string()).await;
    let (mut a, mut b) = (tunnel.connect().await, tunnel.connect().await);
    exchange(&mut a, b"first").await;
    exchange(&mut b, b"second").await;
    exchange(&mut a, b"first again").await;
    assert_eq!(tunnel.dialed.load(Ordering::SeqCst), 1);
    assert_eq!(tunnel.reports(), ["ok", "ok"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_large_transfer_arrives_whole_after_a_half_close() {
    let tunnel = Tunnel::to(&echo().await.to_string()).await;
    let data: Vec<u8> = (0..4_000_000u32).map(|i| (i % 251) as u8).collect();
    let (mut read, mut write) = tunnel.connect().await.into_split();
    let sent = data.clone();
    let sending = tokio::spawn(async move {
        write.write_all(&sent).await.unwrap();
        write.shutdown().await.unwrap();
    });
    let mut received = Vec::new();
    read.read_to_end(&mut received).await.unwrap();
    sending.await.unwrap();
    assert!(received == data, "{} bytes received", received.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_database_that_does_not_answer_is_reported() {
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = free.local_addr().unwrap();
    drop(free);
    let tunnel = Tunnel::to(&address.to_string()).await;
    let mut tcp = tunnel.connect().await;
    tcp.write_all(b"hello").await.unwrap();
    assert_ended(&mut tcp).await;
    // The client's connection ends just before the report.
    let reported = async {
        while tunnel.reports().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(5), reported).await;
    assert_eq!(tunnel.reports(), ["database"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stream_that_is_not_admitted_never_reaches_the_database() {
    let passes = Arc::new(AtomicUsize::new(1));
    let tunnel = Tunnel::guarded(&echo().await.to_string(), passes.clone()).await;
    let mut first = tunnel.connect().await;
    exchange(&mut first, b"in").await;
    let mut second = tunnel.connect().await;
    second.write_all(b"out").await.unwrap();
    assert_ended(&mut second).await;
    // The one that is in stays in.
    exchange(&mut first, b"still in").await;
    passes.store(1, Ordering::SeqCst);
    exchange(&mut tunnel.connect().await, b"later").await;
    // The client's connection ends just before the report.
    let reported = async {
        while tunnel.reports().len() < 3 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(5), reported).await;
    let mut reports = tunnel.reports();
    reports.sort();
    assert_eq!(reports, ["held", "ok", "ok"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_connection_is_dialed_again() {
    let tunnel = Tunnel::to(&echo().await.to_string()).await;
    let mut before = tunnel.connect().await;
    exchange(&mut before, b"before").await;
    let connection = tunnel.accepted.lock().unwrap().remove(0);
    connection.close(0u32.into(), b"cut");
    assert_ended(&mut before).await;

    let mut after = tunnel.connect().await;
    exchange(&mut after, b"after").await;
    assert_eq!(tunnel.dialed.load(Ordering::SeqCst), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_server_limits_the_streams_of_a_workstation() {
    let tunnel = Tunnel::to(&echo().await.to_string()).await;
    let mut held = Vec::new();
    for _ in 0..MAX_CONNECTIONS {
        let mut tcp = tunnel.connect().await;
        exchange(&mut tcp, b"x").await;
        held.push(tcp);
    }
    // A client that ignores the limit of the workstation's end.
    let dialer = endpoint().await;
    let mut addr = EndpointAddr::new(tunnel.exit.id());
    for socket in tunnel.exit.bound_sockets() {
        addr = addr.with_ip_addr(socket);
    }
    let connection = dialer.connect(addr, ALPN).await.unwrap();
    let mut streams = Vec::new();
    for index in 0..=MAX_CONNECTIONS {
        let (mut send, mut recv) = connection.open_bi().await.unwrap();
        send.write_all(b"x").await.unwrap();
        let status = Status::from_byte(recv.read_u8().await.unwrap());
        let expected = if index < MAX_CONNECTIONS {
            Status::Connected
        } else {
            Status::Busy
        };
        assert_eq!(status, Some(expected), "stream {index}");
        streams.push((send, recv));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_the_entry_cuts_everything() {
    let tunnel = Tunnel::to(&echo().await.to_string()).await;
    let mut tcp = tunnel.connect().await;
    exchange(&mut tcp, b"open").await;
    let connection = tunnel.accepted.lock().unwrap().remove(0);
    tunnel.entry.abort();
    assert_ended(&mut tcp).await;
    tokio::time::timeout(Duration::from_secs(5), connection.closed())
        .await
        .expect("the iroh connection stays open");
    assert!(TcpStream::connect(tunnel.local).await.is_err());
}
