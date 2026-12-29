//! A depot and a browser on this machine: another WebRTC in the place of the
//! browser, and a small service that tells the addresses. The real browsers
//! are in `dev/direct-video.sh`.

#![cfg(test)]

use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::time::Duration;

use banc_proto::direct::{is_public, Host};
use banc_proto::viewer::{Ask, Seen, Side};
use banc_viewers::{Content, Error, Network, Pace, Viewer};
use data_encoding::HEXLOWER;
use str0m::channel::ChannelConfig;
use str0m::config::Fingerprint;
use str0m::ice::IceCreds;
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output, Rtc};
use tokio::io::{AsyncWriteExt, DuplexStream};
use tokio::net::UdpSocket;
use tokio::sync::watch;
use tokio::time::timeout;

const SIZE: u64 = 40 * 16 * 1024 + 5;

/// Says which chunks were asked, then as many bytes as there are in them.
struct Chunks;

impl Content for Chunks {
    fn size(&self) -> u64 {
        SIZE
    }

    fn read(
        &self,
        [from, to]: [u64; 2],
        mut out: DuplexStream,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            let _ = out.write_all(&[from as u8, to as u8]).await;
            for chunk in from..to {
                if out.write_all(&[chunk as u8; 1024]).await.is_err() {
                    return;
                }
            }
        })
    }
}

/// Answers every question with the address it came from.
async fn stun() -> Host {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut packet = [0; 100];
        while let Ok((_, from)) = socket.recv_from(&mut packet).await {
            let SocketAddr::V4(from) = from else { continue };
            let mut answer = vec![1, 1, 0, 12];
            answer.extend(&packet[4..20]);
            answer.extend([0, 0x20, 0, 8, 0, 1]);
            answer.extend((from.port() ^ 0x2112).to_be_bytes());
            let cookie = [0x21, 0x12, 0xa4, 0x42];
            answer.extend(from.ip().octets().iter().zip(cookie).map(|(a, b)| a ^ b));
            let _ = socket.send_to(&answer, from).await;
        }
    });
    Host {
        name: "127.0.0.1".into(),
        port,
    }
}

struct Browser {
    rtc: Rtc,
    socket: UdpSocket,
    at: SocketAddr,
}

impl Browser {
    async fn new() -> (Self, Side) {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let at = socket.local_addr().unwrap();
        let mut rtc = Rtc::builder().build(std::time::Instant::now());
        rtc.add_local_candidate(Candidate::host(at, "udp").unwrap());
        let mut api = rtc.direct_api();
        api.set_ice_controlling(true);
        let credentials = api.local_ice_credentials();
        let side = Side {
            ufrag: credentials.ufrag,
            password: credentials.pass,
            fingerprint: HEXLOWER.encode(&api.local_dtls_fingerprint().bytes),
            addresses: vec![at],
        };
        (Self { rtc, socket, at }, side)
    }

    /// Asks these things once the channel is open, and returns what came
    /// until this many reads ended.
    async fn run(mut self, depot: Side, asks: &[Ask], ends: usize) -> Vec<(u32, Vec<u8>)> {
        for at in &depot.addresses {
            let there = Candidate::host(*at, "udp").unwrap();
            self.rtc.add_remote_candidate(there);
        }
        let mut api = self.rtc.direct_api();
        api.set_remote_ice_credentials(IceCreds {
            ufrag: depot.ufrag,
            pass: depot.password,
        });
        api.set_remote_fingerprint(Fingerprint {
            hash_func: "sha-256".into(),
            bytes: HEXLOWER.decode(depot.fingerprint.as_bytes()).unwrap(),
        });
        api.start_dtls(false).unwrap();
        api.start_sctp(false);
        let channel = api.create_data_channel(ChannelConfig {
            negotiated: Some(0),
            label: "banc".into(),
            ..ChannelConfig::default()
        });
        let mut done = Vec::new();
        let mut came: Vec<(u32, Vec<u8>)> = Vec::new();
        let mut packet = [0; 2048];
        loop {
            let until = match self.rtc.poll_output().unwrap() {
                Output::Timeout(at) => at,
                Output::Transmit(packet) => {
                    let to = packet.destination;
                    self.socket.send_to(&packet.contents, to).await.unwrap();
                    continue;
                }
                Output::Event(Event::ChannelOpen(..)) => {
                    let mut channel = self.rtc.channel(channel).unwrap();
                    for ask in asks {
                        let ask = serde_json::to_vec(ask).unwrap();
                        assert!(channel.write(false, &ask).unwrap());
                    }
                    continue;
                }
                Output::Event(Event::ChannelData(said)) => {
                    let (id, bytes) = said.data.split_first_chunk().unwrap();
                    let id = u32::from_be_bytes(*id);
                    match came.iter().position(|(one, _)| *one == id) {
                        Some(at) if bytes.is_empty() => done.push(came.remove(at)),
                        Some(at) => came[at].1.extend(bytes),
                        None => came.push((id, bytes.to_vec())),
                    }
                    if done.len() == ends {
                        return done;
                    }
                    continue;
                }
                Output::Event(_) => continue,
            };
            let input = tokio::select! {
                () = tokio::time::sleep_until(until.into()) => {
                    Input::Timeout(std::time::Instant::now())
                }
                received = self.socket.recv_from(&mut packet) => {
                    let (length, source) = received.unwrap();
                    Input::Receive(std::time::Instant::now(), Receive {
                        proto: Protocol::Udp,
                        source,
                        destination: self.at,
                        contents: packet[..length].try_into().unwrap(),
                    })
                }
            };
            self.rtc.handle_input(input).unwrap();
        }
    }
}

