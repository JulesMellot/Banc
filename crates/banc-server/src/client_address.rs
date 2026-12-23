//! The address a request comes from, as far as it can be trusted.

use std::net::{IpAddr, Ipv6Addr};
use std::str::FromStr;

use axum::http::HeaderMap;
use serde::Deserialize;

const FORWARDED_FOR: &str = "x-forwarded-for";

/// `10.0.0.2` or `172.16.0.0/12`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Network {
    ip: IpAddr,
    prefix: u8,
}

impl TryFrom<String> for Network {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl FromStr for Network {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let refused = || format!("{text:?} is not an address or a network such as 172.16.0.0/12");
        let (ip, prefix) = match text.split_once('/') {
            Some((ip, prefix)) => (ip, Some(prefix)),
            None => (text, None),
        };
        let ip: IpAddr = ip.trim().parse().map_err(|_| refused())?;
        let longest = if ip.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix {
            Some(prefix) => prefix.trim().parse().map_err(|_| refused())?,
            None => longest,
        };
        // A /0 would believe anyone.
        if prefix == 0 || prefix > longest {
            return Err(refused());
        }
        Ok(Self { ip, prefix })
    }
}

impl Network {
    fn contains(self, ip: IpAddr) -> bool {
        match (self.ip, ip) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => {
                (u32::from(net) ^ u32::from(ip)).leading_zeros() >= u32::from(self.prefix)
            }
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                (u128::from(net) ^ u128::from(ip)).leading_zeros() >= u32::from(self.prefix)
            }
            _ => false,
        }
    }
}

/// The client's address, `None` when it is not known.
///
/// `X-Forwarded-For` is only read when `peer` is a trusted proxy, from the
/// right: each proxy appends the address it saw, and what is on the left may
/// come from the client. An internal address is that of a proxy nobody
/// declared, which every request shares: it does not tell clients apart.
pub fn client(peer: Option<IpAddr>, headers: &HeaderMap, trusted: &[Network]) -> Option<IpAddr> {
    let is_trusted = |ip: IpAddr| trusted.iter().any(|network| network.contains(ip));
    let mut client = peer?.to_canonical();
    if is_trusted(client) {
        let forwarded: Vec<&str> = headers
            .get_all(FORWARDED_FOR)
            .iter()
            .flat_map(|value| value.to_str().unwrap_or("").split(','))
            .collect();
        for hop in forwarded.into_iter().rev() {
            client = hop.trim().parse::<IpAddr>().ok()?.to_canonical();
            if !is_trusted(client) {
                break;
            }
        }
    }
    (!is_internal(client)).then_some(client)
}

fn is_internal(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            // 100.64.0.0/10 is shared by carriers and hosting platforms.
            let shared = ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64;
            ip.is_private() || ip.is_loopback() || ip.is_link_local() || shared
        }
        IpAddr::V6(ip) => {
            ip == Ipv6Addr::LOCALHOST || ip.is_unique_local() || ip.is_unicast_link_local()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn client_of(peer: &str, forwarded: &[&'static str], trusted: &[&str]) -> Option<String> {
        let mut headers = HeaderMap::new();
        for value in forwarded {
            headers.append(FORWARDED_FOR, HeaderValue::from_static(value));
        }
        let trusted: Vec<Network> = trusted.iter().map(|text| text.parse().unwrap()).collect();
        client(Some(peer.parse().unwrap()), &headers, &trusted).map(|ip| ip.to_string())
    }

    #[test]
    fn the_header_is_ignored_without_a_trusted_proxy() {
        let forged = ["198.51.100.9"];
        assert_eq!(
            client_of("203.0.113.5", &forged, &[]).as_deref(),
            Some("203.0.113.5")
        );
        // Coolify with nothing configured: the proxy's address, which says
        // nothing about the client.
        assert_eq!(client_of("172.18.0.3", &forged, &[]), None);
        assert_eq!(client_of("::ffff:172.18.0.3", &forged, &[]), None);
        assert_eq!(client(None, &HeaderMap::new(), &[]), None);
    }

    #[test]
    fn a_trusted_proxy_gives_the_address_it_saw() {
        let trusted = ["172.16.0.0/12"];
        let client = |forwarded: &[&'static str]| client_of("172.18.0.3", forwarded, &trusted);
        assert_eq!(client(&["198.51.100.9"]).as_deref(), Some("198.51.100.9"));
        // What the client wrote itself is on the left.
        assert_eq!(
            client(&["1.2.3.4, 198.51.100.9"]).as_deref(),
            Some("198.51.100.9")
        );
        assert_eq!(
            client(&["1.2.3.4", "198.51.100.9, 172.18.0.9"]).as_deref(),
            Some("198.51.100.9")
        );
        assert_eq!(client(&["198.51.100.9, unknown"]), None);
        assert_eq!(client(&[]), None);
        // The header of anyone else is not read.
        assert_eq!(
            client_of("203.0.113.5", &["198.51.100.9"], &trusted).as_deref(),
            Some("203.0.113.5")
        );
    }

    #[test]
    fn networks() {
        for refused in [
            "",
            "caddy",
            "10.0.0.0/33",
            "0.0.0.0/0",
            "10.0.0.0/x",
            "::/129",
        ] {
            assert!(refused.parse::<Network>().is_err(), "{refused}");
        }
        let network: Network = "fd00::/8".parse().unwrap();
        assert!(network.contains("fd12::1".parse().unwrap()));
        assert!(!network.contains("2001:db8::1".parse().unwrap()));
        assert!(!network.contains("10.0.0.1".parse().unwrap()));
        let one: Network = "10.0.0.2".parse().unwrap();
        assert!(one.contains("10.0.0.2".parse().unwrap()));
        assert!(!one.contains("10.0.0.3".parse().unwrap()));
    }
}
