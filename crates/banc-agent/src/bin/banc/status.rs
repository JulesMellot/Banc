//! `banc status`: where Banc stands on this machine.

use banc_platform::{machine, volume};
use banc_proto::direct::{Way, Why};
use banc_proto::local::{
    AgentStatus, Connection, Enrollment, PeerWay, Purpose, TunnelState, UpdatePhase, UpdateStatus,
    VolumeState,
};
use banc_proto::machine::{Inventory, MachineRole, PersonRole};
use banc_proto::packages::{InstallerPhase, PackageReport, PackageState, WorkstationReport};
use serde_json::json;

use crate::args::Options;
use crate::out::{self, count, size, Exit};
use crate::service;

pub fn run(options: &Options) -> anyhow::Result<Exit> {
    let status = service::status(options);
    if options.json {
        out::json(&json!({ "version": banc_proto::VERSION, "service": status }))?;
        return Ok(Exit::good_if(status.is_some()));
    }
    let Some(status) = status else {
        out::complain(&service::silence(options));
        return Ok(Exit::Failed);
    };
    out::line(&text(&status, machine::resolve_state()))?;
    Ok(Exit::Good)
}

pub fn text(status: &AgentStatus, resolve_open: Option<bool>) -> String {
    let mut rows = vec![("Banc", version(status))];
    let Some(enrollment) = &status.enrollment else {
        rows.push(("Machine", machine_text(&status.inventory)));
        rows.push((
            "Team",
            "none yet: `banc enroll <link>` joins one".to_owned(),
        ));
        rows.push(("Update", update(status.update.as_ref())));
        return render(rows);
    };
    rows.push((
        "Machine",
        format!(
            "\"{}\", {}, {}",
            enrollment.name,
            role(enrollment),
            machine_text(&status.inventory)
        ),
    ));
    rows.push(("Team", team(enrollment, status)));
    rows.extend(peers(status).into_iter().map(|one| ("", one)));
    if enrollment.machine_role != MachineRole::Depot {
        rows.push(("Projects", projects_disk(status)));
        if !is_camera(status) {
            rows.push(("Resolve", resolve(status, resolve_open)));
            rows.push(("Library", library(status.tunnel).1.to_owned()));
        }
        if let Some(report) = &status.packages {
            rows.push(("Packages", packages(report)));
            let unsettled = report.packages.iter().filter(|one| !is_settled(one));
            rows.extend(unsettled.map(|one| ("", package(one))));
        }
    }
    rows.push(("Update", update(status.update.as_ref())));
    render(rows)
}

fn render(rows: Vec<(&str, String)>) -> String {
    let rows: Vec<_> = rows
        .into_iter()
        .map(|(name, text)| vec![name.to_owned(), text])
        .collect();
    out::table(&rows)
}

fn version(status: &AgentStatus) -> String {
    let own = banc_proto::VERSION;
    if status.version == own {
        own.to_owned()
    } else {
        format!("{} (this command is {own})", status.version)
    }
}

fn machine_text(inventory: &Inventory) -> String {
    format!("{} on {}", inventory.hostname, inventory.os_version)
}

/// Whether a camera assistant works here, without Resolve.
pub fn is_camera(status: &AgentStatus) -> bool {
    status.enrollment.as_ref().is_some_and(|enrollment| {
        enrollment.machine_role == MachineRole::Workstation
            && enrollment.person_role == PersonRole::Camera
    })
}

fn role(enrollment: &Enrollment) -> String {
    let person = match enrollment.person_role {
        PersonRole::Admin => "an admin",
        PersonRole::Editor => "an editor",
        PersonRole::Colorist => "a colorist",
        PersonRole::Camera => "a camera assistant",
    };
    match enrollment.machine_role {
        MachineRole::Depot => "depot".to_owned(),
        role => format!("{role} of {person}"),
    }
}

pub fn team(enrollment: &Enrollment, status: &AgentStatus) -> String {
    let server = &enrollment.server;
    match enrollment.connection {
        Connection::Connected => {
            let known = status.ways.as_ref().and_then(|ways| ways.server.as_ref());
            let link = match (known, status.latency_ms) {
                (Some(known), _) => format!(", {}", way(known)),
                (None, Some(ms)) => format!(", {ms} ms"),
                (None, None) => String::new(),
            };
            format!("connected to {server}{link}")
        }
        Connection::Connecting => format!("NOT CONNECTED to {server}, trying"),
        Connection::Revoked => format!("revoked by the admin of {server}"),
    }
}

