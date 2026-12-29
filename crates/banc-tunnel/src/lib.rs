//! TCP tunnel over iroh streams, to reach the collaboration PostgreSQL.
//!
//! The workstation accepts TCP connections on [`LOCAL_ADDR`] ([`entry`]) and
//! carries each one on its own bidirectional stream of a single iroh
//! connection, protocol [`ALPN`]. The server ([`exit`]) connects every
//! stream to the one address of its own configuration.
//!
//! Nothing in the protocol names a destination: the workstation sends the
//! bytes of its TCP connection and nothing else, so it has no way to ask for
//! another one. The server's first byte is a [`Status`], then come the bytes
//! of the database.
//!
//! Two more ways follow from Resolve's collaboration: [`relay`] gives each
//! workstation its own address in PostgreSQL, and [`peer`] carries what the
//! Resolves say to each other.
//!
//! A QUIC stream only exists for the other side once it carries data. That
//! is enough for PostgreSQL, whose client always speaks first.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

use iroh::endpoint::{RecvStream, SendStream};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;

pub mod entry;
pub mod exit;
pub mod peer;
pub mod relay;

/// iroh protocol identifier of the tunnel. All the workstations that use it
/// have the same address for PostgreSQL.
pub const ALPN: &[u8] = b"banc/tunnel/1";

/// The same tunnel, for a workstation that carries the connections between
/// Resolves ([`peer`]): PostgreSQL sees the address of the machine.
pub const ALPN_OWN_ADDRESS: &[u8] = b"banc/tunnel/2";

/// Where Resolve finds the shared library. Its window has no port field, so
/// the port is PostgreSQL's; the address leaves 127.0.0.1 to a PostgreSQL
/// already installed on the workstation.
pub const LOCAL_ADDR: SocketAddr =
    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(127, 0, 0, 2), 5432));

/// TCP connections of one workstation at the same time. Resolve opens a
/// few; PostgreSQL accepts 100 in all by default.
pub const MAX_CONNECTIONS: usize = 32;

/// Error code of a stream cut before its end.
const ABORTED: u32 = 1;

/// The server's answer to a new stream, one byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    /// The bytes of the database follow.
    Connected = 0,
    /// The server cannot reach its database.
    DatabaseUnreachable = 1,
    /// This workstation already has [`MAX_CONNECTIONS`].
    Busy = 2,
    /// The server keeps this workstation out of the library for now. An
    /// older workstation takes it for a server that does not answer.
    Held = 3,
}

impl Status {
    fn from_byte(byte: u8) -> Option<Self> {
        [
            Self::Connected,
            Self::DatabaseUnreachable,
            Self::Busy,
            Self::Held,
        ]
        .into_iter()
        .find(|status| *status as u8 == byte)
    }
}

/// Copies one direction, then passes the end of the data on, as a TCP
/// connection closed on one side only.
async fn upload<R: AsyncRead + Unpin>(tcp: &mut R, send: &mut SendStream) -> std::io::Result<()> {
    tokio::io::copy(tcp, send).await?;
    // Already closed by the other side: nothing left to say.
    let _ = send.finish();
    Ok(())
}

async fn download<W: AsyncWrite + Unpin>(
    recv: &mut RecvStream,
    tcp: &mut W,
) -> std::io::Result<()> {
    tokio::io::copy(recv, tcp).await?;
    tokio::io::AsyncWriteExt::shutdown(tcp).await
}

/// Cuts both directions: without this, a dropped stream would look like a
/// normal end of the data.
fn abort(send: &mut SendStream, recv: &mut RecvStream) {
    let _ = send.reset(ABORTED.into());
    let _ = recv.stop(ABORTED.into());
}

/// PostgreSQL exchanges small messages: waiting to group them would add a
/// delay to each one.
fn no_delay(tcp: &TcpStream) {
    let _ = tcp.set_nodelay(true);
}

#[cfg(test)]
mod tests;
