//! Decoded payload structures for the vendor HID configuration channel.

use serde::{Deserialize, Serialize};

use crate::consts::{
    charge_status_name, led_direction_encoding, led_mode_has_direction, work_mode_name, Command,
    LED_CHECK_CODE, LED_DRIVER_SETTING_FLAG,
};
use crate::{ProtoError, Result};

/// USB product name mapping for the PIDs supported by this driver.
pub fn product_name(pid: u16) -> &'static str {
    match pid {
        crate::consts::PID_WIRED => "EWEADN X87",
        crate::consts::PID_DONGLE_24G => "EWEADN X87 (2.4G)",
        _ => "Huafenda keyboard",
    }
}

/// RGB color used by lighting configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb {
    /// Red channel (0..=255).
    pub r: u8,
    /// Green channel (0..=255).
    pub g: u8,
    /// Blue channel (0..=255).
    pub b: u8,
}

impl Rgb {
    /// Own color.
    pub const WHITE: Rgb = Rgb {
        r: 255,
        g: 255,
        b: 255,
    };
    /// Black / off.
    pub const BLACK: Rgb = Rgb { r: 0, g: 0, b: 0 };

    /// Construct a color.
    pub const fn new(r: u8, g: u8, b: u8) -> Rgb {
        Rgb { r, g, b }
    }

    /// `#RRGGBB` representation.
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Parse `#RRGGBB` / `RRGGBB`.
    pub fn from_hex(text: &str) -> Option<Rgb> {
        let text = text.trim().trim_start_matches('#');
        if text.len() != 6 {
            return None;
        }
        let value = u32::from_str_radix(text, 16).ok()?;
        Some(Rgb {
            r: (value >> 16) as u8,
            g: (value >> 8) as u8,
            b: value as u8,
        })
    }
}

/// Decoded `GET_DEVICE_INFO` (0x10) payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// Vendor id reported by the firmware.
    pub vendor_id: u16,
    /// Product id reported by the firmware.
    pub product_id: u16,
    /// Marketing name derived from the PID.
    pub model: String,
    /// Firmware version, e.g. `1.08`.
    pub firmware_version: String,
    /// Manufacturer id used by the vendor SDK for model disambiguation.
    pub manufacturer: u16,
    /// Product id used by the vendor SDK for model disambiguation.
    pub product: u16,
    /// Transport: 0 = USB, 1 = Bluetooth, 2 = 2.4G.
    pub work_mode: u8,
    /// Human readable transport mode.
    pub work_mode_name: String,
    /// Raw battery level byte reported by the firmware (0..=100).
    ///
    /// Wired firmware often reports `0` here even when the battery is full, so
    /// use `battery_percent` for display purposes.
    pub battery_level: u8,
    /// Normalized battery percentage for display. `None` when the firmware does
    /// not expose a real level — which is the normal case on wired USB (the
    /// level byte stays 0 even when the charge state says full).
    pub battery_percent: Option<u8>,
    /// Charging state: 0 idle, 1 charging, 2 full.
    pub charge_status: u8,
    /// Human readable charging state.
    pub charge_status_name: String,
    /// Raw axis info word (magnetic switch boards).
    pub axis_info: u16,
    /// Maximum TFT animation frames.
    pub tft_max_frames: u16,
    /// Maximum GIF frames.
    pub gif_max_frames: u16,
    /// Maximum LED animation frames.
    pub led_max_frames: u16,
    /// TFT orientation byte.
    pub tft_direction: u8,
    /// RT precision byte.
    pub rt_precision: u8,
    /// Firmware framework generation.
    pub frame_version: u8,
    /// Lighting engine generation.
    pub lighting_version: u8,
    /// 0 = healthy, 1 = corrupted.
    pub firmware_status: u8,
}

