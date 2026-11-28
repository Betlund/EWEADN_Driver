//! Protocol constants: device identifiers, report layout, command codes and
//! firmware enums.

use serde::{Deserialize, Serialize};

/// USB vendor ID used by Sonix based EWEADN / Huafenda keyboards.
pub const VENDOR_ID: u16 = 0x0C45;
/// Classic X87 wired PID (`SONIX X87`).
pub const PID_WIRED: u16 = 0x8006;
/// 2.4 GHz dongle PID used by the classic X87 and several siblings.
pub const PID_DONGLE_24G: u16 = 0xFEFE;

/// HID usage page of the vendor (configuration) interface.
pub const VENDOR_USAGE_PAGE: u16 = 0xFF68;
/// HID usage of the vendor configuration interface.
pub const VENDOR_USAGE: u16 = 0x61;

/// Fixed report size of both input and output reports on the vendor interface.
pub const REPORT_SIZE: usize = 64;
/// Bytes of protocol header in front of every payload fragment.
pub const HEADER_SIZE: usize = 8;
/// Maximum payload bytes carried by a single report.
pub const MAX_PAYLOAD: usize = REPORT_SIZE - HEADER_SIZE;

/// Magic byte of host -> keyboard requests.
pub const REQ_MAGIC: u8 = 0xAA;
/// Magic byte of keyboard -> host responses.
pub const RESP_MAGIC: u8 = 0x55;

/// Number of 4-byte slots in the firmware key table.
pub const KEY_SLOT_COUNT: usize = 128;
/// Bytes per key table slot.
pub const KEY_SLOT_BYTES: usize = 4;
/// Total size of the firmware key table (512 bytes, fragmented into 10 reports).
pub const KEY_TABLE_SIZE: usize = KEY_SLOT_COUNT * KEY_SLOT_BYTES;

/// Total size of the per-key RGB table (`SET_CUSTOM_LED_DATA`).
pub const CUSTOM_LED_TABLE_SIZE: usize = KEY_TABLE_SIZE;

/// Number of 4-byte pointer entries in the macro table.
pub const MACRO_SLOT_COUNT: usize = 100;
/// Size of the macro pointer table area.
pub const MACRO_POINTER_TABLE_SIZE: usize = MACRO_SLOT_COUNT * 4;

/// The official UI uses `9999` as "lights off" sentinel; the firmware expects 0.
pub const UI_OFF_SENTINEL: u16 = 9999;
/// Byte 4 of the LED payload must always be 0xFF when written by a driver.
pub const LED_DRIVER_SETTING_FLAG: u8 = 0xFF;
/// Magic check code written at the end of the 16-byte LED payload.
pub const LED_CHECK_CODE: [u8; 2] = [0xAA, 0x55];

/// Number of reports needed for a 512-byte table (56 bytes each).
pub const KEY_TABLE_REPORTS: usize = KEY_TABLE_SIZE.div_ceil(MAX_PAYLOAD);

/// Command codes (`v` enum of the vendor SDK).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
#[allow(missing_docs)]
pub enum Command {
    CommunicationStart = 0x01,
    CommunicationEnd = 0x02,
    FactoryReset = 0x0F,
    GetDeviceInfo = 0x10,
    GetGameMode = 0x11,
    GetKey = 0x12,
    GetLedEffect = 0x13,
    GetCustomLedData = 0x14,
    GetMacro = 0x15,
    GetFnKey = 0x16,
    GetMagneticAxisRt = 0x17,
    GetMagneticAxisDks = 0x18,
    GetLightBox = 0x1B,
    GetDefaultFnKeyMatrix = 0x1C,
    GetSideLight = 0x1D,
    GetDefaultKeyMatrix = 0x1F,
    SetGameMode = 0x21,
    SetKey = 0x22,
    SetLedEffect = 0x23,
    SetCustomLedData = 0x24,
    SetMacro = 0x25,
    SetFnKey = 0x26,
    SetLightBox = 0x2B,
    SetSideLight = 0x2D,
    SetKeyboardCustomFunctionOn = 0x30,
    SetKeyboardCustomFunctionOff = 0x31,
    GetLedData = 0x32,
    GetAllLightsRgb = 0x33,
    SetTemporaryCommandData = 0x34,
    SetMusicData = 0x35,
    ClearLedData = 0x36,
    GetAllLightsRgb24G = 0x37,
    GetAllLightsRgb24G64Byte = 0x3B,
    SetMusicData24G64Byte = 0x3C,
    GetDotMatrixConfig = 0x3D,
    SetLedData = 0x42,
    NotificationDevice = 0xFA,
    NotificationMagneticCalibration = 0xFB,
    Notification24GDisconnect = 0xFC,
    NotificationTftState = 0xFD,
}

