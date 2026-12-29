//! The news of the team on Discord, Slack or ntfy, if an admin wants it.
//!
//! Off by default, and then nothing is even written down. The events wait in
//! the database, a task sends them grouped, and never holds the database
//! while it does. A message that may have arrived is never sent again: a
//! second one is worse than a missing one.
//!
//! The address is a secret, since it lets anyone write to the channel. It is
//! read here to send, and appears nowhere else: not in an answer, a log or an
//! error.

pub(crate) mod address;
pub(crate) mod api;
mod message;
mod send;

use std::sync::Arc;
use std::time::Duration;

use banc_proto::news::Event;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tokio::sync::{watch, Notify};

use crate::state::AppState;
use crate::store::{parse, Result};

use address::Address;
use send::{Outside, Sent};

/// Events that wait, at most. The oldest give way.
const MAX_WAITING: i64 = 100;
/// An event that could not be sent for this long is no news, in seconds.
const TOO_OLD: i64 = 24 * 3600;
/// What happens together makes one message.
const GATHER: Duration = Duration::from_secs(5);
/// Between two tries, longer each time.
const PAUSES: &[Duration] = &[
    Duration::from_secs(60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(15 * 60),
    Duration::from_secs(3600),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Service {
    Discord,
    Slack,
    Ntfy,
}

impl Service {
    fn as_str(self) -> &'static str {
        match self {
            Self::Discord => "discord",
            Self::Slack => "slack",
            Self::Ntfy => "ntfy",
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("unknown service")]
pub(crate) struct UnknownService;

impl std::str::FromStr for Service {
    type Err = UnknownService;

    fn from_str(text: &str) -> std::result::Result<Self, UnknownService> {
        [Self::Discord, Self::Slack, Self::Ntfy]
            .into_iter()
            .find(|service| service.as_str() == text)
            .ok_or(UnknownService)
    }
}

/// The part of the webhook that lives in memory.
pub struct Webhook {
    events: Notify,
    /// The admin changed the address: no pause is worth keeping.
    changed: watch::Sender<()>,
    outside: Outside,
    /// See [`GATHER`] and [`PAUSES`]. Shorter in tests.
    gather: Duration,
    pauses: &'static [Duration],
}

impl Default for Webhook {
    fn default() -> Self {
        Self {
            events: Notify::new(),
            changed: watch::Sender::default(),
            outside: Outside::default(),
            gather: GATHER,
            pauses: PAUSES,
        }
    }
}

impl Webhook {
    pub(crate) fn wake(&self) {
        self.events.notify_one();
    }
}

// ----------------------------------------------------------- the database

pub(crate) struct Settings {
    pub address: Address,
    pub names: bool,
    pub language: banc_proto::language::Language,
}

pub(crate) fn settings(db: &Connection) -> Result<Option<Settings>> {
    let row = db
        .query_row(
            "SELECT service, url, names, language FROM webhook",
            [],
            |row| {
                Ok((
                    parse(row, 0)?,
                    row.get::<_, String>(1)?,
                    row.get(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    // An address that a newer check refuses counts for none.
    Ok(row.and_then(|(service, url, names, language)| {
        let address = Address::new(service, &url).ok()?;
        Some(Settings {
            address,
            names,
            language: banc_proto::language::Language::known(&language).unwrap_or_default(),
        })
    }))
}

/// Turns the webhook on, or off with `None`. What waited was for the previous
/// address.
pub(crate) fn set(db: &Connection, settings: Option<&Settings>) -> Result<()> {
    db.execute("DELETE FROM webhook_events", [])?;
    db.execute("DELETE FROM webhook", [])?;
    if let Some(settings) = settings {
        db.execute(
            "INSERT INTO webhook (id, service, url, names, language) VALUES (1, ?1, ?2, ?3, ?4)",
            params![
                settings.address.service.as_str(),
                settings.address.secret(),
                settings.names,
                settings.language.code
            ],
        )?;
    }
    Ok(())
}

/// Writes down an event to send. Nothing without a webhook.
pub(crate) fn add(db: &Connection, event: &Event, now: i64) -> Result<()> {
    let added = db.execute(
        "INSERT INTO webhook_events (at, event)
         SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM webhook)",
        params![now, serde_json::to_string(event)?],
    )?;
    if added > 0 {
        db.execute(
            "DELETE FROM webhook_events WHERE id NOT IN
             (SELECT id FROM webhook_events ORDER BY id DESC LIMIT ?1)",
            [MAX_WAITING],
        )?;
    }
    Ok(())
}

pub(crate) fn has_events(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS (SELECT 1 FROM webhook_events WHERE sending = 0)",
        [],
        |row| row.get(0),
    )?)
}

/// Everything that waits, from now on on its way.
fn take(db: &mut Connection, now: i64) -> Result<Option<(Settings, Vec<Event>)>> {
    let tx = db.transaction()?;
    tx.execute("DELETE FROM webhook_events WHERE at < ?1", [now - TOO_OLD])?;
    let mut events = Vec::new();
    {
        let mut query =
            tx.prepare("SELECT event FROM webhook_events WHERE sending = 0 ORDER BY id")?;
        let rows = query.query_map([], |row| row.get::<_, String>(0))?;
        for event in rows {
            events.push(serde_json::from_str(&event?).unwrap_or(Event::Unknown));
        }
    }
    tx.execute("UPDATE webhook_events SET sending = 1", [])?;
    let settings = settings(&tx)?;
    tx.commit()?;
    Ok(settings
        .filter(|_| !events.is_empty())
        .map(|settings| (settings, events)))
}

/// What became of the events on their way. `address` is the one they went to:
/// the admin may have changed it meanwhile, and its rows are gone.
fn settle(db: &mut Connection, address: &Address, sent: &Sent, now: i64) -> Result<()> {
    let tx = db.transaction()?;
    let service = address.service.as_str();
    match sent {
        Sent::Arrived => {
            tx.execute(
                "UPDATE webhook SET sent_at = ?1, failed_at = NULL, failure = NULL
                 WHERE service = ?2 AND url = ?3",
                params![now, service, address.secret()],
            )?;
        }
        Sent::Lost(failure) | Sent::Later(failure, _) => {
            tx.execute(
                "UPDATE webhook SET failed_at = ?1, failure = ?4
                 WHERE service = ?2 AND url = ?3",
                params![now, service, address.secret(), failure.as_str()],
            )?;
        }
    }
    let after = if matches!(sent, Sent::Later(..)) {
        "UPDATE webhook_events SET sending = 0 WHERE sending = 1"
    } else {
        "DELETE FROM webhook_events WHERE sending = 1"
    };
    tx.execute(after, [])?;
    tx.commit()?;
    Ok(())
}

// --------------------------------------------------------------- the task

/// Sends what waits until the server stops. Asleep while nothing does.
pub(crate) async fn run(state: Arc<AppState>) {
    // Nobody knows whether these arrived.
    let lost = state
        .db()
        .execute("DELETE FROM webhook_events WHERE sending = 1", []);
    if let Err(error) = lost {
        tracing::error!(name: "database_failed", "forgetting the webhook's messages: {error:#}");
    }
    if has_events(&state.db()).unwrap_or(false) {
        state.webhook.wake();
    }
    let Webhook { gather, pauses, .. } = state.webhook;
    let mut failures = 0;
    let mut changed = state.webhook.changed.subscribe();
    loop {
        state.webhook.events.notified().await;
        tokio::time::sleep(gather).await;
        changed.mark_unchanged();
        let taken = take(&mut state.db(), state.now());
        let (settings, events) = match taken {
            Ok(Some(taken)) => taken,
            Ok(None) => continue,
            Err(error) => {
                tracing::error!(name: "database_failed", "reading the webhook's messages: {error:#}");
                continue;
            }
        };
        let text = message::text(
            settings.address.service,
            &events,
            settings.names,
            settings.language,
        );
        let sent = match text {
            Some(text) => state.webhook.outside.send(&settings.address, &text).await,
            // Only events that this version does not know.
            None => Sent::Arrived,
        };
        if let Err(error) = settle(&mut state.db(), &settings.address, &sent, state.now()) {
            tracing::error!(name: "database_failed", "noting the webhook's messages: {error:#}");
        }
        let (failure, pause) = match sent {
            Sent::Arrived => {
                failures = 0;
                continue;
            }
            Sent::Lost(failure) => (failure, None),
            Sent::Later(failure, asked) => {
                let pause = pauses.get(failures).or(pauses.last());
                let pause = pause.copied().max(asked);
                (failure, Some(pause.unwrap_or(GATHER)))
            }
        };
        if failures == 0 {
            // The address is not in it, on purpose.
            tracing::warn!(name: "webhook_failed", "the webhook did not take a message: {}", failure.as_str());
        }
        failures += 1;
        if let Some(pause) = pause {
            // What happens meanwhile waits too.
            tokio::select! {
                () = tokio::time::sleep(pause) => {}
                _ = changed.changed() => failures = 0,
            }
            state.webhook.wake();
        }
    }
}

#[cfg(test)]
mod tests;
