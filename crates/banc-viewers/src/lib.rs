//! The video of a review link, from a depot straight to a browser.
//!
//! One [`Viewer`] is one WebRTC connection with one data channel, for one
//! content. It has its socket and its state, runs in the future of
//! [`Viewer::serve`], and leaves nothing behind it: a depot that nobody
//! watches does none of this. No port is open: the socket is a new one each
//! time, and both sides call each other at the same moment.
//!
//! What goes through the channel is the transfer protocol of `banc-blobs`,
//! with the hashes that tie each group of 16 KiB to the file. The page checks
//! them: neither this connection nor the depot is believed.

mod pace;
mod stun;

use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::time::Duration;

use banc_proto::direct::Host;
use banc_proto::viewer::{Ask, Seen, Side, MAX_ADDRESSES, MAX_GROUPS, MAX_READS};
use data_encoding::HEXLOWER;
use str0m::channel::{ChannelConfig, ChannelId};
use str0m::config::Fingerprint;
use str0m::ice::IceCreds;
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output, Rtc};
use tokio::io::{duplex, AsyncReadExt, DuplexStream};
use tokio::net::{lookup_host, UdpSocket};
use tokio::sync::watch;
use tokio::time::{sleep_until, timeout_at, Instant};

pub use pace::Pace;

