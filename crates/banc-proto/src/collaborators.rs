//! The way between the Resolves that share a project.
//!
//! Besides the library, the Resolves of the people in one project connect to
//! each other. Each one gives the others the address that PostgreSQL sees,
//! and a port: the first free one from [`FIRST_PORT`]. Banc gives each
//! machine its own [`address`], which means nothing outside of Banc, and the
//! agents carry what is sent there.
//!
//! The ports follow from a rule, since a Resolve connects as soon as a
//! project opens: there is no time to ask. Where Banc listening beside
//! Resolve pushes it to the next port ([`is_pushed`]), each machine gets
//! ports of its own, and its agent holds every port below.

use std::net::{Ipv4Addr, SocketAddr};
use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::keys::PublicKey;
use crate::machine::Os;
use crate::services::MAX_ADDRS;

/// The ports of Resolve's collaboration, as Blackmagic Design gives them.
pub const FIRST_PORT: u16 = 50059;
pub const LAST_PORT: u16 = 50314;
/// Ports of one machine: Resolve skips those that another program holds.
pub const WINDOW: u16 = 4;

/// Most machines in a [`Team`]. Each one costs [`WINDOW`] listening ports
/// while Resolve runs, and macOS lets a service open 256 files.
pub const MAX_MACHINES: usize = 32;

/// Most [`OlderResolve`]s in one answer, for it to fit in a frame.
pub const MAX_OLDER: usize = 16;

/// The address of a machine in the shared library, from its number, which
/// never changes. `None` beyond what fits.
pub fn address(machine: i64) -> Option<Ipv4Addr> {
    let number = u16::try_from(machine).ok()?;
    if number == 0 || number == u16::MAX {
        return None;
    }
    let [high, low] = number.to_be_bytes();
    Some(Ipv4Addr::new(127, 77, high, low))
}

/// Whether [`address`] can give this one. It leaves out 127.0.0.1, where the
/// programs of a machine are, and the address of the library.
pub fn is_address(ip: Ipv4Addr) -> bool {
    let [a, b, high, low] = ip.octets();
    (a, b) == (127, 77) && address(i64::from(u16::from_be_bytes([high, low]))) == Some(ip)
}

/// Whether a port taken on another local address keeps Resolve, which
/// listens on all of them, from taking it too. Windows allows both. Linux
/// never does, and macOS does not between two users.
pub fn is_pushed(os: Os) -> bool {
    os != Os::Windows
}

/// The first port of a machine that has `before` pushed machines before it
/// in the team, revoked ones included, so that it never changes. `None` when
/// there are too many.
pub fn first_port(os: Os, before: usize) -> Option<u16> {
    let place = if is_pushed(os) {
        before.checked_add(1)?
    } else {
        0
    };
    let first = place
        .checked_mul(usize::from(WINDOW))?
        .checked_add(usize::from(FIRST_PORT))?;
    u16::try_from(first)
        .ok()
        .filter(|first| is_first_port(*first))
}

fn is_first_port(port: u16) -> bool {
    (FIRST_PORT..=LAST_PORT + 1 - WINDOW).contains(&port)
        && (port - FIRST_PORT).is_multiple_of(WINDOW)
}

/// Where the Resolve of a machine is expected.
pub fn window(first_port: u16) -> RangeInclusive<u16> {
    first_port..=first_port.saturating_add(WINDOW - 1)
}

/// Another machine of the team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collaborator {
    pub key: PublicKey,
    /// See [`address`].
    pub address: Ipv4Addr,
    pub first_port: u16,
    /// Its Resolve has the shared library open.
    pub open: bool,
    /// Where it may be reached directly.
    pub addresses: Vec<SocketAddr>,
    /// Its name in the team, to show. Empty from an older server.
    #[serde(default)]
    pub name: String,
}

/// What a workstation needs to know of the others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Team {
    /// Of the machine that asks.
    pub address: Ipv4Addr,
    pub first_port: u16,
    pub machines: Vec<Collaborator>,
}

impl Team {
    /// Checked by the workstation, which listens and connects on its word.
    pub fn is_valid(&self) -> bool {
        let mut taken = std::collections::HashSet::from([self.address]);
        let own = is_address(self.address) && is_first_port(self.first_port);
        own && self.machines.len() <= MAX_MACHINES
            && self.machines.iter().all(|machine| {
                is_address(machine.address)
                    && is_first_port(machine.first_port)
                    && machine.addresses.len() <= MAX_ADDRS
                    && taken.insert(machine.address)
            })
    }
}

