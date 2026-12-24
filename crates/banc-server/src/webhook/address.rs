//! Which addresses the server agrees to call.
//!
//! The server stands next to PostgreSQL, on a network of containers. An admin
//! session must not be a way to reach them: only HTTPS, on its usual port,
//! towards a public address. The name is resolved here and the connection
//! goes to the addresses that were checked, so that a name cannot change its
//! mind in between.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use reqwest::Url;

use super::Service;

/// Longest address accepted.
const MAX_LEN: usize = 2048;

/// A checked address. Without `Debug`: it is a secret.
#[derive(Clone)]
pub(crate) struct Address {
    pub service: Service,
    url: Url,
}

/// Not an address of this service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Refused;

impl Address {
    pub fn new(service: Service, text: &str) -> Result<Self, Refused> {
        let text = text.trim();
        if text.len() > MAX_LEN {
            return Err(Refused);
        }
        let mut url = Url::parse(text).map_err(|_| Refused)?;
        url.set_fragment(None);
        let plain = url.scheme() == "https"
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none();
        if !plain || !is_of(service, &url) {
            return Err(Refused);
        }
        Ok(Self { service, url })
    }

    pub fn host(&self) -> &str {
        self.url.host_str().unwrap_or_default()
    }

    /// The address if the host is one, and not a name.
    pub fn ip(&self) -> Option<IpAddr> {
        let host = self.host();
        let host = host.strip_prefix('[').unwrap_or(host);
        host.strip_suffix(']').unwrap_or(host).parse().ok()
    }

    pub fn url(&self) -> Url {
        self.url.clone()
    }

    /// Only for the database.
    pub fn secret(&self) -> &str {
        self.url.as_str()
    }
}

fn is_of(service: Service, url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let mut path = url.path_segments().into_iter().flatten();
    match service {
        Service::Discord => {
            let known = [
                "discord.com",
                "ptb.discord.com",
                "canary.discord.com",
                "discordapp.com",
            ];
            let mut path = path.filter(|part| !is_version(part));
            known.contains(&host)
                && path.next() == Some("api")
                && path.next() == Some("webhooks")
                && path.filter(|part| !part.is_empty()).count() == 2
        }
        Service::Slack => {
            matches!(host, "hooks.slack.com" | "hooks.slack-gov.com")
                && path.next() == Some("services")
                && path.filter(|part| !part.is_empty()).count() == 3
        }
        // Anyone may run one. Its topic is the only part of the path.
        Service::Ntfy => {
            let topic = path.next().unwrap_or_default();
            path.next().is_none()
                && (1..=64).contains(&topic.len())
                && topic
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        }
    }
}

/// `v10`, in the addresses of Discord.
fn is_version(part: &str) -> bool {
    part.strip_prefix('v').is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
    })
}

/// Whether this address is somewhere on the Internet, and nowhere closer.
pub(crate) fn is_public(ip: IpAddr) -> bool {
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
        // Shared by the customers of an operator.
        || (a == 100 && (64..128).contains(&b))
        || (a, b, c) == (192, 0, 0)
        // Relays towards IPv6, no longer in use.
        || (a, b, c) == (192, 88, 99)
        // Measurements between networks.
        || (a == 198 && (b == 18 || b == 19))
        // Reserved, and the broadcast.
        || a >= 240)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn accepts(service: Service, url: &str) -> bool {
        Address::new(service, url).is_ok()
    }

    #[test]
    fn only_the_addresses_of_the_service() {
        for (service, url) in [
            (Service::Discord, "https://discord.com/api/webhooks/12/abc"),
            (
                Service::Discord,
                "https://discord.com/api/v10/webhooks/12/abc",
            ),
            (Service::Slack, " https://hooks.slack.com/services/T0/B0/x "),
            (Service::Ntfy, "https://ntfy.sh/our-team_1"),
            (Service::Ntfy, "https://ntfy.example.com/team?auth=abc"),
        ] {
            assert!(accepts(service, url), "{url}");
        }
        for (service, url) in [
            (Service::Discord, "http://discord.com/api/webhooks/12/abc"),
            (
                Service::Discord,
                "https://discord.com.evil.example/api/webhooks/12/abc",
            ),
            (
                Service::Discord,
                "https://discord.com:8443/api/webhooks/12/abc",
            ),
            (
                Service::Discord,
                "https://a:b@discord.com/api/webhooks/12/abc",
            ),
            (Service::Discord, "https://discord.com/api/webhooks/12"),
            (Service::Discord, "https://discord.com/api/users/12/abc"),
            (Service::Slack, "https://hooks.slack.com/triggers/T0/1/x"),
            (Service::Slack, "https://ntfy.sh/team"),
            (Service::Ntfy, "https://ntfy.sh/"),
            (Service::Ntfy, "https://ntfy.sh/a/b"),
            (Service::Ntfy, "https://postgres:5432/team"),
            (Service::Ntfy, "file:///etc/passwd"),
            (Service::Ntfy, "ntfy.sh/team"),
        ] {
            assert!(!accepts(service, url), "{url}");
        }
    }

    #[test]
    fn an_address_written_in_another_way_is_still_seen() {
        for url in [
            "https://127.0.0.1/t",
            "https://2130706433/t",
            "https://0x7f.1/t",
            "https://[::1]/t",
            "https://[::ffff:127.0.0.1]/t",
        ] {
            let address = Address::new(Service::Ntfy, url).ok().unwrap();
            assert!(address.ip().is_some_and(|ip| !is_public(ip)), "{url}");
        }
    }

    #[test]
    fn nothing_near_the_server_is_public() {
        for ip in [
            "0.0.0.0",
            "10.1.2.3",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.17.0.2",
            "172.31.255.255",
            "192.0.0.8",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:10.0.0.1",
            "::ffff:8.8.8.8",
            "::7f00:1",
            "64:ff9b::a00:1",
            "64:ff9b:1::808:808",
            "100::1",
            "2001::1",
            "2001:db8::1",
            "2002:7f00:1::",
            "3fff::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "1.1.1.1",
            "100.128.0.1",
            "162.159.135.232",
            "172.32.0.1",
            "198.20.0.1",
            "2606:4700::1111",
            "2001:4860:4860::8888",
            "64:ff9b::808:808",
        ] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }
}
