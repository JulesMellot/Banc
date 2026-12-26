//! Links to watch an export in a browser, without an account.
//!
//! The one place where someone outside of the team gets something from the
//! server, and where the server carries a video on purpose. Both are limited
//! to the exports that a link shows:
//!
//! - [`links`]: the rows. A link that is unknown, ended or cut is the same
//!   thing for whoever asks;
//! - [`session`]: what a viewer holds, sealed for one link;
//! - [`movie`]: what a file says of its pictures, read when a link is made;
//! - [`source`]: verified parts of a file, asked from the depot;
//! - [`stream`]: these parts on their way to a browser, with a bound on what
//!   waits in memory. Nothing is written on the disk;
//! - [`direct`]: the same video from the depot straight to the browser, when
//!   the two can reach each other. The server only makes them meet;
//! - [`comments`]: what is said of a version, and drawn on its pictures;
//! - [`shared`]: what the workstations of the team get of it;
//! - [`told`]: when the team hears of it;
//! - [`page`]: the page, with a policy that lets nothing else in.
//!
//! The depot learns nothing new: it asks the server who may read a file, as
//! it always did, and [`needs`] is the answer for the server itself.

pub(crate) mod api;
mod comments;
mod direct;
mod links;
mod movie;
pub(crate) mod page;
mod session;
pub(crate) mod shared;
mod source;
mod stream;
pub(crate) mod told;

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use banc_blobs::Hash;
use rusqlite::Connection as Db;
use tokio::sync::Semaphore;

use crate::state::AppState;
use crate::store::Result;

pub struct Review {
    seal: session::Seal,
    streams: stream::Streams,
    views: direct::Views,
    lines: source::Lines,
    pace: comments::Pace,
    /// Exports whose index is being read, before any link shows them.
    looked_at: Mutex<HashMap<Hash, usize>>,
    /// An index can take 32 MB: one at a time.
    looks: Semaphore,
}

impl Review {
    pub fn new(secret: &[u8; 32]) -> Self {
        Self {
            seal: session::Seal::new(secret),
            streams: stream::Streams::default(),
            views: direct::Views::default(),
            lines: source::Lines::default(),
            pace: comments::Pace::default(),
            looked_at: Mutex::default(),
            looks: Semaphore::new(1),
        }
    }

    /// Nobody goes on watching this link.
    fn stop(&self, link: i64) {
        self.streams.stop(link);
        self.views.stop(link);
    }

    fn look_at(&self, hash: Hash) -> Look<'_> {
        *held(&self.looked_at).entry(hash).or_default() += 1;
        Look { review: self, hash }
    }
}

/// While it lives, the server may read this file from the depot.
struct Look<'a> {
    review: &'a Review,
    hash: Hash,
}

impl Drop for Look<'_> {
    fn drop(&mut self) {
        let mut looked_at = held(&self.review.looked_at);
        if let Some(count) = looked_at.get_mut(&self.hash) {
            *count -= 1;
            if *count == 0 {
                looked_at.remove(&self.hash);
            }
        }
    }
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the server has a reason to read this file from a depot: a link
/// that opens shows it, or an admin is making one.
pub fn needs(state: &AppState, db: &Db, hash: &Hash) -> Result<bool> {
    Ok(held(&state.review.looked_at).contains_key(hash) || links::shows(db, hash, state.now())?)
}

#[cfg(test)]
mod tests;
