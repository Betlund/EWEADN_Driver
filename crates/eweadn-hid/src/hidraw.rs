//! Real hidraw transport: non-blocking reads driven by `poll(2)`.
//!
//! We intentionally do not use libudev/hidapi.  Opening the vendor interface
//! requires only a readable/writable `/dev/hidrawN` node; permissions are
//! handled by the udev rule installed by `eweadn install`.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eweadn_proto::Frame;

use crate::error::HidError;
use crate::transport::{strip_report_id, wire_bytes, BackendKind, HidBackend};

/// A `/dev/hidrawN` handle owned exclusively by this process.
#[derive(Debug)]
pub struct HidrawDevice {
    node: PathBuf,
    file: File,
    uses_report_ids: bool,
    report_id: u8,
    label: String,
}

impl HidrawDevice {
    /// Open a hidraw node read-write and take an exclusive advisory lock.
    pub fn open(
        node: &Path,
        uses_report_ids: bool,
        report_id: u8,
    ) -> Result<HidrawDevice, HidError> {
        if !node.exists() {
            return Err(HidError::NodeMissing {
                path: node.to_path_buf(),
            });
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(node)
            .map_err(|error| match error.kind() {
                io::ErrorKind::PermissionDenied => HidError::PermissionDenied {
                    path: node.to_path_buf(),
                    hint: "运行 `eweadn doctor` 检查 udev 规则，或先把当前用户加入 `eweadn` 组"
                        .to_string(),
                },
                _ => HidError::Io(error),
            })?;

        // Prevent a second driver instance from stealing reports.  flock is
        // advisory, which is exactly what we want between cooperating tools.
        let lock_result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if lock_result != 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::EWOULDBLOCK) {
                return Err(HidError::Busy {
                    path: node.to_path_buf(),
                });
            }
            return Err(HidError::Io(error));
        }

        let label = node.display().to_string();
        Ok(HidrawDevice {
            node: node.to_path_buf(),
            file,
            uses_report_ids,
            report_id: if uses_report_ids { report_id } else { 0 },
            label,
        })
    }

    /// Path of the opened node.
    pub fn node(&self) -> &Path {
        &self.node
    }

    fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<(), HidError> {
        let mut written = 0usize;
        while written < bytes.len() {
            let result = unsafe {
                libc::write(
                    self.fd(),
                    bytes[written..].as_ptr().cast(),
                    bytes.len() - written,
                )
            };
            if result > 0 {
                written += result as usize;
                continue;
            }
            if result == 0 {
                return Err(HidError::Disconnected);
            }
            let error = io::Error::last_os_error();
            match error.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::EAGAIN) => {
                    self.poll(libc::POLLOUT, Duration::from_millis(500))?;
                }
                Some(libc::ENODEV) | Some(libc::EIO) => return Err(HidError::Disconnected),
                _ => return Err(HidError::Io(error)),
            }
        }
        Ok(())
    }

    /// Wait for the given poll events; returns false on timeout.
    fn poll(&self, events: libc::c_short, timeout: Duration) -> Result<bool, HidError> {
        let millis = timeout.as_millis().min(i32::MAX as u128) as i32;
        let mut poll_fd = libc::pollfd {
            fd: self.fd(),
            events,
            revents: 0,
        };
        loop {
            let result = unsafe { libc::poll(&mut poll_fd, 1, millis) };
            if result > 0 {
                if poll_fd.revents & libc::POLLNVAL != 0 {
                    return Err(HidError::Disconnected);
                }
                if poll_fd.revents & (libc::POLLERR | libc::POLLHUP) != 0
                    && poll_fd.revents & libc::POLLIN == 0
                {
                    return Err(HidError::Disconnected);
                }
                return Ok(true);
            }
            if result == 0 {
                return Ok(false);
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            if error.raw_os_error() == Some(libc::ENODEV) {
                return Err(HidError::Disconnected);
            }
            return Err(HidError::Io(error));
        }
    }
}

impl HidBackend for HidrawDevice {
    fn kind(&self) -> BackendKind {
        BackendKind::Hidraw
    }

    fn description(&self) -> String {
        self.label.clone()
    }

    fn write_frame(&mut self, frame: &Frame) -> Result<(), HidError> {
        let bytes = wire_bytes(frame, self.report_id);
        self.write_all(&bytes)
    }

    fn read_report(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, HidError> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(None);
            }
            if !self.poll(libc::POLLIN, remaining)? {
                return Ok(None);
            }
            let mut buffer = [0u8; eweadn_proto::REPORT_SIZE + 8];
            let result = unsafe { libc::read(self.fd(), buffer.as_mut_ptr().cast(), buffer.len()) };
            if result > 0 {
                let raw = &buffer[..result as usize];
                return Ok(Some(strip_report_id(raw, self.uses_report_ids)));
            }
            if result == 0 {
                return Err(HidError::Disconnected);
            }
            let error = io::Error::last_os_error();
            match error.raw_os_error() {
                Some(libc::EINTR) => continue,
                Some(libc::EAGAIN) => return Ok(None),
                Some(libc::ENODEV) | Some(libc::EIO) => return Err(HidError::Disconnected),
                _ => return Err(HidError::Io(error)),
            }
        }
    }

    fn flush_input(&mut self) -> Result<(), HidError> {
        // Drain at most 32 stale reports to avoid an unbounded loop on a
        // misbehaving device.
        for _ in 0..32 {
            match self.read_report(Duration::from_millis(0))? {
                Some(_) => continue,
                None => break,
            }
        }
        Ok(())
    }
}

/// Open the first discovered device (used by the CLI direct mode).
pub fn open_discovered(
    device: &crate::discovery::DiscoveredDevice,
) -> Result<HidrawDevice, HidError> {
    HidrawDevice::open(
        device.preferred_node(),
        device.uses_report_ids,
        device.report_id,
    )
}
