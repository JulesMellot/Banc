//! The way between the Resolve of this machine and those of the team
//! (`banc_proto::collaborators`), only while Resolve has the shared library.
//!
//! A Resolve connects to its colleagues as soon as a project opens, and
//! closes it if one does not answer. So everything is ready before: the
//! agent listens on the address of every other machine, and is connected to
//! those that have the library open. It listens for the others too, since
//! what is sent to their address would otherwise reach the Resolve of this
//! machine, which listens on all of them.
//!
//! Nothing here can stop the library: without this, one person at a time can
//! still work in a project.

mod aliases;

use std::collections::HashMap;
use std::future::Future;
use std::net::SocketAddr;
use std::ops::RangeInclusive;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use banc_platform::loopback::{self, Hold};
use banc_proto::collaborators::{window, Collaborator, Team, FIRST_PORT, LAST_PORT};
use banc_proto::direct::callable;
use banc_proto::keys::PublicKey;
use banc_proto::local::Purpose;
use banc_proto::services::{Reply, Request};
use banc_tunnel::peer::{self, Lost, Way};
use iroh::endpoint::Connection;
use iroh::{Endpoint, EndpointAddr, RelayUrl};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinSet};

use crate::control::{self, relayed, Link};
use crate::lock;

use aliases::Aliases;

/// To reach another workstation, the relay included.
const DIAL: Duration = Duration::from_secs(8);
/// Pause after a failed `accept`, out of file descriptors for example.
const ACCEPT_PAUSE: Duration = Duration::from_millis(200);
/// Connections of colleagues that wait to be looked at.
const CALLS: usize = 8;
const CLOSED: u32 = 1;

type Dialing = Pin<Box<dyn Future<Output = Result<Connection, String>> + Send>>;
type Dial = Box<dyn Fn() -> Dialing + Send + Sync>;

/// Hands the connections of colleagues over to [`run`].
pub struct Calls {
    sender: mpsc::Sender<Connection>,
    receiver: crate::Mutex<Option<mpsc::Receiver<Connection>>>,
}

impl Default for Calls {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel(CALLS);
        Self {
            sender,
            receiver: crate::Mutex::new(Some(receiver)),
        }
    }
}

impl Calls {
    pub(crate) fn take(&self, connection: Connection) {
        if let Err(refused) = self.sender.try_send(connection) {
            close(&refused.into_inner());
        }
    }
}

fn close(connection: &Connection) {
    connection.close(CLOSED.into(), b"not now");
}

/// Gives back the local addresses that an agent added and did not take back:
/// it was stopped while Resolve was open.
pub(crate) async fn clean(state_dir: &Path) {
    Aliases::load(state_dir).clear().await;
}

/// Never ends. Dropping the future closes every port and connection; then
/// [`clean`] has to be called.
pub(crate) async fn run(
    endpoint: &Endpoint,
    relay: Option<RelayUrl>,
    state_dir: &Path,
    link: &Link,
    check: Duration,
) {
    let mut aliases = Aliases::load(state_dir);
    aliases.clear().await;
    let Some(mut calls) = lock(&link.calls.receiver).take() else {
        return std::future::pending().await;
    };
    let mut open = link.library_open.subscribe();
    loop {
        tokio::select! {
            known = async { open.wait_for(|open| *open).await.is_ok() } => {
                if !known {
                    return std::future::pending().await;
                }
            }
            Some(call) = calls.recv() => {
                close(&call);
                continue;
            }
        }
        let mut station = Station {
            endpoint,
            relay: relay.clone(),
            link,
            aliases: &mut aliases,
            team: None,
            held: HashMap::new(),
            colleagues: HashMap::new(),
            served: JoinSet::new(),
            serving: HashMap::new(),
            elsewhere: false,
            look: None,
            stale: true,
        };
        tokio::select! {
            () = station.follow(&mut calls, check) => {}
            () = async { let _ = open.wait_for(|open| !*open).await; } => {}
        }
        drop(station);
        aliases.clear().await;
    }
}

/// What the listeners of a colleague need to know at each connection.
struct Reach {
    open: AtomicBool,
    addresses: crate::Mutex<Vec<SocketAddr>>,
    /// Being connected to.
    preparing: AtomicBool,
}

struct Colleague {
    info: Collaborator,
    reach: Arc<Reach>,
    way: Arc<Way<Dial>>,
    listeners: JoinSet<()>,
    /// Ports that could not be opened yet.
    missing: Vec<u16>,
}

struct Station<'a> {
    endpoint: &'a Endpoint,
    relay: Option<RelayUrl>,
    link: &'a Link,
    aliases: &'a mut Aliases,
    team: Option<Team>,
    /// The ports below ours, so that the Resolve of this machine takes the
    /// one where the others look for it.
    held: HashMap<u16, Hold>,
    colleagues: HashMap<PublicKey, Colleague>,
    served: JoinSet<()>,
    serving: HashMap<PublicKey, AbortHandle>,
    /// See [`Request::Collaborators`].
    elsewhere: bool,
    /// Whether a project was just opened, for the port of Resolve to be
    /// looked at once.
    look: Option<bool>,
    /// The server has to be asked again.
    stale: bool,
}

