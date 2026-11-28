//! Persistent configuration for the EWEADN X87 Linux driver.
//!
//! The keyboard firmware can only hold one key map / lighting configuration at
//! a time.  This crate stores an arbitrary number of named profiles on the host
//! (`~/.config/eweadn/config.json`) and tracks which one is currently applied.

pub mod model;
pub mod paths;
pub mod store;

pub use model::{
    AppliedProfile, Config, ConfigError, HttpSettings, Profile, ProfileSummary, Settings,
    ThemeMode, CONFIG_SCHEMA, DEFAULT_HTTP_PORT,
};
pub use paths::{config_dir, config_path, default_socket_path, log_path, runtime_dir, state_dir};
pub use store::ConfigStore;

/// Current unix epoch time in milliseconds.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}
