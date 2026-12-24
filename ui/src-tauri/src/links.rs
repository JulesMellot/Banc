//! `banc://` links: the one that opened the window, and those clicked while
//! it is open.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_deep_link::DeepLinkExt;

/// The last invitation received, and whether the web admin asked to delete the
/// content of a project, until the interface takes them.
#[derive(Default)]
pub struct Links(Mutex<Option<String>>, AtomicBool);

/// Event sent to the interface when a link arrives while it runs.
pub const EVENT: &str = "banc-link";
/// Event sent when the web admin asks for the draft to be signed.
pub const PUBLISH_EVENT: &str = "banc-publish";
/// The link the web admin opens after saving a draft. It carries nothing: the
/// window reads the draft from the server and shows it before any signature.
const PUBLISH_LINK: &str = "banc://publish";

/// Event sent when the web admin asks to delete the content of a project.
pub const ERASE_EVENT: &str = "banc-erase";
/// The link behind that button. It names no project: the admin chooses it in
/// the window, from what the server lists.
const ERASE_LINK: &str = "banc://erase";

pub fn watch(app: &tauri::App) {
    let handle = app.handle().clone();
    // Development builds are not installed: register the scheme at run
    // time where the OS allows it (Linux, Windows).
    if cfg!(debug_assertions) {
        let _ = app.deep_link().register_all();
    }
    if let Ok(Some(urls)) = app.deep_link().get_current() {
        if let Some(url) = urls.first() {
            remember(&handle, url.to_string());
        }
    }
    app.deep_link().on_open_url(move |event| {
        if let Some(url) = event.urls().first() {
            if url.as_str().starts_with(PUBLISH_LINK) {
                if let Some(window) = handle.get_webview_window("main") {
                    let _ = window.set_focus();
                }
                let _ = handle.emit(PUBLISH_EVENT, ());
                return;
            }
            remember(&handle, url.to_string());
            if url.as_str().starts_with(ERASE_LINK) {
                if let Some(window) = handle.get_webview_window("main") {
                    let _ = window.set_focus();
                }
                let _ = handle.emit(ERASE_EVENT, ());
                return;
            }
            let _ = handle.emit(EVENT, url.to_string());
        }
    });
}

fn remember(app: &AppHandle, url: String) {
    if url.starts_with(ERASE_LINK) {
        app.state::<Links>().1.store(true, Ordering::Relaxed);
        return;
    }
    if !url.starts_with(banc_proto::invite::LINK_PREFIX) {
        return;
    }
    let links = app.state::<Links>();
    *links.0.lock().unwrap_or_else(|p| p.into_inner()) = Some(url);
}

/// The link not yet handled by the interface, if any.
#[tauri::command]
pub fn pending_link(links: tauri::State<'_, Links>) -> Option<String> {
    links.0.lock().unwrap_or_else(|p| p.into_inner()).take()
}

/// Whether the web admin asked to delete the content of a project, said once.
#[tauri::command]
pub fn pending_erase(links: tauri::State<'_, Links>) -> bool {
    links.1.swap(false, Ordering::Relaxed)
}
