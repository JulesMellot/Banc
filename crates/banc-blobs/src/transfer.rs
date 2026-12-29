//! Verified transfer of a file between two machines.
//!
//! The receiver opens a stream with [`ALPN`] and sends a [`Request`]: the
//! hash, the size, and the ranges it still lacks. The sender answers with an
//! [`Answer`] frame, then the requested ranges in BLAKE3 verified streaming
//! order: each group of 16 KiB arrives with the hashes that tie it to the
//! file's hash, and is checked before it is written. Nothing the other
//! machine sends is trusted.
//!
//! The functions work on any tokio stream; the agent and the server give
//! them the two halves of an iroh stream.

use std::ops::Range;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use banc_proto::control::{read_frame, write_frame, FrameError};
use bao_tree::io::fsm::{encode_ranges_validated, ResponseDecoder, ResponseDecoderNext};
use bao_tree::io::{BaoContentItem, DecodeError, EncodeError, Leaf, Parent};
use bao_tree::{BaoTree, ChunkNum, ChunkRanges};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::Mutex as AsyncMutex;

use crate::io::{OwnedReader, StreamReader, StreamWriter};
use crate::shares::{Shares, SourceId};
use crate::store::{boundaries, from_boundaries, Partial};
use crate::{Entry, Hash, Store, StoreError, BLOCK_SIZE};

/// iroh protocol identifier of file transfers.
pub const ALPN: &[u8] = b"banc/blobs/1";

/// Most range boundaries in one request. A download whose missing ranges
/// are more scattered asks for everything from the first gap on.
pub const MAX_BOUNDARIES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub hash: Hash,
    /// The size the receiver expects. The hash covers it: a wrong size fails
    /// verification at the first piece.
    pub size: u64,
    /// Boundaries of the wanted ranges, in chunks of 1 KiB. An odd count
    /// leaves the last range open to the end.
    pub ranges: Vec<u64>,
    #[serde(flatten)]
    pub turn: Turn,
}

/// What a sender whose line is shared lets go first. Only a wish: older
/// machines neither say it nor read it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    /// Someone waits for this file and it is small, a proxy for instance.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first: bool,
    /// The receiver is a depot: the others take the file from there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub depot: bool,
}

impl Request {
    /// Whether it only asks for the end of a file, as [`prove`] does. A file
    /// of a single group is asked whole either way.
    pub fn is_proof(&self) -> bool {
        last_group(self.size).is_some_and(|(start, end)| start > 0 && self.ranges == [start, end])
    }

    /// Whether answering costs next to nothing: a proof, or a file of a
    /// single group, for which a proof is the whole file.
    pub fn is_light(&self) -> bool {
        last_group(self.size).is_none_or(|(start, end)| self.ranges == [start, end])
    }
}

/// The chunks of the last group of a file. An empty file has none.
fn last_group(size: u64) -> Option<(u64, u64)> {
    let chunks = size.div_ceil(1024);
    let group = BLOCK_SIZE.bytes() as u64 / 1024;
    Some((chunks.checked_sub(1)? / group * group, chunks))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    /// The ranges follow.
    Found,
    NotFound,
    /// It sends nothing for now, and says nothing about the file: a person
    /// needs this machine. An older receiver does not know this answer, and
    /// takes it for a network failure.
    Busy,
}

#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("connection: {0}")]
    Frame(#[from] FrameError),
    #[error("connection: {0}")]
    Io(#[from] std::io::Error),
    #[error("the other machine does not have this file")]
    NotFound,
    #[error("the other machine sends nothing for now")]
    Busy,
    #[error("the other machine sent data that does not match the hash")]
    Corrupt,
    #[error("the connection ended before the file was complete")]
    Incomplete,
    #[error("malformed request")]
    BadRequest,
    /// The copy here no longer matches its hash: it has to be checked, and
    /// fetched again from elsewhere.
    #[error("the local copy of {0} does not match its hash")]
    LocalCorrupt(Hash),
}

/// How a request was answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Served {
    /// The stream closed without a request.
    Nothing,
    Sent {
        hash: Hash,
    },
    NotFound {
        hash: Hash,
    },
}

/// Answers one request read from `recv`.
pub async fn serve<R, W>(store: &Store, recv: &mut R, send: &mut W) -> Result<Served, TransferError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let Some(request) = read_frame::<_, Request>(recv).await? else {
        return Ok(Served::Nothing);
    };
    serve_request(store, request, send).await
}

/// Tells the other machine to ask elsewhere, or later.
pub async fn refuse_for_now<W: AsyncWrite + Unpin>(send: &mut W) -> Result<(), TransferError> {
    write_frame(send, &Answer::Busy).await?;
    Ok(send.shutdown().await?)
}

