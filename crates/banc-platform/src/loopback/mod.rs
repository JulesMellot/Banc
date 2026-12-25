//! Local addresses: the one on which Resolve finds the shared library, and
//! those that stand for the colleagues' machines.

use std::net::{IpAddr, Ipv4Addr, TcpListener, UdpSocket};
use std::ops::RangeInclusive;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as os;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as os;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as os;

/// Whether a program can listen on `ip` here.
pub fn is_present(ip: IpAddr) -> bool {
    missing(ip).is_none()
}

/// A UDP socket on a free port only fails if the address is missing.
fn missing(ip: IpAddr) -> Option<std::io::Error> {
    UdpSocket::bind((ip, 0)).err()
}

/// Makes `ip`, a loopback address, usable on this machine. `true` if it had
/// to be added: Linux and Windows answer on the whole of 127.0.0.0/8, macOS
/// only on 127.0.0.1. macOS forgets the address when it restarts.
///
/// Runs a system command on macOS: not for an async thread.
pub fn ensure(ip: IpAddr) -> std::io::Result<bool> {
    if !ip.is_loopback() {
        return Err(std::io::Error::other("not a loopback address"));
    }
    let Some(error) = missing(ip) else {
        return Ok(false);
    };
    os::add(ip, error)?;
    Ok(true)
}

/// Takes back an address that [`ensure`] added. Never 127.0.0.1.
///
/// Runs a system command on macOS: not for an async thread.
pub fn remove(ip: IpAddr) -> std::io::Result<()> {
    if !ip.is_loopback() || ip == IpAddr::V4(Ipv4Addr::LOCALHOST) {
        return Err(std::io::Error::other("not an added loopback address"));
    }
    os::remove(ip)
}

/// A port that a program cannot listen on for all the addresses of this
/// machine, until this is dropped.
#[derive(Debug)]
pub struct Hold {
    _listener: TcpListener,
}

/// Takes `port` on `own`, a local address that nobody else uses, and answers
/// nothing there. That is enough on Linux, and on macOS for the programs of
/// the other users: the service is not the person's. Windows keeps nobody
/// away, and needs nothing (`is_pushed` in `banc-proto`).
pub fn hold(own: Ipv4Addr, port: u16) -> std::io::Result<Hold> {
    if !own.is_loopback() {
        return Err(std::io::Error::other("not a loopback address"));
    }
    TcpListener::bind((own, port)).map(|listener| Hold {
        _listener: listener,
    })
}

/// The ports of `range` on which some program listens for all the addresses
/// of this machine. `None` when the system does not tell.
///
/// Runs a system command on macOS and Windows: not for an async thread.
pub fn listening(range: &RangeInclusive<u16>) -> Option<Vec<u16>> {
    let mut ports = os::listening()?;
    ports.retain(|port| range.contains(port));
    ports.sort_unstable();
    ports.dedup();
    Some(ports)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_address_needs_nothing() {
        assert!(!ensure(IpAddr::from([127, 0, 0, 1])).unwrap());
    }

    #[test]
    fn only_loopback_addresses() {
        assert!(ensure(IpAddr::from([192, 0, 2, 1])).is_err());
        assert!(ensure(IpAddr::from([0, 0, 0, 0])).is_err());
        assert!(remove(IpAddr::from([192, 0, 2, 1])).is_err());
        assert!(remove(IpAddr::from([127, 0, 0, 1])).is_err());
        assert!(hold(Ipv4Addr::UNSPECIFIED, 0).is_err());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_tunnel_address_exists_already() {
        assert!(!ensure(IpAddr::from([127, 0, 0, 2])).unwrap());
        // Nothing was added: nothing goes.
        remove(IpAddr::from([127, 0, 0, 2])).unwrap();
        assert!(is_present(IpAddr::from([127, 0, 0, 2])));
    }

    #[test]
    fn a_program_that_listens_everywhere_is_seen() {
        let listener = TcpListener::bind("0.0.0.0:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(listening(&(port..=port)), Some(vec![port]));
        drop(listener);
        let local = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = local.local_addr().unwrap().port();
        assert_eq!(listening(&(port..=port)), Some(Vec::new()));
    }

    /// The same on macOS, but only between two users, seen by hand.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_held_port_pushes_whoever_listens_everywhere() {
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let held = hold(Ipv4Addr::LOCALHOST, port).unwrap();
        assert!(TcpListener::bind(("0.0.0.0", port)).is_err());
        assert_eq!(listening(&(port..=port)), Some(Vec::new()));
        drop(held);
        TcpListener::bind(("0.0.0.0", port)).unwrap();
    }
}
