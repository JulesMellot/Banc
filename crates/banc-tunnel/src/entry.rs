//! The workstation's end: a local TCP port whose connections come out on
//! the server.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use iroh::endpoint::{Connection, RecvStream, SendStream};
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;
use tokio::task::JoinSet;

use crate::{abort, download, no_delay, upload, Status, MAX_CONNECTIONS};

/// Pause after a failed `accept`, out of file descriptors for example.
const ACCEPT_PAUSE: Duration = Duration::from_millis(200);

/// Why a TCP connection was not carried, or was cut.
#[derive(Debug, thiserror::Error)]
pub enum Failure {
    #[error("the server is unreachable: {0}")]
    Server(String),
    #[error("the server cannot reach its database")]
    Database,
    #[error("too many connections from this workstation")]
    Busy,
    #[error("the server keeps the library closed for this workstation")]
    Held,
    /// The connection worked, then was cut.
    #[error("connection cut: {0}")]
    Cut(#[from] std::io::Error),
}

/// What is known of the way to the database after each TCP connection.
pub type Report = Arc<dyn Fn(Result<(), Failure>) + Send + Sync>;

/// The single iroh connection that all the streams share. Opened for the
/// first TCP connection, and again after a cut.
pub(crate) struct Shared<D> {
    dial: D,
    connection: Mutex<Option<Connection>>,
}

impl<D, F> Shared<D>
where
    D: Fn() -> F,
    F: Future<Output = Result<Connection, String>>,
{
    pub(crate) fn new(dial: D) -> Self {
        Self {
            dial,
            connection: Mutex::new(None),
        }
    }

    /// Opens the iroh connection ahead of the first stream, or again after a
    /// cut.
    pub(crate) async fn prepare(&self) -> Result<(), Failure> {
        let mut current = self.connection.lock().await;
        if !current
            .as_ref()
            .is_some_and(|connection| connection.close_reason().is_none())
        {
            *current = None;
            *current = Some((self.dial)().await.map_err(Failure::Server)?);
        }
        Ok(())
    }

    /// Simultaneous callers wait for the same attempt.
    pub(crate) async fn open(&self) -> Result<(SendStream, RecvStream), Failure> {
        let mut current = self.connection.lock().await;
        if let Some(connection) = current.as_ref() {
            if let Ok(streams) = connection.open_bi().await {
                return Ok(streams);
            }
        }
        *current = None;
        let connection = (self.dial)().await.map_err(Failure::Server)?;
        let streams = connection
            .open_bi()
            .await
            .map_err(|error| Failure::Server(error.to_string()))?;
        *current = Some(connection);
        Ok(streams)
    }
}

/// Closes the iroh connection with the tunnel, without waiting for the
/// streams to let go of it.
pub(crate) struct CloseOnDrop<D>(pub(crate) Arc<Shared<D>>);

impl<D> Drop for CloseOnDrop<D> {
    fn drop(&mut self) {
        // Locked: an attempt is running, and is dropped with its task.
        if let Ok(mut connection) = self.0.connection.try_lock() {
            if let Some(connection) = connection.take() {
                connection.close(0u32.into(), b"tunnel closed");
            }
        }
    }
}

/// Carries the connections of `listener` through the connection that `dial`
/// opens, `first` before them if it was already accepted. Never ends by itself:
/// dropping the future closes every TCP connection and the iroh connection. The
/// port is the caller's.
///
/// `report` gets `Ok` when the database answers, and the reason otherwise.
pub async fn serve<D, F>(listener: &TcpListener, first: Option<TcpStream>, dial: D, report: Report)
where
    D: Fn() -> F + Send + Sync + 'static,
    F: Future<Output = Result<Connection, String>> + Send + 'static,
{
    let shared = Arc::new(Shared::new(dial));
    let _close = CloseOnDrop(shared.clone());
    let mut carried = JoinSet::new();
    let start = |carried: &mut JoinSet<()>, tcp: TcpStream| {
        let (shared, report) = (shared.clone(), report.clone());
        carried.spawn(async move {
            if let Err(failure) = carry(tcp, &shared, &report).await {
                report(Err(failure));
            }
        });
    };
    if let Some(tcp) = first {
        start(&mut carried, tcp);
    }
    loop {
        tokio::select! {
            Some(_) = carried.join_next(), if !carried.is_empty() => {}
            // Beyond the limit, new connections wait in the port's queue.
            accepted = listener.accept(), if carried.len() < MAX_CONNECTIONS => {
                let Ok((tcp, _)) = accepted else {
                    tokio::time::sleep(ACCEPT_PAUSE).await;
                    continue;
                };
                start(&mut carried, tcp);
            }
        }
    }
}

async fn carry<D, F>(mut tcp: TcpStream, shared: &Shared<D>, report: &Report) -> Result<(), Failure>
where
    D: Fn() -> F,
    F: Future<Output = Result<Connection, String>>,
{
    no_delay(&tcp);
    let (mut send, mut recv) = shared.open().await?;
    let (mut read, mut write) = tcp.split();
    // The client's first bytes leave without waiting for the status.
    let up = async { Ok(upload(&mut read, &mut send).await?) };
    let down = async {
        let status = recv.read_u8().await?;
        match Status::from_byte(status) {
            Some(Status::Connected) => report(Ok(())),
            Some(Status::DatabaseUnreachable) => return Err(Failure::Database),
            Some(Status::Busy) => return Err(Failure::Busy),
            Some(Status::Held) => return Err(Failure::Held),
            None => return Err(Failure::Server("unknown answer".to_owned())),
        }
        Ok(download(&mut recv, &mut write).await?)
    };
    let result = tokio::try_join!(up, down).map(|_| ());
    if result.is_err() {
        abort(&mut send, &mut recv);
    }
    result
}
