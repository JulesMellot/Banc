//! The agent's local endpoint, through which the interface talks to it.
//!
//! A Unix socket on Linux and macOS, a named pipe on Windows. Any local
//! user may connect: the agent decides what each request is allowed to do.

use std::path::Path;

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use unix as os;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as os;

/// A connection to the agent.
pub use os::ClientStream;
/// A connection accepted by the agent.
pub use os::ServerStream;

pub struct LocalListener {
    inner: os::Listener,
}

impl LocalListener {
    /// Starts listening. A leftover socket from a previous run is replaced.
    pub fn bind(endpoint: &Path) -> std::io::Result<Self> {
        Ok(Self {
            inner: os::Listener::bind(endpoint)?,
        })
    }

    pub async fn accept(&mut self) -> std::io::Result<ServerStream> {
        self.inner.accept().await
    }

    /// Stops listening. Returns the clients that had already connected:
    /// their requests still deserve an answer.
    pub async fn close(self) -> Vec<ServerStream> {
        self.inner.close().await
    }
}

/// Whether one side can end its data and still read, as on a TCP connection.
/// A named pipe cannot: the other side only learns the end once the whole
/// connection is dropped.
pub const fn closes_by_halves() -> bool {
    os::CLOSES_BY_HALVES
}

/// An endpoint private to a folder, for development and tests: a socket
/// file in it, or on Windows a pipe whose name is derived from it.
pub fn endpoint_in(dir: &Path, name: &str) -> std::path::PathBuf {
    os::endpoint_in(dir, name)
}

/// Waits until a closed endpoint no longer exists for the clients, once every
/// accepted connection is dropped. Gives up after a second.
pub async fn released(endpoint: &Path) {
    os::released(endpoint).await;
}

/// Connects to the agent.
pub async fn connect(endpoint: &Path) -> std::io::Result<ClientStream> {
    os::connect(endpoint).await
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    #[test]
    fn request_and_response() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let endpoint = test_endpoint(tmp.path());
        runtime.block_on(async {
            let mut listener = LocalListener::bind(&endpoint).unwrap();
            let server = async {
                let mut stream = listener.accept().await.unwrap();
                let mut buffer = [0; 4];
                stream.read_exact(&mut buffer).await.unwrap();
                stream.write_all(b"pong").await.unwrap();
                buffer
            };
            let client = async {
                let mut stream = connect(&endpoint).await.unwrap();
                stream.write_all(b"ping").await.unwrap();
                let mut buffer = [0; 4];
                stream.read_exact(&mut buffer).await.unwrap();
                buffer
            };
            let (received, answered) = tokio::join!(server, client);
            assert_eq!(&received, b"ping");
            assert_eq!(&answered, b"pong");
        });
    }

    #[test]
    fn closing_keeps_the_clients_already_connected_and_refuses_the_next() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let endpoint = test_endpoint(tmp.path());
        runtime.block_on(async {
            let listener = LocalListener::bind(&endpoint).unwrap();
            let mut client = connect(&endpoint).await.unwrap();
            client.write_all(b"ping").await.unwrap();

            let mut waiting = listener.close().await;
            assert_eq!(waiting.len(), 1);
            let mut stream = waiting.remove(0);
            let mut buffer = [0; 4];
            stream.read_exact(&mut buffer).await.unwrap();
            stream.write_all(b"pong").await.unwrap();
            drop(stream);
            client.read_exact(&mut buffer).await.unwrap();
            assert_eq!(&buffer, b"pong");
            drop(client);

            released(&endpoint).await;
            assert!(connect(&endpoint).await.is_err());
            LocalListener::bind(&endpoint).unwrap();
        });
    }

    #[test]
    fn closing_an_unused_endpoint_returns_nobody() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let endpoint = test_endpoint(tmp.path());
        runtime.block_on(async {
            let mut listener = LocalListener::bind(&endpoint).unwrap();
            // The agent stops while it waits for a client.
            let wait = std::time::Duration::from_millis(20);
            assert!(tokio::time::timeout(wait, listener.accept()).await.is_err());
            assert!(listener.close().await.is_empty());
            released(&endpoint).await;
            assert!(connect(&endpoint).await.is_err());
            LocalListener::bind(&endpoint).unwrap();
        });
    }

    fn test_endpoint(dir: &Path) -> std::path::PathBuf {
        endpoint_in(dir, "agent")
    }
}
