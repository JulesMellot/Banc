//! The server's end: each stream goes to the configured database.

use std::sync::Arc;
use std::time::Duration;

use iroh::endpoint::{Connection, RecvStream, SendStream};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::task::JoinSet;

use crate::{abort, download, no_delay, upload, Status, MAX_CONNECTIONS};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Serves one workstation until its iroh connection ends. `target` is the
/// database's `host:port`; `unreachable` is told when it does not answer.
/// `admit` is asked for each stream, and what it gives is kept until the
/// stream has ended. With `None`, nothing reaches the database.
///
/// Dropping the future cuts every TCP connection to the database.
pub async fn serve<P: Send + 'static>(
    connection: &Connection,
    target: &str,
    admit: impl Fn() -> Option<P>,
    unreachable: impl Fn(&std::io::Error) + Send + Sync + 'static,
) {
    let target: Arc<str> = target.into();
    let unreachable = Arc::new(unreachable);
    let mut streams = JoinSet::new();
    loop {
        tokio::select! {
            Some(_) = streams.join_next(), if !streams.is_empty() => {}
            stream = connection.accept_bi() => {
                let Ok((mut send, mut recv)) = stream else { return };
                let busy = streams.len() >= MAX_CONNECTIONS;
                let (target, unreachable) = (target.clone(), unreachable.clone());
                if busy {
                    // One byte always fits in a new stream's window.
                    let _ = refuse(&mut send, &mut recv, Status::Busy).await;
                    continue;
                }
                let Some(pass) = admit() else {
                    let _ = refuse(&mut send, &mut recv, Status::Held).await;
                    continue;
                };
                streams.spawn(async move {
                    let _pass = pass;
                    match connect(&target).await {
                        Ok(tcp) => {
                            if carry(tcp, &mut send, &mut recv).await.is_err() {
                                abort(&mut send, &mut recv);
                            }
                        }
                        Err(error) => {
                            unreachable(&error);
                            let _ = refuse(&mut send, &mut recv, Status::DatabaseUnreachable).await;
                        }
                    }
                });
            }
        }
    }
}

async fn connect(target: &str) -> std::io::Result<TcpStream> {
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(target)).await??;
    no_delay(&tcp);
    Ok(tcp)
}

async fn carry(
    mut tcp: TcpStream,
    send: &mut SendStream,
    recv: &mut RecvStream,
) -> std::io::Result<()> {
    send.write_all(&[Status::Connected as u8]).await?;
    let (mut read, mut write) = tcp.split();
    tokio::try_join!(upload(&mut read, send), download(recv, &mut write))?;
    Ok(())
}

async fn refuse(
    send: &mut SendStream,
    recv: &mut RecvStream,
    status: Status,
) -> std::io::Result<()> {
    let _ = recv.stop(crate::ABORTED.into());
    send.write_all(&[status as u8]).await?;
    send.flush().await?;
    let _ = send.finish();
    Ok(())
}
