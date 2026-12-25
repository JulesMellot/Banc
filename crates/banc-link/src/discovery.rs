//! Learns the public address of this machine, tells it to the others, and
//! goes back to a direct path after a fall to the relay.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use banc_proto::direct::{Host, Outside};
use iroh::dns::DnsResolver;
use iroh::endpoint::{presets, BindError, Builder, QuicTransportConfig};
use iroh::unstable_net_report::NetReport;
use iroh::{Endpoint, RelayConfig, RelayMap, RelayMode, RelayUrl, Watcher};
use tokio::sync::{mpsc, watch};
use tokio::time::{sleep, sleep_until, timeout, Instant};

use crate::links::Count;
use crate::names::{self, Names};
use crate::plan::Tries;
use crate::Links;

/// A silent path is given up after this. iroh sends something every 5
/// seconds on each path, and the rest is for a machine too busy to answer at
/// once. Its own default is 15 seconds, during which nothing goes through.
const SILENT_PATH: Duration = Duration::from_secs(8);
/// For the answers to a question. iroh waits 3 seconds for each service.
const ANSWERS: Duration = Duration::from_secs(6);
/// No answer means nothing before that.
const TOO_SOON: Duration = Duration::from_millis(200);
/// Between two questions, whatever asks for them.
const PAUSE: Duration = Duration::from_secs(1);
/// For the others to forget an address before it is given again.
const FORGET: Duration = Duration::from_millis(50);
/// How long the server shows its address after a call: a few trips.
const SHOWN: Duration = Duration::from_secs(2);
/// For the call to land, and the server to have answered it.
const LANDS: Duration = Duration::from_millis(150);
/// The server asks again before a call when it knows its address for longer.
const STILL_TRUE: Duration = Duration::from_secs(600);
/// A network that comes up changes several addresses in a row.
const SETTLE: Duration = Duration::from_millis(300);

/// What the last question taught.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Found {
    /// Over IPv4 only: with IPv6, an address of the machine is public.
    address: Option<SocketAddr>,
    /// Whether two services saw two ports. `None`: one answer or none.
    varies: Option<bool>,
}

impl Found {
    fn of(report: &NetReport) -> Self {
        Self {
            address: report.global_v4.map(SocketAddr::from),
            varies: report.mapping_varies_by_dest(),
        }
    }

    /// `asked`: at least one service had an address.
    fn outside(self, asked: bool) -> Outside {
        match self.address {
            Some(_) if self.varies == Some(true) => Outside::Changing,
            Some(_) => Outside::Open,
            None if asked => Outside::Blocked,
            None => Outside::Unknown,
        }
    }
}

/// One for each endpoint, made before it.
pub struct Discovery {
    map: RelayMap,
    names: Names,
    /// Others call this machine, which never calls: only those who call can
    /// try a direct path again.
    called: bool,
    hosts: watch::Sender<Vec<Host>>,
    outside: watch::Sender<Outside>,
    searching: watch::Sender<bool>,
    /// The public addresses known, which the others get by this code.
    given: Mutex<Vec<SocketAddr>>,
    /// Counts the calls of this machine to the others, which follow each new
    /// or repeated address.
    calls: watch::Sender<u64>,
    /// Counts the calls that machines announced to this one.
    announced: watch::Sender<u64>,
}

impl Default for Discovery {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Discovery {
    /// Asks nobody until [`Self::set_hosts`].
    pub fn new(relay: Option<RelayUrl>) -> Self {
        let map = RelayMap::empty();
        let new = Self {
            names: Names::new(map.clone()),
            map,
            called: false,
            hosts: watch::Sender::default(),
            outside: watch::Sender::new(Outside::Off),
            searching: watch::Sender::default(),
            given: Mutex::default(),
            calls: watch::Sender::default(),
            announced: watch::Sender::default(),
        };
        if let Some(url) = relay {
            new.set_relay(url);
        }
        new
    }

