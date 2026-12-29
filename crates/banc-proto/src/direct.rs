//! Direct links: how two machines behind home routers reach each other
//! without the relay, and what can be said about it.
//!
//! A machine learns its public address by asking an outside service, over
//! QUIC, from the socket it uses for everything else. The service sees the
//! public address and the time, nothing else: no key, no name, no traffic.
//! The server names the services in its welcome, so that the admin decides
//! for the whole team.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::services::MAX_ADDRS;

/// Port of the address discovery of iroh relays.
pub const PORT: u16 = 7842;
/// Most services asked at once.
pub const MAX_HOSTS: usize = 4;
/// Public relays of n0, who write iroh, on both coasts of America. Two of
/// them, for one to replace the other, and to see whether both are told the
/// same port. They are asked for an address only, never used as relays.
pub const DEFAULT_HOSTS: [&str; 2] = ["use1-1.relay.n0.iroh.link", "usw1-1.relay.n0.iroh.link"];

/// A service that tells a machine its public address.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Host {
    pub name: String,
    pub port: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HostError {
    #[error("a service of address discovery is a domain name, with a port if it is not 7842")]
    Host,
    #[error("at most {MAX_HOSTS} services of address discovery")]
    TooMany,
}

impl FromStr for Host {
    type Err = HostError;

    /// Names only: what they lead to is checked at each question.
    fn from_str(text: &str) -> Result<Self, HostError> {
        let (name, port) = match text.split_once(':') {
            Some((name, port)) => (name, port.parse().map_err(|_| HostError::Host)?),
            None => (text, PORT),
        };
        let label = |label: &str| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        let last = name.rsplit('.').next().unwrap_or_default();
        let valid = port != 0
            && name.len() <= 253
            && name.contains('.')
            && name.split('.').all(label)
            // Otherwise an address, however it is written.
            && last.starts_with(|c: char| c.is_ascii_alphabetic());
        if !valid {
            return Err(HostError::Host);
        }
        Ok(Self {
            name: name.to_ascii_lowercase(),
            port,
        })
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.port {
            PORT => f.write_str(&self.name),
            port => write!(f, "{}:{port}", self.name),
        }
    }
}

/// The setting of the admin: nothing for the default services, `off`, or
/// services separated by commas.
pub fn setting(text: &str) -> Result<Vec<Host>, HostError> {
    let text = text.trim();
    let names: Vec<&str> = match text {
        "off" => return Ok(Vec::new()),
        "" => DEFAULT_HOSTS.to_vec(),
        _ => text.split(',').map(str::trim).collect(),
    };
    if names.len() > MAX_HOSTS {
        return Err(HostError::TooMany);
    }
    names.into_iter().map(str::parse).collect()
}

/// Port of the services that tell a browser its address: STUN (RFC 8489), the
/// only way that browsers know.
pub const STUN_PORT: u16 = 3478;
/// Two public services, of Cloudflare and of Nextcloud. They see an address
/// and the time, and carry nothing.
pub const DEFAULT_STUN: [&str; 2] = ["stun.cloudflare.com:3478", "stun.nextcloud.com:3478"];

/// The services for the links between a browser and a depot, from the setting
/// of the links between machines and from their own. Whoever turned the first
/// one off gets none, and whoever chose other services than the public ones is
/// not sent to them here.
pub fn for_browsers(machines: &str, own: &str) -> Result<Vec<Host>, HostError> {
    let (machines, own) = (machines.trim(), own.trim());
    let names: Vec<&str> = match (machines, own) {
        ("off", _) | (_, "off") => return Ok(Vec::new()),
        ("", "") => DEFAULT_STUN.to_vec(),
        (_, "") => return Ok(Vec::new()),
        _ => own.split(',').map(str::trim).collect(),
    };
    if names.len() > MAX_HOSTS {
        return Err(HostError::TooMany);
    }
    let named = |name: &str| match name.contains(':') {
        true => name.parse(),
        false => format!("{name}:{STUN_PORT}").parse(),
    };
    names.into_iter().map(named).collect()
}

/// What the server names, for a workstation: all of it or nothing.
pub fn hosts(given: &[String]) -> Result<Vec<Host>, HostError> {
    if given.len() > MAX_HOSTS {
        return Err(HostError::TooMany);
    }
    given.iter().map(|host| host.parse()).collect()
}

/// What a machine knows of its own way out to the Internet, over UDP.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outside {
    /// The admin turned the discovery off, or the server is too old for it.
    Off,
    /// Its public address is known, and is the same for everyone.
    Open,
    /// Each destination sees another port: nobody can be told where to call.
    Changing,
    /// No answer came back: UDP does not go out.
    Blocked,
    /// Not asked yet, no Internet, or from a newer version.
    #[default]
    #[serde(other)]
    Unknown,
}