impl DeviceInfo {
    /// Decode the 56-byte `GET_DEVICE_INFO` payload.
    pub fn decode(payload: &[u8]) -> Result<DeviceInfo> {
        if payload.len() < 33 {
            return Err(ProtoError::MalformedPayload {
                command: "GET_DEVICE_INFO",
                message: "payload shorter than 33 bytes",
            });
        }
        let vendor_id = u16::from_le_bytes([payload[4], payload[5]]);
        let product_id = u16::from_le_bytes([payload[6], payload[7]]);
        // BCD-ish version encoding used by the SDK: low nibble + high nibble *
        // 10 + third digit * 100, divided by 100.
        let version_value = u32::from(payload[8] & 0x0F)
            + u32::from(payload[8] >> 4) * 10
            + u32::from(payload[9]) * 100;
        let firmware_version = format!("{:.2}", f64::from(version_value) / 100.0);
        let manufacturer = u16::from_le_bytes([payload[12], payload[13]]);
        let product = u16::from_le_bytes([payload[14], payload[15]]);
        let work_mode = payload[16];
        let battery_level = payload[17];
        let charge_status = payload[18];
        // Battery capacity is only reported on wireless transports. Wired
        // firmware keeps the level byte at 0; do not turn that (or the
        // "charge status: full" flag) into a fake percentage.
        let battery_percent = if work_mode != 0 && battery_level > 0 {
            Some(battery_level.min(100))
        } else {
            None
        };
        let axis_info = u16::from_le_bytes([payload[20], payload[21]]);
        let tft_max_frames = u16::from_le_bytes([payload[22], payload[23]]);
        let gif_max_frames = u16::from_le_bytes([payload[24], payload[25]]);
        let led_max_frames = u16::from_le_bytes([payload[26], payload[27]]);
        Ok(DeviceInfo {
            vendor_id,
            product_id,
            model: product_name(product_id).to_string(),
            firmware_version,
            manufacturer,
            product,
            work_mode,
            work_mode_name: work_mode_name(work_mode).to_string(),
            battery_level,
            battery_percent,
            charge_status,
            charge_status_name: charge_status_name(charge_status).to_string(),
            axis_info,
            tft_max_frames,
            gif_max_frames,
            led_max_frames,
            tft_direction: payload[28],
            rt_precision: payload[29],
            frame_version: payload[30],
            lighting_version: payload[31],
            firmware_status: payload[32],
        })
    }

    /// Whether the board reports a healthy firmware image.
    pub fn firmware_healthy(&self) -> bool {
        self.firmware_status == 0
    }

    /// Parse `firmware_version` (`"1.23"`) into `(major, minor)`.
    pub fn firmware_version_tuple(&self) -> Option<(u16, u16)> {
        let (major, minor) = self.firmware_version.trim().split_once('.')?;
        Some((major.parse().ok()?, minor.parse().ok()?))
    }

    /// Classic X87 enables hardware SOCD starting from firmware `1.23`.
    pub fn supports_socd(&self) -> bool {
        self.firmware_version_tuple()
            .is_some_and(|version| version >= (1, 23))
    }
}

/// Performance / system configuration (`GET_GAME_MODE` 0x11, `SET_GAME_MODE` 0x21).
///
/// Writes are read-modify-write: reserved bytes read from the keyboard are
/// preserved so that unrelated firmware settings are not clobbered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameMode {
    /// Windows key lock.
    pub win_lock: bool,
    /// Fn layer switch byte.
    pub fn_switch: bool,
    /// Wireless sleep timeout in minutes, 0 = never.
    pub sleep_time_min: u8,
    /// Debounce level (1..=5).
    pub debounce_level: u8,
    /// Polling rate selector: 0=125 Hz, 1=250 Hz, 2=500 Hz, 3=1000 Hz.
    pub report_rate: u8,
    /// System mode: 0 = Windows, 1 = macOS.
    pub system_mode: u8,
    /// TFT clock format (0 = 24h, 1 = 12h), only on boards with a screen.
    pub tft_display_time: u8,
    /// Raw magnetic-switch top dead zone byte.
    pub top_dead_zone: u8,
    /// Raw magnetic-switch bottom dead zone byte.
    pub bottom_dead_zone: u8,
    /// Raw scan rate byte.
    pub scan_rate: u8,
    /// Raw stability mode byte.
    pub stability_mode: u8,
    /// Raw auto calibration byte.
    pub auto_calibration: u8,
}

impl Default for GameMode {
    fn default() -> Self {
        GameMode {
            win_lock: false,
            fn_switch: false,
            sleep_time_min: 3,
            debounce_level: 3,
            report_rate: 3,
            system_mode: 0,
            tft_display_time: 0,
            top_dead_zone: 0,
            bottom_dead_zone: 0,
            scan_rate: 0,
            stability_mode: 0,
            auto_calibration: 0,
        }
    }
}

