//! Transport abstraction shared by the real hidraw backend and the mock.

use std::path::PathBuf;
use std::time::Duration;

use eweadn_proto::Frame;
use serde::Serialize;

use crate::error::HidError;

/// Which backend implementation is in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    /// Real `/dev/hidrawN` device.
    Hidraw,
    /// In-process firmware emulator.
    Mock,
}

/// A bidirectional raw report transport.
///
/// The transport deals in protocol reports (64 bytes, no report id).  Backends
/// are responsible for the OS specific framing (the hidraw node expects a
/// leading report id byte).
pub trait HidBackend: Send {
    /// Backend kind, for logging and UI badges.
    fn kind(&self) -> BackendKind;

    /// Human readable device description (`/dev/hidraw3`, `mock:x87`).
    fn description(&self) -> String;

    /// Write one 64-byte report.
    fn write_frame(&mut self, frame: &Frame) -> Result<(), HidError>;

    /// Read one report.  Returns `Ok(None)` if the timeout elapsed, and an
    /// error when the device went away.
    ///
    /// The returned bytes are the raw report (possibly 65 bytes including a
    /// report id); [`strip_report_id`] normalizes them.
    fn read_report(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, HidError>;

    /// Discard any stale input reports (best effort).
    fn flush_input(&mut self) -> Result<(), HidError> {
        Ok(())
    }
}

impl<T: HidBackend + ?Sized> HidBackend for &mut T {
    fn kind(&self) -> BackendKind {
        (**self).kind()
    }

    fn description(&self) -> String {
        (**self).description()
    }

    fn write_frame(&mut self, frame: &Frame) -> Result<(), HidError> {
        (**self).write_frame(frame)
    }

    fn read_report(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, HidError> {
        (**self).read_report(timeout)
    }

    fn flush_input(&mut self) -> Result<(), HidError> {
        (**self).flush_input()
    }
}

impl HidBackend for Box<dyn HidBackend> {
    fn kind(&self) -> BackendKind {
        (**self).kind()
    }

    fn description(&self) -> String {
        (**self).description()
    }

    fn write_frame(&mut self, frame: &Frame) -> Result<(), HidError> {
        (**self).write_frame(frame)
    }

    fn read_report(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, HidError> {
        (**self).read_report(timeout)
    }

    fn flush_input(&mut self) -> Result<(), HidError> {
        (**self).flush_input()
    }
}

/// Build the bytes written to a hidraw node: a leading report id byte
/// (`0x00` for unnumbered reports, or the numbered report id).
pub fn wire_bytes(frame: &Frame, report_id: u8) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(frame.len() + 1);
    bytes.push(report_id);
    bytes.extend_from_slice(frame);
    bytes
}

/// Normalize a report read from hidraw: strip a leading report id byte.
pub fn strip_report_id(raw: &[u8], uses_report_ids: bool) -> Vec<u8> {
    if raw.len() > eweadn_proto::REPORT_SIZE && (uses_report_ids || raw.first() == Some(&0)) {
        raw[1..].to_vec()
    } else {
        raw.to_vec()
    }
}

/// Where a backend points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendSource {
    /// Real device node.
    Node(PathBuf),
    /// Mock firmware.
    Mock,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_bytes_prefix_report_id() {
        let frame = [0xAAu8; 64];
        let bytes = wire_bytes(&frame, 0);
        assert_eq!(bytes.len(), 65);
        assert_eq!(bytes[0], 0);
        assert_eq!(&bytes[1..], &frame);

        let numbered = wire_bytes(&frame, 5);
        assert_eq!(numbered.len(), 65);
        assert_eq!(numbered[0], 5);
        assert_eq!(&numbered[1..], &frame);
    }

    #[test]
    fn strip_report_id_behaviour() {
        let mut with_id = vec![0u8; 65];
        with_id[1] = 0x55;
        let stripped = strip_report_id(&with_id, false);
        assert_eq!(stripped.len(), 64);
        assert_eq!(stripped[0], 0x55);
        assert_eq!(stripped[1], 0);

        let plain = vec![0x55u8; 64];
        assert_eq!(strip_report_id(&plain, false).len(), 64);

        let numbered = {
            let mut bytes = vec![7u8];
            bytes.extend_from_slice(&[0x55u8; 64]);
            bytes
        };
        assert_eq!(strip_report_id(&numbered, true)[0], 0x55);
        assert_eq!(strip_report_id(&numbered, true).len(), 64);
    }
}
