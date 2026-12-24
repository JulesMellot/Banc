//! Files sent by the web admin to the package store, in pieces.
//!
//! An installer of Resolve weighs several GB, and a proxy in front of the
//! server may cut a request after a minute (Traefik, which Coolify and
//! Dokploy use, does by default). The page therefore sends small requests
//! one after the other, each at the position the server expects, and carries
//! on after a cut. A restart of the server drops the uploads in progress.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use axum::body::Bytes;
use futures_util::{Stream, StreamExt};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

/// Largest file the store accepts.
const MAX_FILE: u64 = 64 * 1024 * 1024 * 1024;
/// Left free on the disk of the server: its database is there too.
const RESERVE: u64 = 1024 * 1024 * 1024;
/// An upload nobody continues is dropped after this many seconds.
const FORGOTTEN: i64 = 24 * 3600;

#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    #[error("the file is empty")]
    Empty,
    #[error("the file is larger than the store accepts")]
    TooLarge,
    #[error("not enough space on the server")]
    NoSpace,
    #[error("unknown upload")]
    Unknown,
    /// Also when another request is sending the same file.
    #[error("the upload is at another position")]
    Elsewhere,
    #[error("writing the file: {0}")]
    Io(#[from] std::io::Error),
}

/// Where an upload stands after a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// Bytes received so far.
    Partial(u64),
    /// The whole file is in the store, under this hash.
    Whole { blake3: String, size: u64 },
}

pub struct Uploads {
    dir: PathBuf,
    slots: Mutex<HashMap<String, Arc<Slot>>>,
}

struct Slot {
    size: u64,
    /// For the count of the free space, while a request holds `content`.
    missing: AtomicU64,
    touched: AtomicI64,
    content: Arc<tokio::sync::Mutex<Content>>,
}

struct Content {
    path: PathBuf,
    received: u64,
    hasher: blake3::Hasher,
    /// Its hash, once it is in the store.
    whole: Option<String>,
}

impl Slot {
    fn progress(&self, content: &Content) -> Progress {
        match &content.whole {
            Some(blake3) => Progress::Whole {
                blake3: blake3.clone(),
                size: self.size,
            },
            None => Progress::Partial(content.received),
        }
    }
}

/// Whether a file fits, next to what the other uploads still have to bring.
fn fits(available: u64, expected: u64, size: u64) -> bool {
    expected
        .checked_add(size)
        .and_then(|bytes| bytes.checked_add(RESERVE))
        .is_some_and(|needed| needed <= available)
}