impl GameMode {
    /// Decode the 56-byte `GET_GAME_MODE` payload.
    pub fn decode(payload: &[u8]) -> Result<GameMode> {
        if payload.len() < 15 {
            return Err(ProtoError::MalformedPayload {
                command: "GET_GAME_MODE",
                message: "payload shorter than 15 bytes",
            });
        }
        Ok(GameMode {
            win_lock: payload[1] != 0,
            fn_switch: payload[2] != 0,
            sleep_time_min: payload[3],
            debounce_level: payload[4],
            report_rate: payload[5],
            system_mode: payload[6],
            tft_display_time: payload[7],
            top_dead_zone: payload[8],
            bottom_dead_zone: payload[9],
            scan_rate: payload[10],
            stability_mode: payload[11],
            auto_calibration: payload[14],
        })
    }

    /// Write the known fields into an existing 56-byte payload, preserving all
    /// bytes the driver does not own (dead zones, scan rate, ... are kept as
    /// they were read from the device and overwritten only when non-zero).
    pub fn write_into(&self, payload: &mut [u8; 56]) {
        payload[1] = u8::from(self.win_lock);
        payload[2] = u8::from(self.fn_switch);
        payload[3] = self.sleep_time_min;
        payload[4] = self.debounce_level;
        payload[5] = self.report_rate;
        payload[6] = self.system_mode;
        payload[7] = self.tft_display_time;
        // Magnetic-switch only fields: never clobber a value the device
        // reported unless the caller explicitly set one.
        if self.top_dead_zone != 0 {
            payload[8] = self.top_dead_zone;
        }
        if self.bottom_dead_zone != 0 {
            payload[9] = self.bottom_dead_zone;
        }
        if self.scan_rate != 0 {
            payload[10] = self.scan_rate;
        }
        if self.stability_mode != 0 {
            payload[11] = self.stability_mode;
        }
        if self.auto_calibration != 0 {
            payload[14] = self.auto_calibration;
        }
    }

    /// Polling rate in Hz.
    pub fn polling_rate_hz(&self) -> u16 {
        crate::consts::polling_rate_hz(self.report_rate).unwrap_or(0)
    }

    /// Validate the fields exposed by the GUI.
    pub fn validate(&self) -> Result<()> {
        if self.sleep_time_min > 30 {
            return Err(ProtoError::MalformedPayload {
                command: "SET_GAME_MODE",
                message: "sleep timeout must be 0..=30 minutes",
            });
        }
        if !(1..=5).contains(&self.debounce_level) {
            return Err(ProtoError::MalformedPayload {
                command: "SET_GAME_MODE",
                message: "debounce level must be 1..=5",
            });
        }
        if self.report_rate > 3 {
            return Err(ProtoError::MalformedPayload {
                command: "SET_GAME_MODE",
                message: "report rate must be 0..=3",
            });
        }
        if self.system_mode > 1 {
            return Err(ProtoError::MalformedPayload {
                command: "SET_GAME_MODE",
                message: "system mode must be 0 (Windows) or 1 (macOS)",
            });
        }
        Ok(())
    }
}

/// Main lighting effect configuration (`GET_LED_EFFECT` 0x13 / `SET_LED_EFFECT` 0x23).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedEffect {
    /// Lighting mode, see the catalog for the supported values.
    pub mode: u8,
    /// Primary color.
    pub rgb: Rgb,
    /// Secondary color (used by some animated modes).
    pub secondary_rgb: Rgb,
    /// 0 = single color, 1 = rainbow / color cycle.
    pub color_mode: u8,
    /// Hardware brightness level (1..=5).
    pub brightness: u8,
    /// Animation speed level (1..=5).
    pub speed: u8,
    /// Animation direction; ignored by modes without a direction.
    pub backward: bool,
    /// Sub-mode used by the heartbeat effect (`mode == 0xFE`).
    pub effect_mode_type: u8,
}

impl Default for LedEffect {
    fn default() -> Self {
        LedEffect {
            mode: 1,
            rgb: Rgb::WHITE,
            secondary_rgb: Rgb::BLACK,
            color_mode: 0,
            brightness: 5,
            speed: 5,
            backward: false,
            effect_mode_type: 0,
        }
    }
}

