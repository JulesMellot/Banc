//! The names of the discovery services, answered once per question.
//!
//! iroh asks for an address only to the relays it knows, and takes the
//! fastest of them as its own relay. A service of address discovery must
//! never become that. So it is known to iroh for the time of a question: at
//! the lookup of its name, which comes before the first packet, it is already
//! out of the list. When the answers are weighed, only the relay of the team
//! is left to choose from.
//!
//! A relay is also tried over HTTPS, a little later. These lookups get no
//! answer: the service only sees the question about the address.

use std::collections::HashSet;
use std::fmt;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use banc_proto::direct::{is_public, Host};
use iroh::dns::{BoxIter, DnsError, DnsResolver, Resolver, TxtRecordData};
use iroh::{RelayMap, RelayUrl};

/// iroh looks the name up at once for the address, and 200 ms later or more
/// for HTTPS.
const AT_ONCE: Duration = Duration::from_millis(150);
const LOOKUP: Duration = Duration::from_secs(3);

type Answer<T> = Pin<Box<dyn Future<Output = Result<BoxIter<T>, DnsError>> + Send>>;

pub(crate) fn url(host: &Host) -> Option<RelayUrl> {
    format!("https://{}", host.name).parse().ok()
}

#[derive(Default)]
struct Question {
    hosts: Vec<Host>,
    /// The name and the family of what was looked up already.
    seen: HashSet<(String, bool)>,
    first: Option<Instant>,
    /// Services that have an address to be asked at.
    found: usize,
}

/// The names of the endpoint: those of the services, and all the others.
#[derive(Clone)]
pub(crate) struct Names {
    map: RelayMap,
    question: Arc<Mutex<Question>>,
    system: DnsResolver,
    /// Which addresses a service may have.
    allows: fn(IpAddr) -> bool,
}

impl fmt::Debug for Names {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Names")
    }
}

impl Names {
    pub fn new(map: RelayMap) -> Self {
        Self {
            map,
            question: Arc::default(),
            system: DnsResolver::new(),
            allows: is_public,
        }
    }

    pub fn with(mut self, system: DnsResolver, allows: fn(IpAddr) -> bool) -> Self {
        (self.system, self.allows) = (system, allows);
        self
    }

    fn question(&self) -> MutexGuard<'_, Question> {
        self.question.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// To call before the services enter the list of relays.
    pub fn begin(&self, hosts: &[Host]) {
        *self.question() = Question {
            hosts: hosts.to_vec(),
            ..Question::default()
        };
    }

    /// Whatever happened, no service stays in the list. Tells whether one
    /// had an address.
    pub fn end(&self) -> bool {
        let question = std::mem::take(&mut *self.question());
        for url in question.hosts.iter().filter_map(url) {
            self.map.remove(&url);
        }
        question.found > 0
    }

    /// Since when iroh asks the services: `None` until it looked every one
    /// of them up.
    pub fn asked_for(&self) -> Option<Duration> {
        let question = self.question();
        let looked = |host: &Host| question.seen.iter().any(|(name, _)| *name == host.name);
        let all = question.hosts.iter().all(looked);
        question.first.filter(|_| all).map(|first| first.elapsed())
    }

    /// `None` for any other name. Otherwise, whether to answer.
    fn admit(&self, name: &str, v6: bool) -> Option<bool> {
        let name = name.trim_end_matches('.').to_ascii_lowercase();
        let mut question = self.question();
        let host = question.hosts.iter().find(|host| host.name == name)?;
        if let Some(url) = url(host) {
            self.map.remove(&url);
        }
        let now = Instant::now();
        let first = *question.first.get_or_insert(now);
        let new = question.seen.insert((name, v6));
        Some(new && now.duration_since(first) <= AT_ONCE)
    }

    fn found(&self, any: bool) {
        self.question().found += usize::from(any);
    }
}

impl Resolver for Names {
    fn lookup_ipv4(&self, host: String) -> Answer<Ipv4Addr> {
        let me = self.clone();
        // Before the first poll: what matters is when iroh asked.
        let admitted = me.admit(&host, false);
        Box::pin(async move {
            if admitted == Some(false) {
                return Ok(Box::new(std::iter::empty()) as BoxIter<Ipv4Addr>);
            }
            let found = me.system.lookup_ipv4(host, LOOKUP).await?;
            let found = found.filter_map(|ip| match ip {
                IpAddr::V4(ip) => Some(ip),
                IpAddr::V6(_) => None,
            });
            if admitted.is_none() {
                return Ok(Box::new(found.collect::<Vec<_>>().into_iter()) as BoxIter<Ipv4Addr>);
            }
            let found: Vec<_> = found.filter(|ip| (me.allows)((*ip).into())).collect();
            me.found(!found.is_empty());
            Ok(Box::new(found.into_iter()) as BoxIter<Ipv4Addr>)
        })
    }

    fn lookup_ipv6(&self, host: String) -> Answer<Ipv6Addr> {
        let me = self.clone();
        // A machine knows its public IPv6 address. Asked over both, iroh may
        // stop before two services said which IPv4 port they see.
        let service = me.admit(&host, true).is_some();
        Box::pin(async move {
            if service {
                return Ok(Box::new(std::iter::empty()) as BoxIter<Ipv6Addr>);
            }
            let found = me.system.lookup_ipv6(host, LOOKUP).await?;
            let found = found.filter_map(|ip| match ip {
                IpAddr::V4(_) => None,
                IpAddr::V6(ip) => Some(ip),
            });
            Ok(Box::new(found.collect::<Vec<_>>().into_iter()) as BoxIter<Ipv6Addr>)
        })
    }

    fn lookup_txt(&self, host: String) -> Answer<TxtRecordData> {
        let system = self.system.clone();
        Box::pin(async move {
            let found: Vec<_> = system.lookup_txt(host, LOOKUP).await?.collect();
            Ok(Box::new(found.into_iter()) as BoxIter<TxtRecordData>)
        })
    }

    fn clear_cache(&self) {
        self.system.clear_cache();
    }

    fn reset(&self) -> Box<dyn Resolver> {
        self.system.reset();
        Box::new(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_leaves_the_list_at_its_first_lookup_and_answers_once() {
        let team: RelayUrl = "https://banc.example".parse().unwrap();
        let map = RelayMap::from(team.clone());
        let names = Names::new(map.clone());
        let host: Host = "a.example".parse().unwrap();
        assert_eq!(names.admit("a.example", false), None, "no question yet");
        names.begin(std::slice::from_ref(&host));
        map.insert(
            url(&host).unwrap(),
            Arc::new(iroh::RelayConfig::from(url(&host).unwrap())),
        );
        assert_eq!(names.admit("banc.example", false), None);
        assert_eq!(map.len(), 2);
        assert!(names.asked_for().is_none());
        assert_eq!(names.admit("A.example.", false), Some(true));
        assert_eq!(map.urls::<Vec<_>>(), std::slice::from_ref(&team));
        assert!(names.asked_for().is_some());
        assert_eq!(names.admit("a.example", true), Some(true));
        assert_eq!(names.admit("a.example", false), Some(false));
        std::thread::sleep(AT_ONCE);
        names.question().seen.clear();
        assert_eq!(names.admit("a.example", true), Some(false), "HTTPS");
        assert!(!names.end());
        assert_eq!(names.admit("a.example", false), None);
        assert_eq!(map.urls::<Vec<_>>(), [team]);
    }
}
