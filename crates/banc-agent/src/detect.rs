//! Looks for the packages that someone else installed, by the rules of the
//! signed manifest.
//!
//! No timer of its own: the package work looks when it runs, and the
//! connection to the server looks again when it reads the inventory, at each
//! heartbeat. Everything here reads the disk: not for an async thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use banc_platform::detect::{self, Found as OnDisk};
use banc_proto::detect::DetectRule;
use banc_proto::packages::Found;

use crate::install::Places;
use crate::lock;
use crate::packages::{combine, judge, Detections};

type Wanted = Vec<(String, Vec<DetectRule>)>;

/// What is looked for, and what the last look found.
pub struct Watch {
    places: Places,
    last: Mutex<(Wanted, Detections)>,
    /// A look at a disk that does not answer must not pile up.
    looking: AtomicBool,
}

impl Watch {
    pub fn new(places: Places) -> Self {
        Self {
            places,
            last: Mutex::default(),
            looking: AtomicBool::new(false),
        }
    }

    /// Looks for these packages, and remembers them for [`Self::changed`].
    pub fn look(&self, wanted: Wanted) -> Detections {
        let found = find(&wanted, &self.places);
        let mut last = lock(&self.last);
        for (id, now) in &found {
            log_change(id, last.1.get(id).copied(), *now);
        }
        *last = (wanted, found.clone());
        found
    }

    /// Whether another look finds something else than the last one.
    pub fn changed(&self) -> bool {
        if self.looking.swap(true, Ordering::SeqCst) {
            return false;
        }
        let (wanted, before) = lock(&self.last).clone();
        let changed = find(&wanted, &self.places) != before;
        self.looking.store(false, Ordering::SeqCst);
        changed
    }

    /// Whether there is anything to look for.
    pub fn is_idle(&self) -> bool {
        lock(&self.last).0.is_empty()
    }
}

fn find(wanted: &Wanted, places: &Places) -> Detections {
    wanted
        .iter()
        .map(|(id, rules)| {
            let found: Vec<Found> = rules
                .iter()
                .map(|rule| judge(rule, &read(rule, places)))
                .collect();
            (id.clone(), combine(&found))
        })
        .collect()
}

fn read(rule: &DetectRule, places: &Places) -> OnDisk {
    match rule {
        DetectRule::FileExists { path } => detect::path(path),
        DetectRule::BundleVersion { path, .. } => detect::bundle(path),
        DetectRule::Registry { key, value, .. } => detect::registry(key, value),
        DetectRule::OfxBundle { name, version } => {
            detect::ofx_bundle(&places.resolve.ofx, name, version.is_some())
        }
        DetectRule::Font { name } => match places.font_folders() {
            Ok(folders) => detect::font(&folders, name),
            Err(_) => OnDisk::Unreadable,
        },
    }
}

fn log_change(id: &str, before: Option<Found>, now: Found) {
    if before == Some(now) {
        return;
    }
    let item = banc_proto::diagnostics::item_tag(id.as_bytes());
    let fault = match now {
        Found::Right => {
            tracing::info!(name: "package_found", item, package = %id, "already installed by someone else: left alone");
            return;
        }
        // Not there, as for any package to install.
        Found::Missing if before.is_none() => return,
        Found::Missing => "missing",
        Found::OtherVersion => "other_version",
        Found::Partial => "partial",
        Found::Unreadable | Found::Unknown => "unreadable",
    };
    tracing::warn!(name: "package_mismatch", fault, item, package = %id, "installed by someone else, but not as the manifest asks: {fault}");
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use banc_platform::paths::ResolveDirs;

    use super::*;
    use crate::install::Fonts;

    fn watch(root: &Path) -> Watch {
        Watch::new(Places {
            resolve: ResolveDirs {
                ofx: root.join("ofx"),
                lut: root.join("lut"),
                fusion_templates: root.join("templates"),
                scripts: root.join("scripts"),
            },
            fonts: Fonts::Folder(root.join("fonts")),
        })
    }

    fn glow() -> Wanted {
        let plugin = DetectRule::OfxBundle {
            name: "Glow.ofx.bundle".to_owned(),
            version: Some("2.0".to_owned()),
        };
        let font = DetectRule::Font {
            name: "Glow.ttf".to_owned(),
        };
        vec![("glow".to_owned(), vec![plugin, font])]
    }

    fn install(root: &Path, version: &str) {
        let contents = root.join("ofx/Glow.ofx.bundle/Contents");
        std::fs::create_dir_all(&contents).unwrap();
        let plist = format!("<key>CFBundleVersion</key><string>{version}</string>");
        std::fs::write(contents.join("Info.plist"), plist).unwrap();
    }

    #[test]
    fn what_a_person_installs_updates_or_removes_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let watch = watch(root);
        assert!(watch.is_idle());
        let look = |expected| {
            assert_eq!(watch.look(glow())["glow"], expected);
            assert!(!watch.changed(), "nothing moved since");
        };
        look(Found::Missing);
        assert!(!watch.is_idle());

        install(root, "2.0.1");
        assert!(watch.changed());
        look(Found::Partial);

        std::fs::create_dir(root.join("fonts")).unwrap();
        std::fs::write(root.join("fonts/Glow.ttf"), b"x").unwrap();
        assert!(watch.changed());
        look(Found::Right);

        install(root, "3.0");
        assert!(watch.changed());
        look(Found::OtherVersion);

        install(root, "");
        assert!(watch.changed());
        look(Found::Unreadable);

        std::fs::remove_dir_all(root.join("ofx")).unwrap();
        std::fs::remove_dir_all(root.join("fonts")).unwrap();
        assert!(watch.changed());
        look(Found::Missing);

        assert!(watch.look(Vec::new()).is_empty());
        assert!(watch.is_idle());
    }
}
