//! `banc-server --check-udp`, in words: whether this machine can have direct
//! links without an open port.

use banc_link::Checked;
use banc_proto::direct::{Host, Outside};

/// `off`: the admin turned the discovery off, and the default services were
/// asked for this check only.
pub fn text(hosts: &[Host], off: bool, checked: &Checked) -> String {
    let asked: Vec<_> = hosts.iter().map(Host::to_string).collect();
    let list = |addresses: &[std::net::SocketAddr]| {
        let all: Vec<_> = addresses.iter().map(ToString::to_string).collect();
        if all.is_empty() {
            "none".to_owned()
        } else {
            all.join(", ")
        }
    };
    let (out, end) = match checked.outside {
        Outside::Open => (
            "works",
            "Direct links are possible from here, with no open port.",
        ),
        Outside::Changing => (
            "works",
            "The router in front gives another port to each destination: only machines\n\
             whose router lets everything in can have a direct link. The others go through\n\
             the relay, as before.",
        ),
        Outside::Blocked => (
            "BLOCKED: no answer came back",
            "Everything goes through the relay, as before. Look for a firewall that stops\n\
             outgoing UDP. No port has to be opened.",
        ),
        Outside::Off | Outside::Unknown => (
            "unknown: no service was found by its name",
            "Check that this machine resolves names, then try again.",
        ),
    };
    let same = match checked.same_port {
        Some(true) => "yes, by two services",
        Some(false) => "NO, each service saw another one",
        None => "unknown, fewer than two services answered",
    };
    let off = if off {
        "Banc does not use this now: address discovery is off.\n"
    } else {
        ""
    };
    format!(
        "Asked:           {}\n\
         Outgoing UDP:    {out}\n\
         From here:       {}\n\
         Seen outside as: {}\n\
         Same port seen:  {same}\n\n\
         {end}\n{off}",
        asked.join(", "),
        list(&checked.from),
        list(&checked.seen),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(outside: Outside, same_port: Option<bool>, off: bool) -> String {
        let hosts = ["a.example".parse().unwrap(), "b.example".parse().unwrap()];
        let seen = if matches!(outside, Outside::Open | Outside::Changing) {
            vec!["5.6.7.8:41000".parse().unwrap()]
        } else {
            Vec::new()
        };
        let checked = Checked {
            outside,
            from: vec!["0.0.0.0:41000".parse().unwrap()],
            seen,
            same_port,
        };
        text(&hosts, off, &checked)
    }

    #[test]
    fn each_outcome_says_what_follows() {
        let good = said(Outside::Open, Some(true), false);
        assert!(good.contains("5.6.7.8:41000") && good.contains("possible from here"));
        assert!(said(Outside::Changing, Some(false), false).contains("NO, each"));
        let blocked = said(Outside::Blocked, None, false);
        assert!(blocked.contains("BLOCKED") && blocked.contains("No port has to be opened"));
        assert!(said(Outside::Unknown, None, false).contains("resolves names"));
        assert!(said(Outside::Open, Some(true), true).contains("discovery is off"));
    }
}
