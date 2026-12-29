//! Carries the connections between the Resolves of two workstations,
//! protocol [`ALPN`].
//!
//! The workstation whose Resolve connects opens a stream and sends 2 bytes,
//! the port. The other one checks it against the few where its own Resolve
//! may be, connects to it on 127.0.0.1 and answers with a [`Status`]. Then
//! come the bytes of the two Resolves. Nothing else can be asked.
//!
//! A Resolve closes its project when a colleague does not answer: what
//! cannot be carried is reset at once, never left waiting.

use std::future::Future;
use std::net::Ipv4Addr;
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::time::Duration;

use iroh::endpoint::{Connection, RecvStream, SendStream};
use tokio::io::AsyncReadExt;
use tokio::net::{TcpSocket, TcpStream};
use tokio::task::JoinSet;

use crate::entry::{CloseOnDrop, Failure, Shared};
use crate::{abort, download, no_delay, upload};

/// iroh protocol identifier.
pub const ALPN: &[u8] = b"banc/resolve/1";

/// Connections of one workstation to another at the same time.
pub const MAX_CONNECTIONS: usize = 16;

/// To connect to a program of the same machine.
const LOCAL: Duration = Duration::from_secs(2);
/// For the other workstation to answer, its connection being open.
const ANSWER: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Status {
    Connected = 0,
    /// No program on this port.
    NobodyThere = 1,
    Refused = 2,
}

/// Why a connection of Resolve was not carried, or was cut.
#[derive(Debug, thiserror::Error)]
pub enum Lost {
    #[error("the other workstation is unreachable: {0}")]
    Unreachable(String),
    #[error("no Resolve answers on the other workstation")]
    NobodyThere,
    #[error("the other workstation refuses")]
    Refused,
    /// The connection worked, then was cut.
    #[error("connection cut: {0}")]
    Cut(std::io::Error),
}

/// The way to one workstation. Dropping it closes everything it carries.
pub struct Way<D> {
    shared: Arc<Shared<D>>,
    _close: CloseOnDrop<D>,
}

impl<D, F> Way<D>
where
    D: Fn() -> F,
    F: Future<Output = Result<Connection, String>>,
{
    pub fn new(dial: D) -> Self {
        let shared = Arc::new(Shared::new(dial));
        Self {
            _close: CloseOnDrop(shared.clone()),
            shared,
        }
    }

    /// Connects ahead: Resolve will not wait long.
    pub async fn prepare(&self) -> Result<(), Lost> {
        self.shared.prepare().await.map_err(unreachable)
    }

    /// Carries a connection of the Resolve of this machine to `port` of the
    /// other one, until it ends.
    pub async fn carry(&self, mut tcp: TcpStream, port: u16) -> Result<(), Lost> {
        no_delay(&tcp);
        let result = self.exchange(&mut tcp, port).await;
        if result.is_err() {
            reset(tcp);
        }
        result
    }

    async fn exchange(&self, tcp: &mut TcpStream, port: u16) -> Result<(), Lost> {
        let (mut send, mut recv) = self.shared.open().await.map_err(unreachable)?;
        let asked = async {
            send.write_all(&port.to_be_bytes()).await?;
            recv.read_u8().await
        };
        let status = match tokio::time::timeout(ANSWER, asked).await {
            Ok(Ok(status)) => status,
            Ok(Err(error)) => return Err(Lost::Unreachable(error.to_string())),
            Err(_) => {
                abort(&mut send, &mut recv);
                return Err(Lost::Unreachable("timed out".to_owned()));
            }
        };
        if status != Status::Connected as u8 {
            return Err(if status == Status::NobodyThere as u8 {
                Lost::NobodyThere
            } else {
                Lost::Refused
            });
        }
        copy(tcp, &mut send, &mut recv).await.map_err(Lost::Cut)
    }
}

fn unreachable(failure: Failure) -> Lost {
    Lost::Unreachable(match failure {
        Failure::Server(reason) => reason,
        other => other.to_string(),
    })
}

/// Ends a connection of Resolve the way a refused one ends, as nearly as
/// possible once it was accepted.
pub fn reset(tcp: TcpStream) {
    let _ = tcp.set_zero_linger();
}

/// Serves another workstation until its iroh connection ends. `expected` are
/// the ports where the Resolve of this machine may be: the only ones that
/// can be reached. That Resolve sees `caller`, the address that stands for
/// the other workstation, if this machine has it.
pub async fn serve(connection: &Connection, caller: Ipv4Addr, expected: RangeInclusive<u16>) {
    let mut streams = JoinSet::new();
    loop {
        tokio::select! {
            Some(_) = streams.join_next(), if !streams.is_empty() => {}
            stream = connection.accept_bi() => {
                let Ok((mut send, mut recv)) = stream else { return };
                if streams.len() >= MAX_CONNECTIONS {
                    abort(&mut send, &mut recv);
                    continue;
                }
                let expected = expected.clone();
                streams.spawn(async move {
                    if answer(&mut send, &mut recv, caller, &expected).await.is_err() {
                        abort(&mut send, &mut recv);
                    }
                });
            }
        }
    }
}

async fn answer(
    send: &mut SendStream,
    recv: &mut RecvStream,
    caller: Ipv4Addr,
    expected: &RangeInclusive<u16>,
) -> std::io::Result<()> {
    let port = tokio::time::timeout(ANSWER, recv.read_u16()).await??;
    if !expected.contains(&port) {
        return refuse(send, Status::Refused).await;
    }
    // Never another address: the agent itself listens on those that stand
    // for the colleagues.
    let connecting = connect_from(caller, port);
    let Ok(Ok(mut tcp)) = tokio::time::timeout(LOCAL, connecting).await else {
        return refuse(send, Status::NobodyThere).await;
    };
    no_delay(&tcp);
    send.write_all(&[Status::Connected as u8]).await?;
    let result = copy(&mut tcp, send, recv).await;
    if result.is_err() {
        reset(tcp);
    }
    result
}

/// Connects to a program of this machine, from `caller` rather than
/// 127.0.0.1: Resolve would otherwise take every colleague for the same one.
async fn connect_from(caller: Ipv4Addr, port: u16) -> std::io::Result<TcpStream> {
    let socket = TcpSocket::new_v4()?;
    if socket.bind((caller, 0).into()).is_err() {
        // Better a colleague without their address than none.
        return TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await;
    }
    socket.connect((Ipv4Addr::LOCALHOST, port).into()).await
}

async fn refuse(send: &mut SendStream, status: Status) -> std::io::Result<()> {
    send.write_all(&[status as u8]).await?;
    let _ = send.finish();
    Ok(())
}

async fn copy(
    tcp: &mut TcpStream,
    send: &mut SendStream,
    recv: &mut RecvStream,
) -> std::io::Result<()> {
    let (mut read, mut write) = tcp.split();
    let result = tokio::try_join!(upload(&mut read, send), download(recv, &mut write)).map(|_| ());
    if result.is_err() {
        abort(send, recv);
    }
    result
}

#[cfg(test)]
#[path = "peer_tests.rs"]
mod tests;