impl LedEffect {
    /// Decode the 16-byte `GET_LED_EFFECT` payload.
    pub fn decode(payload: &[u8]) -> Result<LedEffect> {
        if payload.len() < 13 {
            return Err(ProtoError::MalformedPayload {
                command: "GET_LED_EFFECT",
                message: "payload shorter than 13 bytes",
            });
        }
        let mode = payload[0];
        let direction = payload[11];
        let backward = match mode {
            0x0A => direction == 2,
            0x0B | 0x0C | 0x10 | 0x12 => direction == 1,
            _ => false,
        };
        Ok(LedEffect {
            mode,
            rgb: Rgb::new(payload[1], payload[2], payload[3]),
            secondary_rgb: Rgb::new(payload[5], payload[6], payload[7]),
            color_mode: payload[8],
            brightness: payload[9].clamp(1, 5),
            speed: payload[10].clamp(1, 5),
            backward,
            effect_mode_type: payload[12],
        })
    }

    /// Encode the 16-byte `SET_LED_EFFECT` payload (including driver flag and
    /// `0xAA 0x55` check code).
    pub fn encode(&self) -> [u8; 16] {
        let mut payload = [0u8; 16];
        payload[0] = self.mode;
        payload[1] = self.rgb.r;
        payload[2] = self.rgb.g;
        payload[3] = self.rgb.b;
        payload[4] = LED_DRIVER_SETTING_FLAG;
        payload[5] = self.secondary_rgb.r;
        payload[6] = self.secondary_rgb.g;
        payload[7] = self.secondary_rgb.b;
        payload[8] = self.color_mode;
        payload[9] = self.brightness.clamp(0, 5);
        payload[10] = self.speed.clamp(0, 5);
        payload[11] = led_direction_encoding(self.mode, self.backward);
        payload[12] = if self.mode == 0xFE {
            self.effect_mode_type
        } else {
            0
        };
        payload[14] = LED_CHECK_CODE[0];
        payload[15] = LED_CHECK_CODE[1];
        payload
    }

    /// Effect that switches the LEDs off.
    pub fn off() -> LedEffect {
        LedEffect {
            mode: 0,
            rgb: Rgb::BLACK,
            secondary_rgb: Rgb::BLACK,
            color_mode: 0,
            // Firmware validates brightness/speed as 1..=5 even in off mode.
            brightness: 1,
            speed: 1,
            backward: false,
            effect_mode_type: 0,
        }
    }

    /// Whether this effect disables the LEDs.
    pub fn is_off(&self) -> bool {
        self.mode == 0
    }

    /// Whether the current mode reacts to the direction toggle.
    pub fn has_direction(&self) -> bool {
        led_mode_has_direction(self.mode)
    }

    /// Validate user supplied values.
    pub fn validate(&self) -> Result<()> {
        if !(1..=5).contains(&self.brightness) {
            return Err(ProtoError::MalformedPayload {
                command: "SET_LED_EFFECT",
                message: "brightness must be 1..=5",
            });
        }
        if !(1..=5).contains(&self.speed) {
            return Err(ProtoError::MalformedPayload {
                command: "SET_LED_EFFECT",
                message: "speed must be 1..=5",
            });
        }
        if self.color_mode > 1 {
            return Err(ProtoError::MalformedPayload {
                command: "SET_LED_EFFECT",
                message: "color mode must be 0 or 1",
            });
        }
        if self.mode == 0xFE && self.effect_mode_type > 3 {
            return Err(ProtoError::MalformedPayload {
                command: "SET_LED_EFFECT",
                message: "heartbeat effect_mode_type must be 0..=3",
            });
        }
        Ok(())
    }
}

/// One entry of the per-key RGB table (`GET_CUSTOM_LED_DATA` 0x14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedColorEntry {
    /// LED / key index as stored by the firmware.
    pub led_id: u8,
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
}

/// Decode the 512-byte custom LED table.
pub fn decode_custom_led_table(payload: &[u8]) -> Result<Vec<LedColorEntry>> {
    if payload.len() < crate::consts::CUSTOM_LED_TABLE_SIZE {
        return Err(ProtoError::MalformedPayload {
            command: "GET_CUSTOM_LED_DATA",
            message: "payload shorter than 512 bytes",
        });
    }
    Ok((0..crate::consts::KEY_SLOT_COUNT)
        .map(|index| LedColorEntry {
            led_id: payload[index * 4],
            r: payload[index * 4 + 1],
            g: payload[index * 4 + 2],
            b: payload[index * 4 + 3],
        })
        .collect())
}

