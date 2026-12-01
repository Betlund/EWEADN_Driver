//! Request/response protocol on top of a [`HidBackend`].
//!
//! The vendor SDK sends one 64-byte report and waits for a matching `0x55`
//! response report for *every* fragment (default timeout 500 ms, 3 retries).
//! Async notifications (`0xFA..=0xFD`) and stale responses are ignored.

use std::time::{Duration, Instant};

use eweadn_proto::frame::{reassemble, Response};
use eweadn_proto::{Frame, ProtoError};

use crate::error::HidError;
use crate::transport::HidBackend;
use crate::{DEFAULT_RETRIES, DEFAULT_TIMEOUT};

/// Statistics of one logical transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferStats {
    /// Number of report fragments sent.
    pub frames: usize,
    /// Number of retransmissions caused by timeouts.
    pub retries: usize,
    /// Wall clock duration.
    pub elapsed: Duration,
}

/// A framed request/response session.
pub struct Session<T: HidBackend> {
    backend: T,
    timeout: Duration,
    retries: u32,
    check_addr: bool,
    notifications: Vec<Response>,
    retries_used: usize,
}

impl<T: HidBackend> Session<T> {
    /// Create a session with the default 800 ms timeout and 2 retries.
    pub fn new(backend: T) -> Session<T> {
        Session {
            backend,
            timeout: DEFAULT_TIMEOUT,
            retries: DEFAULT_RETRIES,
            check_addr: true,
            notifications: Vec::new(),
            retries_used: 0,
        }
    }

    /// Override the per-report timeout and retry count.
    pub fn with_options(mut self, timeout: Duration, retries: u32) -> Session<T> {
        self.timeout = timeout;
        self.retries = retries;
        self
    }

    /// Require the echoed address to match as well as the command byte.
    pub fn with_addr_check(mut self, check: bool) -> Session<T> {
        self.check_addr = check;
        self
    }

    /// Backend reference.
    pub fn backend(&self) -> &T {
        &self.backend
    }

    /// Mutable backend reference.
    pub fn backend_mut(&mut self) -> &mut T {
        &mut self.backend
    }

    /// Consume the session and return the backend.
    pub fn into_backend(self) -> T {
        self.backend
    }

    /// Take the notifications collected since the last call.
    pub fn take_notifications(&mut self) -> Vec<Response> {
        std::mem::take(&mut self.notifications)
    }

