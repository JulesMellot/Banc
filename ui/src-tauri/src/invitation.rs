//! The invitation that this window is about to use, kept from the moment it
//! arrives until it has served: the application may be started again in the
//! middle, and the link only opens Banc once.
//!
//! It opens the door of the team, so it is only written where the user's
//! secrets are, beside the admin key, and never in a log.

use std::sync::{Mutex, MutexGuard};

use banc_platform::clipboard::{self, Mark};
use banc_platform::paths::Scope;
use banc_platform::secrets::SecretStore;
use banc_proto::invite::Invite;
use tauri::{AppHandle, Manager};

use crate::error::{CommandError, CommandResult};

const SECRET_NAME: &str = "invitation";

#[derive(Default)]
pub struct Invitations {
    held: Mutex<Held>,
    /// One write at a time, each of what is held at that moment.
    writing: Mutex<()>,
}

#[derive(Default)]
struct Held {
    /// The keychain was looked at, or something newer replaced its content.
    known: bool,
    link: Option<String>,
    /// The clipboard, when the link came from it.
    copied: Option<Mark>,
}

impl Invitations {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn keep(&self, link: Option<String>, copied: Option<Mark>) -> Option<Mark> {
        let before = std::mem::replace(
            &mut *self.held(),
            Held {
                known: true,
                link,
                copied,
            },
        );
        before.copied
    }

    /// The one held, or the one that an earlier start of Banc left.
    fn pending(&self, store: Option<&SecretStore>) -> Option<String> {
        let mut held = self.held();
        if !held.known {
            held.known = true;
            held.link = store
                .and_then(|store| store.get(SECRET_NAME).ok().flatten())
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .filter(|link| Invite::parse_link(link).is_ok());
        }
        held.link.clone()
    }

    /// Without the keychain, the invitation lasts as long as the window.
    fn write(&self, store: &SecretStore) {
        let _one = self.writing.lock().unwrap_or_else(|p| p.into_inner());
        let link = self.held().link.clone();
        // A broken link is only held to be told.
        let written = match link.filter(|link| Invite::parse_link(link).is_ok()) {
            Some(link) => store.set(SECRET_NAME, link.as_bytes()),
            None => store.delete(SECRET_NAME),
        };
        if written.is_err() {
            tracing::warn!(name: "invitation_not_kept", "the keychain did not take the change of the invitation");
        }
    }

    /// A link that the system gave to the window.
    pub fn receive(&self, app: &AppHandle, link: String) {
        self.keep(Some(link), None);
        let app = app.clone();
        // The keychain may ask something to the person.
        tauri::async_runtime::spawn_blocking(move || app.state::<Self>().save());
    }

    fn save(&self) {
        if let Some(store) = store() {
            self.write(&store);
        }
    }
}

fn store() -> Option<SecretStore> {
    SecretStore::os(Scope::User).ok()
}

/// Runs where waiting for the keychain or the clipboard stops nothing.
async fn apart<T: Send + 'static>(
    app: AppHandle,
    work: impl FnOnce(&Invitations) -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(move || work(&app.state::<Invitations>()))
        .await
        .map_err(|e| CommandError::new("internal", e))?
}

/// The invitation to use, if there is one.
#[tauri::command]
pub async fn pending_link(app: AppHandle) -> CommandResult<Option<String>> {
    apart(app, |invitations| Ok(invitations.pending(store().as_ref()))).await
}

/// The invitation that the page copied. Only for a click: a Mac may ask the
/// person whether Banc can paste. Whatever else the clipboard holds is
/// forgotten here.
#[tauri::command]
pub async fn copied_invitation(app: AppHandle) -> CommandResult<Option<String>> {
    apart(app, |invitations| {
        let read = clipboard::read().map_err(|e| CommandError::new("clipboard", e))?;
        let Some((link, mark)) = read.and_then(|(text, mark)| Some((invitation_in(&text)?, mark)))
        else {
            return Ok(None);
        };
        invitations.keep(Some(link.clone()), Some(mark));
        invitations.save();
        Ok(Some(link))
    })
    .await
}