/// Allows the caller to check access to the precise hash requested before
/// the first disk access. The caller must pass the same request it checked.
pub async fn serve_request<W: AsyncWrite + Unpin>(
    store: &Store,
    request: Request,
    send: &mut W,
) -> Result<Served, TransferError> {
    let chunks = request.size.div_ceil(1024);
    if request.ranges.is_empty()
        || request.ranges.len() > MAX_BOUNDARIES
        || request.ranges.windows(2).any(|pair| pair[0] >= pair[1])
        || request
            .ranges
            .chunks(2)
            .any(|pair| pair[0] >= chunks || pair.get(1).is_some_and(|end| *end > chunks))
    {
        return Err(TransferError::BadRequest);
    }
    let hash = request.hash;
    let blob = store
        .open_blob(hash)?
        .filter(|(entry, _, _)| entry.size == request.size);
    let Some((_, data, outboard)) = blob else {
        write_frame(send, &Answer::NotFound).await?;
        send.shutdown().await?;
        return Ok(Served::NotFound { hash });
    };
    write_frame(send, &Answer::Found).await?;
    let ranges = from_boundaries(&request.ranges);
    // Each piece is checked against the outboard before it leaves: a file
    // damaged on this disk is reported here, not spread.
    let sent = encode_ranges_validated(data, outboard, &ranges, StreamWriter(send))
        .await
        .map_err(|error| match error {
            EncodeError::ParentHashMismatch(_)
            | EncodeError::LeafHashMismatch(_)
            | EncodeError::SizeMismatch => TransferError::LocalCorrupt(hash),
            EncodeError::Io(error) => TransferError::Io(error),
            other => TransferError::Io(std::io::Error::other(other.to_string())),
        });
    if matches!(sent, Err(TransferError::LocalCorrupt(_))) {
        // Invalidate before any further await. A disconnected peer may
        // cancel this task while it is closing its stream.
        store.invalidate(hash)?;
    }
    // Closed in every case, so that the receiver stops waiting.
    let closed = send.shutdown().await;
    sent?;
    closed?;
    Ok(Served::Sent { hash })
}

/// Fetches a file into the store, or what is missing of it. What arrives
/// verified is kept even if the transfer fails, and a later call asks only
/// for the rest.
pub async fn download<R, W>(
    store: &Store,
    hash: Hash,
    size: u64,
    send: &mut W,
    recv: &mut R,
) -> Result<Entry, TransferError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    download_inner(store, hash, size, send, recv, true).await
}

/// Also used by the local service, which must keep its write half open
/// for the server's acknowledgement after receiving the last byte.
pub async fn receive_upload<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    store: &Store,
    hash: Hash,
    size: u64,
    send: &mut W,
    recv: &mut R,
) -> Result<Entry, TransferError> {
    download_inner(store, hash, size, send, recv, false).await
}

async fn download_inner<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
    store: &Store,
    hash: Hash,
    size: u64,
    send: &mut W,
    recv: &mut R,
    finish_request: bool,
) -> Result<Entry, TransferError> {
    if let Some(entry) = store.entry(hash)?.filter(|entry| entry.size == size) {
        return Ok(entry);
    }
    let mut partial = store.begin(hash, size)?;
    let missing = partial.missing();
    if missing.is_empty() {
        if finish_request {
            send.shutdown().await?;
        }
    } else {
        let request = Request {
            hash,
            size,
            ranges: request_ranges(&missing),
            turn: Turn::default(),
        };
        write_frame(send, &request).await?;
        if finish_request {
            send.shutdown().await?;
        }
        match read_frame::<_, Answer>(recv).await? {
            Some(Answer::Found) => {}
            Some(Answer::NotFound) => return Err(TransferError::NotFound),
            Some(Answer::Busy) => return Err(TransferError::Busy),
            None => return Err(TransferError::Incomplete),
        }
        let wanted = from_boundaries(&request.ranges);
        let received = receive(&mut partial, hash, wanted, recv).await;
        partial.save().await?;
        received?;
        if !partial.missing().is_empty() {
            return Err(TransferError::Incomplete);
        }
    }
    Ok(partial.finish().await?)
}

/// The download of one file from several machines at once.
///
/// [`Shares`] says who fetches what. Everything verified goes to the same
/// partial file, under one lock: it is saved and resumed like that of
/// [`download`].
pub struct Download {
    hash: Hash,
    size: u64,
    turn: Turn,
    partial: AsyncMutex<Partial>,
    shares: Mutex<Shares>,
}

/// Gives back what a source did not send, however its request ends.
struct Held<'a>(&'a Download, SourceId);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.shares().release(self.1, Instant::now());
    }
}

impl Download {
    pub fn begin(store: &Store, hash: Hash, size: u64) -> Result<Self, TransferError> {
        let partial = store.begin(hash, size)?;
        Ok(Self {
            hash,
            size,
            turn: Turn::default(),
            shares: Mutex::new(Shares::new(partial.missing())),
            partial: AsyncMutex::new(partial),
        })
    }

