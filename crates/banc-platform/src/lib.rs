//! All of Banc's OS-dependent code.
//!
//! Repository rule: no OS `cfg` outside this crate
//! (`cargo xtask check architecture` checks it). Each module groups its
//! per-OS variants in `linux`, `macos` and `windows` submodules.

#[cfg(feature = "clipboard")]
pub mod clipboard;
pub mod command;
pub mod detect;
pub mod disk_image;
pub mod elevate;
pub mod fonts;
pub mod fs;
pub mod language;
pub mod local;
pub mod local_media;
pub mod logging;
pub mod loopback;
pub mod machine;
pub mod notify;
pub mod package;
pub mod paths;
pub mod plist;
pub mod process;
pub mod secrets;
pub mod service;
pub mod signal;
pub mod terminal;
pub mod tray;
pub mod volume;