/// Encode the 512-byte custom LED table.
pub fn encode_custom_led_table(
    entries: &[LedColorEntry],
) -> [u8; crate::consts::CUSTOM_LED_TABLE_SIZE] {
    let mut payload = [0u8; crate::consts::CUSTOM_LED_TABLE_SIZE];
    for (index, entry) in entries
        .iter()
        .take(crate::consts::KEY_SLOT_COUNT)
        .enumerate()
    {
        payload[index * 4] = index as u8;
        payload[index * 4 + 1] = entry.r;
        payload[index * 4 + 2] = entry.g;
        payload[index * 4 + 3] = entry.b;
    }
    payload
}

/// Asynchronous notification sub-types carried in byte 2 of `0xFA..=0xFD` reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notification {
    /// `0xFC` sub-type `0x04`: 2.4G link lost.
    DongleDisconnected,
    /// `0xFC` sub-type `0x05`: device reset.
    DeviceReset,
    /// `0xFC` sub-type `0x06`: device entering sleep.
    Sleeping,
    /// Any other notification.
    Other { cmd: u8, sub_type: u8 },
}

impl Notification {
    /// Decode from a parsed response.
    pub fn from_response(response: &crate::frame::Response) -> Option<Notification> {
        let command = response.command()?;
        if !command.is_notification() {
            return None;
        }
        Some(match (response.cmd, response.len_or_type) {
            (0xFC, 0x04) => Notification::DongleDisconnected,
            (0xFC, 0x05) => Notification::DeviceReset,
            (0xFC, 0x06) => Notification::Sleeping,
            (cmd, sub_type) => Notification::Other { cmd, sub_type },
        })
    }
}

