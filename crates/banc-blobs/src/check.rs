//! Reads the files of a store again, slowly, to find the damaged ones before
//! someone needs them.
//!
//! A file is read by pieces and compared with its outboard. The record of the
//! file keeps how far the check is, so that a store that is stopped goes on
//! from there. A damaged file is marked in its record: from then on the store
//! does not have it, serves nothing of it and proves nothing. Its data stays:
//! it may be the only copy, and most of it may be good.

use std::fs;
use std::io;
use std::str::FromStr;

use bao_tree::io::outboard::PreOrderOutboard;
use bao_tree::io::sync::encode_ranges_validated;
use bao_tree::io::EncodeError;
use bao_tree::{ChunkNum, ChunkRanges};

use crate::store::{blocking, hash_file, Busy, StopOnDrop, Store, StoreError};
use crate::Hash;

/// Read between two saves of the position.
pub const PIECE: u64 = 16 * 1024 * 1024;

/// Where the check of a file stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// This piece was fine, others are left.
    More,
    /// The whole file was read since the check began, and is intact.
    Intact,
    /// Marked as damaged from here on.
    Damaged,
    /// Not to be checked: gone, replaced or already marked.
    Gone,
}

/// A file known by its record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Known {
    pub hash: Hash,
    pub size: u64,
    /// When it was last known to be intact, in Unix seconds.
    pub checked: Option<i64>,
    pub damaged: bool,
}

