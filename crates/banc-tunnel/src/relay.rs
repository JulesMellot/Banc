//! Gives each workstation its own address in PostgreSQL.
//!
//! The Resolves of a project find each other by the address from which each
//! one reaches the database. Through a tunnel, that is the server's address
//! for everyone. This relay runs beside PostgreSQL, in its container: the
//! server names the machine's address, and the relay connects from it. Linux
//! gives any address of 127.0.0.0/8 to whoever asks.
//!
//! It gives no more access than PostgreSQL's port: the password is still
//! asked. It listens on a socket file, in a folder that only the server's
//! account can enter, and leads to one place.
//!
//! The server sends 4 bytes, the address, and gets 1 byte, an [`Answer`].
//! Then come the bytes of the database.

use std::io::{Error, ErrorKind};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::time::Duration;

use banc_platform::local::{self, ClientStream, LocalListener, ServerStream};
use banc_proto::collaborators::is_address;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpSocket, TcpStream};
use tokio::task::JoinSet;

use crate::no_delay;

const TIMEOUT: Duration = Duration::from_secs(5);
/// Pause after a failed `accept`, out of file descriptors for example.
const ACCEPT_PAUSE: Duration = Duration::from_millis(200);
/// More than the 100 connections that PostgreSQL accepts by default.
const MAX_CONNECTIONS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Answer {
    Connected = 0,
    DatabaseUnreachable = 1,
    /// Not an address of a machine.
    Refused = 2,
}

/// Connects to the database from `address`.
pub async fn connect(socket: &Path, address: Ipv4Addr) -> std::io::Result<ClientStream> {
    let exchange = async {
        let mut stream = local::connect(socket).await?;
        stream.write_all(&address.octets()).await?;
        let answer = stream.read_u8().await?;
        if answer == Answer::Connected as u8 {
            return Ok(stream);
        }
        Err(if answer == Answer::DatabaseUnreachable as u8 {
            Error::new(
                ErrorKind::HostUnreachable,
                "the relay cannot reach PostgreSQL",
            )
        } else {
            Error::new(ErrorKind::InvalidInput, "address refused by the relay")
        })
    };
    // The relay itself waits for the database.
    tokio::time::timeout(TIMEOUT * 2, exchange).await?
}

/// Whether the relay works on this system: it has to pass on the end of the
/// data of one side. Not on Windows, where both would wait for ever.
pub fn is_supported() -> bool {
    local::closes_by_halves()
}

/// Serves the server until the task is dropped, on a system where it
/// [`is_supported`]. `database` is where
/// PostgreSQL listens in this container.
pub async fn serve(mut listener: LocalListener, database: SocketAddr) {
    let mut carried = JoinSet::new();
    loop {
        tokio::select! {
            Some(_) = carried.join_next(), if !carried.is_empty() => {}
            accepted = listener.accept(), if carried.len() < MAX_CONNECTIONS => {
                match accepted {
                    Ok(stream) => {
                        carried.spawn(carry(stream, database));
                    }
                    Err(_) => tokio::time::sleep(ACCEPT_PAUSE).await,
                }
            }
        }
    }
}

async fn carry(mut stream: ServerStream, database: SocketAddr) -> std::io::Result<()> {
    let mut address = [0; 4];
    tokio::time::timeout(TIMEOUT, stream.read_exact(&mut address)).await??;
    let address = Ipv4Addr::from(address);
    if !is_address(address) {
        return stream.write_all(&[Answer::Refused as u8]).await;
    }
    let Ok(mut tcp) = from(address, database).await else {
        return stream.write_all(&[Answer::DatabaseUnreachable as u8]).await;
    };
    stream.write_all(&[Answer::Connected as u8]).await?;
    tokio::io::copy_bidirectional(&mut stream, &mut tcp).await?;
    Ok(())
}

async fn from(address: Ipv4Addr, database: SocketAddr) -> std::io::Result<TcpStream> {
    let socket = TcpSocket::new_v4()?;
    socket.bind((address, 0).into())?;
    let tcp = tokio::time::timeout(TIMEOUT, socket.connect(database)).await??;
    no_delay(&tcp);
    Ok(tcp)
}

#[cfg(test)]
#[path = "relay_tests.rs"]
mod tests;