/// How a link travels now, since when, and why it is relayed.
fn way(way: &Way) -> String {
    let mut text = if way.relayed {
        "through the relay".to_owned()
    } else {
        "direct".to_owned()
    };
    if let Some(ms) = way.latency_ms {
        text.push_str(&format!(", {ms} ms"));
    }
    text.push_str(&format!(", for {}", lasting(way.since_secs)));
    if let Some(why) = way.why.filter(|_| way.relayed) {
        text.push_str(&format!(" ({})", reason(why)));
    }
    text
}

pub fn lasting(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs} s"),
        60..3600 => format!("{} min", secs / 60),
        3600..86_400 => format!("{} h", secs / 3600),
        _ => count((secs / 86_400) as usize, "day"),
    }
}

/// Of this machine and the other one, as this machine sees them.
pub fn reason(why: Why) -> &'static str {
    match why {
        Why::Off => "direct links are off on the server, or its Banc is too old",
        Why::BlockedHere => "UDP does not leave the network of this machine",
        Why::ChangingHere => "the router here changes its port for each destination",
        Why::BlockedThere => "UDP does not leave the network of the other side",
        Why::ChangingThere => "the router of the other side changes its port for each destination",
        Why::Searching => "Banc is looking for a direct path",
        Why::Unknown => "no direct path was found",
    }
}

/// One line for each open link to another machine.
fn peers(status: &AgentStatus) -> Vec<String> {
    let Some(ways) = &status.ways else {
        return Vec::new();
    };
    let line = |peer: &PeerWay| {
        let name = match &peer.name {
            Some(name) => format!("\"{name}\""),
            None => "another machine".to_owned(),
        };
        let purpose = match peer.purpose {
            Purpose::Collaboration => "Resolve",
            Purpose::Files => "files",
            Purpose::Unknown => "other",
        };
        format!("{name} ({purpose}): {}", way(&peer.way))
    };
    ways.peers.iter().map(line).collect()
}

fn projects_disk(status: &AgentStatus) -> String {
    let disk = match &status.volume.disk {
        Some(disk) => format!(" (disk \"{disk}\")"),
        None => String::new(),
    };
    match status.volume.state {
        VolumeState::Absent => "no volume yet: the first `banc sync` creates it".to_owned(),
        VolumeState::Missing => format!("NOT THERE: plug in the disk of the projects{disk}"),
        VolumeState::Ready => {
            let free = status.inventory.storage.as_ref().map(|storage| {
                format!(
                    ", {} free of {}",
                    size(storage.available),
                    size(storage.total)
                )
            });
            let path = volume::path().display();
            format!("{path}{disk}{}", free.unwrap_or_default())
        }
        VolumeState::Unknown => "unknown".to_owned(),
    }
}

fn resolve(status: &AgentStatus, open: Option<bool>) -> String {
    let mut text = match &status.inventory.resolve {
        Some(resolve) => format!("{} installed", resolve.version),
        None => "not installed".to_owned(),
    };
    let report = status.packages.as_deref();
    if let Some(required) = report.and_then(|report| report.resolve_required.as_ref()) {
        text.push_str(&format!(", the team uses {required}"));
    }
    if report.is_some_and(|report| report.resolve_mismatch) {
        text.push_str(" (NOT THE SAME)");
    }
    if let Some(installer) = report.and_then(|report| report.resolve_installer.as_ref()) {
        let phase = match installer.phase {
            InstallerPhase::Downloading => Some("its installer is being downloaded"),
            InstallerPhase::Ready => Some("its installer is ready, in the Banc window"),
            InstallerPhase::WaitingForResolve => Some("it is installed once Resolve is closed"),
            InstallerPhase::Installing => Some("it is being installed"),
            InstallerPhase::Failed => Some("its installation failed, see the Banc window"),
            InstallerPhase::RestartNeeded => Some("restart the computer"),
            InstallerPhase::NoInstaller | InstallerPhase::Newer | InstallerPhase::Unknown => None,
        };
        if let Some(phase) = phase {
            text.push_str(&format!(", {phase}"));
        }
    }
    match open {
        Some(true) => text.push_str(", open"),
        Some(false) => text.push_str(", closed"),
        None => {}
    }
    text
}