impl Store {
    /// The hashes this store has a record of, without looking at the files.
    /// They come one by one: a depot has hundreds of thousands of them.
    pub fn hashes(&self) -> io::Result<impl Iterator<Item = Hash>> {
        Ok(fs::read_dir(self.folder("blobs"))?
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                Hash::from_str(name.strip_suffix(".json")?).ok()
            }))
    }

    pub fn known(&self, hash: Hash) -> Result<Option<Known>, StoreError> {
        Ok(self.read_record(hash)?.map(|record| Known {
            hash,
            size: record.size,
            checked: record.checked,
            damaged: record.damaged,
        }))
    }

    /// Checks the next [`PIECE`] of a file. `now` becomes the date of its
    /// last check when this was the last one.
    pub async fn check_next(&self, hash: Hash, now: i64) -> Result<Progress, StoreError> {
        let Some(mut record) = self.read_record(hash)? else {
            return Ok(Progress::Gone);
        };
        let Some((entry, data, outboard)) = self.open_blob(hash)? else {
            return Ok(Progress::Gone);
        };
        let from = record.checking.min(entry.size);
        let to = entry.size.min(from + PIECE);
        // An empty file still has its root to compare.
        let ranges = ChunkRanges::from(ChunkNum(from / 1024)..ChunkNum::chunks(to.max(1)));
        let read = blocking(move || {
            banc_platform::fs::avoid_cache(&data.0);
            let outboard = PreOrderOutboard {
                root: outboard.root,
                tree: outboard.tree,
                data: outboard.data.0,
            };
            Ok(encode_ranges_validated(
                &data.0,
                &outboard,
                &ranges,
                io::sink(),
            ))
        })
        .await?;
        let damaged = match read {
            Ok(()) => false,
            Err(EncodeError::ParentHashMismatch(_) | EncodeError::LeafHashMismatch(_)) => true,
            // Shorter than its record says, or a sector that cannot be read
            // on a disk that still opens its files.
            Err(EncodeError::Io(error))
                if error.kind() == io::ErrorKind::UnexpectedEof
                    || error.raw_os_error().is_some() =>
            {
                if self.open_blob(hash)?.is_none() {
                    return Ok(Progress::Gone);
                }
                true
            }
            Err(error) => return Err(io::Error::from(error).into()),
        };
        let _guard = Busy::take(&self.busy, hash)?;
        // Changed, forgotten or received again during the read.
        match self.read_record(hash)? {
            Some(current) if current.modified == record.modified => {}
            _ => return Ok(Progress::Gone),
        }
        let progress = if damaged {
            record.damaged = true;
            record.checking = 0;
            Progress::Damaged
        } else if to < entry.size {
            record.checking = to;
            Progress::More
        } else {
            record.checking = 0;
            record.checked = Some(now);
            Progress::Intact
        };
        self.record(hash, &record)?;
        Ok(progress)
    }

    /// Reads a file marked as damaged once more, on its own. If its content
    /// is right after all, its outboard was the damaged part: it is written
    /// again, and the file counts again.
    pub async fn repair_here(&self, hash: Hash, now: i64) -> Result<bool, StoreError> {
        let _guard = Busy::take(&self.busy, hash)?;
        let Some(mut record) = self.read_record(hash)? else {
            return Ok(false);
        };
        if !record.damaged || record.place.is_some() {
            return Ok(false);
        }
        let outboard = self.temporary();
        let stop = StopOnDrop::default();
        let job = {
            let (path, outboard) = (record.path.clone(), outboard.0.clone());
            let file = stop.reader(fs::File::open(&path)?);
            move || hash_file(file, || fs::File::open(&path), &outboard)
        };
        let (found, size, modified) = blocking(job).await?;
        if found != hash || size != record.size {
            return Ok(false);
        }
        fs::rename(&outboard.0, self.path("blobs", hash, "obao"))?;
        record.damaged = false;
        record.modified = modified;
        record.checked = Some(now);
        self.record(hash, &record)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    struct Held {
        dir: tempfile::TempDir,
        store: Store,
        hash: Hash,
        path: PathBuf,
    }

    async fn held(size: usize) -> Held {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("store")).unwrap();
        let content: Vec<u8> = (0..size).map(|i| (i / 3 % 251) as u8).collect();
        let hash = Hash::of(&content);
        let path = store.path("data", hash, "");
        fs::write(&path, content).unwrap();
        store.import(&path).await.unwrap();
        Held {
            dir,
            store,
            hash,
            path,
        }
    }

    /// Changes one byte and nothing else: same size, same date.
    fn damage(path: &std::path::Path, at: usize) {
        let date = fs::metadata(path).unwrap().modified().unwrap();
        let mut bytes = fs::read(path).unwrap();
        bytes[at] ^= 1;
        fs::write(path, bytes).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(date).unwrap();
    }

    const PIECE_LEN: usize = PIECE as usize;

    #[tokio::test]
    async fn a_check_goes_on_after_a_restart_and_ends_with_a_date() {
        let Held {
            dir, store, hash, ..
        } = held(2 * PIECE_LEN + 5000).await;
        let known = |store: &Store| store.known(hash).unwrap().unwrap();
        assert!(known(&store).checked.is_none());
        assert_eq!(store.check_next(hash, 100).await.unwrap(), Progress::More);
        drop(store);
        let store = Store::open(dir.path().join("store")).unwrap();
        assert_eq!(store.check_next(hash, 200).await.unwrap(), Progress::More);
        assert_eq!(known(&store).checked, None);
        assert_eq!(store.check_next(hash, 300).await.unwrap(), Progress::Intact);
        assert_eq!(known(&store).checked, Some(300));
        assert_eq!(store.hashes().unwrap().collect::<Vec<_>>(), [hash]);
        // The next month starts over.
        assert_eq!(store.check_next(hash, 400).await.unwrap(), Progress::More);
    }

    #[tokio::test]
    async fn one_changed_byte_is_found_wherever_it_is() {
        let size = PIECE_LEN + 40_000;
        for (at, pieces) in [(0, 1), (PIECE_LEN - 1, 1), (PIECE_LEN, 2), (size - 1, 2)] {
            let Held {
                dir,
                store,
                hash,
                path,
            } = held(size).await;
            damage(&path, at);
            assert!(store.entry(hash).unwrap().is_some(), "nobody knows yet");
            for left in (0..pieces).rev() {
                let expected = if left == 0 {
                    Progress::Damaged
                } else {
                    Progress::More
                };
                assert_eq!(store.check_next(hash, 1).await.unwrap(), expected, "{at}");
            }
            // Neither served nor proved from here on, even after a restart.
            let store = Store::open(dir.path().join("store")).unwrap();
            assert!(store.entry(hash).unwrap().is_none());
            assert!(store.open_blob(hash).unwrap().is_none());
            assert!(store.known(hash).unwrap().unwrap().damaged);
            assert_eq!(store.check_next(hash, 2).await.unwrap(), Progress::Gone);
            // The only copy stays.
            assert!(!store.repair_here(hash, 2).await.unwrap());
            assert!(!store.forget(hash).unwrap());
            assert!(path.exists());
            assert!(store.known(hash).unwrap().unwrap().damaged);
        }
    }

    #[tokio::test]
    async fn a_damaged_outboard_is_written_again() {
        let Held {
            dir: _dir,
            store,
            hash,
            ..
        } = held(200_000).await;
        damage(&store.path("blobs", hash, "obao"), 10);
        assert_eq!(store.check_next(hash, 1).await.unwrap(), Progress::Damaged);
        assert!(store.repair_here(hash, 2).await.unwrap());
        assert!(store.entry(hash).unwrap().is_some());
        assert_eq!(store.check_next(hash, 3).await.unwrap(), Progress::Intact);
    }

    #[tokio::test]
    async fn small_and_empty_files_are_checked_in_one_piece() {
        for size in [0, 1, 16 * 1024, 16 * 1024 + 1] {
            let Held {
                dir: _dir,
                store,
                hash,
                ..
            } = held(size).await;
            assert_eq!(
                store.check_next(hash, 7).await.unwrap(),
                Progress::Intact,
                "{size}"
            );
        }
    }

    #[tokio::test]
    async fn a_file_that_went_away_is_not_damaged() {
        let Held {
            dir: _dir,
            store,
            hash,
            path,
        } = held(100).await;
        fs::remove_file(path).unwrap();
        assert_eq!(store.check_next(hash, 1).await.unwrap(), Progress::Gone);
        assert!(!store.known(hash).unwrap().unwrap().damaged);
        assert!(store.forget(hash).unwrap());
    }
}
