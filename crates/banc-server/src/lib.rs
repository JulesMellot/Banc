//! Banc server: API, admin, iroh relay, cache, render queue.
//!
//! Phase 1: enrollment, invitations, machines, admin accounts, iroh endpoint
//! with the control channel, relay.

pub mod api;
pub mod archive;
pub mod auth;
pub mod backup;
pub mod cache;
pub mod catalog;
pub mod client_address;
mod clip_facts;
mod clip_notes;
pub mod collaborators;
pub mod config;
pub mod control;
pub mod damage;
pub mod db;
pub mod depot;
mod depot_updates;
pub mod depots;
pub mod diagnostics;
pub mod erasure;
pub mod history;
mod in_resolve;
pub mod invite_page;
pub mod library;
pub mod news;
pub mod notices;
pub mod packages;
pub mod presence;
pub mod projects;
pub mod reach;
pub mod recovery;
pub mod relay;
pub mod relay_proxy;
pub mod release;
pub mod renders;
pub mod resolve_link;
pub mod review;
pub mod safety;
pub mod server;
pub mod sign_in;
pub mod state;
pub mod store;
pub mod switchover;
pub mod templates;
pub mod throttle;
pub mod totp;
pub mod traffic;
pub mod tunnel;
pub mod uploads;
pub mod versions;
pub mod webhook;