    /// Asks once, outside of any team, from an endpoint made for that.
    pub async fn check(&self, builder: Builder, hosts: &[Host]) -> Result<Checked, BindError> {
        // Stands for the relay of a team, and never answers. Without one that
        // takes its time, iroh forgets the answers as soon as it has them.
        let relay = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok();
        let address = relay.as_ref().and_then(|relay| relay.local_addr().ok());
        if let Some(url) = address.and_then(|address| format!("http://{address}").parse().ok()) {
            self.set_relay(url);
        }
        let endpoint = self.configure(builder).bind().await?;
        let (found, outside) = self.question(&endpoint, hosts).await;
        let from = endpoint.bound_sockets();
        endpoint.close().await;
        Ok(Checked {
            outside,
            from,
            seen: found.address.into_iter().collect(),
            same_port: found.varies.map(|varies| !varies),
        })
    }

    /// The relay of the team, before the endpoint is made.
    pub fn set_relay(&self, url: RelayUrl) {
        // It only answers over HTTPS: iroh would wait for its answer over
        // UDP each time.
        let config = RelayConfig::new(url.clone(), None);
        self.map.insert(url, Arc::new(config));
    }

    /// Other names than those of the system, for tests. `allows` tells which
    /// addresses a service may have: only public ones otherwise.
    #[must_use]
    pub fn with_names(mut self, system: DnsResolver, allows: fn(IpAddr) -> bool) -> Self {
        self.names = self.names.with(system, allows);
        self
    }

    /// For the server, which waits for the calls of the machines and keeps
    /// its address for itself in between.
    ///
    /// The host of its container may have no firewall. It then notes each
    /// packet that nobody there expects, and gives another port to what the
    /// container sends to the same place, for 30 seconds and more: the two
    /// never meet. So the server must send first. A machine that does not
    /// know where the server is only says where it is itself, through the
    /// relay, and iroh on the server sends to it. Then only, the server shows
    /// its address: see [`Self::expect_call`].
    #[must_use]
    pub fn called(mut self) -> Self {
        self.called = true;
        self
    }

    /// Prepares the endpoint: its relay, its names, and when it gives up a
    /// path that says nothing more.
    pub fn configure(&self, builder: Builder) -> Builder {
        let mode = if self.map.is_empty() {
            RelayMode::Disabled
        } else {
            RelayMode::Custom(self.map.clone())
        };
        let transport = QuicTransportConfig::builder()
            .default_path_max_idle_timeout(SILENT_PATH)
            .build();
        builder
            .relay_mode(mode)
            .dns_resolver(DnsResolver::custom(self.names.clone()))
            .transport_config(transport)
    }

    /// The services to ask. None: the discovery is off.
    pub fn set_hosts(&self, hosts: Vec<Host>) {
        self.hosts.send_if_modified(|known| {
            let changed = *known != hosts;
            *known = hosts;
            changed
        });
    }

    pub fn outside(&self) -> Outside {
        *self.outside.borrow()
    }

    pub fn subscribe(&self) -> watch::Receiver<Outside> {
        self.outside.subscribe()
    }

    /// Changes each time this machine called the others. The server must
    /// be told, with [`Self::expect_call`] on its side.
    pub fn calls(&self) -> watch::Receiver<u64> {
        let mut calls = self.calls.subscribe();
        // A call is made on each new connection too.
        if self.knows() {
            calls.mark_changed();
        }
        calls
    }

    /// A machine just called this one: its address may be shown.
    pub fn expect_call(&self) {
        self.announced.send_modify(|count| *count += 1);
    }

    /// Whether this machine knows a public address of its own.
    fn knows(&self) -> bool {
        let given = self.given.lock().unwrap_or_else(PoisonError::into_inner);
        !given.is_empty()
    }

    /// Whether more tries for a direct path are to come.
    pub fn is_searching(&self) -> bool {
        *self.searching.borrow()
    }

    fn set_outside(&self, outside: Outside) {
        let new = self
            .outside
            .send_if_modified(|known| std::mem::replace(known, outside) != outside);
        if new {
            tracing::info!(name: "outside_known", "the way out over UDP: {outside:?}");
        }
    }

