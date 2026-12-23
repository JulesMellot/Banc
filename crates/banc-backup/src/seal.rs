//! A file that only the holder of the admin key can read.
//!
//! The construction is HPKE (RFC 9180) in base mode, with X25519,
//! HKDF-SHA256 and ChaCha20-Poly1305, from the `hpke` crate. The admin key is
//! an Ed25519 key: its X25519 form comes from the standard conversion between
//! the two forms of the curve. Using one key for both is what RFC 9180 allows
//! with a label of its own, and what "On using the same key pair for Ed25519
//! and an X25519 based KEM" (eprint 2021/509) proves sound.
//!
//! ```text
//! "BANC-BACKUP-1\n"  admin public key (32)  encapsulated key (32)
//! chunk: 64 KiB sealed + tag (16), repeated; the last one may be shorter
//! ```
//!
//! HPKE numbers the chunks, so one that is moved, repeated or missing does
//! not open. Each says whether it is the last one, so a file cut between two
//! chunks does not open either. The sender's key is new for every file and
//! is not kept: the server cannot read what it sealed.
//!
//! A seal says who can read, not who wrote: anybody who knows the public key
//! can make one.

use std::io::{self, ErrorKind, Read, Write};

use banc_proto::keys::{Fingerprint, PublicKey, SecretKey};
use hpke::aead::{AeadCtxR, AeadCtxS, ChaCha20Poly1305};
use hpke::kdf::HkdfSha256;
use hpke::kem::X25519HkdfSha256;
use hpke::{Deserializable, Kem, OpModeR, OpModeS, Serializable};

const MAGIC: &[u8; 14] = b"BANC-BACKUP-1\n";
/// Binds the keys to this use. Never changes: old backups must open.
const DOMAIN: &[u8] = b"banc/backup/1\0";
const KEY: usize = 32;
const CHUNK: usize = 64 * 1024;
const TAG: usize = 16;
const MORE: &[u8] = &[0];
const LAST: &[u8] = &[1];

/// What precedes the first chunk.
pub const HEADER: usize = MAGIC.len() + 2 * KEY;

type Sender = AeadCtxS<ChaCha20Poly1305, HkdfSha256, X25519HkdfSha256>;
type Receiver = AeadCtxR<ChaCha20Poly1305, HkdfSha256, X25519HkdfSha256>;

#[derive(Debug, thiserror::Error)]
pub enum SealError {
    #[error("this file is not a Banc backup")]
    NotABackup,
    #[error("this backup is sealed for the admin key {sealed_for}, and the code given is that of {given}")]
    WrongKey {
        sealed_for: Fingerprint,
        given: Fingerprint,
    },
    #[error("this backup is cut or damaged")]
    Damaged,
    #[error("the admin key cannot be used to seal a backup")]
    BadKey,
    #[error("{0}")]
    Io(#[from] io::Error),
}

fn info(key: &PublicKey) -> Vec<u8> {
    [DOMAIN, key.as_bytes()].concat()
}

/// Seals what is written to it. Without [`Sealer::finish`] the file has no
/// end, and does not open.
pub struct Sealer<W> {
    out: W,
    context: Sender,
    pending: Vec<u8>,
}

impl<W: Write> Sealer<W> {
    pub fn new(admin_key: &PublicKey, mut out: W) -> Result<Self, SealError> {
        let montgomery = admin_key.as_verifying_key().to_montgomery().to_bytes();
        let recipient = <X25519HkdfSha256 as Kem>::PublicKey::from_bytes(&montgomery)
            .map_err(|_| SealError::BadKey)?;
        let (encapsulated, context) = hpke::setup_sender::<
            ChaCha20Poly1305,
            HkdfSha256,
            X25519HkdfSha256,
        >(&OpModeS::Base, &recipient, &info(admin_key))
        .map_err(|_| SealError::BadKey)?;
        out.write_all(MAGIC)?;
        out.write_all(admin_key.as_bytes())?;
        out.write_all(&encapsulated.to_bytes())?;
        Ok(Self {
            out,
            context,
            pending: Vec::with_capacity(CHUNK),
        })
    }

    fn seal(&mut self, kind: &[u8]) -> io::Result<()> {
        let sealed = self
            .context
            .seal(&self.pending, kind)
            .map_err(|error| io::Error::other(format!("sealing: {error}")))?;
        self.pending.clear();
        self.out.write_all(&sealed)
    }

