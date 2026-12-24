use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::sync::atomic::{AtomicPtr, Ordering};

use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_INFO, NIIF_INFO, NIIF_RESPECT_QUIET_TIME, NIM_MODIFY, NOTIFYICONDATAW,
};

use super::Shown;

/// The window behind the tray icon, null while there is none.
static WINDOW: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// `tray-icon` numbers its icons from 1 and does not say which number it
/// took. The window holds a single one, and Windows refuses the others.
const NUMBERS: std::ops::RangeInclusive<u32> = 1..=4;

#[cfg(feature = "tray")]
pub(crate) fn set_window(window: *mut c_void) {
    WINDOW.store(window, Ordering::Release);
}

/// From the tray icon: a program that was not installed with a shortcut of
/// its own has no other way, and this one needs no XML.
pub(super) fn show(title: &str, text: &str) -> io::Result<Shown> {
    let window = WINDOW.load(Ordering::Acquire);
    if window.is_null() {
        return Err(io::ErrorKind::NotConnected.into());
    }
    for number in NUMBERS {
        let data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: number,
            uFlags: NIF_INFO,
            szInfo: super::wide(text),
            szInfoTitle: super::wide(title),
            dwInfoFlags: NIIF_INFO | NIIF_RESPECT_QUIET_TIME,
            ..Default::default()
        };
        // SAFETY: the structure is whole and outlives the call. A window that
        // closed meanwhile is refused.
        if unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) } != 0 {
            return Ok(Shown::Yes);
        }
    }
    Err(io::Error::other("the tray icon took no notification"))
}
