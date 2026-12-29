//! Direct links between machines that open no port.
//!
//! iroh finds a direct path by itself once each side knows the address that
//! its router gives it. It normally learns it from its relay, which the one
//! of the team cannot tell: only HTTPS reaches it. [`Discovery`] asks another
//! service, for the address alone, and [`Links`] says how each link travels.
//!
//! Nothing here can break a link: without an answer, and between two routers
//! that let nothing through, everything goes through the relay of the team.

mod discovery;
mod links;
mod names;
mod plan;

pub use discovery::{check, Checked, Discovery};
pub use links::{Links, Tracked};