/// Why a workstation cannot reach the others, nor be reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Apart {
    /// Its Banc is too old.
    Agent,
    /// The database of the server is too old: it concerns everyone.
    Server,
    /// Its Resolve is not on the ports expected.
    Port,
    /// From a newer server.
    #[serde(other)]
    Unknown,
}

/// A workstation in the shared library whose Resolve is older than another
/// one there. Both can open the same project, but they refuse to talk to
/// each other. It is information: nothing is refused for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OlderResolve {
    pub machine_id: i64,
    pub user: String,
    pub machine: String,
    pub version: String,
    /// A machine with the newest version, and this version.
    pub newer_machine: String,
    pub newer_version: String,
}

/// What two Resolves compare before they talk to each other: 21.0.4 refused
/// 21.1. Whether 21.0.3 would refuse 21.0.4 is not known, so the third number
/// is left out. `None` for what is not a version.
pub fn compared_version(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.trim().split('.').map(str::parse);
    let major = parts.next()?.ok()?;
    let minor = parts.next().unwrap_or(Ok(0)).ok()?;
    Some((major, minor))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_known_to_matter_is_compared() {
        assert_eq!(compared_version("21.0.4"), Some((21, 0)));
        assert_eq!(compared_version("21.1"), Some((21, 1)));
        assert_eq!(compared_version("21"), compared_version("21.0.4"));
        assert_eq!(compared_version("21.1.0"), compared_version("21.1.2"));
        assert!(compared_version("21.2") < compared_version("21.10"));
        for unknown in ["", "x", "21.x", "21."] {
            assert_eq!(compared_version(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn each_machine_has_its_address() {
        assert_eq!(address(1), Some(Ipv4Addr::new(127, 77, 0, 1)));
        assert_eq!(address(258), Some(Ipv4Addr::new(127, 77, 1, 2)));
        for machine in [i64::MIN, -1, 0, 65_535, 65_536, i64::MAX] {
            assert_eq!(address(machine), None, "{machine}");
        }
        for machine in [1, 255, 256, 65_534] {
            assert!(is_address(address(machine).unwrap()));
        }
        for refused in [
            "127.0.0.1",
            "127.0.0.2",
            "127.77.0.0",
            "127.77.255.255",
            "10.77.0.1",
            "0.0.0.0",
        ] {
            assert!(!is_address(refused.parse().unwrap()), "{refused}");
        }
    }

    #[test]
    fn a_pushed_machine_has_ports_of_its_own() {
        assert_eq!(first_port(Os::Windows, 0), Some(50059));
        assert_eq!(first_port(Os::Windows, 40), Some(50059));
        assert_eq!(first_port(Os::Macos, 0), Some(50063));
        assert_eq!(first_port(Os::Linux, 1), Some(50067));
        assert_eq!(first_port(Os::Linux, 62), Some(50311));
        assert_eq!(*window(50311).end(), LAST_PORT);
        assert_eq!(first_port(Os::Linux, 63), None);
        assert_eq!(first_port(Os::Linux, usize::MAX), None);
    }

    #[test]
    fn a_team_that_leads_elsewhere_is_refused() {
        let key = crate::keys::SecretKey::from_bytes(&[1; 32]).public();
        let machine = |address: [u8; 4], first_port| Collaborator {
            key,
            address: address.into(),
            first_port,
            open: true,
            addresses: Vec::new(),
            name: String::new(),
        };
        let team = |machines| Team {
            address: Ipv4Addr::new(127, 77, 0, 1),
            first_port: 50059,
            machines,
        };
        assert!(team(vec![machine([127, 77, 0, 2], 50063)]).is_valid());
        for (address, port) in [
            ([127, 77, 0, 1], 50059), // this machine
            ([127, 0, 0, 2], 50059),  // the library
            ([192, 0, 2, 1], 50059),
            ([127, 77, 0, 2], 5432),
            ([127, 77, 0, 2], 50060),
            ([127, 77, 0, 2], 50315),
        ] {
            assert!(!team(vec![machine(address, port)]).is_valid());
        }
        let twice = vec![machine([127, 77, 0, 2], 50059); 2];
        assert!(!team(twice).is_valid());
        let mut own = team(Vec::new());
        own.first_port = 22;
        assert!(!own.is_valid());
    }
}