impl Station<'_> {
    async fn follow(&mut self, calls: &mut mpsc::Receiver<Connection>, check: Duration) {
        let mut notices = self.link.collaborators.subscribe();
        let mut permissions = self.link.permissions.subscribe();
        let mut project = self.link.project_open.subscribe();
        project.mark_changed();
        let mut ticker = tokio::time::interval(check);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = ticker.tick() => {}
                _ = notices.changed() => self.stale = true,
                _ = permissions.changed() => self.stale = true,
                _ = project.changed() => {
                    self.look = Some(project.borrow_and_update().is_some());
                }
                Some(call) = calls.recv() => {
                    self.serve(call).await;
                    continue;
                }
                Some(_) = self.served.join_next(), if !self.served.is_empty() => continue,
            }
            if self.stale {
                self.ask().await;
            }
            self.look_for_resolve().await;
            if self.stale {
                self.ask().await;
            }
            self.settle().await;
        }
    }

    async fn ask(&mut self) {
        let request = Request::Collaborators {
            elsewhere: self.elsewhere,
        };
        // Offline: what is known still serves, as the library itself does,
        // and the next look asks again.
        let team = match self.link.request(request).await {
            Ok(Reply::Collaborators { team }) if team.is_valid() => team,
            Ok(Reply::Collaborators { .. }) => {
                tracing::warn!(name: "collaborators_refused", "the list of the team leads elsewhere: ignored");
                self.stale = false;
                return;
            }
            Ok(Reply::Refused) => {
                self.stale = false;
                return;
            }
            _ => return,
        };
        self.stale = false;
        self.adopt(team);
    }

    fn adopt(&mut self, team: Team) {
        self.link.learn_names(&team);
        self.colleagues.retain(|key, known| {
            team.machines.iter().any(|one| {
                one.key == *key
                    && one.address == known.info.address
                    && one.first_port == known.info.first_port
            })
        });
        let known = &self.colleagues;
        self.serving.retain(|key, task| {
            let stays = known.contains_key(key);
            if !stays {
                task.abort();
            }
            stays
        });
        for one in &team.machines {
            if one.key == self.endpoint.id() {
                continue;
            }
            if !self.colleagues.contains_key(&one.key) {
                let colleague = self.meet(one);
                self.colleagues.insert(one.key, colleague);
            }
            if let Some(known) = self.colleagues.get(&one.key) {
                known.reach.open.store(one.open, Ordering::Relaxed);
                *lock(&known.reach.addresses) = one.addresses.clone();
            }
        }
        self.team = Some(team);
    }

    fn meet(&self, info: &Collaborator) -> Colleague {
        let reach = Arc::new(Reach {
            open: AtomicBool::new(info.open),
            addresses: crate::Mutex::new(info.addresses.clone()),
            preparing: AtomicBool::new(false),
        });
        let (endpoint, relay, key) = (self.endpoint.clone(), self.relay.clone(), info.key);
        let (known, links) = (reach.clone(), self.link.links.clone());
        let dial: Dial = Box::new(move || {
            let mut addr = EndpointAddr::new(key);
            let mine: Vec<_> = endpoint.addr().ip_addrs().map(|a| a.ip()).collect();
            for address in callable(&lock(&known.addresses), &mine) {
                addr = addr.with_ip_addr(address);
            }
            // Both at once: iroh keeps the direct path when there is one.
            if let Some(url) = &relay {
                addr = addr.with_relay_url(url.clone());
            }
            let (endpoint, links) = (endpoint.clone(), links.clone());
            Box::pin(async move {
                let connecting = endpoint.connect(addr, peer::ALPN);
                let connection = tokio::time::timeout(DIAL, connecting)
                    .await
                    .map_err(|_| "timed out".to_owned())?
                    .map_err(|error| error.to_string())?;
                let purpose = control::Purpose::Peer(Purpose::Collaboration);
                links.follow(purpose, true, &connection);
                tracing::info!(name: "collaborator_linked", relayed = relayed(&connection), "connected to the workstation of a colleague");
                Ok(connection)
            })
        });
        Colleague {
            info: info.clone(),
            reach,
            way: Arc::new(Way::new(dial)),
            listeners: JoinSet::new(),
            missing: window(info.first_port).collect(),
        }
    }

    /// Opens what is not open yet, and connects again to whoever is there.
    async fn settle(&mut self) {
        let Some(team) = &self.team else {
            return;
        };
        // First: Resolve must not find a port below its own free.
        self.aliases.ensure(team.address.into()).await;
        for port in FIRST_PORT..team.first_port {
            if self.held.contains_key(&port) {
                continue;
            }
            match loopback::hold(team.address, port) {
                Ok(hold) => {
                    self.held.insert(port, hold);
                }
                Err(error) => tracing::debug!("holding port {port}: {error}"),
            }
        }
        for colleague in self.colleagues.values_mut() {
            if !colleague.missing.is_empty()
                && self.aliases.ensure(colleague.info.address.into()).await
            {
                colleague.listen().await;
            }
            colleague.prepare();
        }
    }

    /// Serves a colleague whose Resolve connects to the one of this machine.
    async fn serve(&mut self, call: Connection) {
        let key = call.remote_id();
        if !self.colleagues.contains_key(&key) {
            // Someone who has just joined the team?
            self.ask().await;
        }
        let Some(team) = &self.team else {
            return close(&call);
        };
        let Some(colleague) = self.colleagues.get(&key) else {
            tracing::warn!(name: "collaborator_refused", "a machine that is not in the team was refused");
            return close(&call);
        };
        let caller = colleague.info.address;
        let expected = window(team.first_port);
        // For our Resolve to see the call come from there.
        self.aliases.ensure(caller.into()).await;
        let task = self.served.spawn(async move {
            peer::serve(&call, caller, expected).await;
        });
        if let Some(old) = self.serving.insert(key, task) {
            old.abort();
        }
    }

    /// Whether the Resolve of this machine is where the others look for it.
    async fn look_for_resolve(&mut self) {
        // Without the team, nothing to compare with yet.
        let Some(expected) = self.team.as_ref().map(|team| window(team.first_port)) else {
            return;
        };
        let Some(project_open) = self.look.take() else {
            return;
        };
        let elsewhere = project_open && {
            let ports =
                tokio::task::spawn_blocking(|| loopback::listening(&(FIRST_PORT..=LAST_PORT)))
                    .await
                    .ok()
                    .flatten();
            is_elsewhere(&ports.unwrap_or_default(), &expected)
        };
        if elsewhere && !self.elsewhere {
            tracing::warn!(name: "collaborator_port_unexpected", number = expected.start(), "Resolve listens on another port than expected: colleagues cannot reach it");
        }
        self.stale |= elsewhere != self.elsewhere;
        self.elsewhere = elsewhere;
    }
}

