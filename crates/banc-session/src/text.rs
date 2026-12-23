//! Interface text of the tray icon, read from the same `fr.json` as the
//! window: one place for all French text.

use std::collections::HashMap;

use banc_platform::tray::TrayStatus;
use banc_proto::local::{AgentStatus, Connection, TunnelState, UpdatePhase};

static FR: &str = include_str!("../../../ui/src/lib/i18n/fr.json");

pub struct Text(HashMap<String, String>);

impl Text {
    pub fn load() -> Self {
        Self(serde_json::from_str(FR).unwrap_or_default())
    }

    /// The text of `key`, or the key itself if missing (tests catch that).
    pub fn get(&self, key: &str) -> String {
        self.0.get(key).cloned().unwrap_or_else(|| key.to_owned())
    }

    /// What the icon says: a library that Resolve lost, then a new version, the agent's state otherwise.
    pub fn status(&self, status: Option<&AgentStatus>) -> TrayStatus {
        let available = status
            .and_then(|status| status.update.as_ref())
            .filter(|update| update.phase == UpdatePhase::Available)
            .and_then(|update| update.version.as_deref());
        // Resolve needs it at this moment: more urgent than a new version.
        let lost = status.is_some_and(|status| {
            matches!(
                status.tunnel,
                TunnelState::ServerUnreachable | TunnelState::DatabaseUnreachable
            )
        });
        if lost {
            return TrayStatus {
                line: self.get("tray.library_lost"),
                notice: Some(self.get("tray.library_badge")),
            };
        }
        match available {
            Some(version) => TrayStatus {
                line: self.get("tray.update").replace("{version}", version),
                notice: Some(self.get("tray.update_badge")),
            },
            None => TrayStatus {
                line: self.status_line(status),
                notice: None,
            },
        }
    }

    /// The files that two people changed, until someone opens the window.
    pub fn conflict(&self, paths: &[String]) -> Option<TrayStatus> {
        let line = match paths {
            [] => return None,
            [path] => {
                let file = path.rsplit('/').next().unwrap_or(path);
                self.get("tray.conflict").replace("{file}", file)
            }
            paths => self
                .get("tray.conflicts")
                .replace("{count}", &paths.len().to_string()),
        };
        Some(TrayStatus {
            line,
            notice: Some(self.get("tray.conflict_badge")),
        })
    }

    fn status_line(&self, status: Option<&AgentStatus>) -> String {
        let Some(status) = status else {
            return self.get("error.agent_unreachable");
        };
        match &status.enrollment {
            None => self.get("tray.not_enrolled"),
            Some(enrollment) => self.get(match enrollment.connection {
                Connection::Connecting => "connection.connecting",
                Connection::Connected => "connection.connected",
                Connection::Revoked => "connection.revoked",
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use banc_proto::keys::{Fingerprint, SecretKey};
    use banc_proto::local::{Enrollment, UpdateStatus};
    use banc_proto::machine::{Inventory, MachineRole, PersonRole};

    use super::*;

    #[test]
    fn every_key_exists() {
        let text = Text::load();
        for key in [
            "tray.open",
            "tray.quit",
            "tray.not_enrolled",
            "tray.update",
            "tray.update_badge",
            "tray.conflict",
            "tray.conflicts",
            "tray.conflict_badge",
            "tray.library_lost",
            "tray.library_badge",
            "error.agent_unreachable",
            "connection.connecting",
            "connection.connected",
            "connection.revoked",
        ] {
            assert_ne!(text.get(key), key, "{key} missing from fr.json");
        }
    }

    #[test]
    fn conflicts_are_announced() {
        let text = Text::load();
        assert_eq!(text.conflict(&[]), None);
        let one = ["Graphics/logo.png".to_owned()];
        let shown = text.conflict(&one).unwrap();
        assert!(shown.line.contains(" logo.png"), "{}", shown.line);
        assert!(shown.notice.is_some());
        let two = [one[0].clone(), "Audio/a.wav".to_owned()];
        let shown = text.conflict(&two).unwrap();
        assert!(shown.line.starts_with('2'), "{}", shown.line);
    }

    #[test]
    fn status_lines() {
        let text = Text::load();
        assert_eq!(text.status_line(None), text.get("error.agent_unreachable"));
        let mut status = AgentStatus {
            version: "0".to_owned(),
            enrollment: None,
            inventory: Inventory::default(),
            packages: None,
            update: None,
            tunnel: banc_proto::local::TunnelState::default(),
            latency_ms: None,
            volume: banc_proto::local::VolumeStatus::default(),
        };
        assert_eq!(
            text.status_line(Some(&status)),
            text.get("tray.not_enrolled")
        );
        status.enrollment = Some(Enrollment {
            server: "https://banc.example.com".to_owned(),
            machine_id: 1,
            name: "Station".to_owned(),
            machine_role: MachineRole::Workstation,
            person_role: PersonRole::Editor,
            admin_fingerprint: Fingerprint::of(&SecretKey::from_bytes(&[1; 32]).public()),
            connection: Connection::Connected,
        });
        assert_eq!(
            text.status_line(Some(&status)),
            text.get("connection.connected")
        );
        assert_eq!(text.status(Some(&status)).notice, None);

        let update = |phase| {
            Some(UpdateStatus {
                phase,
                version: Some("0.9.0".to_owned()),
                error: None,
            })
        };
        status.update = update(UpdatePhase::Available);
        let shown = text.status(Some(&status));
        assert!(shown.line.contains("0.9.0"), "{}", shown.line);
        assert!(shown.notice.is_some());
        status.tunnel = TunnelState::DatabaseUnreachable;
        let shown = text.status(Some(&status));
        assert_eq!(shown.line, text.get("tray.library_lost"));
        status.tunnel = TunnelState::Open;
        status.update = update(UpdatePhase::Downloading);
        assert_eq!(
            text.status(Some(&status)).line,
            text.get("connection.connected")
        );
    }
}