impl Command {
    /// Raw command byte.
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Stable human readable name (matches the vendor SDK enum names).
    pub const fn name(self) -> &'static str {
        match self {
            Command::CommunicationStart => "COMMUNICATION_START",
            Command::CommunicationEnd => "COMMUNICATION_END",
            Command::FactoryReset => "SET_FACTORY_RESET",
            Command::GetDeviceInfo => "GET_DEVICE_INFO",
            Command::GetGameMode => "GET_GAME_MODE",
            Command::GetKey => "GET_KEY",
            Command::GetLedEffect => "GET_LED_EFFECT",
            Command::GetCustomLedData => "GET_CUSTOM_LED_DATA",
            Command::GetMacro => "GET_MACRO",
            Command::GetFnKey => "GET_FN_KEY",
            Command::GetMagneticAxisRt => "GET_MAGNETIC_AXIS_RT",
            Command::GetMagneticAxisDks => "GET_MAGNETIC_AXIS_DKS_DATA",
            Command::GetLightBox => "GET_LIGHT_BOX",
            Command::GetDefaultFnKeyMatrix => "GET_DEFAULT_FN_KEY_MATRIX",
            Command::GetSideLight => "GET_SIDE_LIGHT",
            Command::GetDefaultKeyMatrix => "GET_DEFAULT_KEY_MATRIX",
            Command::SetGameMode => "SET_GAME_MODE",
            Command::SetKey => "SET_KEY",
            Command::SetLedEffect => "SET_LED_EFFECT",
            Command::SetCustomLedData => "SET_CUSTOM_LED_DATA",
            Command::SetMacro => "SET_MACRO",
            Command::SetFnKey => "SET_FN_KEY",
            Command::SetLightBox => "SET_LIGHT_BOX",
            Command::SetSideLight => "SET_SIDE_LIGHT",
            Command::SetKeyboardCustomFunctionOn => "SET_KEYBOARD_CUSTOM_FUNCTION_ON",
            Command::SetKeyboardCustomFunctionOff => "SET_KEYBOARD_CUSTOM_FUNCTION_OFF",
            Command::GetLedData => "GET_LED_DATA",
            Command::GetAllLightsRgb => "GET_ALL_LIGHTS_RGB",
            Command::SetTemporaryCommandData => "SET_TEMPORARY_COMMAND_DATA",
            Command::SetMusicData => "SET_MUSIC_DATA",
            Command::ClearLedData => "CLEAR_LED_DATA",
            Command::GetAllLightsRgb24G => "GET_ALL_LIGHTS_RGB_24G",
            Command::GetAllLightsRgb24G64Byte => "GET_ALL_LIGHTS_RGB_24G_64_BYTE",
            Command::SetMusicData24G64Byte => "SET_MUSIC_DATA_24G_64_BYTE",
            Command::GetDotMatrixConfig => "GET_DOT_MATRIX_CONFIG",
            Command::SetLedData => "SET_LED_DATA",
            Command::NotificationDevice => "GET_DEVICE_NOTIFY",
            Command::NotificationMagneticCalibration => "GET_MAGNETIC_AXIS_CALIBRATION_DATA",
            Command::Notification24GDisconnect => "GET_24G_DISCONNECT_NOTIFY",
            Command::NotificationTftState => "GET_TFT_STATE_NOTIFY",
        }
    }

    /// Interpret a raw command byte.
    pub const fn from_id(id: u8) -> Option<Command> {
        Some(match id {
            0x01 => Command::CommunicationStart,
            0x02 => Command::CommunicationEnd,
            0x0F => Command::FactoryReset,
            0x10 => Command::GetDeviceInfo,
            0x11 => Command::GetGameMode,
            0x12 => Command::GetKey,
            0x13 => Command::GetLedEffect,
            0x14 => Command::GetCustomLedData,
            0x15 => Command::GetMacro,
            0x16 => Command::GetFnKey,
            0x17 => Command::GetMagneticAxisRt,
            0x18 => Command::GetMagneticAxisDks,
            0x1B => Command::GetLightBox,
            0x1C => Command::GetDefaultFnKeyMatrix,
            0x1D => Command::GetSideLight,
            0x1F => Command::GetDefaultKeyMatrix,
            0x21 => Command::SetGameMode,
            0x22 => Command::SetKey,
            0x23 => Command::SetLedEffect,
            0x24 => Command::SetCustomLedData,
            0x25 => Command::SetMacro,
            0x26 => Command::SetFnKey,
            0x2B => Command::SetLightBox,
            0x2D => Command::SetSideLight,
            0x30 => Command::SetKeyboardCustomFunctionOn,
            0x31 => Command::SetKeyboardCustomFunctionOff,
            0x32 => Command::GetLedData,
            0x33 => Command::GetAllLightsRgb,
            0x34 => Command::SetTemporaryCommandData,
            0x35 => Command::SetMusicData,
            0x36 => Command::ClearLedData,
            0x37 => Command::GetAllLightsRgb24G,
            0x3B => Command::GetAllLightsRgb24G64Byte,
            0x3C => Command::SetMusicData24G64Byte,
            0x3D => Command::GetDotMatrixConfig,
            0x42 => Command::SetLedData,
            0xFA => Command::NotificationDevice,
            0xFB => Command::NotificationMagneticCalibration,
            0xFC => Command::Notification24GDisconnect,
            0xFD => Command::NotificationTftState,
            _ => return None,
        })
    }

    /// Whether this command is an asynchronous device notification.
    pub const fn is_notification(self) -> bool {
        matches!(
            self,
            Command::NotificationDevice
                | Command::NotificationMagneticCalibration
                | Command::Notification24GDisconnect
                | Command::NotificationTftState
        )
    }
}

