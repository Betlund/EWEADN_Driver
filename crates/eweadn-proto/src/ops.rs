//! High level request builders for the operations the driver performs.
//!
//! Every function returns the exact 64-byte report sequence to send.  Reads
//! expect one response per report; writes only need the acknowledgement.

use crate::consts::{Command, CUSTOM_LED_TABLE_SIZE, KEY_TABLE_SIZE};
use crate::device::{LedColorEntry, LedEffect};
use crate::frame::{build_frame, build_packets, build_sized_request, Frame};
use crate::keys::KeyTable;

/// Payload size of `GET_DEVICE_INFO` / `GET_GAME_MODE` responses.
pub const DEVICE_INFO_SIZE: usize = 56;
/// Payload size of `GET_GAME_MODE` / `SET_GAME_MODE`.
pub const GAME_MODE_SIZE: usize = 56;
/// Payload size of `GET_LED_EFFECT` / `SET_LED_EFFECT`.
pub const LED_EFFECT_SIZE: usize = 16;

/// `GET_DEVICE_INFO` (0x10) request.
pub fn read_device_info() -> Vec<Frame> {
    build_sized_request(Command::GetDeviceInfo, DEVICE_INFO_SIZE)
}

/// `GET_GAME_MODE` (0x11) request.
pub fn read_game_mode() -> Vec<Frame> {
    build_sized_request(Command::GetGameMode, GAME_MODE_SIZE)
}

/// `SET_GAME_MODE` (0x21) request for a fully prepared 56-byte payload.
pub fn write_game_mode(payload: &[u8]) -> Vec<Frame> {
    vec![build_frame(
        Command::SetGameMode.id(),
        GAME_MODE_SIZE as u8,
        0,
        payload,
        true,
    )]
}

/// `GET_LED_EFFECT` (0x13) request.
pub fn read_led_effect() -> Vec<Frame> {
    build_sized_request(Command::GetLedEffect, LED_EFFECT_SIZE)
}

/// `SET_LED_EFFECT` (0x23) request.
pub fn write_led_effect(effect: &LedEffect) -> Vec<Frame> {
    let payload = effect.encode();
    build_packets(Command::SetLedEffect, &payload, Some(16), 0, true)
}

/// `GET_KEY` (0x12) request: ten reports carrying a 512-byte read.
pub fn read_key_table() -> Vec<Frame> {
    build_sized_request(Command::GetKey, KEY_TABLE_SIZE)
}

/// `SET_KEY` (0x22) request: ten reports carrying the full 512-byte table.
pub fn write_key_table(table: &KeyTable) -> Vec<Frame> {
    build_packets(
        Command::SetKey,
        &table.encode(),
        Some(KEY_TABLE_SIZE),
        0,
        true,
    )
}

/// `GET_CUSTOM_LED_DATA` (0x14) request.
pub fn read_custom_led_table() -> Vec<Frame> {
    build_sized_request(Command::GetCustomLedData, CUSTOM_LED_TABLE_SIZE)
}

/// `SET_CUSTOM_LED_DATA` (0x24) request.
pub fn write_custom_led_table(entries: &[LedColorEntry]) -> Vec<Frame> {
    let payload = crate::device::encode_custom_led_table(entries);
    build_packets(
        Command::SetCustomLedData,
        &payload,
        Some(CUSTOM_LED_TABLE_SIZE),
        0,
        true,
    )
}

/// Factory reset variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FactoryReset {
    /// Restore every setting to the factory defaults (`0xFF`).
    All,
    /// Clear the magnetic switch calibration (`0x05`).
    Calibration,
}

impl FactoryReset {
    /// Wire value written into the content-length byte.
    pub const fn value(self) -> u8 {
        match self {
            FactoryReset::All => 0xFF,
            FactoryReset::Calibration => 0x05,
        }
    }
}

/// `SET_FACTORY_RESET` (0x0F) request.
///
/// The vendor SDK sends this frame and waits 100 ms without expecting a
/// response; it re-uses the content-length byte for the reset type.
pub fn factory_reset(kind: FactoryReset) -> Frame {
    build_frame(Command::FactoryReset.id(), kind.value(), 0, &[], true)
}

