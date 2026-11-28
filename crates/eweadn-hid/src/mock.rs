//! In-process firmware emulator.
//!
//! Used by unit tests, by the daemon `--mock` mode (`EWEADN_MOCK=1`) and by the
//! GUI demo mode so the whole stack can be exercised without hardware.  The
//! emulator implements the same request/response semantics as the real device:
//! every output report is answered with a `0x55` report, fragmented writes are
//! accumulated until the "is last" flag and then committed.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use eweadn_proto::{
    Command, Frame, GameMode, KeyTable, LedEffect, Response, KEY_TABLE_SIZE, PID_DONGLE_24G,
    PID_WIRED, REPORT_SIZE, VENDOR_ID,
};

use crate::error::HidError;
use crate::transport::{BackendKind, HidBackend};

/// Emulated persistent device state.
#[derive(Debug, Clone)]
pub struct MockState {
    /// Raw `GET_DEVICE_INFO` payload.
    pub device_info: [u8; 56],
    /// Raw `GET_GAME_MODE` payload.
    pub game_mode: [u8; 56],
    /// Raw `GET_LED_EFFECT` payload.
    pub led: [u8; 16],
    /// Raw 512-byte key table.
    pub key_table: [u8; KEY_TABLE_SIZE],
    /// Raw 512-byte per-key RGB table.
    pub custom_led: [u8; KEY_TABLE_SIZE],
    /// Raw macro area (pointer table + bodies).
    pub macro_area: Vec<u8>,
}

impl MockState {
    /// Decoded device info.
    pub fn info(&self) -> eweadn_proto::DeviceInfo {
        eweadn_proto::DeviceInfo::decode(&self.device_info).expect("mock device info is valid")
    }

    /// Decoded LED effect.
    pub fn led_effect(&self) -> LedEffect {
        LedEffect::decode(&self.led).expect("mock led payload is valid")
    }

    /// Decoded game mode.
    pub fn game_mode(&self) -> GameMode {
        GameMode::decode(&self.game_mode).expect("mock game mode payload is valid")
    }

    /// Decoded key table.
    pub fn keys(&self) -> KeyTable {
        KeyTable::decode(&self.key_table).expect("mock key table is valid")
    }
}

/// A fake keyboard implementing [`HidBackend`].
#[derive(Debug)]
pub struct MockDevice {
    state: MockState,
    queue: VecDeque<(Instant, Vec<u8>)>,
    pending_key_table: Vec<u8>,
    pending_custom_led: Vec<u8>,
    pending_macro: Vec<u8>,
    latency: Duration,
    fail_next: usize,
    disconnected: bool,
    frames_written: usize,
}

impl Default for MockDevice {
    fn default() -> Self {
        MockDevice::new()
    }
}

impl MockDevice {
    /// Create a wired mock keyboard with factory defaults.
    pub fn new() -> MockDevice {
        MockDevice::with_product(PID_WIRED)
    }

    /// Create a 2.4G mock keyboard (battery 87%, charging).
    pub fn new_24g() -> MockDevice {
        MockDevice::with_product(PID_DONGLE_24G)
    }

    fn with_product(product_id: u16) -> MockDevice {
        let mut device_info = [0u8; 56];
        device_info[4..6].copy_from_slice(&VENDOR_ID.to_le_bytes());
        device_info[6..8].copy_from_slice(&product_id.to_le_bytes());
        device_info[8] = 0x08;
        device_info[9] = 0x01;
        device_info[14..16].copy_from_slice(&5u16.to_le_bytes());
        let (work_mode, battery, charge) = if product_id == PID_DONGLE_24G {
            (2u8, 87u8, 1u8)
        } else {
            (0u8, 100u8, 0u8)
        };
        device_info[16] = work_mode;
        device_info[17] = battery;
        device_info[18] = charge;
        device_info[30] = 1;
        device_info[31] = 1;

        let mut game_mode = [0u8; 56];
        game_mode[3] = 3;
        game_mode[4] = 3;
        game_mode[5] = 3;

        let key_table = KeyTable::factory_default().encode();
        MockDevice {
            state: MockState {
                device_info,
                game_mode,
                led: LedEffect::default().encode(),
                key_table,
                custom_led: [0u8; KEY_TABLE_SIZE],
                macro_area: Vec::new(),
            },
            queue: VecDeque::new(),
            pending_key_table: Vec::new(),
            pending_custom_led: Vec::new(),
            pending_macro: Vec::new(),
            latency: Duration::ZERO,
            fail_next: 0,
            disconnected: false,
            frames_written: 0,
        }
    }

