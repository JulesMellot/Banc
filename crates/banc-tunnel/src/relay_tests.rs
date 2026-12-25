use std::path::PathBuf;

use tokio::net::TcpListener;

use super::*;

struct Relay {
    _dir: tempfile::TempDir,
    socket: PathBuf,
}

fn relay(database: SocketAddr) -> Relay {
    let dir = tempfile::tempdir().unwrap();
    let socket = local::endpoint_in(dir.path(), "relay");
    let listener = LocalListener::bind(&socket).unwrap();
    tokio::spawn(serve(listener, database));
    Relay { _dir: dir, socket }
}

fn machine(number: i64) -> Ipv4Addr {
    banc_proto::collaborators::address(number).unwrap()
}

/// macOS only has 127.0.0.1, and the relay only runs beside PostgreSQL.
fn can_run() -> bool {
    is_supported() && banc_platform::loopback::is_present(machine(1).into())
}

#[tokio::test]
async fn the_database_sees_the_address_of_the_machine() {
    if !can_run() {
        return;
    }
    let database = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = relay(database.local_addr().unwrap());
    for number in [7, 300] {
        let (client, accepted) =
            tokio::join!(connect(&relay.socket, machine(number)), database.accept());
        let (mut tcp, seen) = accepted.unwrap();
        assert_eq!(seen.ip(), machine(number));
        let mut client = client.unwrap();
        client.write_all(b"hello").await.unwrap();
        let mut bytes = [0; 5];
        tcp.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"hello");
        tcp.write_all(b"world").await.unwrap();
        client.read_exact(&mut bytes).await.unwrap();
        assert_eq!(&bytes, b"world");
        // One end closes: the other one learns it.
        drop(tcp);
        assert_eq!(client.read(&mut bytes).await.unwrap_or(0), 0);
    }
}

/// Otherwise a workstation that left would keep a connection of PostgreSQL.
#[tokio::test]
async fn the_database_is_left_when_the_server_leaves() {
    if !can_run() {
        return;
    }
    let database = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = relay(database.local_addr().unwrap());
    let (client, accepted) = tokio::join!(connect(&relay.socket, machine(7)), database.accept());
    let (mut tcp, _) = accepted.unwrap();
    drop(client.unwrap());
    let mut byte = [0];
    let left = tokio::time::timeout(TIMEOUT, tcp.read(&mut byte)).await;
    assert_eq!(left.unwrap().unwrap(), 0);
}

#[tokio::test]
async fn only_the_address_of_a_machine() {
    let database = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = relay(database.local_addr().unwrap());
    for address in ["127.0.0.1", "127.0.0.2", "0.0.0.0", "192.0.2.1"] {
        let error = connect(&relay.socket, address.parse().unwrap())
            .await
            .err()
            .unwrap();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{address}");
    }
}

#[tokio::test]
async fn a_database_that_does_not_answer_is_told_apart_from_a_missing_relay() {
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let database = free.local_addr().unwrap();
    drop(free);
    let relay = relay(database);
    let error = connect(&relay.socket, machine(1)).await.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::HostUnreachable);

    let dir = tempfile::tempdir().unwrap();
    let nothing = local::endpoint_in(dir.path(), "nothing");
    let error = connect(&nothing, machine(1)).await.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::NotFound);
}
