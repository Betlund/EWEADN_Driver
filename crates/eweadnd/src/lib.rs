//! `eweadnd` — background driver daemon for EWEADN X87 keyboards.
//!
//! The daemon is the only process that opens the vendor hidraw interface.  It
//! owns the device session, applies profiles, persists configuration and serves
//! two APIs:
//!
//! * a newline-delimited JSON protocol over a Unix socket
//!   (see `docs/api.md`), used by the CLI and the GUI backend;
//! * an optional read/write HTTP JSON API on `127.0.0.1`.
//!
//! Everything runs in a single actor-like event loop so that device access and
//! configuration updates are strictly serialized.

pub mod api;
pub mod args;
pub mod daemon;
pub mod device;
pub mod http;
pub mod instance;
pub mod ipc;
mod menu_filter;
pub mod runtime;
pub mod sys;
pub mod types;

pub use daemon::{Daemon, StartOptions};
pub use types::*;

/// Daemon crate version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
