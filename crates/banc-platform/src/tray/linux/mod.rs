//! The icon on Linux: StatusNotifierItem and its menu over D-Bus, written
//! here rather than with a library. `tray-icon` needs GTK, and the D-Bus
//! crates bring their own macros and runtime into a program that must stay
//! under 10 MB.
//!
//! The desktop may have nothing that shows icons (GNOME without its
//! extension), or no bus at all. The rest of the session helper does not
//! depend on it: the icon waits, without looking again more than once per
//! refresh.

use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

use tokio::time::MissedTickBehavior;

use super::{Tray, TrayError, TrayStatus};

mod bus;
mod desktop;
mod item;
mod wire;

use bus::{Bus, BUS};
pub use desktop::Desktop;
use item::{Action, Item};
use wire::{Message, CALL, ERROR, SIGNAL};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";

pub(super) fn run<S, F>(
    tray: Tray,
    interval: Duration,
    status: S,
    open: impl FnMut() + 'static,
) -> Result<(), TrayError>
where
    S: FnMut() -> F + Send + 'static,
    F: Future<Output = TrayStatus>,
{
    let failed = |e: std::io::Error| TrayError::Failed(e.to_string());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(failed)?;
    let find = || bus::address(|name| std::env::var_os(name));
    runtime
        .block_on(show(tray, interval, status, open, find))
        .map_err(failed)
}

/// Runs until the person quits or the system asks to stop.
async fn show<S, F>(
    tray: Tray,
    interval: Duration,
    mut status: S,
    mut open: impl FnMut(),
    find: impl Fn() -> Option<PathBuf>,
) -> std::io::Result<()>
where
    S: FnMut() -> F,
    F: Future<Output = TrayStatus>,
{
    let mut item = Item::new(tray);
    let mut link: Option<Bus> = None;
    let mut asked = None;
    let mut told = false;
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let shutdown = crate::signal::shutdown();
    tokio::pin!(shutdown);
    loop {
        // What went wrong with the bus, if something did.
        let mut done = Ok(());
        tokio::select! {
            result = &mut shutdown => return result,
            _ = super::tick(&mut ticker) => {
                if asked.is_none() {
                    asked = Some(Box::pin(status()));
                }
                // The only place that connects: a bus that refuses or dies
                // at once is not tried in a loop.
                if link.is_none() {
                    match connect(find()).await {
                        Ok(bus) => {
                            told = false;
                            link = Some(bus);
                        }
                        Err(error) if !told => {
                            told = true;
                            tracing::info!(name: "tray_unavailable", "no icon for now: {error}");
                        }
                        Err(_) => {}
                    }
                }
            }
            status = finished(&mut asked) => {
                asked = None;
                let signals = item.update(status);
                if let Some(bus) = &mut link {
                    done = announce(bus, signals).await;
                }
            }
            message = next(&mut link) => {
                let action = match (message, &mut link) {
                    (Ok(message), Some(bus)) => handle(bus, &item, &message).await,
                    (Ok(_), None) => Ok(None),
                    (Err(error), _) => Err(error),
                };
                match action {
                    Ok(Some(Action::Open)) => open(),
                    Ok(Some(Action::Quit)) => return Ok(()),
                    Ok(None) => {}
                    Err(error) => done = Err(error),
                }
            }
        }
        if let Err(error) = done {
            tracing::info!(name: "tray_bus_lost", "the bus of the session is gone: {error}");
            link = None;
        }
    }
}

/// The state asked for, once there is one.
async fn finished<F: Future + Unpin>(asked: &mut Option<F>) -> F::Output {
    match asked {
        Some(asked) => asked.await,
        None => std::future::pending().await,
    }
}

async fn next(link: &mut Option<Bus>) -> std::io::Result<Message> {
    match link {
        Some(bus) => bus.next().await,
        None => std::future::pending().await,
    }
}

async fn connect(address: Option<PathBuf>) -> std::io::Result<Bus> {
    let address = address.ok_or(std::io::ErrorKind::NotFound)?;
    let mut bus = Bus::connect(&address).await?;
    // Watched before it is asked: a host that starts in between is seen.
    bus.watch_name(WATCHER).await?;
    bus.request_name(&own_name()).await?;
    register(&mut bus).await?;
    Ok(bus)
}

fn own_name() -> String {
    format!("{}-{}-1", item::ITEM, std::process::id())
}

/// Tells the desktop about the icon. Without anyone to show it, the answer
/// is an error: nothing to do until a host starts.
async fn register(bus: &mut Bus) -> std::io::Result<()> {
    let call = Message::call(WATCHER, WATCHER_PATH, WATCHER, "RegisterStatusNotifierItem");
    bus.send(call.with("s", |w| w.str(&own_name())))
        .await
        .map(drop)
}

async fn announce(bus: &mut Bus, signals: Vec<Message>) -> std::io::Result<()> {
    for signal in signals {
        bus.send(signal).await?;
    }
    Ok(())
}

async fn handle(bus: &mut Bus, item: &Item, message: &Message) -> std::io::Result<Option<Action>> {
    match message.kind {
        CALL => {
            let (answer, action) = item.answer(message);
            if message.wants_reply() {
                bus.send(answer).await?;
            }
            return Ok(action);
        }
        SIGNAL if message.sender == BUS && host_started(message) => register(bus).await?,
        ERROR => {
            tracing::debug!(name: "tray_no_host", error = message.error, "nothing shows icons yet");
        }
        _ => {}
    }
    Ok(None)
}

/// `NameOwnerChanged`: the name, its old owner, its new owner.
fn host_started(signal: &Message) -> bool {
    let mut args = signal.args();
    let name = args.str();
    let _old = args.str();
    signal.member == "NameOwnerChanged"
        && name == Some(WATCHER)
        && args.str().is_some_and(|owner| !owner.is_empty())
}

#[cfg(test)]
mod tests;