    /// Never ends. Asks at the start, on another network, and while a link of
    /// `links` goes through the relay, more often when it is `busy`.
    pub async fn keep<K: Copy + PartialEq + Send + 'static>(
        &self,
        endpoint: &Endpoint,
        links: &Links<K>,
        mut busy: watch::Receiver<bool>,
    ) {
        // Without a relay, there is nothing to agree on a direct path through.
        if self.map.is_empty() {
            return std::future::pending().await;
        }
        let mut hosts = self.hosts.subscribe();
        hosts.mark_changed();
        let mut announced = self.announced.subscribe();
        let mut asked = Instant::now();
        let mut count = links.count();
        let mut addresses = endpoint.watch_addr();
        let mut network = self.network(endpoint);
        let mut tries = Tries::default();
        let mut seen = Count::default();
        let mut next = None;
        loop {
            let off = hosts.borrow().is_empty();
            let now = *count.borrow_and_update();
            tries.set_busy(*busy.borrow_and_update() || now.wanted > 0);
            if now.falls != seen.falls {
                tries.start_again();
                next = None;
            }
            // A direct link came back: nothing blocks it, whatever the last
            // question said.
            if now.relayed == 0 && seen.relayed > 0 && self.outside() == Outside::Blocked {
                self.set_outside(Outside::Unknown);
            }
            seen = now;
            let wait = (!off && now.relayed > 0).then(|| tries.wait()).flatten();
            self.searching.send_if_modified(|searching| {
                std::mem::replace(searching, wait.is_some()) != wait.is_some()
            });
            next = match wait {
                None => None,
                Some(wait) => {
                    let soon = Instant::now() + wait;
                    Some(next.map_or(soon, |next: Instant| next.min(soon)))
                }
            };
            tokio::select! {
                Ok(()) = hosts.changed() => {
                    let given = hosts.borrow_and_update().clone();
                    if given.is_empty() {
                        self.give(endpoint, Found::default()).await;
                        self.set_outside(Outside::Off);
                        continue;
                    }
                    self.ask(endpoint, &given, false).await;
                    asked = Instant::now();
                    network = self.network(endpoint);
                    tries.start_again();
                }
                Ok(()) = announced.changed(), if self.called && !off => {
                    if !self.knows() || asked.elapsed() > STILL_TRUE {
                        let given = hosts.borrow().clone();
                        self.ask(endpoint, &given, false).await;
                        asked = Instant::now();
                        network = self.network(endpoint);
                    }
                    self.show(endpoint).await;
                }
                Ok(_) = addresses.updated() => {
                    if self.network(endpoint) == network {
                        continue;
                    }
                    sleep(SETTLE).await;
                    network = self.network(endpoint);
                    if !off && !network.is_empty() {
                        tracing::debug!("another network");
                        let given = hosts.borrow().clone();
                        self.ask(endpoint, &given, false).await;
                        network = self.network(endpoint);
                        tries.start_again();
                    }
                }
                Ok(()) = count.changed() => continue,
                Ok(()) = busy.changed() => continue,
                () = sleep_until(next.unwrap_or_else(Instant::now)), if next.is_some() => {
                    // The server waits for a call once it knows its address.
                    if !self.called || !self.knows() {
                        let given = hosts.borrow().clone();
                        self.ask(endpoint, &given, true).await;
                        asked = Instant::now();
                    }
                    tries.made();
                }
            }
            next = None;
            sleep(PAUSE).await;
        }
    }

    /// The addresses of the machine itself, without those it was told.
    fn network(&self, endpoint: &Endpoint) -> BTreeSet<IpAddr> {
        let given = self.given.lock().unwrap_or_else(PoisonError::into_inner);
        let all = endpoint.addr();
        all.ip_addrs()
            .map(SocketAddr::ip)
            .filter(|ip| !given.iter().any(|given| given.ip() == *ip))
            .collect()
    }

    /// One question to every service, and what follows from the answers.
    /// With `again`, an address that did not change is given again: iroh then
    /// tries the direct paths at once instead of within a minute.
    async fn ask(&self, endpoint: &Endpoint, hosts: &[Host], again: bool) {
        // Nobody to tell the address to before that.
        endpoint.online().await;
        let (found, outside) = self.question(endpoint, hosts).await;
        self.set_outside(outside);
        // Without an answer, the address known may still be the right one.
        if outside == Outside::Blocked || outside == Outside::Unknown {
            return;
        }
        if !self.give(endpoint, found).await && again {
            self.give(endpoint, Found::default()).await;
            sleep(FORGET).await;
            self.give(endpoint, found).await;
        }
        if self.knows() {
            self.calls.send_modify(|count| *count += 1);
        }
    }