    pub fn with_turn(self, turn: Turn) -> Self {
        Self { turn, ..self }
    }

    pub fn shares(&self) -> MutexGuard<'_, Shares> {
        self.shares
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Asks one machine for what [`Shares::claim`] just gave it, over a new
    /// stream. Returns once it holds nothing more: the end of its range may
    /// have gone to another machine, and the stream then has to be dropped
    /// before its end. Can be cancelled at any time.
    pub async fn receive<R, W>(
        &self,
        source: SourceId,
        ranges: &ChunkRanges,
        send: &mut W,
        recv: &mut R,
    ) -> Result<(), TransferError>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let _held = Held(self, source);
        let result = self.receive_inner(source, ranges, send, recv).await;
        if result.is_err() {
            self.partial.lock().await.save().await?;
        }
        result
    }

    async fn receive_inner<R, W>(
        &self,
        source: SourceId,
        ranges: &ChunkRanges,
        send: &mut W,
        recv: &mut R,
    ) -> Result<(), TransferError>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let request = Request {
            hash: self.hash,
            size: self.size,
            ranges: boundaries(ranges),
            turn: self.turn,
        };
        write_frame(send, &request).await?;
        send.shutdown().await?;
        match read_frame::<_, Answer>(recv).await? {
            Some(Answer::Found) => {}
            Some(Answer::NotFound) => return Err(TransferError::NotFound),
            Some(Answer::Busy) => return Err(TransferError::Busy),
            None => return Err(TransferError::Incomplete),
        }
        let tree = BaoTree::new(self.size, BLOCK_SIZE);
        let mut decoder =
            ResponseDecoder::new(self.hash.into(), ranges.clone(), tree, StreamReader(recv));
        while !self.shares().is_empty_handed(source) {
            let (next, item) = match decoder.next().await {
                ResponseDecoderNext::Done(_) => return Err(TransferError::Incomplete),
                ResponseDecoderNext::More(more) => more,
            };
            decoder = next;
            let item = item.map_err(decode_error)?;
            let mut partial = self.partial.lock().await;
            match item {
                BaoContentItem::Parent(Parent { node, pair }) => {
                    partial.parent(node, &pair).await.map_err(StoreError::Io)?;
                }
                BaoContentItem::Leaf(Leaf { offset, data }) => {
                    let end = offset + data.len() as u64;
                    let group = ChunkRanges::from(ChunkNum(offset / 1024)..ChunkNum::chunks(end));
                    if self.shares().take(source, &group, Instant::now()) {
                        partial.leaf(offset, data).await?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Keeps what arrived for a later attempt.
    pub async fn save(&self) -> Result<(), TransferError> {
        Ok(self.partial.lock().await.save().await?)
    }

    /// Moves the complete file into the store.
    pub async fn finish(self) -> Result<Entry, TransferError> {
        Ok(self.partial.into_inner().finish().await?)
    }
}

/// Part of a file read from another machine, without a store: nothing is
/// written, and each group is checked before it is given.
pub struct Reading<R> {
    /// `None` once everything arrived, or something failed.
    decoder: Option<ResponseDecoder<OwnedReader<R>>>,
}

impl<R: AsyncRead + Unpin> Reading<R> {
    /// Asks for the groups of 16 KiB that hold these bytes, over a new
    /// stream. An empty range, or one outside of the file, is refused.
    pub async fn begin<W: AsyncWrite + Unpin>(
        hash: Hash,
        size: u64,
        bytes: Range<u64>,
        send: &mut W,
        mut recv: R,
    ) -> Result<Self, TransferError> {
        if bytes.start >= bytes.end || bytes.end > size {
            return Err(TransferError::BadRequest);
        }
        let group = BLOCK_SIZE.bytes() as u64 / 1024;
        let first = bytes.start / 1024 / group * group;
        let last = bytes.end.div_ceil(1024).next_multiple_of(group);
        let request = Request {
            hash,
            size,
            ranges: vec![first, last.min(size.div_ceil(1024))],
            turn: Turn::default(),
        };
        write_frame(send, &request).await?;
        send.shutdown().await?;
        match read_frame::<_, Answer>(&mut recv).await? {
            Some(Answer::Found) => {}
            Some(Answer::NotFound) => return Err(TransferError::NotFound),
            Some(Answer::Busy) => return Err(TransferError::Busy),
            None => return Err(TransferError::Incomplete),
        }
        let wanted = from_boundaries(&request.ranges);
        let tree = BaoTree::new(size, BLOCK_SIZE);
        let reader = OwnedReader(recv);
        Ok(Self {
            decoder: Some(ResponseDecoder::new(hash.into(), wanted, tree, reader)),
        })
    }

    /// The next verified group and its place in the file, in order. `None`
    /// after the last one.
    pub async fn next(&mut self) -> Result<Option<(u64, Bytes)>, TransferError> {
        while let Some(decoder) = self.decoder.take() {
            let ResponseDecoderNext::More((next, item)) = decoder.next().await else {
                break;
            };
            let item = item.map_err(decode_error)?;
            self.decoder = Some(next);
            if let BaoContentItem::Leaf(leaf) = item {
                return Ok(Some((leaf.offset, leaf.data)));
            }
        }
        Ok(None)
    }
}

/// Has the other machine prove that it holds a file, without fetching it.
///
/// Asks for the last group of 16 KiB. It arrives with the hashes that tie it
/// to the hash and to the size of the whole file: a machine that lost the
/// file, or has another one, cannot answer. This does not read the rest of
/// the file on the other machine's disk.
///
/// An empty file proves nothing: `size` must not be 0.
pub async fn prove<R, W>(
    hash: Hash,
    size: u64,
    send: &mut W,
    recv: &mut R,
) -> Result<(), TransferError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let (last, _) = last_group(size).ok_or(TransferError::BadRequest)?;
    let mut reading = Reading::begin(hash, size, last * 1024..size, send, recv).await?;
    let mut proven = false;
    while let Some((offset, data)) = reading.next().await? {
        proven |= !data.is_empty() && offset + data.len() as u64 == size;
    }
    if proven {
        Ok(())
    } else {
        Err(TransferError::Incomplete)
    }
}

/// The boundaries to ask for. Scattered gaps (a source that kept failing
/// in places) are merged into one range rather than a huge request.
fn request_ranges(missing: &ChunkRanges) -> Vec<u64> {
    let all = boundaries(missing);
    if all.len() <= MAX_BOUNDARIES {
        return all;
    }
    all.first().map(|first| vec![*first]).unwrap_or_default()
}

async fn receive<R>(
    partial: &mut Partial,
    hash: Hash,
    wanted: ChunkRanges,
    recv: &mut R,
) -> Result<(), TransferError>
where
    R: AsyncRead + Unpin,
{
    let mut decoder = ResponseDecoder::new(hash.into(), wanted, partial.tree(), StreamReader(recv));
    loop {
        let (next, item) = match decoder.next().await {
            ResponseDecoderNext::Done(_) => return Ok(()),
            ResponseDecoderNext::More(more) => more,
        };
        decoder = next;
        match item.map_err(decode_error)? {
            BaoContentItem::Parent(Parent { node, pair }) => partial.parent(node, &pair).await?,
            BaoContentItem::Leaf(Leaf { offset, data }) => partial.leaf(offset, data).await?,
        }
    }
}

fn decode_error(error: DecodeError) -> TransferError {
    match error {
        DecodeError::ParentHashMismatch(_) | DecodeError::LeafHashMismatch(_) => {
            TransferError::Corrupt
        }
        DecodeError::ParentNotFound(_) | DecodeError::LeafNotFound(_) => TransferError::Incomplete,
        DecodeError::Io(error) => TransferError::Io(error),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use bao_tree::ChunkNum;

    use super::*;
    use crate::shares::Reach;

    /// The chunk that holds byte `offset`.
    fn chunk_of(offset: u64) -> ChunkNum {
        ChunkNum(offset / 1024)
    }

    /// Content that differs from one 16 KiB group to the next.
    fn content(size: usize) -> Vec<u8> {
        (0..size).map(|i| (i * 31 + i / 997) as u8).collect()
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        sender: Store,
        receiver: Store,
        source: std::path::PathBuf,
    }

    async fn fixture(data: &[u8]) -> (Fixture, Entry) {
        let dir = tempfile::tempdir().unwrap();
        let sender = Store::open(dir.path().join("sender")).unwrap();
        let receiver = Store::open(dir.path().join("receiver")).unwrap();
        let source = dir.path().join("A001.braw");
        fs::write(&source, data).unwrap();
        let entry = sender.import(&source).await.unwrap();
        let fixture = Fixture {
            _dir: dir,
            sender,
            receiver,
            source,
        };
        (fixture, entry)
    }

    /// One download from `sender` to `receiver` over an in-memory pipe.
    async fn transfer(
        sender: &Store,
        receiver: &Store,
        hash: Hash,
        size: u64,
    ) -> (Result<Entry, TransferError>, Result<Served, TransferError>) {
        let (mut here, mut there) = tokio::io::duplex(64 * 1024);
        let (mut here_recv, mut here_send) = tokio::io::split(&mut here);
        let (mut there_recv, mut there_send) = tokio::io::split(&mut there);
        tokio::join!(
            download(receiver, hash, size, &mut here_send, &mut here_recv),
            serve(sender, &mut there_recv, &mut there_send),
        )
    }

    /// What `sender` answers to `request`, as raw bytes.
    async fn answer(sender: &Store, request: &Request) -> Vec<u8> {
        let mut framed = Vec::new();
        write_frame(&mut framed, request).await.unwrap();
        let mut out = Vec::new();
        serve(sender, &mut framed.as_slice(), &mut out)
            .await
            .unwrap();
        out
    }

    fn request_all(entry: &Entry) -> Request {
        Request {
            hash: entry.hash,
            size: entry.size,
            ranges: vec![0],
            turn: Turn::default(),
        }
    }

    #[tokio::test]
    async fn a_file_arrives_whole_and_verified() {
        let data = content(1_000_000 + 123);
        let (f, entry) = fixture(&data).await;

        let (received, served) = transfer(&f.sender, &f.receiver, entry.hash, entry.size).await;
        let received = received.unwrap();
        assert_eq!(served.unwrap(), Served::Sent { hash: entry.hash });
        assert_eq!(received.hash, entry.hash);
        assert_eq!(fs::read(&received.path).unwrap(), data);
        assert_eq!(f.receiver.entry(entry.hash).unwrap(), Some(received));
        assert!(f
            .receiver
            .missing(entry.hash, entry.size)
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn the_receiver_serves_what_it_received() {
        let data = content(200_000);
        let (f, entry) = fixture(&data).await;
        transfer(&f.sender, &f.receiver, entry.hash, entry.size)
            .await
            .0
            .unwrap();

        let dir = tempfile::tempdir().unwrap();
        let third = Store::open(dir.path()).unwrap();
        let (received, _) = transfer(&f.receiver, &third, entry.hash, entry.size).await;
        assert_eq!(fs::read(received.unwrap().path).unwrap(), data);
    }

    #[tokio::test]
    async fn an_empty_file_is_checked_by_its_hash() {
        let (f, entry) = fixture(&[]).await;
        let (received, _) = transfer(&f.sender, &f.receiver, entry.hash, 0).await;
        assert_eq!(received.unwrap().size, 0);

        let dir = tempfile::tempdir().unwrap();
        let other = Store::open(dir.path()).unwrap();
        let mut sink = tokio::io::sink();
        let wrong = download(
            &other,
            Hash::of(b"x"),
            0,
            &mut sink,
            &mut tokio::io::empty(),
        )
        .await;
        assert!(matches!(
            wrong,
            Err(TransferError::Store(StoreError::Mismatch))
        ));
    }

    #[tokio::test]
    async fn a_cut_transfer_resumes_where_it_stopped() {
        let data = content(3 * 1024 * 1024 + 5);
        let (f, entry) = fixture(&data).await;
        let full = answer(&f.sender, &request_all(&entry)).await;

        // The connection drops at 40%.
        let cut = &full[..full.len() * 2 / 5];
        let mut sink = tokio::io::sink();
        let first = download(
            &f.receiver,
            entry.hash,
            entry.size,
            &mut sink,
            &mut &cut[..],
        )
        .await;
        assert!(matches!(first, Err(TransferError::Incomplete)));
        let missing = f.receiver.missing(entry.hash, entry.size).unwrap();
        let total = ChunkNum::chunks(entry.size).0;
        let left: u64 = boundaries(&missing).chunks(2).map(|r| r[1] - r[0]).sum();
        assert!(
            left > 0 && left < total * 7 / 10,
            "{left} of {total} chunks left"
        );

        // The second attempt asks only for the rest.
        let (received, _) = transfer(&f.sender, &f.receiver, entry.hash, entry.size).await;
        assert_eq!(fs::read(received.unwrap().path).unwrap(), data);
    }

    #[tokio::test]
    async fn corrupted_data_is_refused_and_not_kept() {
        let data = content(300_000);
        let (f, entry) = fixture(&data).await;
        let mut full = answer(&f.sender, &request_all(&entry)).await;
        // One byte changed near the end of the stream, inside the data.
        let at = full.len() - 1000;
        full[at] ^= 0xff;

        let mut sink = tokio::io::sink();
        let result = download(
            &f.receiver,
            entry.hash,
            entry.size,
            &mut sink,
            &mut full.as_slice(),
        )
        .await;
        assert!(matches!(result, Err(TransferError::Corrupt)));
        assert_eq!(f.receiver.entry(entry.hash).unwrap(), None);
        // Everything before the damaged piece was kept; the piece was not.
        let missing = f.receiver.missing(entry.hash, entry.size).unwrap();
        assert!(!missing.is_empty());
        assert!(!missing.contains(&ChunkNum(0)));
        assert!(missing.contains(&chunk_of(entry.size - 1)));
    }

    #[tokio::test]
    async fn a_wrong_size_is_refused() {
        let data = content(100_000);
        let (f, entry) = fixture(&data).await;
        let (received, served) = transfer(&f.sender, &f.receiver, entry.hash, 99_000).await;
        assert!(matches!(received, Err(TransferError::NotFound)));
        assert_eq!(served.unwrap(), Served::NotFound { hash: entry.hash });
    }

    #[tokio::test]
    async fn an_unknown_file_is_not_found() {
        let (f, _) = fixture(b"x").await;
        let hash = Hash::of(b"y");
        let (received, served) = transfer(&f.sender, &f.receiver, hash, 1).await;
        assert!(matches!(received, Err(TransferError::NotFound)));
        assert_eq!(served.unwrap(), Served::NotFound { hash });
        assert!(f.receiver.entry(hash).unwrap().is_none());
    }

    #[tokio::test]
    async fn a_file_damaged_on_the_senders_disk_is_not_sent() {
        let data = content(100_000);
        let (f, entry) = fixture(&data).await;
        // Same size, same date: only the content says it changed.
        let modified = fs::metadata(&f.source).unwrap().modified().unwrap();
        let mut damaged = data.clone();
        damaged[50_000] ^= 1;
        fs::write(&f.source, &damaged).unwrap();
        fs::File::options()
            .write(true)
            .open(&f.source)
            .unwrap()
            .set_modified(modified)
            .unwrap();

        let (received, served) = transfer(&f.sender, &f.receiver, entry.hash, entry.size).await;
        assert!(matches!(served, Err(TransferError::LocalCorrupt(h)) if h == entry.hash));
        assert!(received.is_err());
        assert_eq!(f.receiver.entry(entry.hash).unwrap(), None);
        assert_eq!(f.sender.entry(entry.hash).unwrap(), None);
        assert_eq!(fs::read(&f.source).unwrap(), damaged);
    }

    /// How a source of a [`Download`] behaves.
    #[derive(Clone, Copy)]
    enum Peer {
        Good,
        /// Stops after this many bytes: `cut` ends the stream, otherwise it
        /// stays silent.
        Stops {
            after: usize,
            cut: bool,
        },
        /// Changes the byte at this place of each answer.
        Lies {
            at: usize,
        },
    }

    /// What one source does until the file is complete or it fails.
    async fn work(download: &Download, sender: &Store, peer: Peer) -> Result<(), TransferError> {
        let id = download.shares().join(Instant::now());
        download.shares().set_reach(id, Some(Reach::Near));
        let result = loop {
            if download.shares().is_done() {
                break Ok(());
            }
            let claimed = download.shares().claim(id, Instant::now());
            let Some(ranges) = claimed else {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                continue;
            };
            let request = Request {
                hash: download.hash,
                size: download.size,
                ranges: boundaries(&ranges),
                turn: Turn::default(),
            };
            let mut bytes = answer(sender, &request).await;
            if let Peer::Lies { at } = peer {
                bytes[at] ^= 1;
            }
            let (mut near, mut far) = tokio::io::duplex(64 * 1024);
            let feed = async {
                let (after, cut) = match peer {
                    Peer::Stops { after, cut } => (after.min(bytes.len()), cut),
                    _ => (bytes.len(), true),
                };
                for piece in bytes[..after].chunks(32 * 1024) {
                    if far.write_all(piece).await.is_err() {
                        return;
                    }
                    tokio::task::yield_now().await;
                }
                if !cut {
                    std::future::pending::<()>().await;
                }
                drop(far);
                std::future::pending::<()>().await;
            };
            let mut sink = tokio::io::sink();
            let taken_over = async {
                while download.shares().may_go_on(id, Instant::now()) {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            };
            let received = tokio::select! {
                received = download.receive(id, &ranges, &mut sink, &mut near) => received,
                () = feed => unreachable!(),
                () = taken_over => Ok(()),
            };
            if received.is_err() {
                break received;
            }
        };
        download.shares().leave(id, Instant::now());
        result
    }

    #[tokio::test]
    async fn one_file_comes_from_two_sources() {
        let data = content(20 * 1024 * 1024 + 7);
        let (f, entry) = fixture(&data).await;
        let download = Download::begin(&f.receiver, entry.hash, entry.size).unwrap();
        let (one, two) = tokio::join!(
            work(&download, &f.sender, Peer::Good),
            work(&download, &f.sender, Peer::Good),
        );
        one.unwrap();
        two.unwrap();
        let received = download.finish().await.unwrap();
        assert_eq!(fs::read(&received.path).unwrap(), data);
        // The outboard put together from both can serve the file.
        let third = Store::open(f._dir.path().join("third")).unwrap();
        let (again, _) = transfer(&f.receiver, &third, entry.hash, entry.size).await;
        assert_eq!(fs::read(again.unwrap().path).unwrap(), data);
    }

    #[tokio::test]
    async fn a_source_lost_midway_does_not_stop_the_file() {
        let data = content(20 * 1024 * 1024 + 7);
        let after = 3 * 1024 * 1024;
        for lost in [
            Peer::Stops { after, cut: true },
            Peer::Stops { after, cut: false },
            Peer::Lies { at: after },
        ] {
            let (f, entry) = fixture(&data).await;
            let download = Download::begin(&f.receiver, entry.hash, entry.size).unwrap();
            let (gone, good) = tokio::join!(
                work(&download, &f.sender, lost),
                work(&download, &f.sender, Peer::Good),
            );
            good.unwrap();
            match lost {
                Peer::Stops { cut: false, .. } => gone.unwrap(),
                Peer::Lies { .. } => assert!(matches!(gone, Err(TransferError::Corrupt))),
                _ => assert!(matches!(
                    gone,
                    Err(TransferError::Incomplete | TransferError::Io(_))
                )),
            }
            let received = download.finish().await.unwrap();
            assert_eq!(fs::read(received.path).unwrap(), data);
        }
    }

    #[tokio::test]
    async fn a_stop_in_the_middle_of_two_sources_resumes_with_what_was_verified() {
        let data = content(20 * 1024 * 1024 + 7);
        let (f, entry) = fixture(&data).await;
        let after = 3 * 1024 * 1024;
        let download = Download::begin(&f.receiver, entry.hash, entry.size).unwrap();
        let cut = Peer::Stops { after, cut: true };
        let (one, two) = tokio::join!(
            work(&download, &f.sender, cut),
            work(&download, &f.sender, cut),
        );
        assert!(one.is_err() && two.is_err());
        // The agent stops here.
        drop(download);

        let missing = f.receiver.missing(entry.hash, entry.size).unwrap();
        let left: u64 = boundaries(&missing).chunks(2).map(|r| r[1] - r[0]).sum();
        let total = ChunkNum::chunks(entry.size).0;
        assert!(left < total * 3 / 4, "{left} of {total} chunks left");
        assert!(boundaries(&missing).len() > 2, "two places to resume from");
        // What is recorded is really there.
        let partial = f
            ._dir
            .path()
            .join("receiver/partial")
            .join(format!("{}.data", entry.hash));
        let partial = fs::read(partial).unwrap();
        for range in boundaries(&(ChunkRanges::from(..ChunkNum(total)) - missing)).chunks(2) {
            let bytes = range[0] as usize * 1024..(range[1] as usize * 1024).min(data.len());
            assert_eq!(partial[bytes.clone()], data[bytes]);
        }

        // One source is enough for the rest.
        let (received, _) = transfer(&f.sender, &f.receiver, entry.hash, entry.size).await;
        assert_eq!(fs::read(received.unwrap().path).unwrap(), data);
    }

    async fn proof(sender: &Store, hash: Hash, size: u64) -> Result<(), TransferError> {
        let (mut here, mut there) = tokio::io::duplex(64 * 1024);
        let (mut here_recv, mut here_send) = tokio::io::split(&mut here);
        let (mut there_recv, mut there_send) = tokio::io::split(&mut there);
        let (proof, _) = tokio::join!(
            prove(hash, size, &mut here_send, &mut here_recv),
            serve(sender, &mut there_recv, &mut there_send),
        );
        proof
    }

    #[tokio::test]
    async fn a_file_is_proven_without_fetching_it() {
        for size in [1, 1024, 16 * 1024, 16 * 1024 + 1, 300_000] {
            let (fixture, entry) = fixture(&content(size)).await;
            let sender = &fixture.sender;
            proof(sender, entry.hash, entry.size).await.unwrap();
            for wrong in [entry.size + 1, entry.size + 50_000] {
                assert!(proof(sender, entry.hash, wrong).await.is_err(), "{size}");
            }
            assert!(proof(sender, Hash::of(b"other"), entry.size).await.is_err());
            // Its end damaged, under the same size and date.
            let modified = fs::metadata(&fixture.source).unwrap().modified().unwrap();
            let mut data = content(size);
            data[size - 1] ^= 1;
            fs::write(&fixture.source, data).unwrap();
            let file = fs::File::options()
                .write(true)
                .open(&fixture.source)
                .unwrap();
            file.set_modified(modified).unwrap();
            assert!(proof(sender, entry.hash, entry.size).await.is_err());
        }
        let (fixture, entry) = fixture(&content(300_000)).await;
        fs::remove_file(&fixture.source).unwrap();
        let gone = proof(&fixture.sender, entry.hash, entry.size).await;
        assert!(matches!(gone, Err(TransferError::NotFound)));
        // Refused before anything is asked.
        let nothing = prove(Hash::of(b""), 0, &mut Vec::new(), &mut &b""[..]).await;
        assert!(matches!(nothing, Err(TransferError::BadRequest)));
    }

    #[tokio::test]
    async fn malformed_ranges_are_refused_before_any_file_data_is_sent() {
        let (f, entry) = fixture(&content(4096)).await;
        for ranges in [
            vec![],
            vec![0, 0],
            vec![2, 1],
            vec![0, 3, 2, 4],
            vec![4],
            vec![0, u64::MAX],
        ] {
            let request = Request {
                hash: entry.hash,
                size: entry.size,
                ranges,
                turn: Turn::default(),
            };
            let mut out = Vec::new();
            let result = serve_request(&f.sender, request, &mut out).await;
            assert!(matches!(result, Err(TransferError::BadRequest)));
            assert!(out.is_empty());
        }
    }

    #[tokio::test]
    async fn too_many_ranges_are_refused() {
        let (f, entry) = fixture(b"x").await;
        let request = Request {
            hash: entry.hash,
            size: 1,
            ranges: (0..=MAX_BOUNDARIES as u64).collect(),
            turn: Turn::default(),
        };
        let mut framed = Vec::new();
        write_frame(&mut framed, &request).await.unwrap();
        let mut out = Vec::new();
        let served = serve(&f.sender, &mut framed.as_slice(), &mut out).await;
        assert!(matches!(served, Err(TransferError::BadRequest)));
    }

    #[test]
    fn scattered_gaps_become_one_request() {
        let few = from_boundaries(&[2, 4, 8, 9]);
        assert_eq!(request_ranges(&few), vec![2, 4, 8, 9]);
        let many: Vec<u64> = (0..2 * MAX_BOUNDARIES as u64).map(|i| 10 + 2 * i).collect();
        assert_eq!(request_ranges(&from_boundaries(&many)), vec![10]);
    }

    /// What `sender` gives of these bytes, group by group.
    async fn read(
        sender: &Store,
        entry: &Entry,
        bytes: Range<u64>,
    ) -> Result<Vec<(u64, Bytes)>, TransferError> {
        let (mut here, mut there) = tokio::io::duplex(1 << 16);
        let (mut asked, mut answer) = tokio::io::split(&mut there);
        let (recv, mut send) = tokio::io::split(&mut here);
        let read = async {
            let mut reading =
                Reading::begin(entry.hash, entry.size, bytes, &mut send, recv).await?;
            let mut groups = Vec::new();
            while let Some(group) = reading.next().await? {
                groups.push(group);
            }
            Ok(groups)
        };
        let (read, _) = tokio::join!(read, serve(sender, &mut asked, &mut answer));
        read
    }

    #[tokio::test]
    async fn a_part_is_read_without_the_rest() {
        let data = content(200_000);
        let (fixture, entry) = fixture(&data).await;
        for (bytes, groups) in [
            (0..1, 1),
            (16_383..16_385, 2),
            (16_384..32_768, 1),
            (199_999..200_000, 1),
            (0..200_000, 13),
        ] {
            let read = read(&fixture.sender, &entry, bytes.clone()).await.unwrap();
            assert_eq!(read.len(), groups, "{bytes:?}");
            assert_eq!(read[0].0, bytes.start / 16_384 * 16_384);
            let mut next = read[0].0 as usize;
            for (offset, group) in read {
                assert_eq!(offset as usize, next);
                next += group.len();
                assert_eq!(group, data[offset as usize..next]);
            }
            assert!(next as u64 >= bytes.end);
        }
    }

    #[tokio::test]
    async fn a_part_that_does_not_match_is_never_given() {
        let data = content(200_000);
        let (fixture, entry) = fixture(&data).await;
        let empty = std::ops::Range { start: 5, end: 5 };
        for refused in [empty, 0..200_001] {
            // Refused here, before anything is sent.
            let (mut here, _there) = tokio::io::duplex(64);
            let (recv, mut send) = tokio::io::split(&mut here);
            let begun = Reading::begin(entry.hash, entry.size, refused, &mut send, recv).await;
            assert!(matches!(begun, Err(TransferError::BadRequest)));
        }
        let missing = Entry {
            hash: Hash::of(b"another"),
            ..entry.clone()
        };
        let read = read(&fixture.sender, &missing, 0..10).await;
        assert!(matches!(read, Err(TransferError::NotFound)));

        // A machine that sends another file under this hash.
        let (mut here, mut there) = tokio::io::duplex(1 << 20);
        write_frame(&mut there, &Answer::Found).await.unwrap();
        there.write_all(&content(100_000)).await.unwrap();
        there.shutdown().await.unwrap();
        let (recv, mut send) = tokio::io::split(&mut here);
        let mut reading = Reading::begin(entry.hash, entry.size, 0..200_000, &mut send, recv)
            .await
            .unwrap();
        assert!(matches!(reading.next().await, Err(TransferError::Corrupt)));
        assert!(matches!(reading.next().await, Ok(None)));
    }
}