    /// Writes the last chunk and gives the file back.
    pub fn finish(mut self) -> io::Result<W> {
        self.seal(LAST)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl<W: Write> Write for Sealer<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        // Only once more data comes: the last chunk is for `finish`.
        if self.pending.len() == CHUNK && !data.is_empty() {
            self.seal(MORE)?;
        }
        let taken = data.len().min(CHUNK - self.pending.len());
        self.pending.extend_from_slice(&data[..taken]);
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// The admin key that opens this file, from its first [`HEADER`] bytes.
/// Anybody can read it: it only says which code to look for.
pub fn sealed_for(header: &[u8]) -> Result<PublicKey, SealError> {
    let header: &[u8; HEADER] = header
        .get(..HEADER)
        .and_then(|header| header.try_into().ok())
        .ok_or(SealError::NotABackup)?;
    let mut key = [0; KEY];
    key.copy_from_slice(&header[MAGIC.len()..MAGIC.len() + KEY]);
    if !header.starts_with(MAGIC) {
        return Err(SealError::NotABackup);
    }
    PublicKey::from_bytes(&key).map_err(|_| SealError::NotABackup)
}

/// Reads a sealed file. Every byte it gives is verified, but the file is only
/// known to be whole at its end: what was read before an error counts for
/// nothing.
pub struct Opener<R> {
    input: R,
    context: Receiver,
    /// The next sealed chunk, and the first byte after it.
    sealed: Vec<u8>,
    plain: Vec<u8>,
    given: usize,
    ended: bool,
}

impl<R: Read> Opener<R> {
    pub fn new(admin_key: &SecretKey, mut input: R) -> Result<Self, SealError> {
        let mut header = [0; HEADER];
        input
            .read_exact(&mut header)
            .map_err(|error| match error.kind() {
                ErrorKind::UnexpectedEof => SealError::NotABackup,
                _ => error.into(),
            })?;
        let key = sealed_for(&header)?;
        if key != admin_key.public() {
            return Err(SealError::WrongKey {
                sealed_for: Fingerprint::of(&key),
                given: Fingerprint::of(&admin_key.public()),
            });
        }
        let secret = <X25519HkdfSha256 as Kem>::PrivateKey::from_bytes(
            &admin_key.as_signing_key().to_scalar_bytes(),
        )
        .map_err(|_| SealError::BadKey)?;
        let encapsulated =
            <X25519HkdfSha256 as Kem>::EncappedKey::from_bytes(&header[MAGIC.len() + KEY..])
                .map_err(|_| SealError::Damaged)?;
        let context = hpke::setup_receiver::<ChaCha20Poly1305, HkdfSha256, X25519HkdfSha256>(
            &OpModeR::Base,
            &secret,
            &encapsulated,
            &info(&key),
        )
        .map_err(|_| SealError::Damaged)?;
        Ok(Self {
            input,
            context,
            sealed: Vec::with_capacity(CHUNK + TAG + 1),
            plain: Vec::new(),
            given: 0,
            ended: false,
        })
    }

    fn next_chunk(&mut self) -> io::Result<()> {
        // One byte more than a chunk tells whether another follows.
        let wanted = (CHUNK + TAG + 1 - self.sealed.len()) as u64;
        self.input
            .by_ref()
            .take(wanted)
            .read_to_end(&mut self.sealed)?;
        let last = self.sealed.len() <= CHUNK + TAG;
        let end = self.sealed.len().min(CHUNK + TAG);
        self.plain = self
            .context
            .open(&self.sealed[..end], if last { LAST } else { MORE })
            .map_err(|_| io::Error::new(ErrorKind::InvalidData, SealError::Damaged))?;
        self.given = 0;
        self.sealed.drain(..end);
        self.ended = last;
        Ok(())
    }
}

impl<R: Read> Read for Opener<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.given == self.plain.len() {
            if self.ended || out.is_empty() {
                return Ok(0);
            }
            self.next_chunk()?;
        }
        let taken = out.len().min(self.plain.len() - self.given);
        out[..taken].copy_from_slice(&self.plain[self.given..self.given + taken]);
        self.given += taken;
        Ok(taken)
    }
}

#[cfg(test)]
mod tests {
    use banc_proto::admin_key;

    use super::*;

    fn key(seed: u8) -> SecretKey {
        SecretKey::from_bytes(&[seed; 32])
    }