/// Whether it is as it must be. `None`: nothing to say, for a team without a
/// shared library.
pub fn library(tunnel: TunnelState) -> (Option<bool>, &'static str) {
    match tunnel {
        TunnelState::Off => (None, "no shared library"),
        TunnelState::WaitingForResolve => (Some(true), "ready, opens with Resolve"),
        TunnelState::Open => (Some(true), "open"),
        TunnelState::PortTaken => (
            Some(false),
            "CLOSED: another program of this machine holds its port",
        ),
        TunnelState::PortFailed => (Some(false), "CLOSED: its port could not be opened"),
        TunnelState::ServerUnreachable => (Some(false), "the server does not answer"),
        TunnelState::DatabaseUnreachable => (Some(false), "the server does not reach its database"),
        TunnelState::Held => (None, "closed while the team changes its version of Resolve"),
        TunnelState::Unknown => (None, "unknown"),
    }
}

fn is_settled(package: &PackageReport) -> bool {
    matches!(
        package.state,
        PackageState::Installed | PackageState::Unavailable
    )
}

fn packages(report: &WorkstationReport) -> String {
    if let Some(refused) = &report.refused {
        return format!("THE LIST OF THE TEAM WAS REFUSED: {refused}");
    }
    let Some(version) = report.manifest_version else {
        return "the team has no list of software yet".to_owned();
    };
    let installed = report
        .packages
        .iter()
        .filter(|package| package.state == PackageState::Installed);
    format!(
        "{} installed, list {version} of the team",
        count(installed.count(), "package")
    )
}

/// One that is not in place, with the reason.
pub fn package(package: &PackageReport) -> String {
    let id = &package.id;
    let need = if package.required { "" } else { " (optional)" };
    match package.state {
        PackageState::Installed => format!("{id}{need}: installed"),
        PackageState::Unavailable => format!("{id}{need}: not for this machine"),
        PackageState::Pending => format!("{id}{need}: waits for its turn, or for Resolve to close"),
        PackageState::Failed => {
            let why = package.error.as_deref().unwrap_or("no reason given");
            format!("{id}{need}: FAILED, {why}")
        }
        PackageState::Manual => format!("{id}{need}: waits for you, see the Banc window"),
    }
}