/// Given to the channel and not yet known to have arrived. More of it fills
/// the 200 KB that a browser keeps for its socket, and is lost there.
const IN_FLIGHT: usize = 512 * 1024;
/// What a browser writes is short.
const LARGEST_ASK: usize = 1024;
/// A message of the channel: its read, then bytes. Every browser takes 64 KiB.
const MESSAGE: usize = 32 * 1024;
const TAG: usize = 4;
/// Between the disk and the channel.
const PIPE: usize = 128 * 1024;
/// For the services to tell the address.
const DISCOVERY: Duration = Duration::from_millis(1500);
const ASK_AGAIN: Duration = Duration::from_millis(400);
/// For the two sides to meet.
const MEET: Duration = Duration::from_secs(20);
/// A browser that asks nothing keeps its place this long.
const QUIET: Duration = Duration::from_secs(600);
/// One viewer, in bytes per second.
const SLOWEST: u64 = 4 * 1024 * 1024;
const FASTEST: u64 = 25 * 1024 * 1024;
/// How many times faster than the video plays: enough for a jump, and a
/// browser that decodes at the same time still reads its socket in time.
const AHEAD: u64 = 4;
/// Early by less than this, a packet leaves: a timer is no finer.
const FINE: Duration = Duration::from_micros(300);
/// Packets read before anything else has its turn.
const BATCH: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the browser said something that is not a session")]
    Invalid,
    /// UDP does not go out, or the router gives a port to each destination.
    #[error("this machine cannot be called from outside")]
    Unreachable,
    #[error("the two sides did not reach each other")]
    NoPath,
    #[error("the browser is gone")]
    Gone,
    #[error("the browser asked for something that does not exist")]
    BadAsk,
    #[error("network: {0}")]
    Io(#[from] io::Error),
    #[error("WebRTC: {0}")]
    Rtc(#[from] str0m::RtcError),
}

/// The one file of a viewer.
pub trait Content: Sync {
    fn size(&self) -> u64;
    /// Writes these chunks of 1 KiB in the transfer protocol, then ends the
    /// stream. Dropped when the browser needs no more of it.
    fn read(
        &self,
        chunks: [u64; 2],
        out: DuplexStream,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

/// Who may be called, and where from.
pub struct Network<'a> {
    pub discovery: &'a [Host],
    /// Private addresses of this machine. Told to a browser behind the same
    /// router, and to nobody else.
    pub near: &'a [IpAddr],
    /// [`banc_proto::direct::is_public`], except in tests.
    pub allows: fn(IpAddr) -> bool,
}

pub struct Viewer {
    rtc: Rtc,
    channel: ChannelId,
    socket: UdpSocket,
    /// The address of the socket, as the packets are said to arrive at.
    local: SocketAddr,
    open: bool,
    asked: VecDeque<Ask>,
    last_ask: Instant,
    /// Packets that leave all at once are lost on their way.
    line: Pace,
}

struct Reading<'a> {
    id: u32,
    pipe: DuplexStream,
    work: Pin<Box<dyn Future<Output = ()> + Send + 'a>>,
    worked: bool,
}

impl Viewer {
    /// Prepares this side for a browser, which plays `rate` bytes per second.
    /// Nothing is sent to it yet.
    pub async fn answer(
        browser: &Side,
        rate: u64,
        network: &Network<'_>,
    ) -> Result<(Self, Side), Error> {
        if !browser.is_valid() {
            return Err(Error::Invalid);
        }
        // Sent by a stranger: a packet only goes to the Internet, never to
        // something inside this network nor to a port of the system.
        let theirs: Vec<SocketAddr> = (browser.addresses.iter().copied())
            .filter(|at| at.is_ipv4() && at.port() >= 1024 && (network.allows)(at.ip()))
            .collect();
        if theirs.is_empty() {
            return Err(Error::Unreachable);
        }
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
        let seen = ask_address(&socket, network).await?;
        let local = SocketAddr::new(way_out(theirs[0]).await?, socket.local_addr()?.port());

        let mut rtc = Rtc::builder()
            .set_sctp_max_buffered_amount(IN_FLIGHT)
            .set_sctp_max_message_size(LARGEST_ASK as u32)
            .build(std::time::Instant::now());
        rtc.add_local_candidate(Candidate::host(local, "udp").map_err(|_| Error::Unreachable)?);
        if seen != local {
            let outside = Candidate::server_reflexive(seen, local, "udp");
            rtc.add_local_candidate(outside.map_err(|_| Error::Unreachable)?);
        }
        for at in &theirs {
            // How it is reached does not matter: only where.
            rtc.add_remote_candidate(Candidate::host(*at, "udp").map_err(|_| Error::Invalid)?);
        }
        let mut api = rtc.direct_api();
        api.set_ice_controlling(false);
        api.set_remote_ice_credentials(IceCreds {
            ufrag: browser.ufrag.clone(),
            pass: browser.password.clone(),
        });
        let bytes = HEXLOWER
            .decode(browser.fingerprint.to_ascii_lowercase().as_bytes())
            .map_err(|_| Error::Invalid)?;
        api.set_remote_fingerprint(Fingerprint {
            hash_func: "sha-256".to_owned(),
            bytes,
        });
        let credentials = api.local_ice_credentials();
        let fingerprint = HEXLOWER.encode(&api.local_dtls_fingerprint().bytes);
        api.start_dtls(true)?;
        api.start_sctp(true);
        // Agreed on both sides: nothing to negotiate.
        let channel = api.create_data_channel(ChannelConfig {
            negotiated: Some(0),
            label: "banc".to_owned(),
            ..ChannelConfig::default()
        });

        let mut addresses = vec![seen];
        if theirs.iter().any(|at| at.ip() == seen.ip()) {
            // Behind the same router, which may not let the two meet outside.
            let near = network.near.iter().filter(|ip| ip.is_ipv4());
            addresses.extend(near.map(|ip| SocketAddr::new(*ip, local.port())));
        }
        addresses.dedup();
        addresses.truncate(MAX_ADDRESSES);
        let side = Side {
            ufrag: credentials.ufrag,
            password: credentials.pass,
            fingerprint,
            addresses,
        };
        let viewer = Self {
            rtc,
            channel,
            socket,
            local,
            open: false,
            asked: VecDeque::new(),
            last_ask: Instant::now(),
            line: Pace::new(rate.saturating_mul(AHEAD).clamp(SLOWEST, FASTEST)),
        };
        Ok((viewer, side))
    }

    /// Gives the browser what it asks of `content`, until it leaves. Dropped
    /// to stop at once.
    pub async fn serve(
        mut self,
        content: &dyn Content,
        pace: &Pace,
        seen: &watch::Sender<Seen>,
    ) -> Result<(), Error> {
        let started = Instant::now();
        let mut reading: Option<Reading<'_>> = None;
        // The next message, and when it may leave.
        let mut message: Vec<u8> = Vec::with_capacity(MESSAGE);
        let mut ready: Option<Instant> = None;
        let mut packet = vec![0; 2048];
        loop {
            let deadline = self.drain(seen).await?;
            let now = Instant::now();
            if !self.open && now - started > MEET {
                return Err(Error::NoPath);
            }
            if now - self.last_ask > QUIET {
                return Err(Error::Gone);
            }
            if self.take_stops(reading.as_ref().map(|one| one.id)) {
                reading = None;
                message.clear();
                ready = None;
            }
            if reading.is_none() {
                reading = self.next_reading(content)?;
            }
            // One message at a time, and everything it causes before the next.
            if ready.is_some_and(|at| at <= now) && self.write(&message)? {
                let sent = message.len() - TAG;
                seen.send_if_modified(|seen| {
                    seen.sent += sent as u64;
                    false
                });
                if sent == 0 {
                    reading = None;
                }
                message.clear();
                ready = None;
                continue;
            }
            let fills = ready.is_none() && reading.is_some();
            let waits = ready.filter(|at| *at > now);
            tokio::select! {
                biased;
                received = self.socket.recv_from(&mut packet) => {
                    self.receive(received, &packet)?;
                    for _ in 0..BATCH {
                        self.drain(seen).await?;
                        let Ok(received) = self.socket.try_recv_from(&mut packet) else { break };
                        self.receive(Ok(received), &packet)?;
                    }
                }
                () = sleep_until(deadline) => {
                    self.rtc.handle_input(Input::Timeout(std::time::Instant::now()))?;
                }
                () = sleep_until(waits.unwrap_or(now)), if waits.is_some() => {}
                () = fill(&mut reading, &mut message), if fills => {
                    ready = Some(pace.take(message.len(), Instant::now()));
                }
            }
        }
    }

    /// Sends what is to be sent, and returns when to look again.
    async fn drain(&mut self, seen: &watch::Sender<Seen>) -> Result<Instant, Error> {
        loop {
            match self.rtc.poll_output()? {
                Output::Timeout(at) => return Ok(Instant::from_std(at)),
                Output::Transmit(packet) => {
                    let slot = self.line.take(packet.contents.len(), Instant::now());
                    if slot > Instant::now() + FINE {
                        sleep_until(slot).await;
                    }
                    // One that cannot leave is a lost one.
                    let _ = (self.socket)
                        .send_to(&packet.contents, packet.destination)
                        .await;
                }
                Output::Event(Event::ChannelOpen(..)) => {
                    self.open = true;
                    self.last_ask = Instant::now();
                    seen.send_modify(|seen| seen.connected = true);
                }
                Output::Event(Event::ChannelData(said)) => {
                    self.last_ask = Instant::now();
                    let ask = (said.data.len() <= LARGEST_ASK)
                        .then(|| serde_json::from_slice(&said.data).ok())
                        .flatten();
                    // Twice: each read may be stopped.
                    if self.asked.len() >= 2 * MAX_READS {
                        return Err(Error::BadAsk);
                    }
                    self.asked.push_back(ask.ok_or(Error::BadAsk)?);
                }
                Output::Event(Event::ChannelClose(_)) => return Err(Error::Gone),
                Output::Event(Event::IceConnectionStateChange(state)) => {
                    if state.is_disconnected() {
                        return Err(if self.open {
                            Error::Gone
                        } else {
                            Error::NoPath
                        });
                    }
                }
                Output::Event(_) => {}
            }
            if !self.rtc.is_alive() {
                return Err(Error::Gone);
            }
        }
    }

    fn receive(
        &mut self,
        received: io::Result<(usize, SocketAddr)>,
        packet: &[u8],
    ) -> Result<(), Error> {
        // An error here is about a packet sent before, to an address that
        // nobody is at.
        let Ok((length, source)) = received else {
            return Ok(());
        };
        let Ok(contents) = packet[..length].try_into() else {
            return Ok(());
        };
        let input = Input::Receive(
            std::time::Instant::now(),
            Receive {
                proto: Protocol::Udp,
                source,
                destination: self.local,
                contents,
            },
        );
        if self.rtc.accepts(&input) {
            self.rtc.handle_input(input)?;
        }
        Ok(())
    }

    /// Forgets the reads that the browser stopped. Whether the current one is
    /// among them.
    fn take_stops(&mut self, current: Option<u32>) -> bool {
        let mut stopped = false;
        while let Some(at) = (self.asked.iter()).position(|ask| matches!(ask, Ask::Stop { .. })) {
            let Some(Ask::Stop { id: wanted }) = self.asked.remove(at) else {
                break;
            };
            stopped |= current == Some(wanted);
            self.asked
                .retain(|ask| !matches!(ask, Ask::Read { id, .. } if *id == wanted));
        }
        stopped
    }

    fn next_reading<'a>(&mut self, content: &'a dyn Content) -> Result<Option<Reading<'a>>, Error> {
        let Some(Ask::Read { id, first, end }) = self.asked.pop_front() else {
            return Ok(None);
        };
        let groups = content.size().div_ceil(16 * 1024);
        if first >= end || end > groups || end - first > MAX_GROUPS {
            return Err(Error::BadAsk);
        }
        let (pipe, out) = duplex(PIPE);
        let chunks = [first * 16, (end * 16).min(content.size().div_ceil(1024))];
        Ok(Some(Reading {
            id,
            pipe,
            work: content.read(chunks, out),
            worked: false,
        }))
    }

    /// `false`: the channel has enough to send for now.
    fn write(&mut self, message: &[u8]) -> Result<bool, Error> {
        let Some(mut channel) = self.rtc.channel(self.channel) else {
            return Err(Error::Gone);
        };
        Ok(channel.write(true, message)?)
    }
}