/// Why a link goes through the relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The discovery is off.
    Off,
    /// UDP does not leave the network of this machine.
    BlockedHere,
    /// The router of this machine gives another port to each destination.
    ChangingHere,
    BlockedThere,
    ChangingThere,
    /// Banc is trying.
    Searching,
    /// Both sides look fine, and it did not work.
    #[serde(other)]
    Unknown,
}

/// The first reason that is enough by itself.
pub fn why(here: Outside, there: Outside, searching: bool) -> Why {
    match (here, there) {
        (Outside::Off, _) => Why::Off,
        (Outside::Blocked, _) => Why::BlockedHere,
        (_, Outside::Blocked) => Why::BlockedThere,
        // Possible all the same when the other side takes calls from any
        // port: tried first, then said.
        _ if searching => Why::Searching,
        (Outside::Changing, _) => Why::ChangingHere,
        (_, Outside::Changing) => Why::ChangingThere,
        (_, Outside::Off) => Why::Off,
        _ => Why::Unknown,
    }
}

/// The way that a link uses now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Way {
    pub relayed: bool,
    /// Since when, in seconds.
    pub since_secs: u64,
    /// Round trip, as the open connection measures it.
    pub latency_ms: Option<u32>,
    /// Only for a relayed link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
}

/// Whether this address is somewhere on the Internet, and nowhere closer.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        || is_shared(ip)
        || (a, b, c) == (192, 0, 0)
        // Relays towards IPv6, no longer in use.
        || (a, b, c) == (192, 88, 99)
        // Measurements between networks.
        || (a == 198 && (b == 18 || b == 19))
        // Reserved, and the broadcast.
        || a >= 240)
}

/// Shared by the customers of an operator.
fn is_shared(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let parts = ip.segments();
    if parts[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        // How a network without IPv4 reaches it: what counts is inside.
        let [a, b] = parts[6].to_be_bytes();
        let [c, d] = parts[7].to_be_bytes();
        return is_public_v4(Ipv4Addr::new(a, b, c, d));
    }
    // The part of the addresses that is given out. The loopback, the private
    // and local ones, and IPv4 written as IPv6 are elsewhere.
    parts[0] & 0xe000 == 0x2000
        // Teredo, benchmarks and other protocols.
        && !(parts[0] == 0x2001 && parts[1] < 0x0200)
        // Documentation.
        && !(parts[0] == 0x2001 && parts[1] == 0x0db8)
        && !(parts[0] == 0x3fff && parts[1] < 0x1000)
        // IPv4 inside, whichever it is.
        && parts[0] != 0x2002
}

/// The block of private addresses that this one belongs to.
fn private_block(ip: IpAddr) -> Option<u8> {
    match ip.to_canonical() {
        IpAddr::V4(ip) if is_shared(ip) => Some(1),
        IpAddr::V4(ip) if ip.is_private() => Some(ip.octets()[0]),
        IpAddr::V6(ip) if ip.is_unique_local() => Some(2),
        _ => None,
    }
}

/// Which addresses of another machine are worth a call: they come from the
/// server, or from the other machine through it, and neither is believed. A
/// call is a packet that nobody asked for, so it goes to the Internet, or to
/// a private network of the same kind as one of `mine`, and never to a port
/// of a system service. The public ones first.
pub fn callable(given: &[SocketAddr], mine: &[IpAddr]) -> Vec<SocketAddr> {
    let blocks: Vec<u8> = mine.iter().filter_map(|ip| private_block(*ip)).collect();
    let near = |ip: IpAddr| {
        // Two machines that are one: the tests, and nothing else.
        mine.contains(&ip) || private_block(ip).is_some_and(|block| blocks.contains(&block))
    };
    let mut kept: Vec<_> = given
        .iter()
        .take(MAX_ADDRS)
        .filter(|address| address.port() >= 1024 && (is_public(address.ip()) || near(address.ip())))
        .copied()
        .collect();
    kept.sort_by_key(|address| !is_public(address.ip()));
    kept
}

