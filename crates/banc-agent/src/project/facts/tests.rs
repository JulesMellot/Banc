//! Files that are cut, damaged, or made to break the readers.

use std::fs;
use std::io::{Cursor, SeekFrom};
use std::time::{Duration, Instant};

use super::*;

fn samples() -> Vec<Vec<u8>> {
    vec![
        quicktime::tests::braw(),
        mxf::tests::sony(),
        red::tests::file(),
    ]
}

/// The same numbers at each run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }
}

#[test]
fn a_file_cut_anywhere_is_no_problem() {
    for file in samples() {
        assert!(!of(Cursor::new(&file[..])).is_empty());
        for len in 0..file.len() {
            let _ = of(Cursor::new(&file[..len])).checked();
        }
    }
}

#[test]
fn damaged_bytes_are_no_problem() {
    let mut dice = Dice(0x5eed);
    for file in samples() {
        for _ in 0..5_000 {
            let mut broken = file.clone();
            for _ in 0..=dice.roll(6) {
                let at = dice.roll(broken.len());
                let value = [0, 1, 0x7f, 0x80, 0xff, dice.roll(256) as u8][dice.roll(6)];
                broken[at] = value;
            }
            let facts = of(Cursor::new(broken)).checked();
            // What leaves the workstation is always small.
            assert!(serde_json::to_vec(&facts).unwrap().len() < 6000);
        }
    }
}

/// A file as large as it says, which counts what is read of it.
struct Endless {
    start: Vec<u8>,
    at: u64,
    read: std::rc::Rc<std::cell::Cell<u64>>,
}

impl Read for Endless {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        for byte in into.iter_mut() {
            // The start again and again: a tree without an end.
            *byte = self.start[(self.at % self.start.len() as u64) as usize];
            self.at += 1;
        }
        self.read.set(self.read.get() + into.len() as u64);
        Ok(into.len())
    }
}

impl Seek for Endless {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(at) => at,
            _ => 1 << 60,
        };
        Ok(self.at)
    }
}

#[test]
fn a_file_without_an_end_is_left_early() {
    let mut starts = samples();
    starts.push(b"\0\0\0\x08moov".to_vec());
    starts.push(b"\0\0\0\0moov\0\0\0\0trak\0\0\0\0mdia".to_vec());
    starts.push(b"\0\0\0\x01moov\0\0\0\0\0\0\0\x10".to_vec());
    starts.push(b"\x06\x0e\x2b\x34\x02\x05\x01\x01\x0d\x01\x02\x01\x01\x02\0\0\x7f".to_vec());
    for start in starts {
        let read = std::rc::Rc::new(std::cell::Cell::new(0));
        let since = Instant::now();
        of(Endless {
            start,
            at: 0,
            read: read.clone(),
        });
        assert!(read.get() <= 8 * 1024 * 1024);
        assert!(since.elapsed() < Duration::from_secs(5));
    }
}

#[test]
fn the_document_beside_a_clip_fills_the_holes() {
    let folder = tempfile::tempdir().unwrap();
    let sony = folder.path().join("C0001.MP4");
    fs::write(&sony, b"not a clip").unwrap();
    let xml =
        b"<NonRealTimeMeta><Device manufacturer=\"Sony\" modelName=\"FX3\"/></NonRealTimeMeta>";
    fs::write(folder.path().join("C0001M01.XML"), xml).unwrap();
    assert_eq!(read(&sony).model.as_deref(), Some("FX3"));

    for name in ["VIDEO", "CLIP"] {
        fs::create_dir(folder.path().join(name)).unwrap();
    }
    let clip = folder.path().join("VIDEO/0001AB00.MXF");
    fs::write(&clip, mxf::tests::sony()).unwrap();
    let xml = b"<P2Main><ClipContent><Duration>1</Duration><ClipMetadata><Scenario>\
        <SceneNo.>4</SceneNo.></Scenario></ClipMetadata></ClipContent></P2Main>";
    fs::write(folder.path().join("CLIP/0001AB.XML"), xml).unwrap();
    let facts = read(&clip);
    // The clip itself has the last word.
    assert_eq!(
        (facts.scene.as_deref(), facts.frames),
        (Some("4"), Some(250))
    );
    assert!(read(&folder.path().join("nothing.mov")).is_empty());
    assert!(read(folder.path()).is_empty());
}

#[test]
fn neither_a_position_nor_a_serial_number_leaves_a_clip() {
    // The samples hold some, under the names that the cameras use.
    for file in samples() {
        let facts = serde_json::to_string(&of(Cursor::new(file)).checked()).unwrap();
        for private in ["000-000", "00000000-0000", "a place", "+00.0000"] {
            assert!(!facts.contains(private), "{facts}");
        }
    }
}
