//! One preference per signed-in user, shared by the window and tray.
use crate::paths::{self, Scope};
use banc_proto::language::Language;
use std::path::PathBuf;
use std::sync::LazyLock;

fn preference() -> Option<PathBuf> {
    Some(paths::state_dir(Scope::User).ok()?.join("language"))
}

pub fn current() -> Language {
    static SYSTEM: LazyLock<Language> = LazyLock::new(system);
    preference()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|code| Language::known(code.trim()))
        .unwrap_or_else(|| *SYSTEM)
}

fn wake() -> Option<PathBuf> {
    Some(crate::local::endpoint_in(
        &paths::state_dir(Scope::User).ok()?,
        "language",
    ))
}

/// The connection carries no data. Only the private file decides the language.
pub async fn save(language: Language) -> std::io::Result<()> {
    let path = preference().ok_or_else(|| std::io::Error::other("no user state directory"))?;
    crate::fs::write_private(&path, language.code.as_bytes())?;
    if let Some(endpoint) = wake() {
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(250),
            crate::local::connect(&endpoint),
        )
        .await;
    }
    Ok(())
}

#[cfg(feature = "tray")]
pub async fn listen() {
    let Some(endpoint) = wake() else { return };
    let Ok(mut listener) = crate::local::LocalListener::bind(&endpoint) else {
        return;
    };
    let mut language = current().code;
    while let Ok(stream) = listener.accept().await {
        drop(stream);
        let next = current().code;
        if next != language {
            language = next;
            crate::tray::refresh();
        }
    }
}

#[cfg(target_os = "linux")]
fn system() -> Language {
    let tags = std::env::var("LANGUAGE").unwrap_or_default();
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    Language::choose(
        None,
        &tags.split(':').chain([locale.as_str()]).collect::<Vec<_>>(),
    )
}

#[cfg(target_os = "macos")]
fn system() -> Language {
    let Ok(output) = std::process::Command::new("/usr/bin/defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
    else {
        return Language::default();
    };
    let list = String::from_utf8_lossy(&output.stdout);
    Language::choose(
        None,
        &list
            .split(',')
            .map(|tag| tag.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
            .collect::<Vec<_>>(),
    )
}

#[cfg(target_os = "windows")]
fn system() -> Language {
    use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
    let mut name = [0u16; 85];
    // SAFETY: name has space for 85 UTF-16 units including the terminator.
    let length = unsafe {
        LCIDToLocaleName(
            u32::from(GetUserDefaultUILanguage()),
            name.as_mut_ptr(),
            85,
            0,
        )
    };
    if length <= 1 {
        return Language::default();
    }
    let tag = String::from_utf16_lossy(&name[..length as usize - 1]);
    Language::choose(None, &[&tag])
}
