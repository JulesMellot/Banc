//! The `Path` of a Windows machine, as the text of the registry. Every entry
//! that is not ours keeps its exact characters, valid Unicode or not.

const SEPARATOR: u16 = b';' as u16;

fn entries(path: &[u16]) -> impl Iterator<Item = &[u16]> {
    path.split(|unit| *unit == SEPARATOR)
}

/// Windows ignores the case, quotes and a last `\`.
fn is_same(entry: &[u16], folder: &str) -> bool {
    let plain = |text: &str| {
        text.trim()
            .trim_matches('"')
            .trim_end_matches('\\')
            .to_lowercase()
    };
    String::from_utf16(entry).is_ok_and(|entry| plain(&entry) == plain(folder))
}

pub(super) fn has(path: &[u16], folder: &str) -> bool {
    entries(path).any(|entry| is_same(entry, folder))
}

/// With `folder` at the end, so that no other program changes. `None` if it
/// is there already.
pub(super) fn with(path: &[u16], folder: &str) -> Option<Vec<u16>> {
    if has(path, folder) {
        return None;
    }
    let mut new = path.to_vec();
    if new.last().is_some_and(|last| *last != SEPARATOR) {
        new.push(SEPARATOR);
    }
    new.extend(folder.encode_utf16());
    Some(new)
}

/// Without `folder`. `None` if it is not there.
pub(super) fn without(path: &[u16], folder: &str) -> Option<Vec<u16>> {
    has(path, folder).then(|| {
        let kept: Vec<_> = entries(path)
            .filter(|entry| !is_same(entry, folder))
            .collect();
        kept.join(&SEPARATOR)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDER: &str = r"C:\Program Files\Banc\bin";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn added_once_at_the_end() {
        let before = r"%SystemRoot%\system32;%SystemRoot%;C:\Tools\";
        let after = with(&wide(before), FOLDER).unwrap();
        assert_eq!(after, wide(&format!("{before};{FOLDER}")));
        assert_eq!(with(&after, FOLDER), None);
        assert_eq!(
            with(&wide("C:\\a;"), FOLDER),
            Some(wide(&format!("C:\\a;{FOLDER}")))
        );
        assert_eq!(with(&[], FOLDER), Some(wide(FOLDER)));
    }

    #[test]
    fn written_another_way_it_is_the_same_folder() {
        for entry in [
            r"c:\program files\banc\BIN",
            r"C:\Program Files\Banc\bin\",
            "\"C:\\Program Files\\Banc\\bin\"",
        ] {
            assert_eq!(
                with(&wide(&format!(r"C:\a;{entry};D:\b")), FOLDER),
                None,
                "{entry}"
            );
        }
        assert!(!has(&wide(r"C:\Program Files\Banc"), FOLDER));
        assert!(!has(&wide(r"C:\Program Files\Banc\bin2"), FOLDER));
    }

    #[test]
    fn removed_alone() {
        let path = wide(&format!(r"%SystemRoot%;{FOLDER};;C:\Tools\"));
        assert_eq!(
            without(&path, FOLDER),
            Some(wide(r"%SystemRoot%;;C:\Tools\"))
        );
        assert_eq!(without(&wide(r"C:\Tools"), FOLDER), None);
        assert_eq!(without(&wide(FOLDER), FOLDER), Some(Vec::new()));
        // Back to the first text, to the character.
        let before = wide(r"C:\a;C:\é;D:\b");
        let after = with(&before, FOLDER).unwrap();
        assert_eq!(without(&after, FOLDER), Some(before));
    }

    #[test]
    fn a_long_or_broken_text_is_not_changed() {
        let mut path: Vec<u16> = wide(r"C:\folder;").repeat(900);
        path.extend([0xD800, SEPARATOR]);
        let after = with(&path, FOLDER).unwrap();
        assert_eq!(after[..path.len()], path);
        assert_eq!(after[path.len()..], wide(FOLDER));
    }
}
