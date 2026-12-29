//! `banc update`: the same as the button of the window. The service does all
//! the work, and only installs what the release key signed.

use std::time::{Duration, Instant};

use banc_proto::local::{Request, Response, UpdatePhase, UpdateStatus};
use serde_json::json;

use crate::args::Options;
use crate::out::{self, Exit};
use crate::{service, status, text};

const POLL: Duration = Duration::from_millis(500);
/// For the check of a new version.
const CHECK: Duration = Duration::from_secs(90);
/// For the service to come back: the old version returns after two minutes.
const RESTART: Duration = Duration::from_secs(300);

pub fn run(options: &Options) -> anyhow::Result<Exit> {
    let Some(before) = service::status(options) else {
        anyhow::bail!("{}", service::silence(options));
    };
    if before.update.is_none() {
        return tell(options, &before.version, None, Exit::Failed);
    }
    if let Response::Error { code, message } = service::ask(options, &Request::CheckUpdate)? {
        out::complain(&text::error(&code, &message));
        return Ok(Exit::Failed);
    }
    let found = wait_for_check(options)?;
    match found.phase {
        UpdatePhase::Available | UpdatePhase::Failed if found.version.is_some() => {}
        // Someone else agreed already.
        UpdatePhase::Downloading | UpdatePhase::WaitingForResolve | UpdatePhase::Installing => {
            return follow(options, &before.version, &found);
        }
        phase => {
            let good = phase == UpdatePhase::UpToDate;
            return tell(options, &before.version, Some(&found), Exit::good_if(good));
        }
    }
    let version = found.version.as_deref().unwrap_or_default();
    let failed = if found.phase == UpdatePhase::Failed {
        " It failed here before."
    } else {
        ""
    };
    let question = format!(
        "Banc {version} is available, this machine has {}.{failed} Install it?",
        before.version
    );
    if !out::agrees(&question, options.yes)? {
        if options.json {
            tell(options, &before.version, Some(&found), Exit::Declined)?;
        }
        return Ok(Exit::Declined);
    }
    if let Response::Error { code, message } = service::ask(options, &Request::InstallUpdate)? {
        out::complain(&text::error(&code, &message));
        return Ok(Exit::Failed);
    }
    follow(options, &before.version, &found)
}

fn tell(
    options: &Options,
    version: &str,
    update: Option<&UpdateStatus>,
    exit: Exit,
) -> anyhow::Result<Exit> {
    if options.json {
        out::json(&json!({ "version": version, "update": update }))?;
    } else {
        out::line(&format!("Banc {version}: {}.", status::update(update)))?;
    }
    Ok(exit)
}

/// The check starts a moment after the request: the first looks may still
/// see the result of the last one, which is as good.
fn wait_for_check(options: &Options) -> anyhow::Result<UpdateStatus> {
    let start = Instant::now();
    loop {
        std::thread::sleep(POLL);
        let update = service::status(options).and_then(|status| status.update);
        if let Some(update) = update {
            if !matches!(update.phase, UpdatePhase::Pending | UpdatePhase::Checking) {
                return Ok(update);
            }
        }
        anyhow::ensure!(
            start.elapsed() < CHECK,
            "the check for a new version takes too long: try again later"
        );
    }
}

/// What one look at the service says of an installation.
#[derive(Debug, PartialEq, Eq)]
enum Look {
    Going(String),
    Installed,
    Failed(String),
}

/// `now`: its version and its update, `None` if it does not answer.
/// `was_away`: it stopped answering since the installation was asked.
fn judge(
    old: &str,
    wanted: &str,
    now: Option<(&str, Option<&UpdateStatus>)>,
    was_away: bool,
) -> Look {
    let Some((version, update)) = now else {
        return Look::Going(format!("installing {wanted}: the service restarts"));
    };
    if version == wanted || version != old {
        return Look::Installed;
    }
    let phase = update.map(|update| update.phase);
    if phase == Some(UpdatePhase::Failed) {
        return Look::Failed(status::update(update));
    }
    let busy = matches!(
        phase,
        Some(UpdatePhase::Downloading | UpdatePhase::WaitingForResolve | UpdatePhase::Installing)
    );
    if was_away && !busy {
        return Look::Failed(format!(
            "{wanted} did not work here, and {old} is back. `banc logs` says why"
        ));
    }
    Look::Going(status::update(update))
}

