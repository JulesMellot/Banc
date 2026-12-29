//! The files this machine knows by hash.
//!
//! ```text
//! <root>/blobs/<hash>.json   where the file is, its size and date
//! <root>/blobs/<hash>.obao  its outboard, in pre-order
//! <root>/data/<hash>        a file the store holds itself (download, depot)
//! <root>/partial/<hash>.*   a download in progress: data, outboard and the
//!                           ranges already verified
//! ```
//!
//! A file imported from a project stays where it is: the store keeps only
//! its outboard and a record. If the file changes afterwards (size or date),
//! the record no longer counts and the file has to be imported again.
//!
//! The service holds the files of the Banc volume the same way, "in place".
//! Its record names a path relative to the volume, and only the [`Opener`]
//! it was given can open one: it never follows a link.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use bao_tree::io::outboard::PreOrderOutboard;
use bao_tree::{BaoTree, ChunkNum, ChunkRanges, TreeNode};
use bytes::Bytes;
use iroh_io::AsyncSliceWriter;
use serde::{Deserialize, Serialize};

use crate::io::FileSlice;
use crate::{Hash, BLOCK_SIZE};

/// How much a download receives between two saves of its progress. A
/// download cut off restarts from its last save.
const SAVE_EVERY: u64 = 64 * 1024 * 1024;

/// Read buffer when hashing a whole file.
const HASH_BUFFER: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("store: {0}")]
    Io(#[from] io::Error),
    #[error("the file changed while it was being hashed")]
    Changed,
    #[error("a store record is unreadable: {0}")]
    Record(#[from] serde_json::Error),
    #[error("this file is already being downloaded")]
    Busy,
    #[error("the data does not match the hash")]
    Mismatch,
}

/// A complete file, verified against its hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub hash: Hash,
    pub size: u64,
    /// Relative to the volume for a file held in place.
    pub path: PathBuf,
}

/// Opens a file of the volume from its relative path. An error of kind
/// `NotFound` or `InvalidInput` means that the file is not there any more,
/// or not one to serve.
pub type Opener = Arc<dyn Fn(&str) -> io::Result<File> + Send + Sync>;

/// Where the content of a hash is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holding {
    /// In a file of the volume, and nowhere else in this store.
    InPlace,
    /// In a file of the store itself.
    Copy,
    Missing,
}

/// A file of the volume whose content was just checked, see
/// [`Store::adopt`].
#[derive(Debug)]
pub struct InPlace {
    hash: Hash,
    size: u64,
    place: String,
    modified: Option<SystemTime>,
    /// Deleted if the file is not adopted.
    outboard: Temporary,
}

/// Ends a long read when dropped. An agent that stops drops its requests,
/// but its runtime then waits for the blocking threads: hashing a rush would
/// hold it for minutes.
#[derive(Default)]
pub(crate) struct StopOnDrop(Arc<AtomicBool>);

impl StopOnDrop {
    pub(crate) fn reader(&self, file: File) -> Stoppable {
        Stoppable {
            file,
            stopped: self.0.clone(),
        }
    }
}

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub(crate) struct Stoppable {
    file: File,
    stopped: Arc<AtomicBool>,
}

impl Read for Stoppable {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.stopped.load(Ordering::Relaxed) {
            return Err(io::Error::other("nobody waits for this file any more"));
        }
        self.file.read(buffer)
    }
}