impl Uploads {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            slots: Mutex::new(HashMap::new()),
        }
    }

    fn slots(&self) -> MutexGuard<'_, HashMap<String, Arc<Slot>>> {
        self.slots
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// What the uploads in progress still have to bring.
    pub fn expected(&self) -> u64 {
        self.slots()
            .values()
            .map(|slot| slot.missing.load(Ordering::Relaxed))
            .sum()
    }

    /// Deletes what a previous run of the server left unfinished.
    pub fn clean(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        for entry in std::fs::read_dir(&self.dir)? {
            let entry = entry?;
            if entry.file_name().to_string_lossy().ends_with(".part") {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    /// Announces a file, or finds again the upload of the same one: `key`
    /// tells files apart. Answers with the identifier of the upload and
    /// where it stands: the page may have missed the last answer.
    pub async fn start(
        &self,
        key: &[&str],
        size: u64,
        now: i64,
    ) -> Result<(String, Progress), UploadError> {
        if size == 0 {
            return Err(UploadError::Empty);
        }
        if size > MAX_FILE {
            return Err(UploadError::TooLarge);
        }
        self.forget(now);
        let mut hasher = blake3::Hasher::new_derive_key("banc 2026 package upload");
        for part in key {
            hasher.update(part.as_bytes()).update(b"\0");
        }
        let id = hasher.update(&size.to_le_bytes()).finalize().to_hex();
        let id = id[..32].to_owned();
        let known = self.slots().get(&id).cloned();
        if let Some(slot) = known {
            slot.touched.store(now, Ordering::Relaxed);
            // Its last request may still be ending.
            let progress = slot.progress(&*slot.content.lock().await);
            return Ok((id, progress));
        }
        std::fs::create_dir_all(&self.dir)?;
        let available = banc_platform::fs::available_space(&self.dir)?;
        let mut slots = self.slots();
        let expected = slots
            .values()
            .map(|slot| slot.missing.load(Ordering::Relaxed))
            .sum();
        if !fits(available, expected, size) {
            return Err(UploadError::NoSpace);
        }
        let content = Content {
            path: self.dir.join(format!("upload-{id}.part")),
            received: 0,
            hasher: blake3::Hasher::new(),
            whole: None,
        };
        slots.entry(id.clone()).or_insert_with(|| {
            Arc::new(Slot {
                size,
                missing: AtomicU64::new(size),
                touched: AtomicI64::new(now),
                content: Arc::new(tokio::sync::Mutex::new(content)),
            })
        });
        Ok((id, Progress::Partial(0)))
    }

    /// Starts over a file that has left the store since.
    pub fn restart(&self, id: &str) {
        self.slots().remove(id);
    }

    /// Adds a piece at `offset`. What arrives before a cut is kept. The file
    /// only gets its place in the store once it is whole.
    ///
    /// Call it from a task of its own: dropped in the middle of a write, it
    /// would not know what reached the disk.
    pub async fn append<S, E>(
        &self,
        id: &str,
        offset: u64,
        now: i64,
        mut piece: S,
    ) -> Result<Progress, UploadError>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
    {
        let slot = self.slots().get(id).cloned().ok_or(UploadError::Unknown)?;
        slot.touched.store(now, Ordering::Relaxed);
        let mut content = slot
            .content
            .try_lock()
            .map_err(|_| UploadError::Elsewhere)?;
        if content.received != offset || content.whole.is_some() {
            return Err(UploadError::Elsewhere);
        }
        let result = write(&mut content, &slot, &mut piece).await;
        if let Err(error) = result {
            // What the disk holds is not known any more: from the start.
            self.slots().remove(id);
            let _ = tokio::fs::remove_file(&content.path).await;
            return Err(error);
        }
        if content.received == slot.size {
            let blake3 = content.hasher.finalize().to_hex().to_string();
            let kept = tokio::fs::rename(&content.path, self.dir.join(&blake3)).await;
            if let Err(error) = kept {
                self.slots().remove(id);
                return Err(error.into());
            }
            content.whole = Some(blake3);
        }
        Ok(slot.progress(&content))
    }

    fn forget(&self, now: i64) {
        self.slots().retain(|_, slot| {
            if now - slot.touched.load(Ordering::Relaxed) < FORGOTTEN {
                return true;
            }
            let Ok(content) = slot.content.try_lock() else {
                return true;
            };
            let _ = std::fs::remove_file(&content.path);
            false
        });
    }
}

async fn write<S, E>(content: &mut Content, slot: &Slot, piece: &mut S) -> Result<(), UploadError>
where
    S: Stream<Item = Result<Bytes, E>> + Unpin,
{
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&content.path)
        .await?;
    file.seek(std::io::SeekFrom::Start(content.received))
        .await?;
    // A cut ends the piece like its end does.
    while let Some(Ok(bytes)) = piece.next().await {
        if content.received + bytes.len() as u64 > slot.size {
            return Err(UploadError::TooLarge);
        }
        file.write_all(&bytes).await?;
        content.hasher.update(&bytes);
        content.received += bytes.len() as u64;
        slot.missing
            .store(slot.size - content.received, Ordering::Relaxed);
    }
    file.flush().await?;
    if content.received == slot.size {
        file.sync_all().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(
        parts: Vec<Result<&'static [u8], ()>>,
    ) -> impl Stream<Item = Result<Bytes, ()>> + Unpin {
        futures_util::stream::iter(
            parts
                .into_iter()
                .map(|part| part.map(Bytes::from_static))
                .collect::<Vec<_>>(),
        )
    }

    fn files(dir: &std::path::Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn a_file_arrives_in_pieces_across_a_cut() {
        let tmp = tempfile::tempdir().unwrap();
        let uploads = Uploads::new(tmp.path().join("packages"));
        let (id, received) = uploads.start(&["a.zip"], 11, 0).await.unwrap();
        assert_eq!(received, Progress::Partial(0));
        let cut = piece(vec![Ok(b"hel"), Ok(b"lo"), Err(()), Ok(b"never")]);
        let progress = uploads.append(&id, 0, 0, cut).await.unwrap();
        assert_eq!(progress, Progress::Partial(5));

        // The page was loaded again: the same file finds its place.
        let again = uploads.start(&["a.zip"], 11, 1).await.unwrap();
        assert_eq!(again, (id.clone(), Progress::Partial(5)));
        let elsewhere = uploads.append(&id, 0, 1, piece(vec![Ok(b"hello")])).await;
        assert!(matches!(elsewhere, Err(UploadError::Elsewhere)));

        let rest = piece(vec![Ok(b" world")]);
        let hash = blake3::hash(b"hello world").to_hex().to_string();
        let whole = Progress::Whole {
            blake3: hash.clone(),
            size: 11,
        };
        assert_eq!(uploads.append(&id, 5, 1, rest).await.unwrap(), whole);
        assert_eq!(files(&tmp.path().join("packages")), [hash]);
        let more = uploads.append(&id, 11, 1, piece(vec![])).await;
        assert!(matches!(more, Err(UploadError::Elsewhere)));

        // The page missed the last answer.
        let again = uploads.start(&["a.zip"], 11, 2).await.unwrap();
        assert_eq!(again, (id.clone(), whole));
        uploads.restart(&id);
        let over = uploads.start(&["a.zip"], 11, 2).await.unwrap();
        assert_eq!(over, (id, Progress::Partial(0)));
    }

    #[tokio::test]
    async fn more_than_announced_is_refused_and_leaves_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let uploads = Uploads::new(tmp.path().to_owned());
        let (id, _) = uploads.start(&["a"], 3, 0).await.unwrap();
        let result = uploads.append(&id, 0, 0, piece(vec![Ok(b"four")])).await;
        assert!(matches!(result, Err(UploadError::TooLarge)));
        assert!(files(tmp.path()).is_empty());
        for (size, empty) in [(0, true), (MAX_FILE + 1, false)] {
            let error = uploads.start(&["a"], size, 0).await.unwrap_err();
            assert_eq!(matches!(error, UploadError::Empty), empty, "{error}");
        }
    }

    #[tokio::test]
    async fn what_nobody_continues_is_dropped() {
        let tmp = tempfile::tempdir().unwrap();
        let uploads = Uploads::new(tmp.path().to_owned());
        let (id, _) = uploads.start(&["a"], 9, 0).await.unwrap();
        uploads
            .append(&id, 0, 0, piece(vec![Ok(b"start")]))
            .await
            .unwrap();
        uploads.start(&["b"], 9, FORGOTTEN - 1).await.unwrap();
        assert_eq!(files(tmp.path()).len(), 1);
        uploads.start(&["b"], 9, FORGOTTEN).await.unwrap();
        assert!(files(tmp.path()).is_empty());

        std::fs::write(tmp.path().join("upload-x.part"), b"x").unwrap();
        std::fs::write(tmp.path().join("ab"), b"kept").unwrap();
        uploads.clean().unwrap();
        assert_eq!(files(tmp.path()), ["ab"]);
    }

    #[test]
    fn the_space_counts_what_is_still_to_come() {
        const GB: u64 = 1024 * 1024 * 1024;
        assert!(fits(10 * GB, 0, 9 * GB));
        assert!(!fits(10 * GB, 1, 9 * GB));
        assert!(!fits(10 * GB, 4 * GB, 6 * GB));
        assert!(!fits(u64::MAX, u64::MAX, 1));
    }
}
