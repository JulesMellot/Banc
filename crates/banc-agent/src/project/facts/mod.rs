//! What the camera wrote in a clip, read from the first and the last pieces
//! of the file and from the document beside it. Never the whole clip.
//!
//! A clip is whatever was on a card: nothing in it is believed. The size of
//! what is read is bounded for each clip ([`source`]), and a clip that says
//! nothing, or lies about its own sizes, only loses its facts. No caller may
//! stop because of a fact: [`read`] returns no error.
//!
//! What each family gives, and where that is known from: `docs/cameras.md`.

mod arri;
mod mxf;
mod quicktime;
mod rdd18;
mod red;
mod source;
mod tiff;
mod xml;

use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use banc_proto::clip::ClipFacts;

use source::Source;

/// The facts of a clip, and none for what is no clip.
pub fn read(clip: &Path) -> ClipFacts {
    let Ok(file) = File::open(clip) else {
        return ClipFacts::default();
    };
    let mut facts = of(file);
    for document in beside(clip) {
        // Read with its size bounded, whatever it is.
        let mut xml = Vec::new();
        let read = File::open(document)
            .and_then(|file| file.take(xml::MAX_XML as u64).read_to_end(&mut xml));
        if read.is_ok() {
            facts.fill(xml::read(&xml));
        }
    }
    facts.checked()
}

fn of(file: impl Read + Seek) -> ClipFacts {
    let Some(mut source) = Source::new(file) else {
        return ClipFacts::default();
    };
    // Each one looks at the first bytes and leaves what is not its own.
    let read = quicktime::read(&mut source)
        .or_else(|| mxf::read(&mut source))
        .or_else(|| red::read(&mut source));
    read.unwrap_or_default()
}

/// The documents that a camera may have written for this clip: `C0001M01.XML`
/// beside it (Sony), or `CLIP/0001AB.XML` for `VIDEO/0001AB00.MXF` (P2).
pub(super) fn documents(clip: &Path) -> Vec<PathBuf> {
    let (Some(folder), Some(name)) = (clip.parent(), clip.file_stem().and_then(|n| n.to_str()))
    else {
        return Vec::new();
    };
    let mut found = vec![folder.join(format!("{name}M01.XML"))];
    let of_p2 = folder.file_name().is_some_and(|name| name == "VIDEO");
    if let (true, Some(name), Some(above)) = (of_p2, name.strip_suffix("00"), folder.parent()) {
        found.push(above.join("CLIP").join(format!("{name}.XML")));
    }
    found
}

/// Those that are there.
fn beside(clip: &Path) -> impl Iterator<Item = PathBuf> {
    documents(clip)
        .into_iter()
        .filter(|path| path.symlink_metadata().is_ok_and(|meta| meta.is_file()))
}

#[cfg(test)]
mod tests;
