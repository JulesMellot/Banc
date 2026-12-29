//! The page of a review link reads the same stream as an agent, with its own
//! code (`ui/src/lib/bao.ts`). `stream.json` keeps both in agreement: this
//! test writes what a depot sends, and `bao.test.ts` reads it.
//!
//! After a deliberate change of the protocol: `BANC_WRITE=1 cargo nextest run
//! -p banc-blobs --test page`.

#![cfg(test)]

use banc_blobs::transfer::{serve_request, Request, Turn};
use banc_blobs::{Hash, Store};
use serde_json::json;

const GROUP: usize = 16 * 1024;

/// The content of the test vectors of BLAKE3.
fn content(size: usize) -> Vec<u8> {
    (0..size).map(|at| (at % 251) as u8).collect()
}

#[tokio::test]
async fn the_page_reads_what_a_depot_sends() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("store")).unwrap();
    let mut cases = Vec::new();
    // Only the end of each file, which is short: what matters is the tree.
    for size in [1, 100, GROUP + 1, 4 * GROUP + 100, 7 * GROUP + 1025] {
        let content = content(size);
        let path = dir.path().join("file");
        std::fs::write(&path, &content).unwrap();
        store.import(&path).await.unwrap();
        let hash = Hash::of(&content);
        let first = ((size - 1) / GROUP) as u64;
        let request = Request {
            hash,
            size: size as u64,
            ranges: vec![first * 16, size.div_ceil(1024) as u64],
            turn: Turn::default(),
        };
        let mut stream = Vec::new();
        serve_request(&store, request, &mut stream).await.unwrap();
        cases.push(json!({
            "size": size,
            "hash": hash,
            "first": first,
            "stream": data_encoding::HEXLOWER.encode(&stream),
        }));
    }
    let text = serde_json::to_string_pretty(&cases).unwrap() + "\n";
    let kept = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stream.json");
    if std::env::var_os("BANC_WRITE").is_some() {
        std::fs::write(kept, &text).unwrap();
    }
    let kept = std::fs::read_to_string(kept).unwrap_or_default();
    assert_eq!(kept.replace("\r\n", "\n"), text);
}