    fn data(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i / 7 % 251) as u8).collect()
    }

    fn sealed(key: &SecretKey, data: &[u8]) -> Vec<u8> {
        let mut sealer = Sealer::new(&key.public(), Vec::new()).unwrap();
        sealer.write_all(data).unwrap();
        sealer.finish().unwrap()
    }

    fn open(key: &SecretKey, file: &[u8]) -> Result<Vec<u8>, SealError> {
        let mut data = Vec::new();
        Opener::new(key, file)?.read_to_end(&mut data)?;
        Ok(data)
    }

    const SIZES: [usize; 6] = [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK];

    #[test]
    fn a_backup_reads_back_with_the_recovery_code_alone() {
        let code = admin_key::recovery_code(&key(1));
        let from_paper = admin_key::from_recovery_code(&code).unwrap();
        for size in SIZES {
            let file = sealed(&key(1), &data(size));
            assert_eq!(open(&from_paper, &file).unwrap(), data(size), "{size}");
        }
    }

    #[test]
    fn a_backup_cut_anywhere_is_refused() {
        let file = sealed(&key(1), &data(2 * CHUNK + 100));
        let chunk = CHUNK + TAG;
        for end in [
            0,
            10,
            HEADER - 1,
            HEADER,
            HEADER + 5,
            HEADER + chunk - 1,
            // Between two chunks: each of them is whole.
            HEADER + chunk,
            HEADER + chunk + 1,
            HEADER + 2 * chunk,
            file.len() - 1,
        ] {
            assert!(open(&key(1), &file[..end]).is_err(), "cut at {end}");
        }
        assert!(open(&key(1), &file).is_ok());
    }

    #[test]
    fn a_backup_never_finished_is_refused() {
        let mut out = Vec::new();
        let mut sealer = Sealer::new(&key(1).public(), &mut out).unwrap();
        sealer.write_all(&data(2 * CHUNK)).unwrap();
        drop(sealer);
        assert!(open(&key(1), &out).is_err());
    }

    #[test]
    fn chunks_moved_repeated_removed_or_added_are_refused() {
        let file = sealed(&key(1), &data(3 * CHUNK + 10));
        let (header, body) = file.split_at(HEADER);
        let chunks: Vec<&[u8]> = body.chunks(CHUNK + TAG).collect();
        let with = |order: &[usize]| {
            let mut out = header.to_vec();
            for &i in order {
                out.extend_from_slice(chunks[i]);
            }
            open(&key(1), &out)
        };
        assert!(with(&[0, 1, 2, 3]).is_ok());
        for order in [
            &[1, 0, 2, 3][..],
            &[0, 0, 1, 2, 3],
            &[0, 2, 3],
            &[0, 1, 3],
            &[0, 1, 2, 3, 3],
        ] {
            assert!(with(order).is_err(), "{order:?}");
        }
    }

    #[test]
    fn one_changed_byte_is_refused() {
        let file = sealed(&key(1), &data(CHUNK + 10));
        for at in [0, 20, HEADER - 1, HEADER, HEADER + CHUNK, file.len() - 1] {
            let mut changed = file.clone();
            changed[at] ^= 1;
            assert!(open(&key(1), &changed).is_err(), "byte {at}");
        }
    }

    #[test]
    fn another_key_is_refused_and_both_are_named() {
        let file = sealed(&key(1), &data(10));
        let error = open(&key(2), &file).unwrap_err();
        let text = error.to_string();
        assert!(matches!(error, SealError::WrongKey { .. }));
        assert!(text.contains(&Fingerprint::of(&key(1).public()).to_string()));
        assert!(text.contains(&Fingerprint::of(&key(2).public()).to_string()));

        // A header that claims the other key does not help.
        let mut relabelled = file.clone();
        relabelled[MAGIC.len()..MAGIC.len() + KEY].copy_from_slice(key(2).public().as_bytes());
        assert!(open(&key(2), &relabelled).is_err());
        assert!(open(&key(1), &relabelled).is_err());
    }

    #[test]
    fn the_same_content_is_never_sealed_twice_the_same_way() {
        let (first, second) = (sealed(&key(1), b"banc"), sealed(&key(1), b"banc"));
        assert_ne!(first[HEADER..], second[HEADER..]);
        assert!(!first.windows(4).skip(HEADER).any(|w| w == b"banc"));
    }

    #[test]
    fn the_header_says_which_key_opens_the_file() {
        let file = sealed(&key(1), b"banc");
        assert_eq!(sealed_for(&file).unwrap(), key(1).public());
        assert!(sealed_for(b"PK\x03\x04").is_err());
        assert!(sealed_for(&[7; HEADER]).is_err());
    }

    /// A file sealed by the first version: later ones must open it.
    #[test]
    fn an_old_backup_still_opens() {
        let file: Vec<u8> = include_str!("../tests/version-1.hex")
            .trim()
            .as_bytes()
            .chunks(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        assert_eq!(open(&key(1), &file).unwrap(), b"a backup of December 2026");
    }
}