pub fn update(status: Option<&UpdateStatus>) -> String {
    let Some(status) = status else {
        return "this build does not update itself".to_owned();
    };
    let version = status.version.as_deref().unwrap_or("a new version");
    match status.phase {
        UpdatePhase::Pending => "not checked yet".to_owned(),
        UpdatePhase::Checking => "looking for a new version".to_owned(),
        UpdatePhase::UpToDate => "up to date".to_owned(),
        UpdatePhase::Available => format!("{version} is available: `banc update` installs it"),
        UpdatePhase::Downloading => format!("downloading {version}"),
        UpdatePhase::WaitingForResolve => {
            format!("{version} is installed once DaVinci Resolve is closed")
        }
        UpdatePhase::Installing => format!("installing {version}"),
        UpdatePhase::Failed => {
            let why = status.error.as_deref().unwrap_or("no reason given");
            match &status.version {
                Some(version) => format!("FAILED for {version}: {why}"),
                None => format!("the last check FAILED: {why}"),
            }
        }
        UpdatePhase::Unknown => "unknown".to_owned(),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A workstation where all is well.
    pub fn healthy() -> AgentStatus {
        serde_json::from_value(json!({
            "version": banc_proto::VERSION,
            "enrollment": {
                "server": "https://banc.example.com", "machine_id": 1, "name": "MAC-LEA",
                "machine_role": "workstation", "person_role": "editor",
                "admin_fingerprint": banc_proto::keys::Fingerprint::of(
                    &banc_proto::keys::SecretKey::from_bytes(&[1; 32]).public()),
                "connection": "connected"
            },
            "inventory": { "hostname": "mac-lea", "os_version": "macOS 15",
                "resolve": { "version": "21.1" },
                "storage": { "available": 900_000_000_000u64, "total": 2_000_000_000_000u64 } },
            "packages": { "manifest_version": 4, "resolve_required": "21.1", "packages": [
                { "id": "neat-video", "state": "installed", "required": true }] },
            "update": { "phase": "up_to_date", "version": null, "error": null },
            "tunnel": "open", "latency_ms": 23,
            "volume": { "state": "ready", "disk": "SSD" }
        }))
        .unwrap()
    }

    #[test]
    fn a_healthy_workstation() {
        let text = text(&healthy(), Some(true));
        for part in [
            "\"MAC-LEA\", workstation of an editor, mac-lea on macOS 15",
            "connected to https://banc.example.com, 23 ms",
            "(disk \"SSD\"), 900.0 GB free of 2.0 TB",
            "21.1 installed, the team uses 21.1, open",
            "1 package installed, list 4 of the team",
            "Update    up to date",
        ] {
            assert!(text.contains(part), "{part}\n{text}");
        }
        assert!(!text.contains("NOT") && !text.contains("FAILED"), "{text}");
    }

    #[test]
    fn how_each_link_travels() {
        let mut status = healthy();
        status.ways = serde_json::from_value(json!({
            "server": { "relayed": true, "since_secs": 200, "latency_ms": 56,
                "why": "blocked_there" },
            "peers": [{ "key": banc_proto::keys::SecretKey::from_bytes(&[2; 32]).public(),
                "name": "PC-SAM", "purpose": "collaboration", "relayed": false,
                "since_secs": 7300, "latency_ms": 14 }]
        }))
        .unwrap();
        let text = text(&status, None);
        for part in [
            "through the relay, 56 ms, for 3 min (UDP does not leave the network of the other side)",
            "\"PC-SAM\" (Resolve): direct, 14 ms, for 2 h",
        ] {
            assert!(text.contains(part), "{part}\n{text}");
        }
        assert_eq!(lasting(86_400), "1 day");
        assert_eq!(lasting(59), "59 s");
    }

    #[test]
    fn what_is_wrong_is_visible() {
        let mut status = healthy();
        status.enrollment.as_mut().unwrap().connection = Connection::Connecting;
        status.volume.state = VolumeState::Missing;
        status.tunnel = TunnelState::PortTaken;
        let report = status.packages.as_mut().unwrap();
        report.resolve_mismatch = true;
        report.packages[0].state = PackageState::Failed;
        report.packages[0].error = Some("code 3".to_owned());
        let text = text(&status, None);
        for part in [
            "NOT CONNECTED",
            "plug in the disk of the projects (disk \"SSD\")",
            "(NOT THE SAME)",
            "neat-video: FAILED, code 3",
            "CLOSED: another program",
        ] {
            assert!(text.contains(part), "{part}\n{text}");
        }
    }

    #[test]
    fn a_machine_without_a_team_and_a_depot() {
        let mut status = healthy();
        status.enrollment.as_mut().unwrap().machine_role = MachineRole::Depot;
        let shown = text(&status, None);
        assert!(shown.contains("\"MAC-LEA\", depot"));
        assert!(
            !shown.contains("Resolve") && !shown.contains("Library"),
            "{shown}"
        );
        status.enrollment = None;
        assert!(text(&status, None).contains("banc enroll"));
    }

    #[test]
    fn every_phase_of_an_update() {
        let of = |phase, version: Option<&str>, error: Option<&str>| {
            update(Some(&UpdateStatus {
                phase,
                version: version.map(str::to_owned),
                error: error.map(str::to_owned),
            }))
        };
        assert!(of(UpdatePhase::Available, Some("1.2.0"), None).contains("banc update"));
        let failed = of(UpdatePhase::Failed, Some("1.2.0"), Some("no answer"));
        assert_eq!(failed, "FAILED for 1.2.0: no answer");
        assert!(of(UpdatePhase::Failed, None, Some("offline")).contains("last check"));
        assert_eq!(update(None), "this build does not update itself");
    }
}
