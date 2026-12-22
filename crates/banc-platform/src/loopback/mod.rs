//! The local address on which Resolve finds the shared library.

use std::net::{IpAddr, UdpSocket};

#[cfg(target_os = "macos")]
mod macos;

/// Makes `ip`, a loopback address, usable on this machine. `true` if it had
/// to be added: Linux and Windows answer on the whole of 127.0.0.0/8, macOS
/// only on 127.0.0.1. macOS forgets the address when it restarts, so nothing
/// has to be cleaned up.
///
/// Runs a system command on macOS: not for an async thread.
pub fn ensure(ip: IpAddr) -> std::io::Result<bool> {
    if !ip.is_loopback() {
        return Err(std::io::Error::other("not a loopback address"));
    }
    // A UDP socket on a free port only fails if the address is missing.
    let Err(error) = UdpSocket::bind((ip, 0)) else {
        return Ok(false);
    };
    add(ip, error)?;
    Ok(true)
}

#[cfg(target_os = "macos")]
fn add(ip: IpAddr, _missing: std::io::Error) -> std::io::Result<()> {
    macos::add(ip)
}

#[cfg(not(target_os = "macos"))]
fn add(_ip: IpAddr, missing: std::io::Error) -> std::io::Result<()> {
    Err(missing)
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
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_tunnel_address_exists_already() {
        assert!(!ensure(IpAddr::from([127, 0, 0, 2])).unwrap());
    }
}