    /// Emulated persistent state.
    pub fn state(&self) -> &MockState {
        &self.state
    }

    /// Number of output reports received so far.
    pub fn frames_written(&self) -> usize {
        self.frames_written
    }

    /// Drop the next `count` responses to exercise retry logic.
    pub fn fail_next_reports(&mut self, count: usize) {
        self.fail_next = count;
    }

    /// Add artificial response latency.
    pub fn set_latency(&mut self, latency: Duration) {
        self.latency = latency;
    }

    /// Simulate the keyboard being unplugged.
    pub fn disconnect(&mut self) {
        self.disconnected = true;
    }

    /// Simulate the keyboard being plugged back in.
    pub fn reconnect(&mut self) {
        self.disconnected = false;
    }

    /// Queue a raw async notification (e.g. 2.4G disconnect).
    pub fn enqueue_notification(&mut self, cmd: u8, sub_type: u8) {
        let mut frame = vec![0u8; REPORT_SIZE];
        frame[0] = 0x55;
        frame[1] = cmd;
        frame[2] = sub_type;
        self.queue.push_back((Instant::now(), frame));
    }

    /// Queue an unrelated response with an arbitrary command byte.
    pub fn enqueue_unrelated_response(&mut self, cmd: u8) {
        let mut frame = vec![0u8; REPORT_SIZE];
        frame[0] = 0x55;
        frame[1] = cmd;
        self.queue.push_back((Instant::now(), frame));
    }

    fn push_response(&mut self, cmd: u8, content_len: u8, addr: u16, payload: &[u8]) {
        if self.fail_next > 0 {
            self.fail_next -= 1;
            return;
        }
        let mut frame = vec![0u8; REPORT_SIZE];
        frame[0] = 0x55;
        frame[1] = cmd;
        frame[2] = content_len;
        frame[3] = (addr & 0xFF) as u8;
        frame[4] = (addr >> 8) as u8;
        let copy_len = payload.len().min(eweadn_proto::MAX_PAYLOAD);
        frame[8..8 + copy_len].copy_from_slice(&payload[..copy_len]);
        self.queue.push_back((Instant::now() + self.latency, frame));
    }

    fn read_area(&self, cmd: Command, addr: u16, len: usize) -> Vec<u8> {
        let source: Vec<u8> = match cmd {
            Command::GetDeviceInfo => self.state.device_info.to_vec(),
            Command::GetGameMode => self.state.game_mode.to_vec(),
            Command::GetLedEffect => self.state.led.to_vec(),
            Command::GetKey => self.state.key_table.to_vec(),
            Command::GetCustomLedData => self.state.custom_led.to_vec(),
            Command::GetMacro => self.state.macro_area.clone(),
            _ => Vec::new(),
        };
        let start = (addr as usize).min(source.len());
        let end = (start + len).min(source.len());
        let slice = source[start..end].to_vec();
        if slice.len() < len {
            tracing::debug!(
                cmd = cmd.name(),
                addr,
                len,
                available = slice.len(),
                "mock read is shorter than requested"
            );
        }
        slice
    }

    fn accumulate(target: &mut Vec<u8>, addr: u16, payload: &[u8]) {
        let start = addr as usize;
        let end = start + payload.len();
        if target.len() < end {
            target.resize(end, 0);
        }
        target[start..end].copy_from_slice(payload);
    }