    /// Send one request report and wait for the matching response.
    pub fn command(&mut self, request: &Frame, operation: &str) -> Result<Response, HidError> {
        let expected_cmd = request[1];
        let expected_addr = u16::from_le_bytes([request[3], request[4]]);
        let started = Instant::now();
        let mut attempts = 0u32;
        loop {
            self.backend.write_frame(request)?;
            let deadline = Instant::now() + self.timeout;
            let mut unrelated = 0usize;
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                let Some(raw) = self.backend.read_report(remaining)? else {
                    break;
                };
                let response = match Response::parse(&raw) {
                    Ok(response) => response,
                    Err(ProtoError::BadMagic(magic)) => {
                        tracing::trace!(
                            operation,
                            magic = format!("{magic:02X}"),
                            "ignoring non-protocol report"
                        );
                        continue;
                    }
                    Err(error) => {
                        tracing::debug!(operation, %error, "ignoring malformed report");
                        continue;
                    }
                };
                if response.is_notification() {
                    tracing::debug!(
                        operation,
                        cmd = format!("{:02X}", response.cmd),
                        "async notification"
                    );
                    if self.notifications.len() < 64 {
                        self.notifications.push(response);
                    }
                    continue;
                }
                if response.cmd == expected_cmd
                    && (!self.check_addr || response.addr == expected_addr)
                {
                    return Ok(response);
                }
                unrelated += 1;
                if unrelated > 64 {
                    return Err(HidError::Protocol(format!(
                        "{operation}: 连续收到 {unrelated} 个无关响应"
                    )));
                }
            }
            if attempts >= self.retries {
                return Err(HidError::Timeout {
                    operation: operation.to_string(),
                    elapsed: started.elapsed(),
                });
            }
            attempts += 1;
            self.retries_used += 1;
            tracing::warn!(operation, attempt = attempts, "响应超时，重发数据包");
        }
    }

    /// Execute a read operation: send every fragment in order and reassemble
    /// the payload returned by the device.
    pub fn read_payload(
        &mut self,
        requests: &[Frame],
        total_len: usize,
        operation: &str,
    ) -> Result<Vec<u8>, HidError> {
        self.retries_used = 0;
        let mut responses = Vec::with_capacity(requests.len());
        for request in requests {
            responses.push(self.command(request, operation)?);
        }
        let payload = reassemble(&responses, total_len);
        if payload.len() < total_len {
            return Err(HidError::ShortResponse {
                expected: total_len,
                actual: payload.len(),
            });
        }
        Ok(payload)
    }

    /// Execute a write operation: every fragment must be acknowledged.
    pub fn write_plan(
        &mut self,
        requests: &[Frame],
        operation: &str,
    ) -> Result<TransferStats, HidError> {
        self.retries_used = 0;
        let started = Instant::now();
        for request in requests {
            self.command(request, operation)?;
        }
        Ok(TransferStats {
            frames: requests.len(),
            retries: self.retries_used,
            elapsed: started.elapsed(),
        })
    }

    /// Send one request report and optionally tolerate immediate USB detach /
    /// response loss when the firmware re-enumerates (e.g. changing wired
    /// polling rate via `SET_GAME_MODE`). Returns `Ok(true)` if the device
    /// disconnected or timed out after accepting the report.
    pub fn write_potentially_reenumerating(
        &mut self,
        request: &Frame,
        allow_reenum: bool,
        operation: &str,
    ) -> Result<bool, HidError> {
        if !allow_reenum {
            self.command(request, operation)?;
            return Ok(false);
        }
        let expected_cmd = request[1];
        let expected_addr = u16::from_le_bytes([request[3], request[4]]);
        match self.backend.write_frame(request) {
            Ok(()) => {}
            // The device may detach while the report is being written when the
            // firmware re-enumerates immediately after accepting it.
            Err(error) if error.is_disconnect() => return Ok(true),
            Err(error) => return Err(error),
        }
        let deadline = Instant::now() + self.timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(true);
            }
            match self.backend.read_report(remaining) {
                Ok(None) => return Ok(true),
                Ok(Some(raw)) => {
                    let Ok(response) = Response::parse(&raw) else {
                        continue;
                    };
                    if response.is_notification() {
                        if self.notifications.len() < 64 {
                            self.notifications.push(response);
                        }
                        continue;
                    }
                    if response.cmd == expected_cmd
                        && (!self.check_addr || response.addr == expected_addr)
                    {
                        return Ok(false);
                    }
                }
                Err(error) if error.is_disconnect() => return Ok(true),
                Err(error) => return Err(error),
            }
        }
    }

    /// Send one report without waiting for a response (factory reset).
    pub fn fire_and_forget(&mut self, request: &Frame, settle: Duration) -> Result<(), HidError> {
        self.backend.write_frame(request)?;
        std::thread::sleep(settle);
        Ok(())
    }

    /// Drain stale reports from the device.
    pub fn flush_input(&mut self) -> Result<(), HidError> {
        self.notifications.clear();
        self.backend.flush_input()
    }

    /// Convenience: read and decode `GET_DEVICE_INFO`.
    pub fn device_info(&mut self) -> Result<eweadn_proto::DeviceInfo, HidError> {
        let payload = self.read_payload(
            &eweadn_proto::ops::read_device_info(),
            eweadn_proto::ops::DEVICE_INFO_SIZE,
            "GET_DEVICE_INFO",
        )?;
        eweadn_proto::DeviceInfo::decode(&payload)
            .map_err(|error| HidError::Protocol(error.to_string()))
    }

    /// Convenience: read and decode `GET_GAME_MODE`.
    pub fn game_mode(&mut self) -> Result<eweadn_proto::GameMode, HidError> {
        let payload = self.read_payload(
            &eweadn_proto::ops::read_game_mode(),
            eweadn_proto::ops::GAME_MODE_SIZE,
            "GET_GAME_MODE",
        )?;
        eweadn_proto::GameMode::decode(&payload)
            .map_err(|error| HidError::Protocol(error.to_string()))
    }

    /// Convenience: read and decode `GET_LED_EFFECT`.
    pub fn led_effect(&mut self) -> Result<eweadn_proto::LedEffect, HidError> {
        let payload = self.read_payload(
            &eweadn_proto::ops::read_led_effect(),
            eweadn_proto::ops::LED_EFFECT_SIZE,
            "GET_LED_EFFECT",
        )?;
        eweadn_proto::LedEffect::decode(&payload)
            .map_err(|error| HidError::Protocol(error.to_string()))
    }

    /// Convenience: read and decode the full key table.
    pub fn key_table(&mut self) -> Result<eweadn_proto::KeyTable, HidError> {
        let payload = self.read_payload(
            &eweadn_proto::ops::read_key_table(),
            eweadn_proto::KEY_TABLE_SIZE,
            "GET_KEY",
        )?;
        eweadn_proto::KeyTable::decode(&payload)
            .map_err(|error| HidError::Protocol(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockDevice;
    use eweadn_proto::{ops, Rgb};

    #[test]
    fn reads_device_info_from_mock() {
        let mut session = Session::new(MockDevice::new());
        let info = session.device_info().unwrap();
        assert_eq!(info.vendor_id, eweadn_proto::VENDOR_ID);
        assert_eq!(info.product_id, eweadn_proto::PID_WIRED);
        assert_eq!(info.firmware_version, "1.08");
    }

    #[test]
    fn writes_led_then_reads_back() {
        let mut session = Session::new(MockDevice::new());
        let effect = eweadn_proto::LedEffect {
            mode: 7,
            rgb: Rgb::new(10, 20, 30),
            brightness: 3,
            speed: 4,
            ..Default::default()
        };
        let stats = session
            .write_plan(&ops::write_led_effect(&effect), "SET_LED_EFFECT")
            .unwrap();
        assert_eq!(stats.frames, 1);
        let read_back = session.led_effect().unwrap();
        assert_eq!(read_back, effect);
    }

    #[test]
    fn writes_full_key_table() {
        let mut session = Session::new(MockDevice::new());
        let mut table = eweadn_proto::KeyTable::factory_default();
        table
            .set_action(49, &eweadn_proto::Action::Keyboard { usage: 0x2A })
            .unwrap();
        let stats = session
            .write_plan(&ops::write_key_table(&table), "SET_KEY")
            .unwrap();
        assert_eq!(stats.frames, 10);
        let read_back = session.key_table().unwrap();
        assert_eq!(read_back, table);
    }

    #[test]
    fn retries_after_dropped_response() {
        let mut mock = MockDevice::new();
        mock.fail_next_reports(1);
        let mut session = Session::new(mock).with_options(Duration::from_millis(50), 1);
        let effect = eweadn_proto::LedEffect {
            mode: 2,
            ..Default::default()
        };
        let stats = session
            .write_plan(&ops::write_led_effect(&effect), "SET_LED_EFFECT")
            .unwrap();
        assert_eq!(stats.retries, 1);
    }

    #[test]
    fn times_out_when_responses_never_arrive() {
        let mut mock = MockDevice::new();
        mock.fail_next_reports(100);
        let mut session = Session::new(mock).with_options(Duration::from_millis(30), 1);
        let error = session
            .read_payload(&ops::read_led_effect(), 16, "GET_LED_EFFECT")
            .unwrap_err();
        assert!(matches!(error, HidError::Timeout { .. }));
    }

    #[test]
    fn skips_notifications_while_waiting() {
        let mut mock = MockDevice::new();
        mock.enqueue_notification(0xFC, 0x04);
        let mut session = Session::new(mock);
        let info = session.device_info().unwrap();
        assert_eq!(info.vendor_id, eweadn_proto::VENDOR_ID);
        let notifications = session.take_notifications();
        assert_eq!(notifications.len(), 1);
        assert_eq!(notifications[0].cmd, 0xFC);
    }

    #[test]
    fn reads_game_mode_from_mock() {
        let mut session = Session::new(MockDevice::new());
        let mode = session.game_mode().unwrap();
        assert_eq!(mode.sleep_time_min, 3);
        assert_eq!(mode.report_rate, 3);
    }

    #[test]
    fn factory_reset_is_fire_and_forget() {
        let mut session =
            Session::new(MockDevice::new()).with_options(Duration::from_millis(50), 0);
        session
            .fire_and_forget(
                &ops::factory_reset(ops::FactoryReset::All),
                Duration::from_millis(10),
            )
            .unwrap();
    }

    #[test]
    fn ignores_mismatched_address_by_default() {
        let mut mock = MockDevice::new();
        let frames = ops::read_key_table();
        // Queue a response at addr=56 ahead of addr=0 to exercise address matching.
        mock.write_frame(&frames[1]).unwrap();
        mock.write_frame(&frames[0]).unwrap();
        let mut session = Session::new(mock).with_options(Duration::from_millis(50), 0);
        let response = session.command(&frames[0], "GET_KEY").unwrap();
        assert_eq!(response.addr, 0);
    }

    #[test]
    fn reenumerating_write_succeeds_on_timeout_after_send() {
        let mut mock = MockDevice::new();
        mock.fail_next_reports(1);
        let mut session = Session::new(mock).with_options(Duration::from_millis(30), 0);
        let frame = ops::write_game_mode(&[0u8; 56])[0];
        let detached = session
            .write_potentially_reenumerating(&frame, true, "SET_GAME_MODE")
            .unwrap();
        assert!(detached);
    }
}
