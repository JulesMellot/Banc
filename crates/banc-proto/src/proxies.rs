//! Which proxy goes with which original: the same name, in the folder
//! `Proxy` beside it, whatever the extensions. The server and the
//! workstations pair them with the same functions.

use crate::folders::{Layout, PROXY};
use crate::project::Class;

/// What a camera or a program writes as one moving picture. Neither sounds,
/// nor stills, nor the files beside a clip: `A001.sidecar` and `A001.wav` are
/// no original of `Proxy/A001.mp4`.
const MOVIES: [&str; 15] = [
    "avi", "braw", "cine", "crm", "m2ts", "m4v", "mkv", "mov", "mp4", "mpg", "mts", "mxf", "nev",
    "r3d", "webm",
];

pub fn is_movie(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, end)| MOVIES.iter().any(|one| end.eq_ignore_ascii_case(one)))
}

fn split(path: &str) -> Option<(&str, &str)> {
    let (folder, file) = path.rsplit_once('/')?;
    Some((folder, file.rsplit_once('.')?.0))
}

/// What an original and its proxies have in common. `None` for anything else
/// than the moving picture of a rush.
pub fn key_of_original(layout: Layout, path: &str) -> Option<String> {
    let (folder, stem) = split(path)?;
    let is_one = layout.class_of(path) == Class::Original && is_movie(path);
    is_one.then(|| format!("{folder}/{stem}").to_lowercase())
}

/// The same, of a proxy.
pub fn key_of_proxy(layout: Layout, path: &str) -> Option<String> {
    let (folder, stem) = split(path)?;
    let (beside, name) = folder.rsplit_once('/')?;
    let is_one =
        layout.class_of(path) == Class::Proxy && name.eq_ignore_ascii_case(PROXY) && is_movie(path);
    is_one.then(|| format!("{beside}/{stem}").to_lowercase())
}

/// The clip that a rush and its proxies are, whatever is there of them. `None`
/// for what no camera filmed.
pub fn key_of_clip(layout: Layout, path: &str) -> Option<String> {
    let is_filmed = matches!(layout.class_of(path), Class::Original | Class::Proxy);
    if !is_filmed || !is_movie(path) {
        return None;
    }
    // A proxy that no original goes with is a clip by itself.
    key_of_original(layout, path)
        .or_else(|| key_of_proxy(layout, path))
        .or_else(|| Some(path.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proxy_goes_with_the_original_of_its_name() {
        let layout = Layout::Numbered;
        let card = "01_RUSHES/D01/CAM_A/CARD_01";
        let key = Some(format!("{card}/a001_c001").to_lowercase());
        let original = |name: &str| key_of_original(layout, &format!("{card}/{name}"));
        let proxy = |name: &str| key_of_proxy(layout, &format!("{card}/{name}"));
        assert_eq!(original("A001_C001.braw"), key);
        assert_eq!(proxy("Proxy/A001_C001.mp4"), key);
        assert_eq!(proxy("proxy/a001_c001.MOV"), key);
        for other in ["A001_C001.sidecar", "A001_C001.wav", "A001_C001", "a.jpg"] {
            assert_eq!(original(other), None, "{other}");
        }
        assert_eq!(original("Proxy/A001_C001.mp4"), None);
        for other in ["A001_C001.braw", "Proxy/A001_C001.xml", "Proxy/x/a.mp4"] {
            assert_eq!(proxy(other), None, "{other}");
        }
        // Not a rush: such a folder has no other meaning than its name.
        assert_eq!(key_of_proxy(layout, "02_AUDIO/Proxy/a.mp4"), None);
        assert_eq!(key_of_original(layout, "04_VIDEOS/a.mp4"), None);
        for one in ["A001_C001.braw", "Proxy/A001_C001.mp4"] {
            assert_eq!(key_of_clip(layout, &format!("{card}/{one}")), key);
        }
        for other in ["02_AUDIO/a.mp4", "01_RUSHES/D01/CAM_A/a.wav"] {
            assert_eq!(key_of_clip(layout, other), None, "{other}");
        }
    }
}