fn invitation_in(text: &str) -> Option<String> {
    Invite::parse_link(text).ok().map(|invite| invite.link())
}

/// What a person pasted: a link, or the address of the server and the key.
#[tauri::command]
pub async fn keep_invitation(app: AppHandle, first: String, key: String) -> CommandResult<String> {
    let invite = pasted(&first, &key).map_err(|e| CommandError::new("invalid_invite", e))?;
    let link = invite.link();
    apart(app, move |invitations| {
        invitations.keep(Some(link.clone()), None);
        invitations.save();
        Ok(link)
    })
    .await
}

fn pasted(first: &str, key: &str) -> Result<Invite, banc_proto::invite::InviteError> {
    Invite::parse_link(first).or_else(|_| Invite::from_server_and_key(first, key))
}

/// The invitation served, or cannot serve any more. Once the team is joined,
/// the clipboard is emptied if it still holds what was read from it.
#[tauri::command]
pub async fn forget_invitation(app: AppHandle, joined: bool) -> CommandResult<()> {
    apart(app, move |invitations| {
        let copied = invitations.keep(None, None);
        invitations.save();
        if let Some(mark) = copied.filter(|_| joined) {
            if clipboard::empty(mark).is_err() {
                tracing::warn!(name: "clipboard_kept", "the clipboard could not be emptied");
            }
        }
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const FINGERPRINT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn link() -> String {
        format!("banc://join?u=https%3A%2F%2Fbanc.example.com&k={TOKEN}&a={FINGERPRINT}")
    }

    #[test]
    fn an_invitation_survives_a_restart_until_it_has_served() {
        let dir = tempfile::tempdir().unwrap();
        let store = SecretStore::in_dir(dir.path());
        let first = Invitations::default();
        assert_eq!(first.pending(Some(&store)), None);
        first.keep(Some(link()), None);
        first.write(&store);

        let again = Invitations::default();
        assert_eq!(again.pending(Some(&store)), Some(link()));
        // Asked twice, given twice.
        assert_eq!(again.pending(Some(&store)), Some(link()));
        again.keep(None, None);
        again.write(&store);
        assert_eq!(again.pending(Some(&store)), None);
        assert_eq!(Invitations::default().pending(Some(&store)), None);
    }

    #[test]
    fn a_newer_link_wins_and_a_broken_one_is_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let store = SecretStore::in_dir(dir.path());
        store.set(SECRET_NAME, link().as_bytes()).unwrap();
        let opened = Invitations::default();
        opened.keep(Some("banc://join?u=cut".to_owned()), None);
        assert_eq!(
            opened.pending(Some(&store)).as_deref(),
            Some("banc://join?u=cut")
        );
        opened.write(&store);
        assert_eq!(store.get(SECRET_NAME).unwrap(), None);
        // Without a keychain, it lasts as long as the window.
        opened.keep(Some(link()), None);
        assert_eq!(opened.pending(None), Some(link()));
    }

    #[test]
    fn only_an_invitation_is_taken_from_what_was_copied() {
        let page = format!(
            " https://example.github.io/Banc/#u=https%3A%2F%2Fbanc.example.com&k={TOKEN}&a={FINGERPRINT}\n"
        );
        assert_eq!(invitation_in(&page), Some(link()));
        assert_eq!(invitation_in("a private message"), None);
        assert_eq!(invitation_in("https://example.com/#private"), None);
    }

    #[test]
    fn a_link_or_an_address_and_a_key_are_pasted() {
        assert_eq!(pasted(&link(), "").unwrap().link(), link());
        let key = format!("{TOKEN}-{FINGERPRINT}");
        assert_eq!(
            pasted("https://banc.example.com", &key).unwrap().link(),
            link()
        );
        assert!(pasted("https://banc.example.com", "").is_err());
        assert!(pasted("", &key).is_err());
    }
}
