#![cfg(test)]
//! Every event that a program names has to be in `diagnostics::Code`, and
//! needs a label in each language. Otherwise the journal of the web admin only says
//! that it does not know it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use banc_proto::diagnostics::{classify, Code};

fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

/// The names given as `info!(name: "...")`, on one line or on several.
fn names(source: &str) -> impl Iterator<Item = &str> {
    source.split("!(").skip(1).filter_map(|call| {
        let name = call.trim_start().strip_prefix("name:")?;
        name.trim_start().strip_prefix('"')?.split('"').next()
    })
}

/// Name, then a file that uses it.
fn events() -> BTreeMap<String, PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(root.join("crates")).unwrap() {
        let folder = entry.unwrap().path().join("src");
        if folder.is_dir() {
            sources(&folder, &mut files);
        }
    }
    sources(&root.join("ui/src-tauri/src"), &mut files);
    let mut found = BTreeMap::new();
    for file in files {
        for name in names(&std::fs::read_to_string(&file).unwrap()) {
            found.insert(name.to_owned(), file.clone());
        }
    }
    found
}

#[test]
fn a_name_is_found_however_it_is_written() {
    let source =
        "warn!(name: \"one\", \"x\"); tracing::info!(\n    name: \"two\",\n); f(name: \"no\")";
    assert_eq!(names(source).collect::<Vec<_>>(), ["one", "two"]);
}

#[test]
fn every_event_is_known_and_has_a_label() {
    let events = events();
    // One of each program, so that a folder that moves is noticed.
    for name in [
        "collaborator_linked",
        "service_reload_failed",
        "version_published",
        "library_shared_address",
        "files_added",
    ] {
        assert!(events.contains_key(name), "{name} was not found");
    }
    let unknown: Vec<_> = events
        .iter()
        .filter(|(name, _)| matches!(classify::<Code>(name), None | Some(Code::Other)))
        .collect();
    assert!(unknown.is_empty(), "add to `Code`: {unknown:?}");
    for language in banc_proto::language::LANGUAGES {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../ui/src/lib/i18n")
            .join(format!("{}.json", language.code));
        let labels: BTreeMap<String, String> =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        for name in events.keys() {
            assert!(
                labels.contains_key(&format!("diagnostics.code.{name}")),
                "add {name} to {}.json",
                language.code
            );
        }
    }
}