/// `SET_KEYBOARD_CUSTOM_FUNCTION_ON` / `_OFF` (0x30 / 0x31) toggle.
pub fn custom_function(enabled: bool) -> Frame {
    let command = if enabled {
        Command::SetKeyboardCustomFunctionOn
    } else {
        Command::SetKeyboardCustomFunctionOff
    };
    build_frame(command.id(), 0, 0, &[], true)
}

/// Decode a `GET_LED_EFFECT` response payload.
pub fn decode_led_effect(payload: &[u8]) -> crate::Result<LedEffect> {
    LedEffect::decode(payload)
}

/// Decode a `GET_GAME_MODE` response payload.
pub fn decode_game_mode(payload: &[u8]) -> crate::Result<crate::GameMode> {
    crate::GameMode::decode(payload)
}

/// Decode a `GET_DEVICE_INFO` response payload.
pub fn decode_device_info(payload: &[u8]) -> crate::Result<crate::DeviceInfo> {
    crate::DeviceInfo::decode(payload)
}

/// Decode a `GET_KEY` response payload.
pub fn decode_key_table(payload: &[u8]) -> crate::Result<KeyTable> {
    KeyTable::decode(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consts::UI_OFF_SENTINEL;
    use crate::device::Rgb;
    use crate::frame::RequestView;

    #[test]
    fn read_requests_have_expected_content_sizes() {
        assert_eq!(
            RequestView::parse(&read_device_info()[0])
                .unwrap()
                .content_len,
            56
        );
        assert_eq!(
            RequestView::parse(&read_game_mode()[0])
                .unwrap()
                .content_len,
            56
        );
        assert_eq!(
            RequestView::parse(&read_led_effect()[0])
                .unwrap()
                .content_len,
            16
        );
        let key_frames = read_key_table();
        assert_eq!(key_frames.len(), 10);
        assert_eq!(RequestView::parse(&key_frames[0]).unwrap().content_len, 56);
        assert_eq!(RequestView::parse(&key_frames[9]).unwrap().content_len, 8);
    }

    #[test]
    fn led_write_matches_documented_example() {
        let effect = LedEffect {
            mode: 0x01,
            rgb: Rgb::new(255, 0, 0),
            brightness: 5,
            speed: 5,
            ..LedEffect::default()
        };
        let frame = write_led_effect(&effect)[0];
        let expected = [
            0xAA, 0x23, 0x10, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0xFF, 0x00, 0x00, 0xFF, 0x00,
            0x00, 0x00, 0x00, 0x05, 0x05, 0x00, 0x00, 0x00, 0xAA, 0x55,
        ];
        assert_eq!(&frame[..24], &expected);
        assert!(frame[24..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn led_off_sentinel_is_normalized() {
        assert_eq!(crate::consts::normalize_led_mode(UI_OFF_SENTINEL), 0);
        assert_eq!(crate::consts::normalize_led_mode(0x07), 0x07);
    }

    #[test]
    fn game_mode_write_is_single_frame_with_56_bytes() {
        let frames = write_game_mode(&[7u8; 56]);
        assert_eq!(frames.len(), 1);
        let view = RequestView::parse(&frames[0]).unwrap();
        assert_eq!(view.cmd, 0x21);
        assert_eq!(view.content_len, 56);
        assert_eq!(frames[0][8], 7);
        assert_eq!(frames[0][63], 7);
    }

    #[test]
    fn key_table_write_is_ten_frames() {
        let table = KeyTable::factory_default();
        let frames = write_key_table(&table);
        assert_eq!(frames.len(), 10);
        for (index, frame) in frames.iter().enumerate() {
            let view = RequestView::parse(frame).unwrap();
            assert_eq!(view.addr as usize, index * 56);
            assert_eq!(view.is_last, index == 9);
        }
    }

    #[test]
    fn factory_reset_reuses_length_byte() {
        let frame = factory_reset(FactoryReset::All);
        assert_eq!(frame[1], 0x0F);
        assert_eq!(frame[2], 0xFF);
        assert_eq!(FactoryReset::Calibration.value(), 0x05);
    }

    #[test]
    fn custom_led_write_is_ten_frames() {
        let entries: Vec<LedColorEntry> = (0..128u8)
            .map(|led_id| LedColorEntry {
                led_id,
                r: 1,
                g: 2,
                b: 3,
            })
            .collect();
        let frames = write_custom_led_table(&entries);
        assert_eq!(frames.len(), 10);
        assert_eq!(RequestView::parse(&frames[0]).unwrap().cmd, 0x24);
    }
}
