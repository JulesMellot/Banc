//! A second tracing layer, independent of the local log level. Only event
//! names from the protocol and explicitly selected numeric fields leave
//! the process. In particular, never format a message or an error here.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use banc_proto::diagnostics::{self, Code, Component, Event, Level, BATCH};
use banc_proto::{control, local::Request};
use tokio::sync::mpsc;
use tracing::field::{Field, Visit};
use tracing::Subscriber;
use tracing_subscriber::layer::{Context, Layer};

use super::{LogConfig, LogError, LogGuard};

#[derive(Debug)]
pub struct Record {
    /// Set only by the server's own instrumentation.
    pub machine: Option<i64>,
    pub event: Event,
}

pub type Receiver = mpsc::Receiver<Record>;
pub type Sender = mpsc::Sender<Record>;

pub fn channel() -> (Sender, Receiver) {
    mpsc::channel(256)
}

pub(super) struct Capture {
    component: Component,
    run: u32,
    seq: AtomicU32,
    dropped: AtomicU32,
    tx: Sender,
}

impl Capture {
    pub(super) fn new(component: Component, tx: Sender) -> Self {
        Self {
            component,
            run: getrandom::u32().unwrap_or_else(|_| std::process::id()),
            seq: AtomicU32::new(0),
            dropped: AtomicU32::new(0),
            tx,
        }
    }
}

impl<S: Subscriber> Layer<S> for Capture {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        let meta = event.metadata();
        let level = match *meta.level() {
            tracing::Level::ERROR => Level::Error,
            tracing::Level::WARN => Level::Warn,
            tracing::Level::INFO => Level::Info,
            _ => Level::Debug,
        };
        let Ok(slot) = self.tx.try_reserve() else {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        };
        let mut record = Record {
            machine: None,
            event: Event {
                component: self.component,
                level,
                code: diagnostics::classify(meta.name()).unwrap_or(Code::Other),
                line: meta.line().unwrap_or_default(),
                at_ms: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as i64,
                build: diagnostics::build(banc_proto::VERSION).unwrap_or_default(),
                run: self.run,
                seq: self.seq.fetch_add(1, Ordering::Relaxed),
                dropped: self.dropped.swap(0, Ordering::Relaxed),
                fault: None,
                number: None,
                bytes: None,
                elapsed_ms: None,
                relayed: None,
                item: None,
            },
        };
        event.record(&mut record);
        slot.send(record);
    }
}

impl Visit for Record {
    fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "fault" {
            self.event.fault = diagnostics::classify(value);
        }
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        match field.name() {
            "machine" if self.event.component == Component::Server => self.machine = Some(value),
            "number" => self.event.number = Some(value),
            _ => {}
        }
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        match field.name() {
            "item" => self.event.item = value.try_into().ok(),
            "size" => self.event.bytes = Some(value),
            "elapsed_ms" => self.event.elapsed_ms = Some(value),
            "version" | "number" => self.event.number = value.try_into().ok(),
            _ => {}
        }
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        if field.name() == "relayed" {
            self.event.relayed = Some(value);
        }
    }
}

/// Installs both the local logger and the nonblocking diagnostic sink.
pub fn init(config: &LogConfig, component: Component, tx: Sender) -> Result<LogGuard, LogError> {
    let (subscriber, guard) = super::build_with(config, Some(Capture::new(component, tx)))?;
    tracing::subscriber::set_global_default(subscriber)
        .map_err(|_| LogError::AlreadyInitialized)?;
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(at) = info.location() {
            tracing::error!(name: "panic", number = at.line(), item = diagnostics::item_tag(at.file().as_bytes()), "unexpected panic");
        }
        previous(info);
    }));
    Ok(guard)
}

pub fn interface_error(issue: diagnostics::InterfaceError) {
    if issue.rejection {
        tracing::error!(name: "unhandled_rejection", "unhandled promise rejection");
    } else {
        tracing::error!(name: "interface_error", number = issue.line, item = issue.column, "uncaught interface error");
    }
}

/// Helper processes never need a team credential. Forward on their existing
/// local socket. Failure to reach the agent cannot block the UI.
pub async fn forward(mut rx: Receiver, socket: std::path::PathBuf) {
    let mut batch = Vec::new();
    while rx.recv_many(&mut batch, BATCH).await > 0 {
        let request = Request::Diagnostics {
            events: batch.drain(..).map(|r| r.event).collect(),
        };
        // A window can open while the agent is starting or being upgraded.
        let mut delay = Duration::from_millis(250);
        loop {
            let deliver = async {
                let mut stream = crate::local::connect(&socket).await.ok()?;
                control::write_frame(&mut stream, &request).await.ok()?;
                control::read_frame::<_, bool>(&mut stream)
                    .await
                    .ok()
                    .flatten()
            };
            if matches!(
                tokio::time::timeout(Duration::from_secs(2), deliver).await,
                Ok(Some(true))
            ) {
                break;
            }
            if delay > Duration::from_secs(4) {
                break;
            }
            tokio::time::sleep(delay).await;
            delay *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_debug_but_never_formats_arguments_or_trusts_machine_ids() {
        let tmp = tempfile::tempdir().unwrap();
        let (tx, mut rx) = channel();
        let (subscriber, _guard) = super::super::build_with(
            &LogConfig::new(tmp.path(), "test"),
            Some(Capture::new(Component::Agent, tx)),
        )
        .unwrap();
        tracing::subscriber::with_default(subscriber, || {
            tracing::debug!(name: "package_failed", machine = 99i64, fault = "conflict", size = 123u64, token = "secret", "private {}", "/home/editor");
            tracing::warn!(target: "third_party", "other");
        });
        let record = rx.try_recv().unwrap();
        assert_eq!(record.machine, None);
        assert_eq!(record.event.code, Code::PackageFailed);
        assert_eq!(record.event.level, Level::Debug);
        assert_eq!(record.event.fault, Some(diagnostics::Fault::Conflict));
        assert_eq!(record.event.bytes, Some(123));
        assert!(rx.try_recv().is_err());
    }
}