    fn handle_write(&mut self, frame: &Frame) {
        let command = match Command::from_id(frame[1]) {
            Some(command) => command,
            None => {
                tracing::debug!(cmd = format!("{:02X}", frame[1]), "mock: unknown command");
                return;
            }
        };
        let content_len = frame[2] as usize;
        let addr = u16::from_le_bytes([frame[3], frame[4]]);
        let is_last = frame[6] != 0;
        let payload = &frame[8..8 + content_len.min(eweadn_proto::MAX_PAYLOAD)];

        match command {
            Command::GetDeviceInfo
            | Command::GetGameMode
            | Command::GetLedEffect
            | Command::GetKey
            | Command::GetCustomLedData
            | Command::GetMacro => {
                let data = self.read_area(command, addr, content_len);
                if data.len() == content_len {
                    self.push_response(frame[1], frame[2], addr, &data);
                } else {
                    // Real firmware pads short reads with zeroes.
                    let mut padded = data;
                    padded.resize(content_len, 0);
                    self.push_response(frame[1], frame[2], addr, &padded);
                }
            }
            Command::SetKey => {
                MockDevice::accumulate(&mut self.pending_key_table, addr, payload);
                self.push_response(frame[1], frame[2], addr, &[]);
                if is_last {
                    if self.pending_key_table.len() >= KEY_TABLE_SIZE {
                        self.state
                            .key_table
                            .copy_from_slice(&self.pending_key_table[..KEY_TABLE_SIZE]);
                    }
                    self.pending_key_table.clear();
                }
            }
            Command::SetCustomLedData => {
                MockDevice::accumulate(&mut self.pending_custom_led, addr, payload);
                self.push_response(frame[1], frame[2], addr, &[]);
                if is_last {
                    if self.pending_custom_led.len() >= KEY_TABLE_SIZE {
                        self.state
                            .custom_led
                            .copy_from_slice(&self.pending_custom_led[..KEY_TABLE_SIZE]);
                    }
                    self.pending_custom_led.clear();
                }
            }
            Command::SetMacro => {
                MockDevice::accumulate(&mut self.pending_macro, addr, payload);
                self.push_response(frame[1], frame[2], addr, &[]);
                if is_last {
                    self.state.macro_area = std::mem::take(&mut self.pending_macro);
                }
            }
            Command::SetLedEffect => {
                if payload.len() >= 16 {
                    self.state.led.copy_from_slice(&payload[..16]);
                }
                self.push_response(frame[1], frame[2], addr, &[]);
            }
            Command::SetGameMode => {
                if payload.len() >= 56 {
                    self.state.game_mode.copy_from_slice(&payload[..56]);
                }
                self.push_response(frame[1], frame[2], addr, &[]);
            }
            Command::FactoryReset => {
                // The firmware applies the reset without acknowledging the report.
                let info = self.state.device_info;
                self.state = MockState {
                    device_info: info,
                    game_mode: [0u8; 56],
                    led: LedEffect::default().encode(),
                    key_table: KeyTable::factory_default().encode(),
                    custom_led: [0u8; KEY_TABLE_SIZE],
                    macro_area: Vec::new(),
                };
            }
            _ => {
                self.push_response(frame[1], frame[2], addr, &[]);
            }
        }
    }
}

impl HidBackend for MockDevice {
    fn kind(&self) -> BackendKind {
        BackendKind::Mock
    }

    fn description(&self) -> String {
        format!(
            "mock:{}",
            if self.state.info().product_id == PID_DONGLE_24G {
                "x87-2.4g"
            } else {
                "x87-wired"
            }
        )
    }

    fn write_frame(&mut self, frame: &Frame) -> Result<(), HidError> {
        if self.disconnected {
            return Err(HidError::Disconnected);
        }
        self.frames_written += 1;
        self.handle_write(frame);
        Ok(())
    }

