//! Messages and types shared by the server, the agent and the session helper.
//!
//! Phase 1: invitation links, enrollment, the control channel between an
//! agent and the server, the local channel between the interface and the
//! agent, machine descriptions, the admin key.

pub mod admin_key;
pub mod backup;
pub mod cache;
pub mod clip;
pub mod collaborators;
pub mod control;
pub mod detect;
pub mod diagnostics;
pub mod direct;
pub mod enroll;
pub mod erase;
pub mod existing;
pub mod folders;
pub mod hash;
pub mod invite;
pub mod keys;
pub mod language;
pub mod library;
pub mod local;
pub mod machine;
pub mod manifest;
pub mod news;
pub mod note;
pub mod packages;
pub mod project;
pub mod proxies;
pub mod render;
pub mod review;
pub mod services;
pub mod switchover;
pub mod template;
mod text;
pub mod update;
pub mod viewer;

/// Version of the programs: the one given by the workflow that builds them,
/// `0.0.0` for a development build.
pub const VERSION: &str = match option_env!("BANC_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};