    /// Shows the address of the server for a moment.
    async fn show(&self, endpoint: &Endpoint) {
        let known = {
            let given = self.given.lock().unwrap_or_else(PoisonError::into_inner);
            given.clone()
        };
        sleep(LANDS).await;
        for address in &known {
            endpoint.add_external_addr(*address).await;
        }
        sleep(SHOWN).await;
        for address in &known {
            endpoint.remove_external_addr(address).await;
        }
    }

    async fn question(&self, endpoint: &Endpoint, hosts: &[Host]) -> (Found, Outside) {
        let mut watched = endpoint.net_report();
        // Marks the current one as seen.
        let _ = watched.get();
        // In a task of its own: iroh may replace a report within a
        // millisecond, before the main future of the program has its turn.
        let (found, mut reports) = mpsc::unbounded_channel();
        let watch = tokio::spawn(async move {
            while let Ok(report) = watched.updated().await {
                if found.send(report).is_err() {
                    return;
                }
            }
        });
        self.names.begin(hosts);
        let mut relays = hosts
            .iter()
            .filter_map(|host| {
                let url = names::url(host)?;
                let mut config = RelayConfig::from(url.clone());
                if let Some(quic) = &mut config.quic {
                    quic.port = host.port;
                }
                Some((url, Arc::new(config)))
            })
            .collect::<Vec<_>>();
        // Only the last one goes through the endpoint, which starts to ask
        // each time.
        let last = relays.pop();
        let url = last.as_ref().map(|(url, _)| url.clone());
        for (url, config) in relays {
            self.map.insert(url, config);
        }
        if let Some((url, config)) = last {
            endpoint.insert_relay(url, config).await;
        }
        let answered = async {
            loop {
                let report = reports.recv().await?;
                let (Some(report), Some(since)) = (report, self.names.asked_for()) else {
                    continue;
                };
                let found = Found::of(&report);
                // One that had begun before the question has nothing to say,
                // and may end just after it.
                if found.address.is_some() || since > TOO_SOON {
                    return Some(found);
                }
            }
        };
        let found = timeout(ANSWERS, answered).await.ok().flatten();
        watch.abort();
        let asked = self.names.end();
        // iroh gives what a service said to everyone, until it looks again.
        if let Some(url) = url.filter(|_| self.called) {
            endpoint.remove_relay(&url).await;
        }
        let found = found.unwrap_or_default();
        (found, found.outside(asked))
    }

    /// Tells the others to call here, except on the server, which only notes
    /// it. `false` if they know already.
    async fn give(&self, endpoint: &Endpoint, found: Found) -> bool {
        let new: Vec<_> = found.address.into_iter().collect();
        let old = {
            let mut given = self.given.lock().unwrap_or_else(PoisonError::into_inner);
            if *given == new {
                return false;
            }
            std::mem::replace(&mut *given, new.clone())
        };
        if self.called {
            return true;
        }
        for address in old.iter().filter(|old| !new.contains(old)) {
            endpoint.remove_external_addr(address).await;
        }
        for address in new.iter().filter(|new| !old.contains(new)) {
            endpoint.add_external_addr(*address).await;
        }
        true
    }
}

/// What [`check`] saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub outside: Outside,
    /// The ports of this machine that were used.
    pub from: Vec<SocketAddr>,
    /// How the services saw them.
    pub seen: Vec<SocketAddr>,
    /// Whether two services saw the same port. `None`: only one answered.
    pub same_port: Option<bool>,
}

/// Asks the services once, from an endpoint made for that, and links to
/// nobody.
pub async fn check(hosts: &[Host]) -> Result<Checked, BindError> {
    let builder = Endpoint::builder(presets::Minimal);
    Discovery::default().check(builder, hosts).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_answers_say() {
        let known = Found {
            address: Some("5.6.7.8:4000".parse().unwrap()),
            ..Found::default()
        };
        assert_eq!(known.outside(true), Outside::Open);
        let varies = Found {
            varies: Some(true),
            ..known
        };
        assert_eq!(varies.outside(true), Outside::Changing);
        assert_eq!(Found::default().outside(true), Outside::Blocked);
        assert_eq!(
            Found::default().outside(false),
            Outside::Unknown,
            "no name was found: no Internet, or the names are blocked"
        );
    }
}