/// What a machine says of its own addresses: the public ones first, so that
/// they are never the ones left out.
pub fn announced(all: impl IntoIterator<Item = SocketAddr>) -> Vec<SocketAddr> {
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by_key(|address| !is_public(address.ip()));
    all.truncate(MAX_ADDRS);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> SocketAddr {
        text.parse().unwrap()
    }

    #[test]
    fn the_setting_of_the_admin() {
        assert_eq!(setting("off"), Ok(Vec::new()));
        let shown = |text| {
            setting(text)
                .unwrap()
                .iter()
                .map(Host::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(" "), DEFAULT_HOSTS);
        assert_eq!(
            shown("Relay.Example.com, b.example.com:3478"),
            ["relay.example.com", "b.example.com:3478"]
        );
        assert_eq!(
            setting("a.example,b.example,c.example,d.example,e.example"),
            Err(HostError::TooMany)
        );
    }

    #[test]
    fn browsers_ask_nobody_that_the_admin_did_not_accept() {
        let shown = |machines, own| {
            let hosts = for_browsers(machines, own).unwrap();
            hosts.iter().map(Host::to_string).collect::<Vec<_>>()
        };
        assert_eq!(shown("", " "), DEFAULT_STUN);
        for (machines, own) in [("off", ""), ("off", "a.example"), ("", "off")] {
            assert!(shown(machines, own).is_empty(), "{machines} {own}");
        }
        assert!(shown("relay.example.com", "").is_empty());
        assert_eq!(
            shown("relay.example.com", "a.example, b.example:3479"),
            ["a.example:3478", "b.example:3479"]
        );
        assert_eq!(for_browsers("", "10.0.0.1"), Err(HostError::Host));
        assert!(for_browsers("", "a.b,a.b,a.b,a.b,a.b").is_err());
    }

    #[test]
    fn a_service_has_a_name() {
        for wrong in [
            "",
            "localhost",
            "10.0.0.1",
            "0x7f.1",
            "[::1]",
            "::1",
            "a.example:0",
            "a.example:99999",
            "a.example/x",
            "user@a.example",
            "-a.example",
            "a..example",
            "a.example.",
        ] {
            assert_eq!(wrong.parse::<Host>(), Err(HostError::Host), "{wrong}");
        }
        assert!(hosts(&["a.example".into(), "127.0.0.1".into()]).is_err());
        assert_eq!(hosts(&[]), Ok(Vec::new()));
    }

    #[test]
    fn a_compromised_server_cannot_point_at_somebody_else() {
        let mine = ["192.168.1.20".parse().unwrap()];
        let kept = callable(
            &[
                at("192.168.1.30:50000"),
                at("127.0.0.1:5432"),
                at("127.77.0.4:50059"),
                at("0.0.0.0:4000"),
                at("169.254.169.254:8080"),
                at("224.0.0.251:5353"),
                at("255.255.255.255:4000"),
                at("5.6.7.8:41000"),
            ],
            &mine,
        );
        assert_eq!(kept, [at("5.6.7.8:41000"), at("192.168.1.30:50000")]);
        assert!(callable(&[at("10.0.0.5:50000"), at("172.17.0.2:50000")], &mine).is_empty());
        assert!(callable(&[at("5.6.7.8:53")], &mine).is_empty());
        assert!(callable(&[at("[::1]:4000"), at("[fe80::1]:4000")], &mine).is_empty());
        let many = vec![at("5.6.7.8:41000"); 100];
        assert_eq!(callable(&many, &mine).len(), MAX_ADDRS);
    }

    #[test]
    fn the_public_address_is_never_left_out() {
        let mut all: Vec<_> = (1..=20).map(|n| at(&format!("10.0.0.{n}:4000"))).collect();
        all.push(at("5.6.7.8:41000"));
        let said = announced(all);
        assert_eq!(said.len(), MAX_ADDRS);
        assert_eq!(said[0], at("5.6.7.8:41000"));
    }

    #[test]
    fn the_reason_is_the_first_that_is_enough() {
        use Outside::{Blocked, Changing, Off, Open, Unknown};
        for (here, there, searching, expected) in [
            (Off, Open, true, Why::Off),
            (Blocked, Blocked, true, Why::BlockedHere),
            (Open, Blocked, true, Why::BlockedThere),
            (Changing, Open, true, Why::Searching),
            (Changing, Open, false, Why::ChangingHere),
            (Open, Changing, false, Why::ChangingThere),
            (Open, Off, false, Why::Off),
            (Open, Open, false, Why::Unknown),
            (Unknown, Unknown, true, Why::Searching),
        ] {
            assert_eq!(why(here, there, searching), expected, "{here:?} {there:?}");
        }
    }

    #[test]
    fn a_word_of_a_newer_version_is_unknown() {
        assert_eq!(
            serde_json::from_str::<Outside>("\"tomorrow\"").unwrap(),
            Outside::Unknown
        );
        assert_eq!(
            serde_json::from_str::<Why>("\"tomorrow\"").unwrap(),
            Why::Unknown
        );
    }
}
