//! One message to one address.

use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use iroh::tls::CaTlsConfig;
use reqwest::header::RETRY_AFTER;
use reqwest::redirect::Policy;
use reqwest::{Client, Response, StatusCode};
use serde::Serialize;

use super::address::{is_public, Address};
use super::message::{self, Body};

const PORT: u16 = 443;
const LOOKUP: Duration = Duration::from_secs(5);
const CONNECT: Duration = Duration::from_secs(5);
const TOTAL: Duration = Duration::from_secs(10);
/// A service may ask for more patience than that, and does not get it.
const MAX_WAIT: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Failure {
    /// No such name, no connection, or no valid certificate.
    Unreachable,
    /// The name leads to a private network.
    PrivateAddress,
    /// The service does not know this address any more, or refused the
    /// message.
    Refused,
    TooMany,
    Unavailable,
    /// Sent, without an answer in time. It may have arrived.
    NoAnswer,
}

impl Failure {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unreachable => "unreachable",
            Self::PrivateAddress => "private_address",
            Self::Refused => "refused",
            Self::TooMany => "too_many",
            Self::Unavailable => "unavailable",
            Self::NoAnswer => "no_answer",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sent {
    Arrived,
    /// Not to be sent again: it was refused, or may have arrived.
    Lost(Failure),
    /// Certainly not arrived. With the time the service asks for.
    Later(Failure, Option<Duration>),
}

type Found = Pin<Box<dyn Future<Output = io::Result<Vec<SocketAddr>>> + Send>>;
type Lookup = Arc<dyn Fn(&str) -> Found + Send + Sync>;

/// How the server gets out. Replaced in tests, where the services are on this
/// machine with a certificate of their own.
pub(crate) struct Outside {
    lookup: Lookup,
    allows: fn(IpAddr) -> bool,
    tls: CaTlsConfig,
}

impl Default for Outside {
    fn default() -> Self {
        Self {
            lookup: Arc::new(|host| {
                let host = host.to_owned();
                Box::pin(async move { Ok(tokio::net::lookup_host((host, PORT)).await?.collect()) })
            }),
            allows: is_public,
            // The image of the server has no authorities of its own.
            tls: CaTlsConfig::embedded(),
        }
    }
}

impl Outside {
    /// Every name leads to `found`, which `allows` accepts or not.
    #[cfg(test)]
    pub fn fake(found: SocketAddr, allows: fn(IpAddr) -> bool, tls: CaTlsConfig) -> Self {
        Self {
            lookup: Arc::new(move |_| Box::pin(async move { Ok(vec![found]) })),
            allows,
            tls,
        }
    }

    /// The addresses to connect to, all of them checked.
    async fn addresses(&self, address: &Address) -> Result<Vec<SocketAddr>, Sent> {
        let found = match address.ip() {
            Some(ip) => vec![SocketAddr::new(ip, PORT)],
            None => tokio::time::timeout(LOOKUP, (self.lookup)(address.host()))
                .await
                .ok()
                .and_then(Result::ok)
                .ok_or(Sent::Later(Failure::Unreachable, None))?,
        };
        let allowed: Vec<_> = found
            .into_iter()
            .filter(|found| (self.allows)(found.ip()))
            .collect();
        if allowed.is_empty() {
            return Err(Sent::Lost(Failure::PrivateAddress));
        }
        Ok(allowed)
    }

    /// A client for this message alone: the connections go to the addresses
    /// just checked, whatever the name says a moment later.
    fn client(&self, address: &Address, addresses: &[SocketAddr]) -> Option<Client> {
        let tls = self.tls.client_config(iroh::tls::default_provider()).ok()?;
        Client::builder()
            .tls_backend_preconfigured(tls)
            .https_only(true)
            .redirect(Policy::none())
            .no_proxy()
            .resolve_to_addrs(address.host(), addresses)
            .connect_timeout(CONNECT)
            .timeout(TOTAL)
            .user_agent("Banc")
            .build()
            .ok()
    }

    pub(crate) async fn send(&self, address: &Address, text: &str) -> Sent {
        let addresses = match self.addresses(address).await {
            Ok(addresses) => addresses,
            Err(sent) => return sent,
        };
        let Some(client) = self.client(address, &addresses) else {
            return Sent::Later(Failure::Unreachable, None);
        };
        let request = client.post(address.url());
        let request = match message::body(address.service, text) {
            Body::Json(json) => request.json(&json),
            Body::Text(text) => request.header("Title", message::title()).body(text),
        };
        // The error names the address: nothing of it goes further.
        match request.send().await {
            Ok(response) => judge(&response),
            Err(error) if error.is_connect() || error.is_builder() => {
                Sent::Later(Failure::Unreachable, None)
            }
            Err(_) => Sent::Lost(Failure::NoAnswer),
        }
    }
}

fn judge(response: &Response) -> Sent {
    let status = response.status();
    match status {
        _ if status.is_success() => Sent::Arrived,
        StatusCode::TOO_MANY_REQUESTS => Sent::Later(Failure::TooMany, wait_of(response)),
        StatusCode::INTERNAL_SERVER_ERROR
        | StatusCode::BAD_GATEWAY
        | StatusCode::SERVICE_UNAVAILABLE => Sent::Later(Failure::Unavailable, wait_of(response)),
        // Something before the service gave up waiting for it.
        _ if status.is_server_error() => Sent::Lost(Failure::NoAnswer),
        // A redirection is not followed.
        _ => Sent::Lost(Failure::Refused),
    }
}

fn wait_of(response: &Response) -> Option<Duration> {
    let seconds: f64 = response
        .headers()
        .get(RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let seconds = seconds.clamp(0.0, MAX_WAIT.as_secs_f64());
    Duration::try_from_secs_f64(seconds).ok()
}