/// What the browser got, or why the depot left first.
async fn watch(asks: &[Ask], ends: usize) -> (Result<Vec<(u32, Vec<u8>)>, Error>, Seen) {
    let services = [stun().await];
    let network = Network {
        discovery: &services,
        near: &[],
        allows: |_| true,
    };
    let (browser, side) = Browser::new().await;
    let (viewer, depot) = Viewer::answer(&side, 1, &network).await.unwrap();
    let seen = watch::Sender::new(Seen::default());
    let pace = Pace::new(1 << 30);
    let result = timeout(Duration::from_secs(20), async {
        tokio::select! {
            result = viewer.serve(&Chunks, &pace, &seen) => Err(result.unwrap_err()),
            came = browser.run(depot, asks, ends) => Ok(came),
        }
    });
    let result = result.await.unwrap();
    let seen = *seen.borrow();
    (result, seen)
}

fn read(id: u32, first: u64, end: u64) -> Ask {
    Ask::Read { id, first, end }
}

#[tokio::test]
async fn a_browser_gets_the_parts_it_asks_for() {
    let asks = [
        read(7, 1, 3),
        // The last one, shorter than a group.
        read(8, 40, 41),
        // Needed no more: it never comes.
        read(9, 0, 40),
        Ask::Stop { id: 9 },
        read(10, 0, 1),
    ];
    let (came, seen) = watch(&asks, 3).await;
    let came = came.unwrap();
    let said: Vec<_> = (came.iter())
        .map(|(id, bytes)| (*id, bytes[0], bytes[1], bytes.len()))
        .collect();
    let whole = 16 * 1024;
    assert_eq!(
        said,
        [
            (7, 16, 48, 2 * whole + 2),
            (8, 128, 129, 1024 + 2),
            (10, 0, 16, whole + 2)
        ]
    );
    for (_, bytes) in &came {
        for (at, chunk) in bytes[2..].chunks(1024).enumerate() {
            assert!(chunk
                .iter()
                .all(|byte| *byte == bytes[0].wrapping_add(at as u8)));
        }
    }
    let sent: usize = came.iter().map(|(_, bytes)| bytes.len()).sum();
    assert!(seen.connected && seen.sent >= sent as u64, "{seen:?}");
}

#[tokio::test]
async fn a_browser_that_asks_for_nonsense_is_left() {
    let many: Vec<_> = (0..100).map(|id| read(id, 0, 1)).collect();
    for asks in [
        &[read(1, 0, 42)][..],
        &[read(1, 3, 3)],
        &[read(1, 0, u64::MAX)],
        &many,
    ] {
        let (left, _) = watch(asks, 100).await;
        assert!(matches!(left, Err(Error::BadAsk)), "{left:?}");
    }
}

#[tokio::test]
async fn nobody_is_called_inside_the_network() {
    let (_browser, side) = Browser::new().await;
    let anywhere: fn(_) -> bool = |_| true;
    for (addresses, allows) in [
        (vec![], anywhere),
        // A port of a system service.
        (vec!["5.6.7.8:53".parse().unwrap()], anywhere),
        (vec!["192.168.1.1:4000".parse().unwrap()], is_public),
        (vec!["127.0.0.1:4000".parse().unwrap()], is_public),
        (vec!["[2606:4700::1]:4000".parse().unwrap()], anywhere),
        // Nobody tells this machine its own address.
        (side.addresses.clone(), anywhere),
    ] {
        let side = Side {
            addresses,
            ..side.clone()
        };
        let network = Network {
            discovery: &[],
            near: &[],
            allows,
        };
        let refused = Viewer::answer(&side, 1, &network).await.err();
        assert!(matches!(refused, Some(Error::Unreachable)), "{refused:?}");
    }
}
