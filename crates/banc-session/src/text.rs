//! Interface text of the tray icon, read from the same `fr.json` as the
//! window: one place for all French text.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::sync::LazyLock;

use banc_platform::tray::TrayStatus;
use banc_proto::local::{AgentStatus, Connection, TunnelState, UpdatePhase};
use banc_proto::news::Notice;
use banc_proto::switchover::Step;
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, Visitor};

static FR: &str = include_str!("../../../ui/src/lib/i18n/fr.json");

/// The keys that this program reads, by their beginning. The file holds more
/// than two thousand texts for the window: none of them is kept here, where
/// they would stay in memory for the whole session.
const KEPT: [&str; 5] = [
    "tray.",
    "notice.",
    "queue.failed",
    "connection.",
    "error.agent_unreachable",
];

#[derive(Default)]
pub struct Text(HashMap<String, String>);

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Kept;
        impl<'de> Visitor<'de> for Kept {
            type Value = Text;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("the interface text")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Text, A::Error> {
                let mut kept = HashMap::new();
                while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                    if KEPT.iter().any(|start| key.starts_with(start)) {
                        kept.insert(key.into_owned(), map.next_value()?);
                    } else {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(Text(kept))
            }
        }
        deserializer.deserialize_map(Kept)
    }
}

impl Text {
    /// Read once: the icon asks for it every minute.
    pub fn load() -> &'static Self {
        static TEXT: LazyLock<Text> =
            LazyLock::new(|| serde_json::from_str(FR).unwrap_or_default());
        &TEXT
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
        if let Some(key) = status.and_then(change_of_version) {
            return TrayStatus {
                line: self.get(key),
                notice: Some(self.get("tray.switchover_badge")),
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

    /// What a notification said, for a system that may not have shown it.
    pub fn told(&self, notice: &Notice) -> TrayStatus {
        let line = self.get("tray.told").replace("{title}", &notice.title);
        TrayStatus {
            line: line.replace("{text}", &notice.text),
            notice: Some(self.get("tray.told_badge")),
        }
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

/// What the change of the version of Resolve asks of the person here.
fn change_of_version(status: &AgentStatus) -> Option<&'static str> {
    let report = status.packages.as_ref()?;
    let resolve_open = !matches!(
        status.tunnel,
        TunnelState::Off | TunnelState::WaitingForResolve | TunnelState::Unknown
    );
    match report.switchover.as_ref()?.step {
        Step::Closing if resolve_open => Some("tray.switchover_close"),
        Step::Open | Step::Upgrading | Step::Done if report.resolve_mismatch => {
            Some("tray.switchover_install")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use banc_proto::keys::{Fingerprint, SecretKey};
    use banc_proto::local::{Enrollment, UpdateStatus};
    use banc_proto::machine::{Inventory, MachineRole, PersonRole};
    use banc_proto::packages::WorkstationReport;
    use banc_proto::switchover::Standing;

    use super::*;

    fn status() -> AgentStatus {
        AgentStatus {
            version: "0".to_owned(),
            enrollment: None,
            inventory: Inventory::default(),
            packages: None,
            update: None,
            tunnel: banc_proto::local::TunnelState::default(),
            latency_ms: None,
            ways: None,
            volume: banc_proto::local::VolumeStatus::default(),
        }
    }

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
            "tray.told",
            "tray.told_badge",
            "tray.switchover_badge",
            "tray.switchover_close",
            "tray.switchover_install",
            "error.agent_unreachable",
            "connection.connecting",
            "connection.connected",
            "connection.revoked",
        ] {
            assert_ne!(text.get(key), key, "{key} missing from fr.json");
        }
    }

    #[test]
    fn only_the_texts_of_this_program_are_kept() {
        let text = Text::load();
        for key in banc_proto::news::KEYS {
            assert_ne!(text.get(key), *key, "{key}");
        }
        assert!(text.0.len() < 100, "{} texts", text.0.len());
    }

    #[test]
    fn a_notification_that_nobody_may_have_seen_stays_on_the_icon() {
        let shown = Text::load().told(&Notice {
            title: "Rendu terminé".to_owned(),
            text: "Film {title}".to_owned(),
        });
        assert_eq!(shown.line, "Rendu terminé : Film {title}");
        assert!(shown.notice.is_some());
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
        let mut status = status();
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

    #[test]
    fn a_change_of_version_says_what_to_do_here() {
        let text = Text::load();
        let look = |step, tunnel, resolve_mismatch| {
            let mut status = status();
            status.tunnel = tunnel;
            status.packages = Some(Box::new(WorkstationReport {
                resolve_mismatch,
                switchover: Some(Standing {
                    version: "21.2".to_owned(),
                    starts_at: 0,
                    step,
                    ready: true,
                    waits_for: None,
                    clock_off: false,
                }),
                ..WorkstationReport::default()
            }));
            text.status(Some(&status)).line
        };
        let nothing = text.get("tray.not_enrolled");
        let close = text.get("tray.switchover_close");
        let install = text.get("tray.switchover_install");
        let (open, closed) = (TunnelState::Open, TunnelState::WaitingForResolve);
        for (step, tunnel, mismatch, expected) in [
            (Step::Planned, open, false, &nothing),
            (Step::Closing, open, false, &close),
            (Step::Closing, TunnelState::Held, false, &close),
            (Step::Closing, closed, false, &nothing),
            (Step::BackingUp, closed, false, &nothing),
            (Step::Open, closed, true, &install),
            (Step::Done, closed, true, &install),
            (Step::Upgrading, open, false, &nothing),
        ] {
            assert_eq!(&look(step, tunnel, mismatch), expected, "{step:?}");
        }
    }
}
