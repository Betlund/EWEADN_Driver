//! Wire protocol for EWEADN X87 keyboards running the Huafenda (`huafenda87`)
//! firmware family.
//!
//! The protocol was recovered by reverse engineering the vendor WebHID client;
//! see `docs/protocol.md` for the full description.  The crate is intentionally
//! free of I/O: it only builds and parses fixed 64-byte HID reports, so it can
//! be unit tested without hardware.
//!
//! Layout of a host -> keyboard request report (64 bytes, report ID 0):
//!
//! ```text
//! 0      magic            0xAA
//! 1      command
//! 2      content length   number of valid payload bytes in this fragment
//! 3..5   address          little-endian offset inside the logical data area
//! 5      header byte 0    command specific
//! 6      is last fragment 1 on the final fragment of a transfer
//! 7      header byte 2    reserved
//! 8..64  payload          up to 56 bytes
//! ```
//!
//! Keyboard -> host responses use magic `0x55`, echo the command and address and
//! carry at most 56 payload bytes.

pub mod catalog;
pub mod consts;
pub mod device;
pub mod frame;
pub mod keys;
pub mod macros;
pub mod ops;

pub use catalog::{catalog, catalog_json, keymap, keymap_json, Catalog, KeyMap};
pub use consts::*;
pub use device::{DeviceInfo, GameMode, LedColorEntry, LedEffect, Rgb};
pub use frame::{build_frame, build_packets, Frame, Response};
pub use keys::{Action, KeySlot, KeyTable};
pub use macros::{Macro, MacroAction};

/// Everything that can go wrong while encoding or decoding protocol data.
#[derive(Debug, thiserror::Error)]
pub enum ProtoError {
    #[error("packet is too short: {0} bytes")]
    ShortPacket(usize),
    #[error("unexpected response magic 0x{0:02X}, expected 0x55")]
    BadMagic(u8),
    #[error("malformed payload for command {command}: {message}")]
    MalformedPayload {
        command: &'static str,
        message: &'static str,
    },
    #[error("invalid key slot index {0} (valid range is 0..128)")]
    InvalidSlot(u8),
    #[error("invalid action encoding: page type {page_type}, params {param1:02X} {param2:02X} {param3:02X}")]
    InvalidAction {
        page_type: u8,
        param1: u8,
        param2: u8,
        param3: u8,
    },
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T, E = ProtoError> = std::result::Result<T, E>;