/// Firmware page types for the 4-byte key table slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
#[allow(missing_docs)]
pub enum PageType {
    Default = 0,
    Mouse = 1,
    Keyboard = 2,
    Consumer = 3,
    System = 4,
    ExtraFunction = 5,
    Macro = 6,
    Combo = 7,
    Dks = 8,
    TapHold = 9,
    Toggle = 10,
    Socd = 11,
    Rs = 12,
    Func = 13,
    End = 14,
    Mpt = 15,
}

impl PageType {
    /// Interpret a raw page type byte. Unknown values are returned verbatim.
    pub const fn from_id(id: u8) -> Option<PageType> {
        Some(match id {
            0 => PageType::Default,
            1 => PageType::Mouse,
            2 => PageType::Keyboard,
            3 => PageType::Consumer,
            4 => PageType::System,
            5 => PageType::ExtraFunction,
            6 => PageType::Macro,
            7 => PageType::Combo,
            8 => PageType::Dks,
            9 => PageType::TapHold,
            10 => PageType::Toggle,
            11 => PageType::Socd,
            12 => PageType::Rs,
            13 => PageType::Func,
            14 => PageType::End,
            15 => PageType::Mpt,
            _ => return None,
        })
    }
}

/// Direction encoding of the LED effect depends on the lighting mode.
///
/// * modes `0x0A` (colorful): `3` = forward, `2` = backward
/// * modes `0x0B`, `0x0C`, `0x10`, `0x12`: `0` = forward, `1` = backward
/// * all other modes ignore the field
pub const fn led_direction_encoding(mode: u8, backward: bool) -> u8 {
    match (mode, backward) {
        (0x0A, true) => 2,
        (0x0A, false) => 3,
        (0x0B | 0x0C | 0x10 | 0x12, true) => 1,
        (0x0B | 0x0C | 0x10 | 0x12, false) => 0,
        _ => 0,
    }
}

/// Whether the lighting mode uses the direction field at all.
pub const fn led_mode_has_direction(mode: u8) -> bool {
    matches!(mode, 0x0A | 0x0B | 0x0C | 0x10 | 0x12)
}

/// Polling rate values stored in `GameMode` byte 5 on the classic X87.
pub const fn polling_rate_hz(value: u8) -> Option<u16> {
    match value {
        0 => Some(125),
        1 => Some(250),
        2 => Some(500),
        3 => Some(1000),
        _ => None,
    }
}

/// Working (transport) mode reported by `GET_DEVICE_INFO`.
pub fn work_mode_name(mode: u8) -> &'static str {
    match mode {
        0 => "USB",
        1 => "Bluetooth",
        2 => "2.4G",
        _ => "Unknown",
    }
}

/// Charging state reported by `GET_DEVICE_INFO`.
pub fn charge_status_name(status: u8) -> &'static str {
    match status {
        0 => "idle",
        1 => "charging",
        2 => "full",
        _ => "unknown",
    }
}

/// Normalize the UI "lights off" sentinel to the firmware value.
pub fn normalize_led_mode(mode: u16) -> u8 {
    if mode == UI_OFF_SENTINEL {
        0
    } else {
        (mode & 0xFF) as u8
    }
}

// Compile-time sanity checks for the protocol layout.
const _: () = assert!(MAX_PAYLOAD == 56);
const _: () = assert!(KEY_TABLE_REPORTS == 10);
