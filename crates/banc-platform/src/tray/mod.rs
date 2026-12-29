//! The tray icon of the session helper (`tray` feature).
//!
//! macOS and Windows: `tray-icon` and `tao`, no web view. Linux:
//! StatusNotifierItem over D-Bus, without GTK.

use std::future::Future;
use std::time::Duration;

#[cfg(all(feature = "tray", any(target_os = "macos", target_os = "windows")))]
mod native;
#[cfg(all(feature = "tray", any(target_os = "macos", target_os = "windows")))]
use native as os;

#[cfg(all(feature = "tray", target_os = "linux"))]
mod linux;
#[cfg(all(feature = "tray", target_os = "linux"))]
use linux as os;
#[cfg(all(feature = "tray", target_os = "linux"))]
pub use linux::Desktop;

#[cfg(not(feature = "tray"))]
mod none;
#[cfg(not(feature = "tray"))]
use none as os;

#[cfg(feature = "tray")]
static REFRESH: tokio::sync::Notify = tokio::sync::Notify::const_new();

#[cfg(feature = "tray")]
pub(crate) fn refresh() {
    REFRESH.notify_one();
}

#[cfg(feature = "tray")]
async fn tick(ticker: &mut tokio::time::Interval) {
    tokio::select! {
       _ = ticker.tick() => {},
       _ = REFRESH.notified() => {},
    }
}

/// What the icon shows at startup.
pub struct Tray {
    /// 32×32 pixels, RGBA.
    pub icon_rgba: Vec<u8>,
    /// The bare shape, same size. The menu bar of macOS takes only its
    /// transparency, and gives it the color of the other icons.
    pub mask_rgba: Vec<u8>,
    pub icon_size: u32,
    pub open_label: String,
    pub quit_label: String,
}

/// What the icon says at one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrayStatus {
    /// First line of the menu, and the tooltip.
    pub line: String,
    pub labels: Option<(String, String)>,
    /// Something waits for the user: the line can be clicked, and opens the
    /// window. macOS also writes this short text next to the icon.
    pub notice: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum TrayError {
    #[error("no tray icon on this system")]
    Unsupported,
    #[error("tray icon: {0}")]
    Failed(String),
}

/// Shows the icon and runs the event loop on the calling thread, which must
/// be the main thread, until the user quits or the OS asks the process to
/// stop.
///
/// Every `interval`, `status` runs next to the event loop. `open` runs when
/// the user picks the first action, or the line while there is a notice.
///
/// On Linux, a desktop that shows no icons is not an error: this returns when
/// the OS asks the process to stop, and the icon appears if a host starts.
pub fn run<S, F>(
    tray: Tray,
    interval: Duration,
    status: S,
    open: impl FnMut() + 'static,
) -> Result<(), TrayError>
where
    S: FnMut() -> F + Send + 'static,
    F: Future<Output = TrayStatus>,
{
    os::run(tray, interval, status, open)
}