/// Reads the next message. One with nothing after its tag ends the read. Can
/// be dropped and called again: what was read stays in `message`.
async fn fill(reading: &mut Option<Reading<'_>>, message: &mut Vec<u8>) {
    let Some(reading) = reading else { return };
    if message.is_empty() {
        message.extend(reading.id.to_be_bytes());
    }
    while message.len() < MESSAGE {
        let mut some = (&mut reading.pipe).take((MESSAGE - message.len()) as u64);
        tokio::select! {
            biased;
            read = some.read_buf(message) => if !matches!(read, Ok(1..)) { return },
            () = &mut reading.work, if !reading.worked => reading.worked = true,
        }
    }
}

/// The public address of this socket, if the same one is told to everybody.
async fn ask_address(socket: &UdpSocket, network: &Network<'_>) -> Result<SocketAddr, Error> {
    let deadline = Instant::now() + DISCOVERY;
    let mut services: Vec<SocketAddr> = Vec::new();
    for host in network.discovery {
        let found = timeout_at(deadline, lookup_host((host.name.as_str(), host.port))).await;
        let Ok(Ok(mut found)) = found else { continue };
        services.extend(found.find(|at| at.is_ipv4() && (network.allows)(at.ip())));
    }
    let mut transaction = stun::Transaction::default();
    getrandom::fill(&mut transaction).map_err(|_| Error::Unreachable)?;
    let question = stun::question(&transaction);
    let mut told: Vec<(SocketAddr, SocketAddr)> = Vec::new();
    let mut packet = [0; 1024];
    while told.len() < services.len() && Instant::now() < deadline {
        for service in &services {
            if !told.iter().any(|(from, _)| from == service) {
                let _ = socket.send_to(&question, service).await;
            }
        }
        let again = deadline.min(Instant::now() + ASK_AGAIN);
        while let Ok(received) = timeout_at(again, socket.recv_from(&mut packet)).await {
            let Ok((length, from)) = received else {
                continue;
            };
            let known = told.iter().any(|(one, _)| *one == from);
            if known || !services.contains(&from) {
                continue;
            }
            if let Some(seen) = stun::answer(&packet[..length], &transaction) {
                told.push((from, seen));
            }
            if told.len() == services.len() {
                break;
            }
        }
    }
    let (_, first) = told.first().ok_or(Error::Unreachable)?;
    if told.iter().any(|(_, seen)| seen != first) || !(network.allows)(first.ip()) {
        return Err(Error::Unreachable);
    }
    Ok(*first)
}

/// The address of this machine on the network that leads there.
async fn way_out(to: SocketAddr) -> io::Result<IpAddr> {
    let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    // Sends nothing: UDP has no connection.
    probe.connect(to).await?;
    Ok(probe.local_addr()?.ip())
}