/// Nobody listening says nothing: the project may not be shared.
fn is_elsewhere(listening: &[u16], expected: &RangeInclusive<u16>) -> bool {
    !listening.is_empty() && !listening.iter().any(|port| expected.contains(port))
}

impl Colleague {
    async fn listen(&mut self) {
        let mut missing = Vec::new();
        for port in std::mem::take(&mut self.missing) {
            match TcpListener::bind((self.info.address, port)).await {
                Ok(listener) => {
                    let (way, reach) = (self.way.clone(), self.reach.clone());
                    self.listeners.spawn(answer(listener, port, way, reach));
                }
                Err(error) => {
                    tracing::debug!("listening for a colleague on port {port}: {error}");
                    missing.push(port);
                }
            }
        }
        self.missing = missing;
    }

    /// In the background: nobody waits for a workstation that is slow to
    /// answer.
    fn prepare(&mut self) {
        while self.listeners.try_join_next().is_some() {}
        if !self.reach.open.load(Ordering::Relaxed)
            || self.reach.preparing.swap(true, Ordering::Relaxed)
        {
            return;
        }
        let (way, reach) = (self.way.clone(), self.reach.clone());
        self.listeners.spawn(async move {
            if let Err(error) = way.prepare().await {
                tracing::debug!("connecting to a colleague ahead: {error}");
            }
            reach.preparing.store(false, Ordering::Relaxed);
        });
    }
}

/// Carries what the Resolve of this machine sends to a colleague.
async fn answer(listener: TcpListener, port: u16, way: Arc<Way<Dial>>, reach: Arc<Reach>) {
    let mut carried = JoinSet::new();
    loop {
        tokio::select! {
            Some(_) = carried.join_next(), if !carried.is_empty() => {}
            accepted = listener.accept(), if carried.len() < peer::MAX_CONNECTIONS => {
                let Ok((tcp, _)) = accepted else {
                    tokio::time::sleep(ACCEPT_PAUSE).await;
                    continue;
                };
                if !reach.open.load(Ordering::Relaxed) {
                    // Still in the database after a crash, for example.
                    peer::reset(tcp);
                    continue;
                }
                let way = way.clone();
                carried.spawn(async move {
                    if let Err(lost) = way.carry(tcp, port).await {
                        let fault = match lost {
                            // Resolve closes its connections as it wants.
                            Lost::Cut(_) => return,
                            Lost::Unreachable(_) => "peer_unreachable",
                            Lost::NobodyThere => "resolve_unreachable",
                            Lost::Refused => "refused",
                        };
                        tracing::warn!(name: "collaborator_link_failed", fault, number = port, "a colleague's Resolve: {lost}");
                    }
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resolve_on_another_port_is_noticed() {
        let expected = window(50063);
        assert!(!is_elsewhere(&[], &expected), "nobody listens");
        assert!(!is_elsewhere(&[50063], &expected));
        assert!(!is_elsewhere(&[50059, 50066], &expected), "another program");
        assert!(is_elsewhere(&[50059], &expected));
        assert!(is_elsewhere(&[50067], &expected));
    }
}
