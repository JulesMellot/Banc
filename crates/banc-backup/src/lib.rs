//! The backups of the server.
//!
//! A backup is one file, sealed for the team's admin key ([`seal`]) before it
//! leaves the server. Neither the depot that keeps it, nor the relay that
//! carries it, nor the server that made it can read it afterwards. Inside,
//! the parts follow one another ([`bundle`]).

pub mod bundle;
pub mod dates;
pub mod seal;

pub use bundle::{About, Library, Part};