fn follow(options: &Options, old: &str, found: &UpdateStatus) -> anyhow::Result<Exit> {
    let wanted = found.version.clone().unwrap_or_default();
    let mut progress = out::Progress::new();
    let mut away: Option<Instant> = None;
    let mut was_away = false;
    let mut told = String::new();
    loop {
        let status = service::status(options);
        match (&status, away) {
            (None, None) => away = Some(Instant::now()),
            (None, Some(since)) if since.elapsed() > RESTART => {
                progress.end();
                out::complain(
                    "the service did not come back. Restart the machine, then see `banc doctor`",
                );
                return Ok(Exit::Failed);
            }
            (None, Some(_)) => {}
            (Some(_), _) => {
                was_away |= away.is_some();
                away = None;
            }
        }
        let now = status
            .as_ref()
            .map(|status| (status.version.as_str(), status.update.as_ref()));
        match judge(old, &wanted, now, was_away) {
            Look::Installed => {
                progress.end();
                let version = status.map_or(wanted, |status| status.version);
                if options.json {
                    out::json(&json!({ "version": version, "from": old }))?;
                } else {
                    out::line(&format!("Banc {version} is installed."))?;
                }
                return Ok(Exit::Good);
            }
            Look::Failed(why) => {
                progress.end();
                out::complain(&why);
                return Ok(Exit::Failed);
            }
            Look::Going(text) => {
                let text = if status
                    .as_ref()
                    .and_then(|status| status.update.as_ref())
                    .is_some_and(|update| update.phase == UpdatePhase::WaitingForResolve)
                {
                    format!("{text} (Ctrl-C stops waiting, not the update)")
                } else {
                    text
                };
                if text != told {
                    progress.show(&text);
                    told = text;
                }
            }
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(phase: UpdatePhase) -> UpdateStatus {
        UpdateStatus {
            phase,
            version: Some("1.1.0".to_owned()),
            error: Some("no answer".to_owned()),
        }
    }

    #[test]
    fn an_installation_seen_from_outside() {
        let look = |version: &str, phase, was_away| {
            judge(
                "1.0.0",
                "1.1.0",
                Some((version, Some(&update(phase)))),
                was_away,
            )
        };
        for phase in [
            UpdatePhase::Downloading,
            UpdatePhase::WaitingForResolve,
            UpdatePhase::Installing,
        ] {
            assert!(matches!(look("1.0.0", phase, false), Look::Going(_)));
            assert!(matches!(look("1.0.0", phase, true), Look::Going(_)));
        }
        assert!(matches!(
            judge("1.0.0", "1.1.0", None, false),
            Look::Going(_)
        ));
        assert_eq!(look("1.1.0", UpdatePhase::Pending, true), Look::Installed);
        // A newer one was published meanwhile.
        assert_eq!(look("1.2.0", UpdatePhase::Pending, true), Look::Installed);
    }

    #[test]
    fn the_old_version_that_comes_back_is_a_failure() {
        let look = |phase, was_away| {
            judge(
                "1.0.0",
                "1.1.0",
                Some(("1.0.0", Some(&update(phase)))),
                was_away,
            )
        };
        assert!(matches!(look(UpdatePhase::Failed, false), Look::Failed(_)));
        assert!(matches!(look(UpdatePhase::Pending, true), Look::Failed(_)));
        assert!(matches!(look(UpdatePhase::Checking, false), Look::Going(_)));
    }
}