/// Human readable summary of a request for verbose logging.
pub fn describe_request(frame: &[u8]) -> String {
    match crate::frame::RequestView::parse(frame) {
        Ok(view) => {
            let command = Command::from_id(view.cmd)
                .map(Command::name)
                .unwrap_or("UNKNOWN");
            format!(
                "cmd={command}(0x{:02X}) addr={} len={} last={}",
                view.cmd, view.addr, view.content_len, view.is_last
            )
        }
        Err(error) => format!("invalid request frame: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device_info_payload() -> [u8; 56] {
        let mut payload = [0u8; 56];
        payload[4..6].copy_from_slice(&0x0C45u16.to_le_bytes());
        payload[6..8].copy_from_slice(&0x8006u16.to_le_bytes());
        payload[8] = 0x08; // 0.08?
        payload[9] = 1; // 1.08
        payload[12..14].copy_from_slice(&0u16.to_le_bytes());
        payload[14..16].copy_from_slice(&5u16.to_le_bytes());
        payload[16] = 2;
        payload[17] = 87;
        payload[18] = 1;
        payload[20..22].copy_from_slice(&0x1234u16.to_le_bytes());
        payload[30] = 1;
        payload[31] = 1;
        payload
    }

    #[test]
    fn decode_device_info() {
        let info = DeviceInfo::decode(&device_info_payload()).unwrap();
        assert_eq!(info.vendor_id, 0x0C45);
        assert_eq!(info.product_id, 0x8006);
        assert_eq!(info.model, "EWEADN X87");
        assert_eq!(info.firmware_version, "1.08");
        assert_eq!(info.product, 5);
        assert_eq!(info.work_mode, 2);
        assert_eq!(info.work_mode_name, "2.4G");
        assert_eq!(info.battery_level, 87);
        assert_eq!(info.battery_percent, Some(87));
        assert_eq!(info.charge_status_name, "charging");
        assert_eq!(info.axis_info, 0x1234);
        assert!(info.firmware_healthy());
    }

    #[test]
    fn wired_battery_is_unknown_even_when_charge_state_says_full() {
        // Wired firmware 1.23 reports battery_level=0 + charge_status=full;
        // capacity is not readable over USB, so the normalized value stays
        // unknown instead of pretending to be 100%.
        let mut payload = device_info_payload();
        payload[16] = 0; // USB
        payload[17] = 0;
        payload[18] = 2; // full
        let info = DeviceInfo::decode(&payload).unwrap();
        assert_eq!(info.battery_percent, None);
        assert_eq!(info.charge_status_name, "full");
    }

    #[test]
    fn unknown_wireless_battery_is_none() {
        let mut payload = device_info_payload();
        payload[16] = 2; // 2.4G
        payload[17] = 0;
        payload[18] = 0;
        let info = DeviceInfo::decode(&payload).unwrap();
        assert_eq!(info.battery_percent, None);
    }

    #[test]
    fn wireless_battery_level_is_clamped_to_one_hundred() {
        let mut payload = device_info_payload();
        payload[16] = 2; // 2.4G
        payload[17] = 200;
        payload[18] = 0;
        let info = DeviceInfo::decode(&payload).unwrap();
        assert_eq!(info.battery_percent, Some(100));
    }

    #[test]
    fn game_mode_roundtrip_preserves_unknown_bytes() {
        let mut payload = [0u8; 56];
        for (index, byte) in payload.iter_mut().enumerate() {
            *byte = index as u8;
        }
        let mode = GameMode::decode(&payload).unwrap();
        assert_eq!(mode.sleep_time_min, 3);
        assert_eq!(mode.report_rate, 5);
        let mut target = [0u8; 56];
        target[0] = 0xEE;
        target[12] = 0xDD;
        mode.write_into(&mut target);
        assert_eq!(target[0], 0xEE);
        assert_eq!(target[12], 0xDD);
        assert_eq!(target[3], 3);
        assert_eq!(target[4], 4);
        assert_eq!(target[5], 5);
    }

    #[test]
    fn led_effect_golden_payload() {
        let effect = LedEffect {
            mode: 0x01,
            rgb: Rgb::new(255, 0, 0),
            brightness: 5,
            speed: 5,
            ..LedEffect::default()
        };
        let encoded = effect.encode();
        assert_eq!(
            encoded,
            [
                0x01, 0xFF, 0x00, 0x00, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x05, 0x05, 0x00, 0x00, 0x00,
                0xAA, 0x55
            ]
        );
        let decoded = LedEffect::decode(&encoded).unwrap();
        assert_eq!(decoded.rgb, Rgb::new(255, 0, 0));
        assert_eq!(decoded.brightness, 5);
    }

    #[test]
    fn led_direction_depends_on_mode() {
        let mut effect = LedEffect {
            mode: 0x0A,
            backward: true,
            ..LedEffect::default()
        };
        assert_eq!(effect.encode()[11], 2);
        effect.backward = false;
        assert_eq!(effect.encode()[11], 3);
        effect.mode = 0x0B;
        effect.backward = true;
        assert_eq!(effect.encode()[11], 1);
        effect.mode = 0x01;
        assert_eq!(effect.encode()[11], 0);
    }

    #[test]
    fn off_effect_is_valid_and_encodes_mode_zero() {
        let effect = LedEffect::off();
        effect.validate().unwrap();
        assert!(effect.is_off());
        let encoded = effect.encode();
        assert_eq!(encoded[0], 0);
        assert_eq!(encoded[14], 0xAA);
        assert_eq!(encoded[15], 0x55);
    }

    #[test]
    fn led_validation() {
        let effect = LedEffect {
            brightness: 0,
            ..LedEffect::default()
        };
        assert!(effect.validate().is_err());

        let mut heartbeat = LedEffect {
            mode: 0xFE,
            effect_mode_type: 3,
            ..LedEffect::default()
        };
        assert!(heartbeat.validate().is_ok());
        heartbeat.effect_mode_type = 4;
        assert!(heartbeat.validate().is_err());
    }

    #[test]
    fn firmware_socd_version_gate() {
        let mut info = DeviceInfo::decode(&device_info_payload()).unwrap();
        assert_eq!(info.firmware_version_tuple(), Some((1, 8)));
        assert!(!info.supports_socd());
        info.firmware_version = "1.23".to_string();
        assert!(info.supports_socd());
        info.firmware_version = "2.00".to_string();
        assert!(info.supports_socd());
    }

    #[test]
    fn custom_led_table_roundtrip() {
        let entries: Vec<LedColorEntry> = (0..128u8)
            .map(|index| LedColorEntry {
                led_id: index,
                r: index,
                g: index.wrapping_mul(2),
                b: index.wrapping_mul(3),
            })
            .collect();
        let payload = encode_custom_led_table(&entries);
        let decoded = decode_custom_led_table(&payload).unwrap();
        assert_eq!(decoded, entries);
    }

    #[test]
    fn rgb_hex_roundtrip() {
        let color = Rgb::new(0x12, 0xAB, 0xFF);
        assert_eq!(color.to_hex(), "#12ABFF");
        assert_eq!(Rgb::from_hex("#12abff"), Some(color));
        assert_eq!(Rgb::from_hex("nope"), None);
    }
}
