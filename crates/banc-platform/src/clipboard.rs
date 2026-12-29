//! The clipboard of the user's session, for the invitation that the page
//! copies. Read when a person clicks, and never otherwise: recent versions of
//! macOS ask the person each time a program looks at it.

use banc_proto::hash::Hash;

#[derive(Debug, thiserror::Error)]
#[error("clipboard: {0}")]
pub struct ClipboardError(String);

/// What the clipboard held when it was read, without the text: enough to
/// tell whether it still holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    text: Hash,
    changes: Option<isize>,
}

fn open() -> Result<arboard::Clipboard, ClipboardError> {
    arboard::Clipboard::new().map_err(|e| ClipboardError(e.to_string()))
}

fn text(clipboard: &mut arboard::Clipboard) -> Result<Option<String>, ClipboardError> {
    match clipboard.get_text() {
        Ok(text) => Ok(Some(text)),
        // Empty, or a picture.
        Err(arboard::Error::ContentNotAvailable) => Ok(None),
        Err(error) => Err(ClipboardError(error.to_string())),
    }
}

/// The text of the clipboard, if it holds one. May wait for the person, on a
/// Mac that asks whether Banc may paste.
pub fn read() -> Result<Option<(String, Mark)>, ClipboardError> {
    // Before the text: a change in between counts as a change.
    let changes = changes();
    let text = text(&mut open()?)?;
    Ok(text.map(|text| {
        let mark = Mark {
            text: Hash::of(text.as_bytes()),
            changes,
        };
        (text, mark)
    }))
}

/// Empties the clipboard if nothing was copied since `mark`. Says whether it
/// did.
pub fn empty(mark: Mark) -> Result<bool, ClipboardError> {
    let mut clipboard = open()?;
    let same = match (mark.changes, changes()) {
        // Without looking at the text, which would ask the person again.
        (Some(then), Some(now)) => then == now,
        _ => text(&mut clipboard)?.is_some_and(|text| Hash::of(text.as_bytes()) == mark.text),
    };
    if same {
        clipboard
            .clear()
            .map_err(|e| ClipboardError(e.to_string()))?;
    }
    Ok(same)
}

/// How many times the clipboard has changed, where the OS counts.
#[cfg(target_os = "macos")]
fn changes() -> Option<isize> {
    Some(objc2_app_kit::NSPasteboard::generalPasteboard().changeCount())
}

#[cfg(not(target_os = "macos"))]
fn changes() -> Option<isize> {
    None
}