    fn read_report(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, HidError> {
        if self.disconnected {
            return Err(HidError::Disconnected);
        }
        let deadline = Instant::now() + timeout;
        loop {
            let ready_at = self.queue.front().map(|(ready_at, _)| *ready_at);
            let Some(ready_at) = ready_at else {
                return Ok(None);
            };
            let now = Instant::now();
            if ready_at <= now {
                return Ok(self.queue.pop_front().map(|(_, frame)| frame));
            }
            let wait = ready_at.saturating_duration_since(now);
            let remaining = deadline.saturating_duration_since(now);
            if remaining.is_zero() {
                return Ok(None);
            }
            std::thread::sleep(wait.min(remaining));
        }
    }

    fn flush_input(&mut self) -> Result<(), HidError> {
        self.queue.clear();
        Ok(())
    }
}

/// Decode the payload of a response frame (used by tests).
pub fn response_payload(response: &Response) -> Vec<u8> {
    response.payload_slice().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Session;
    use eweadn_proto::ops;

    #[test]
    fn device_info_payload_is_consistent() {
        let device = MockDevice::new();
        let info = device.state().info();
        assert_eq!(info.model, "EWEADN X87");
        assert_eq!(info.work_mode_name, "USB");
        assert_eq!(info.battery_level, 100);
        let wireless = MockDevice::new_24g();
        let info = wireless.state().info();
        assert_eq!(info.work_mode_name, "2.4G");
        assert_eq!(info.battery_level, 87);
        assert_eq!(info.charge_status_name, "charging");
    }

    #[test]
    fn led_write_updates_state() {
        let mut mock = MockDevice::new();
        let effect = LedEffect {
            mode: 0x07,
            rgb: eweadn_proto::Rgb::new(1, 2, 3),
            ..Default::default()
        };
        let mut session = Session::new(&mut mock).with_options(Duration::from_millis(100), 0);
        session
            .write_plan(&ops::write_led_effect(&effect), "SET_LED_EFFECT")
            .unwrap();
        // Session borrowed the mock mutably; drop it before inspecting state.
        drop(session);
        assert_eq!(mock.state().led_effect(), effect);
    }

    #[test]
    fn key_table_write_updates_state() {
        let mut mock = MockDevice::new();
        let mut table = KeyTable::factory_default();
        table
            .set_action(49, &eweadn_proto::Action::Keyboard { usage: 0x2A })
            .unwrap();
        {
            let mut session = Session::new(&mut mock).with_options(Duration::from_millis(100), 0);
            session
                .write_plan(&ops::write_key_table(&table), "SET_KEY")
                .unwrap();
        }
        assert_eq!(mock.state().keys(), table);
    }

    #[test]
    fn factory_reset_restores_defaults() {
        let mut mock = MockDevice::new();
        mock.state.game_mode[5] = 0;
        let mut session = Session::new(&mut mock).with_options(Duration::from_millis(100), 0);
        session
            .fire_and_forget(
                &ops::factory_reset(ops::FactoryReset::All),
                Duration::from_millis(5),
            )
            .unwrap();
        drop(session);
        assert_eq!(mock.state().game_mode[5], 0);
        assert_eq!(mock.state().keys(), KeyTable::factory_default());
    }

    #[test]
    fn unplugged_device_errors() {
        let mut mock = MockDevice::new();
        mock.disconnect();
        let frame = ops::read_led_effect()[0];
        let error = mock.write_frame(&frame).unwrap_err();
        assert!(matches!(error, HidError::Disconnected));
        let error = mock.read_report(Duration::from_millis(1)).unwrap_err();
        assert!(matches!(error, HidError::Disconnected));
    }

    #[test]
    fn latency_is_honoured() {
        let mut mock = MockDevice::new();
        mock.set_latency(Duration::from_millis(20));
        let frame = ops::read_led_effect()[0];
        mock.write_frame(&frame).unwrap();
        let started = Instant::now();
        let response = mock.read_report(Duration::from_millis(200)).unwrap();
        assert!(response.is_some());
        assert!(started.elapsed() >= Duration::from_millis(15));
    }

    #[test]
    fn empty_queue_returns_none() {
        let mut mock = MockDevice::new();
        assert!(mock
            .read_report(Duration::from_millis(20))
            .unwrap()
            .is_none());
    }
}