/// A file removed when dropped, unless it was moved away.
#[derive(Debug)]
pub(crate) struct Temporary(pub(crate) PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Record {
    pub(crate) size: u64,
    /// Empty for a file held in place: an older agent then takes it for
    /// missing.
    pub(crate) path: PathBuf,
    /// The file's date when it was hashed: a later date means it changed.
    pub(crate) modified: Option<SystemTime>,
    /// For a file held in place, its path in the volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) place: Option<String>,
    /// When the whole file was last known to be intact, in Unix seconds, see
    /// [`crate::check`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) checked: Option<i64>,
    /// Up to where the check in progress found it intact.
    #[serde(default)]
    pub(crate) checking: u64,
    /// Found damaged: this store no longer has it.
    #[serde(default)]
    pub(crate) damaged: bool,
}

/// What a download has verified so far.
#[derive(Debug, Serialize, Deserialize)]
struct Progress {
    size: u64,
    /// Boundaries of the verified ranges, in chunks of 1 KiB.
    verified: Vec<u64>,
}

pub struct Store {
    root: PathBuf,
    opener: Option<Opener>,
    /// Downloads in progress in this process: one at a time per file.
    pub(crate) busy: Arc<Mutex<HashSet<Hash>>>,
}

impl Store {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, StoreError> {
        Self::open_with(root.into(), None)
    }

    /// A store that can also hold files in place, see [`Store::adopt`].
    pub fn open_in_place(root: impl Into<PathBuf>, opener: Opener) -> Result<Self, StoreError> {
        Self::open_with(root.into(), Some(opener))
    }

    fn open_with(root: PathBuf, opener: Option<Opener>) -> Result<Self, StoreError> {
        for dir in ["blobs", "data", "partial"] {
            fs::create_dir_all(root.join(dir))?;
        }
        Ok(Self {
            root,
            opener,
            busy: Arc::default(),
        })
    }

    pub(crate) fn folder(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    pub(crate) fn path(&self, dir: &str, hash: Hash, extension: &str) -> PathBuf {
        let mut name = hash.to_string();
        if !extension.is_empty() {
            name.push('.');
            name.push_str(extension);
        }
        self.root.join(dir).join(name)
    }

    /// Hashes a file where it is and records it. The work happens on a
    /// blocking thread: a large file takes seconds.
    pub async fn import(&self, path: &Path) -> Result<Entry, StoreError> {
        let path = path.to_path_buf();
        let outboard = self.temporary();
        let stop = StopOnDrop::default();
        let job = {
            let (path, outboard) = (path.clone(), outboard.0.clone());
            let file = stop.reader(File::open(&path)?);
            move || hash_file(file, || File::open(&path), &outboard)
        };
        let (hash, size, modified) = blocking(job).await?;
        fs::rename(&outboard.0, self.path("blobs", hash, "obao"))?;
        self.record(
            hash,
            &Record {
                size,
                path: path.clone(),
                modified,
                ..Record::default()
            },
        )?;
        Ok(Entry { hash, size, path })
    }

    /// A name for an outboard being written.
    pub(crate) fn temporary(&self) -> Temporary {
        let name = format!(".import-{}-{}", std::process::id(), unique());
        Temporary(self.root.join("blobs").join(name))
    }

    pub(crate) fn record(&self, hash: Hash, record: &Record) -> Result<(), StoreError> {
        let json = serde_json::to_vec(record)?;
        Ok(write_atomic(&self.path("blobs", hash, "json"), &json)?)
    }

    fn open_place(&self, place: &str) -> io::Result<File> {
        match &self.opener {
            Some(opener) => opener(place),
            None => Err(io::ErrorKind::NotFound.into()),
        }
    }

    /// Reads a file of the volume and checks that it is the expected one.
    /// `None`: it has another content. Records nothing yet.
    pub async fn check_in_place(
        &self,
        place: &str,
        hash: Hash,
        size: u64,
    ) -> Result<Option<InPlace>, StoreError> {
        let file = self.open_place(place)?;
        if file.metadata()?.len() != size {
            return Ok(None);
        }
        let outboard = self.temporary();
        let stop = StopOnDrop::default();
        let file = stop.reader(file);
        let job = {
            let (opener, place) = (self.opener.clone(), place.to_owned());
            let outboard = outboard.0.clone();
            move || {
                let again = || match opener {
                    Some(opener) => opener(&place),
                    None => Err(io::ErrorKind::NotFound.into()),
                };
                hash_file(file, again, &outboard)
            }
        };
        let (found, size, modified) = blocking(job).await?;
        Ok((found == hash).then(|| InPlace {
            hash,
            size,
            place: place.to_owned(),
            modified,
            outboard,
        }))
    }

    /// Holds a checked file in place from now on. Only then does the store
    /// drop its own copy, and what an interrupted download left of it.
    pub fn adopt(&self, checked: InPlace) -> Result<Entry, StoreError> {
        let InPlace {
            hash,
            size,
            place,
            modified,
            outboard,
        } = checked;
        let _guard = Busy::take(&self.busy, hash)?;
        // Time went by since the check: the announcement to the team.
        let now = self.open_place(&place)?.metadata()?;
        if now.len() != size || now.modified().ok() != modified {
            return Err(StoreError::Changed);
        }
        fs::rename(&outboard.0, self.path("blobs", hash, "obao"))?;
        let entry = Entry {
            hash,
            size,
            path: PathBuf::from(&place),
        };
        self.record(
            hash,
            &Record {
                size,
                path: PathBuf::new(),
                modified,
                place: Some(place),
                ..Record::default()
            },
        )?;
        for file in [
            self.path("data", hash, ""),
            self.path("partial", hash, "json"),
            self.path("partial", hash, "data"),
            self.path("partial", hash, "obao"),
        ] {
            remove_if_there(&file)?;
        }
        Ok(entry)
    }

    pub fn holding(&self, hash: Hash) -> Result<Holding, StoreError> {
        if self.entry(hash)?.is_none() {
            return Ok(Holding::Missing);
        }
        // A copy left by a cut in the middle of `adopt` still counts: the
        // file is then checked again before the copy goes.
        let copy = !self.is_in_place(hash)? || self.path("data", hash, "").exists();
        Ok(if copy {
            Holding::Copy
        } else {
            Holding::InPlace
        })
    }

    /// Whether the record of this hash names a file of the volume, still
    /// valid or not.
    pub fn is_in_place(&self, hash: Hash) -> Result<bool, StoreError> {
        Ok(self
            .read_record(hash)?
            .is_some_and(|record| record.place.is_some()))
    }

    /// Copies a file held in place into the store, before its place gets
    /// another content.
    pub async fn keep_copy(&self, hash: Hash) -> Result<(), StoreError> {
        if self.holding(hash)? != Holding::InPlace {
            return Ok(());
        }
        let guard = Busy::take(&self.busy, hash)?;
        let Some((Entry { size, .. }, source)) = self.open_entry(hash)? else {
            return Err(StoreError::Changed);
        };
        let temporary = Temporary(self.path("partial", hash, "copy"));
        let stop = StopOnDrop::default();
        let mut source = stop.reader(source);
        let target = temporary.0.clone();
        blocking(move || {
            // Held until the copy is done, even if nobody waits for it.
            let _guard = guard;
            let mut hasher = blake3::Hasher::new();
            let mut target = File::create(target)?;
            let mut buffer = vec![0; HASH_BUFFER];
            loop {
                let read = source.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                hasher.update(&buffer[..read]);
                target.write_all(&buffer[..read])?;
            }
            if Hash::from(hasher.finalize()) != hash {
                return Err(StoreError::Changed);
            }
            Ok(target.sync_all()?)
        })
        .await?;
        let path = self.path("data", hash, "");
        fs::rename(&temporary.0, &path)?;
        let modified = fs::metadata(&path)?.modified().ok();
        self.record(
            hash,
            &Record {
                size,
                path,
                modified,
                ..Record::default()
            },
        )
    }

    pub(crate) fn read_record(&self, hash: Hash) -> Result<Option<Record>, StoreError> {
        match fs::read(self.path("blobs", hash, "json")) {
            Ok(json) => Ok(Some(serde_json::from_slice(&json)?)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// The file with this hash, open, if it is still what was hashed: the
    /// checks look at the open file, not at what its path leads to later.
    fn open_entry(&self, hash: Hash) -> Result<Option<(Entry, File)>, StoreError> {
        let Some(record) = self.read_record(hash)? else {
            return Ok(None);
        };
        if record.damaged {
            return Ok(None);
        }
        let opened = match &record.place {
            Some(place) => self.open_place(place),
            None => File::open(&record.path),
        };
        let file = match opened {
            Ok(file) => file,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidInput
                ) =>
            {
                return Ok(None)
            }
            Err(error) => return Err(error.into()),
        };
        let metadata = file.metadata()?;
        if metadata.len() != record.size || metadata.modified().ok() != record.modified {
            return Ok(None);
        }
        if !self.path("blobs", hash, "obao").exists() {
            return Ok(None);
        }
        let entry = Entry {
            hash,
            size: record.size,
            path: record.place.map_or(record.path, PathBuf::from),
        };
        Ok(Some((entry, file)))
    }

    /// The complete file with this hash, if it is still what was hashed.
    pub fn entry(&self, hash: Hash) -> Result<Option<Entry>, StoreError> {
        Ok(self.open_entry(hash)?.map(|(entry, _)| entry))
    }

    /// Forgets a file that is no longer what was hashed. `false`: it still
    /// is, or it is marked as damaged and stays so until it is received
    /// again. Nothing was done then.
    pub fn forget(&self, hash: Hash) -> Result<bool, StoreError> {
        let _guard = Busy::take(&self.busy, hash)?;
        let damaged = self.read_record(hash)?.is_some_and(|record| record.damaged);
        if damaged || self.entry(hash)?.is_some() {
            return Ok(false);
        }
        remove_if_there(&self.path("blobs", hash, "json"))?;
        remove_if_there(&self.path("blobs", hash, "obao"))?;
        Ok(true)
    }

    /// Stops serving a content, before the server is asked to withdraw it.
    /// An agent cut from here on no longer says that it holds the file: the
    /// next synchronization finds it, checks it and announces it again.
    pub fn set_aside(&self, hash: Hash) -> Result<Aside, StoreError> {
        let guard = Busy::take(&self.busy, hash)?;
        let path = self.path("blobs", hash, "json");
        let record = match fs::read(&path) {
            Ok(record) => Some(record),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        remove_if_there(&path)?;
        Ok(Aside {
            hash,
            record,
            _guard: guard,
        })
    }

    /// Serves it again, as before.
    pub fn put_back(&self, aside: Aside) -> Result<(), StoreError> {
        if let Some(record) = &aside.record {
            write_atomic(&self.path("blobs", aside.hash, "json"), record)?;
        }
        Ok(())
    }

    /// Drops what the store keeps of it, a private copy included. A file of
    /// the volume is not touched.
    pub fn drop_aside(&self, aside: Aside) -> Result<(), StoreError> {
        for file in [
            self.path("blobs", aside.hash, "obao"),
            self.path("data", aside.hash, ""),
            self.path("partial", aside.hash, "json"),
            self.path("partial", aside.hash, "data"),
            self.path("partial", aside.hash, "obao"),
        ] {
            remove_if_there(&file)?;
        }
        Ok(())
    }

    /// Whether an interrupted download of this file can go on from here.
    pub fn is_started(&self, hash: Hash) -> bool {
        ["data", "obao", "json"]
            .iter()
            .all(|extension| self.path("partial", hash, extension).exists())
    }

    /// Deletes every file of the store that is not of one of these contents,
    /// and what an interrupted write left. Only for a store that holds
    /// nothing but copies, when nothing uses it yet. Returns how many
    /// contents went.
    pub fn keep_only(&self, kept: &HashSet<Hash>) -> Result<usize, StoreError> {
        let mut gone = HashSet::new();
        for dir in ["blobs", "data", "partial"] {
            for entry in fs::read_dir(self.root.join(dir))? {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                let (stem, extension) = name.split_once('.').unwrap_or((&name, ""));
                let hash = stem.parse::<Hash>().ok();
                let whole = matches!(extension, "" | "json" | "obao" | "data");
                if whole && hash.is_some_and(|hash| kept.contains(&hash)) {
                    continue;
                }
                remove_if_there(&entry.path())?;
                gone.extend(hash.filter(|hash| !kept.contains(hash)));
            }
        }
        Ok(gone.len())
    }

    /// Forget the index entry after a verification failure, even if the
    /// damaged file still matches its recorded length and modification time.
    /// The original file may belong to a user and must never be removed.
    pub(crate) fn invalidate(&self, hash: Hash) -> Result<(), StoreError> {
        let _guard = Busy::take(&self.busy, hash)?;
        Ok(remove_if_there(&self.path("blobs", hash, "json"))?)
    }

    /// A complete file opened for sending, with its outboard.
    pub(crate) fn open_blob(
        &self,
        hash: Hash,
    ) -> Result<Option<(Entry, FileSlice, PreOrderOutboard<FileSlice>)>, StoreError> {
        let Some((entry, data)) = self.open_entry(hash)? else {
            return Ok(None);
        };
        let outboard = File::open(self.path("blobs", hash, "obao"))?;
        let outboard = PreOrderOutboard {
            root: hash.into(),
            tree: BaoTree::new(entry.size, BLOCK_SIZE),
            data: FileSlice(outboard),
        };
        Ok(Some((entry, FileSlice(data), outboard)))
    }

    /// What is still missing of this file here, in chunks of 1 KiB.
    pub fn missing(&self, hash: Hash, size: u64) -> Result<ChunkRanges, StoreError> {
        if self.entry(hash)?.is_some_and(|entry| entry.size == size) {
            return Ok(ChunkRanges::empty());
        }
        let verified = self.read_progress(hash, size)?;
        Ok(whole(size) - verified)
    }

    fn read_progress(&self, hash: Hash, size: u64) -> Result<ChunkRanges, StoreError> {
        let progress: Progress = match fs::read(self.path("partial", hash, "json")) {
            Ok(json) => serde_json::from_slice(&json)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(ChunkRanges::empty())
            }
            Err(error) => return Err(error.into()),
        };
        if progress.size != size {
            return Ok(ChunkRanges::empty());
        }
        Ok(from_boundaries(&progress.verified) & whole(size))
    }

    /// Starts or resumes the download of a file.
    pub(crate) fn begin(&self, hash: Hash, size: u64) -> Result<Partial, StoreError> {
        let guard = Busy::take(&self.busy, hash)?;
        // Progress without its files (deleted by hand) means starting over.
        let files = ["data", "obao"].map(|extension| self.path("partial", hash, extension));
        let verified = if files.iter().all(|file| file.exists()) {
            self.read_progress(hash, size)?
        } else {
            ChunkRanges::empty()
        };
        let fresh = verified.is_empty();
        let open = |path: PathBuf| {
            OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(fresh)
                .open(path)
        };
        let [data, outboard] = files;
        let data = open(data)?;
        let outboard = open(outboard)?;
        Ok(Partial {
            root: self.root.clone(),
            hash,
            size,
            data: FileSlice(data),
            outboard: PreOrderOutboard {
                root: hash.into(),
                tree: BaoTree::new(size, BLOCK_SIZE),
                data: FileSlice(outboard),
            },
            verified,
            unsaved: 0,
            _guard: guard,
        })
    }
}

/// A download in progress. Only verified data is written to it.
pub(crate) struct Partial {
    root: PathBuf,
    hash: Hash,
    size: u64,
    data: FileSlice,
    outboard: PreOrderOutboard<FileSlice>,
    verified: ChunkRanges,
    unsaved: u64,
    _guard: Busy,
}

impl Partial {
    pub(crate) fn tree(&self) -> BaoTree {
        self.outboard.tree
    }

    pub(crate) fn missing(&self) -> ChunkRanges {
        whole(self.size) - &self.verified
    }

    pub(crate) async fn parent(
        &mut self,
        node: TreeNode,
        pair: &(blake3::Hash, blake3::Hash),
    ) -> io::Result<()> {
        use bao_tree::io::fsm::OutboardMut;
        self.outboard.save(node, pair).await
    }

    /// Writes a verified piece of the file.
    pub(crate) async fn leaf(&mut self, offset: u64, data: Bytes) -> Result<(), StoreError> {
        let end = offset + data.len() as u64;
        self.data.write_bytes_at(offset, data).await?;
        self.verified |= ChunkRanges::from(ChunkNum(offset / 1024)..ChunkNum::chunks(end));
        self.unsaved += end - offset;
        if self.unsaved >= SAVE_EVERY {
            self.save().await?;
        }
        Ok(())
    }

    /// Makes what was received so far survive a cut: the data reaches the
    /// disk before the record that says it is there.
    pub(crate) async fn save(&mut self) -> Result<(), StoreError> {
        use bao_tree::io::fsm::OutboardMut;
        self.data.sync().await?;
        self.outboard.sync().await?;
        let progress = Progress {
            size: self.size,
            verified: boundaries(&self.verified),
        };
        write_atomic(
            &self.file("partial", "json"),
            &serde_json::to_vec(&progress)?,
        )?;
        self.unsaved = 0;
        Ok(())
    }

    fn file(&self, dir: &str, extension: &str) -> PathBuf {
        let mut name = self.hash.to_string();
        if !extension.is_empty() {
            name.push('.');
            name.push_str(extension);
        }
        self.root.join(dir).join(name)
    }

    /// Moves the complete file into the store.
    pub(crate) async fn finish(mut self) -> Result<Entry, StoreError> {
        if !self.missing().is_empty() {
            return Err(StoreError::Mismatch);
        }
        // Nothing was received for an empty file: only the hash can tell.
        if self.size == 0 && self.hash != Hash::of(&[]) {
            return Err(StoreError::Mismatch);
        }
        self.save().await?;
        let path = self.file("data", "");
        fs::rename(self.file("partial", "data"), &path)?;
        fs::rename(self.file("partial", "obao"), self.file("blobs", "obao"))?;
        let record = Record {
            size: self.size,
            path: path.clone(),
            modified: fs::metadata(&path)?.modified().ok(),
            // Every group was compared as it came.
            checked: now(),
            ..Record::default()
        };
        write_atomic(&self.file("blobs", "json"), &serde_json::to_vec(&record)?)?;
        fs::remove_file(self.file("partial", "json"))?;
        Ok(Entry {
            hash: self.hash,
            size: self.size,
            path,
        })
    }
}

/// A content that the store stopped serving, see [`Store::set_aside`].
/// Nothing downloads or records it meanwhile.
pub struct Aside {
    hash: Hash,
    record: Option<Vec<u8>>,
    _guard: Busy,
}

/// Marks a file as being downloaded until dropped.
pub(crate) struct Busy {
    set: Arc<Mutex<HashSet<Hash>>>,
    hash: Hash,
}

impl Busy {
    pub(crate) fn take(set: &Arc<Mutex<HashSet<Hash>>>, hash: Hash) -> Result<Self, StoreError> {
        let mut busy = set.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !busy.insert(hash) {
            return Err(StoreError::Busy);
        }
        Ok(Self {
            set: set.clone(),
            hash,
        })
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        let mut busy = self
            .set
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        busy.remove(&self.hash);
    }
}

/// Every chunk of a file of this size.
fn whole(size: u64) -> ChunkRanges {
    ChunkRanges::from(ChunkNum(0)..ChunkNum::chunks(size))
}

pub(crate) fn boundaries(ranges: &ChunkRanges) -> Vec<u64> {
    ranges.boundaries().iter().map(|chunk| chunk.0).collect()
}

/// Ranges from their boundaries. Anything out of order is dropped rather
/// than trusted: the result is always a valid set.
pub(crate) fn from_boundaries(boundaries: &[u64]) -> ChunkRanges {
    let mut ranges = ChunkRanges::empty();
    for pair in boundaries.chunks(2) {
        match *pair {
            [start, end] if start < end => {
                ranges |= ChunkRanges::from(ChunkNum(start)..ChunkNum(end));
            }
            [start] => ranges |= ChunkRanges::from(ChunkNum(start)..),
            _ => {}
        }
    }
    ranges
}

pub(crate) async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, StoreError> + Send + 'static,
) -> Result<T, StoreError> {
    match tokio::task::spawn_blocking(job).await {
        Ok(result) => result,
        Err(error) => Err(io::Error::other(error).into()),
    }
}

/// Hashes a file and writes its outboard. Fails if the file changes on the
/// way, since the hash would then describe neither version. `again` opens
/// the same path once more, to see what it leads to at the end.
pub(crate) fn hash_file(
    file: Stoppable,
    again: impl FnOnce() -> io::Result<File>,
    outboard: &Path,
) -> Result<(Hash, u64, Option<SystemTime>), StoreError> {
    let before = file.file.metadata()?;
    let size = before.len();
    let tree = BaoTree::new(size, BLOCK_SIZE);
    let mut target = PreOrderOutboard {
        root: blake3::hash(&[]),
        tree,
        data: File::create(outboard)?,
    };
    let reader = BufReader::with_capacity(HASH_BUFFER, file);
    let hash = bao_tree::io::sync::outboard(reader, tree, &mut target)?;
    target.data.sync_all()?;
    let after = again()?.metadata()?;
    if after.len() != size || after.modified().ok() != before.modified().ok() {
        return Err(StoreError::Changed);
    }
    Ok((hash.into(), size, before.modified().ok()))
}

fn now() -> Option<i64> {
    let elapsed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    i64::try_from(elapsed.ok()?.as_secs()).ok()
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension(format!("tmp-{}", unique()));
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, path).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

/// A name no other write of this process uses at the same time.
fn unique() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_imported_file_is_known_by_its_hash() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("store")).unwrap();
        let path = dir.path().join("logo.png");
        let content = vec![7; 100_000];
        fs::write(&path, &content).unwrap();

        let entry = store.import(&path).await.unwrap();
        assert_eq!(entry.hash, Hash::of(&content));
        assert_eq!(entry.size, 100_000);
        assert_eq!(store.entry(entry.hash).unwrap(), Some(entry.clone()));
        assert!(store.missing(entry.hash, 100_000).unwrap().is_empty());
        // The outboard keeps one pair of hashes per group of 16 KiB.
        let outboard = fs::metadata(store.path("blobs", entry.hash, "obao")).unwrap();
        assert_eq!(
            outboard.len(),
            BaoTree::new(100_000, BLOCK_SIZE).outboard_size()
        );
    }

    #[tokio::test]
    async fn a_file_changed_after_its_import_no_longer_counts() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("store")).unwrap();
        let path = dir.path().join("music.wav");
        fs::write(&path, b"first version").unwrap();
        let entry = store.import(&path).await.unwrap();

        fs::write(&path, b"second version, longer").unwrap();
        assert_eq!(store.entry(entry.hash).unwrap(), None);
        fs::remove_file(&path).unwrap();
        assert_eq!(store.entry(entry.hash).unwrap(), None);
    }

    /// A store that opens its places under `<dir>/volume`, and one file
    /// there.
    fn in_place(content: &[u8]) -> (tempfile::TempDir, Store, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let volume = dir.path().join("volume");
        fs::create_dir(&volume).unwrap();
        let file = volume.join("a.wav");
        fs::write(&file, content).unwrap();
        let opener: Opener = Arc::new(move |place| File::open(volume.join(place)));
        let store = Store::open_in_place(dir.path().join("store"), opener).unwrap();
        (dir, store, file)
    }

    /// The store's own copy of this content, as a download leaves it.
    async fn held(store: &Store, content: &[u8]) -> PathBuf {
        let hash = Hash::of(content);
        let path = store.path("data", hash, "");
        fs::write(&path, content).unwrap();
        store.import(&path).await.unwrap();
        assert_eq!(store.holding(hash).unwrap(), Holding::Copy);
        path
    }

    #[tokio::test]
    async fn the_copy_goes_once_the_file_is_checked_and_not_before() {
        let content = vec![3; 50_000];
        let hash = Hash::of(&content);
        let (_dir, store, file) = in_place(&content);
        let copy = held(&store, &content).await;
        let cut = store.path("partial", hash, "data");
        fs::write(&cut, b"cut").unwrap();

        let checked = store.check_in_place("a.wav", hash, 50_000).await.unwrap();
        assert!(copy.exists(), "checked is not adopted");
        let entry = store.adopt(checked.unwrap()).unwrap();
        assert_eq!(entry.path, Path::new("a.wav"));
        assert_eq!(store.entry(hash).unwrap(), Some(entry));
        assert_eq!(store.holding(hash).unwrap(), Holding::InPlace);
        assert!(!copy.exists() && !cut.exists());

        fs::write(&file, b"changed").unwrap();
        assert_eq!(store.holding(hash).unwrap(), Holding::Missing);
        assert!(store.forget(hash).unwrap());
        assert_eq!(fs::read_dir(store.root.join("blobs")).unwrap().count(), 0);
        assert_eq!(fs::read(&file).unwrap(), b"changed");
    }

    #[tokio::test]
    async fn a_file_with_another_content_leaves_the_copy_alone() {
        let content = b"published";
        let hash = Hash::of(content);
        let (_dir, store, file) = in_place(b"damaged!!");
        let copy = held(&store, content).await;
        assert!(store
            .check_in_place("a.wav", hash, 9)
            .await
            .unwrap()
            .is_none());
        assert!(store
            .check_in_place("a.wav", hash, 8)
            .await
            .unwrap()
            .is_none());
        assert!(store.check_in_place("b.wav", hash, 9).await.is_err());

        // Right when it was read, replaced before it was adopted.
        fs::write(&file, content).unwrap();
        let checked = store.check_in_place("a.wav", hash, 9).await.unwrap();
        fs::write(&file, b"something else").unwrap();
        let result = store.adopt(checked.unwrap());
        assert!(matches!(result, Err(StoreError::Changed)));
        assert_eq!(store.holding(hash).unwrap(), Holding::Copy);
        assert_eq!(fs::read(copy).unwrap(), content);
        // Nothing but the record and outboard of the copy.
        assert_eq!(fs::read_dir(store.root.join("blobs")).unwrap().count(), 2);
    }

    #[tokio::test]
    async fn a_content_about_to_be_replaced_can_be_kept() {
        let content = vec![9; 40_000];
        let hash = Hash::of(&content);
        let (_dir, store, file) = in_place(&content);
        let checked = store.check_in_place("a.wav", hash, 40_000).await.unwrap();
        store.adopt(checked.unwrap()).unwrap();
        store.keep_copy(hash).await.unwrap();
        fs::write(&file, b"next revision").unwrap();
        assert_eq!(store.holding(hash).unwrap(), Holding::Copy);
        let kept = store.entry(hash).unwrap().unwrap();
        assert_eq!(fs::read(kept.path).unwrap(), content);
        // Still true content: not forgotten.
        assert!(!store.forget(hash).unwrap());
        assert_eq!(store.holding(hash).unwrap(), Holding::Copy);
    }

    #[tokio::test]
    async fn a_content_set_aside_comes_back_or_goes_with_its_copy() {
        let content = vec![5; 40_000];
        let hash = Hash::of(&content);
        let (_dir, store, file) = in_place(&content);
        let checked = store.check_in_place("a.wav", hash, 40_000).await.unwrap();
        store.adopt(checked.unwrap()).unwrap();
        let aside = store.set_aside(hash).unwrap();
        assert_eq!(store.holding(hash).unwrap(), Holding::Missing);
        assert!(matches!(store.set_aside(hash), Err(StoreError::Busy)));
        store.put_back(aside).unwrap();
        assert_eq!(store.holding(hash).unwrap(), Holding::InPlace);

        // Cut in between: the file is there, and no longer served.
        drop(store.set_aside(hash).unwrap());
        assert_eq!(store.holding(hash).unwrap(), Holding::Missing);

        let copy = held(&store, &content).await;
        let aside = store.set_aside(hash).unwrap();
        assert!(copy.exists(), "nothing goes before the server agrees");
        store.drop_aside(aside).unwrap();
        assert!(!copy.exists());
        assert_eq!(fs::read_dir(store.root.join("blobs")).unwrap().count(), 0);
        assert_eq!(fs::read(&file).unwrap(), content);
    }

    #[tokio::test]
    async fn only_the_contents_to_keep_stay() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("store")).unwrap();
        held(&store, b"kept").await;
        held(&store, b"gone").await;
        let (kept, gone) = (Hash::of(b"kept"), Hash::of(b"gone"));
        let started = Hash::of(b"started");
        let mut partial = store.begin(started, 7).unwrap();
        partial.save().await.unwrap();
        drop(partial);
        assert!(store.is_started(started) && !store.is_started(kept));
        for stray in ["blobs/note.txt", "blobs/.import-1-2"] {
            fs::write(store.root.join(stray), b"x").unwrap();
        }
        fs::write(store.path("blobs", kept, "tmp-4"), b"x").unwrap();

        assert_eq!(store.keep_only(&HashSet::from([kept, started])).unwrap(), 1);
        assert!(store.entry(kept).unwrap().is_some());
        assert!(store.entry(gone).unwrap().is_none());
        assert!(store.is_started(started));
        let left = |place: &str| fs::read_dir(store.root.join(place)).unwrap().count();
        assert_eq!((left("blobs"), left("data"), left("partial")), (2, 1, 3));
        assert_eq!(store.keep_only(&HashSet::new()).unwrap(), 2);
        assert_eq!((left("blobs"), left("data"), left("partial")), (0, 0, 0));
    }

    #[test]
    fn a_read_nobody_waits_for_ends() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rush.mov");
        fs::write(&path, vec![1; 100_000]).unwrap();
        let stop = StopOnDrop::default();
        let reader = stop.reader(File::open(&path).unwrap());
        drop(stop);
        let result = hash_file(reader, || File::open(&path), &dir.path().join("obao"));
        assert!(matches!(result, Err(StoreError::Io(_))));
    }

    #[tokio::test]
    async fn an_agent_from_before_takes_a_file_in_place_for_missing() {
        let (_dir, store, _) = in_place(b"x");
        let hash = Hash::of(b"x");
        let checked = store.check_in_place("a.wav", hash, 1).await.unwrap();
        store.adopt(checked.unwrap()).unwrap();
        #[derive(Deserialize)]
        struct Before {
            path: PathBuf,
        }
        let json = fs::read(store.path("blobs", hash, "json")).unwrap();
        let record: Before = serde_json::from_slice(&json).unwrap();
        let error = fs::metadata(record.path).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[tokio::test]
    async fn an_unknown_file_is_missing_whole() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let missing = store.missing(Hash::of(b"x"), 3000).unwrap();
        assert_eq!(boundaries(&missing), vec![0, 3]);
    }

    #[test]
    fn a_file_is_downloaded_once_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let hash = Hash::of(b"x");
        let first = store.begin(hash, 1).unwrap();
        assert!(matches!(store.begin(hash, 1), Err(StoreError::Busy)));
        drop(first);
        assert!(store.begin(hash, 1).is_ok());
    }

    #[test]
    fn boundaries_from_the_network_always_make_a_valid_set() {
        assert_eq!(boundaries(&from_boundaries(&[0, 4, 8])), vec![0, 4, 8]);
        assert_eq!(boundaries(&from_boundaries(&[4, 2, 6, 9])), vec![6, 9]);
        assert_eq!(
            boundaries(&from_boundaries(&[6, 9, 0, 2])),
            vec![0, 2, 6, 9]
        );
        assert!(from_boundaries(&[]).is_empty());
    }
}
