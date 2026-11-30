//! JSON data structures shared by the Unix socket API and the HTTP API.

use std::collections::BTreeMap;

use eweadn_config::{Profile, ThemeMode};
use eweadn_proto::{Action, DeviceInfo, GameMode, LedEffect, Macro};
use serde::{Deserialize, Serialize};

/// Device connection state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DeviceState {
    /// No supported keyboard is connected.
    #[default]
    Disconnected,
    /// The device was found and the driver is initializing it.
    Connecting,
    /// The device is connected and the configuration channel works.
    Ready,
    /// The device is present but initialization failed.
    Error,
}

impl DeviceState {
    /// Chinese human readable label.
    pub fn label(self) -> &'static str {
        match self {
            DeviceState::Disconnected => "未连接",
            DeviceState::Connecting => "连接中",
            DeviceState::Ready => "已连接",
            DeviceState::Error => "异常",
        }
    }
}

/// Cache of the keyboard's current hardware configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HardwareState {
    /// Current LED effect.
    pub led: LedEffect,
    /// Current performance configuration.
    pub game_mode: GameMode,
    /// How many physical keys differ from the factory default table.
    pub keys_overridden: usize,
    /// FNV-1a hash of the raw key table, used by the GUI to detect changes.
    pub key_table_hash: String,
}

/// Result of a lighting on/off override request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct LightingState {
    /// Whether LEDs are currently disabled by an external override.
    pub lighting_disabled: bool,
    /// Hardware state after the change (when the keyboard is connected).
    pub hardware: Option<HardwareState>,
}

/// Device runtime information exposed through both APIs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct DeviceRuntime {
    /// Connection state.
    pub state: DeviceState,
    /// Human readable state detail.
    pub detail: String,
    /// Device node in use (`/dev/eweadn-hidraw` or `/dev/hidrawN`).
    pub node: Option<String>,
    /// `wired` or `2.4G`.
    pub transport: Option<String>,
    /// USB vendor id.
    pub vendor_id: Option<u16>,
    /// USB product id.
    pub product_id: Option<u16>,
    /// Firmware information, when connected.
    pub info: Option<DeviceInfo>,
    /// Hardware configuration, when connected.
    pub hardware: Option<HardwareState>,
    /// True when an external client disabled the LEDs through the lighting
    /// override API.  The override survives reconnects and apply-on-connect;
    /// it is cleared by `/v1/led/on`, a manual profile activation, a direct LED
    /// write, a factory reset or a daemon restart.
    #[serde(default)]
    pub lighting_disabled: bool,
    /// Last error message, if any.
    pub last_error: Option<String>,
    /// Unix epoch milliseconds of the last successful communication.
    pub last_seen_at_ms: u64,
}

impl DeviceRuntime {
    /// Disconnected state with a message.
    pub fn disconnected(detail: impl Into<String>) -> DeviceRuntime {
        DeviceRuntime {
            state: DeviceState::Disconnected,
            detail: detail.into(),
            ..DeviceRuntime::default()
        }
    }

    /// Whether the configuration channel is usable.
    pub fn is_ready(&self) -> bool {
        self.state == DeviceState::Ready
    }
}

/// Phase of the profile application state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ApplyPhase {
    /// Nothing has been applied recently (or the state was reset).
    #[default]
    Idle,
    /// A profile is being written to the keyboard.
    Applying,
    /// The last apply succeeded.
    Success,
    /// The last apply failed.
    Error,
}

/// Profile application progress, exposed to the GUI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ApplyState {
    /// Current phase.
    pub state: ApplyPhase,
    /// Profile currently being applied / last applied.
    pub profile_id: Option<String>,
    /// Current step id (`keys`, `performance`, `led`, `macros`, `done`).
    pub step: Option<String>,
    /// Progress from 0.0 to 1.0.
    pub progress: f32,
    /// Error message when `state == error`.
    pub error: Option<String>,
    /// Unix epoch ms of the last successful apply.
    pub last_applied_at_ms: u64,
    /// Duration of the last successful apply.
    pub last_duration_ms: u64,
}

/// Result of activating a profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivationResult {
    /// Whether the profile was written to the keyboard.
    pub applied: bool,
    /// Time spent writing the profile.
    pub duration_ms: u64,
    /// Why the profile was not written (e.g. device offline).
    #[serde(default)]
    pub reason: Option<String>,
    /// Id of the now active profile.
    pub active_profile_id: String,
}

/// Input for creating a profile.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateProfileInput {
    /// Display name.
    #[serde(default)]
    pub name: Option<String>,
    /// Description.
    #[serde(default)]
    pub description: Option<String>,
    /// Accent color.
    #[serde(default)]
    pub color: Option<String>,
    /// Copy the keys / lighting / performance of this profile.
    #[serde(default)]
    pub duplicate_of: Option<String>,
}

/// Partial update of a profile.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProfilePatch {
    /// New name.
    #[serde(default)]
    pub name: Option<String>,
    /// New description.
    #[serde(default)]
    pub description: Option<String>,
    /// New accent color.
    #[serde(default)]
    pub color: Option<String>,
    /// Replacement sparse key map (whole map).
    #[serde(default)]
    pub keys: Option<BTreeMap<u8, Action>>,
    /// Replacement lighting configuration.
    #[serde(default)]
    pub led: Option<LedEffect>,
    /// Replacement performance configuration.
    #[serde(default)]
    pub performance: Option<GameMode>,
    /// Replacement macro list (reserved).
    #[serde(default)]
    pub macros: Option<Vec<Macro>>,
}

impl ProfilePatch {
    /// Apply this patch to a profile in place.
    pub fn apply_to(&self, profile: &mut Profile) {
        if let Some(name) = &self.name {
            profile.name = name.clone();
        }
        if let Some(description) = &self.description {
            profile.description = description.clone();
        }
        if let Some(color) = &self.color {
            profile.color = color.clone();
        }
        if let Some(keys) = &self.keys {
            profile.keys = keys.clone();
        }
        if let Some(led) = &self.led {
            profile.led = led.clone();
        }
        if let Some(performance) = &self.performance {
            profile.performance = performance.clone();
        }
        if let Some(macros) = &self.macros {
            profile.macros = macros.clone();
        }
    }
}

/// Partial update of HTTP settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HttpPatch {
    /// Enable/disable the HTTP listener.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Loopback port.
    #[serde(default)]
    pub port: Option<u16>,
    /// Bearer token (empty string disables authentication).
    #[serde(default)]
    pub token: Option<String>,
}

/// Partial update of driver settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SettingsPatch {
    /// Theme preference.
    #[serde(default)]
    pub theme: Option<ThemeMode>,
    /// Re-apply the active profile on connect.
    #[serde(default)]
    pub apply_on_connect: Option<bool>,
    /// HTTP API settings patch.
    #[serde(default)]
    pub http: Option<HttpPatch>,
}

impl SettingsPatch {
    /// Apply this patch to the settings in place.
    pub fn apply_to(&self, settings: &mut eweadn_config::Settings) {
        if let Some(theme) = self.theme {
            settings.theme = theme;
        }
        if let Some(apply_on_connect) = self.apply_on_connect {
            settings.apply_on_connect = apply_on_connect;
        }
        if let Some(http) = &self.http {
            if let Some(enabled) = http.enabled {
                settings.http.enabled = enabled;
            }
            if let Some(port) = http.port {
                settings.http.port = port;
            }
            if let Some(token) = &http.token {
                settings.http.token = token.clone();
            }
        }
    }
}

/// One remapped key as reported by `device_keys`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyOverrideView {
    /// Firmware slot index.
    pub slot: u8,
    /// Physical key label (`A`, `Esc`, ...).
    pub label: String,
    /// Decoded action.
    pub action: Action,
}

/// Full key table view returned by `device_keys`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceKeysView {
    /// Raw 128 × 4-byte slots.
    pub slots: Vec<[u8; 4]>,
    /// Slots whose action is not the factory default.
    pub overridden: Vec<KeyOverrideView>,
    /// FNV-1a hash of the table.
    pub key_table_hash: String,
}

/// A subscription event pushed to IPC clients.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventEnvelope {
    /// Event kind: `device`, `apply`, `config`, `settings`, `shutdown`.
    pub event: String,
    /// Event payload.
    pub data: serde_json::Value,
}

/// IPC request line.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcRequest {
    /// Client supplied correlation id.
    #[serde(default)]
    pub id: serde_json::Value,
    /// Method name.
    pub method: String,
    /// Method parameters.
    #[serde(default)]
    pub params: serde_json::Value,
}

/// IPC response line.
#[derive(Debug, Clone, Serialize)]
pub struct IpcResponse {
    /// Correlation id.
    pub id: serde_json::Value,
    /// Whether the call succeeded.
    pub ok: bool,
    /// Result payload on success.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    /// Error message on failure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl IpcResponse {
    /// Successful response.
    pub fn ok(id: serde_json::Value, result: serde_json::Value) -> IpcResponse {
        IpcResponse {
            id,
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    /// Failed response.
    pub fn error(id: serde_json::Value, error: impl Into<String>) -> IpcResponse {
        IpcResponse {
            id,
            ok: false,
            result: None,
            error: Some(error.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_state_serializes_snake_case() {
        let value = serde_json::to_value(DeviceState::Ready).unwrap();
        assert_eq!(value, serde_json::json!("ready"));
    }

    #[test]
    fn profile_patch_applies_partially() {
        let mut profile = Profile::new("A", "", "#112233");
        let patch = ProfilePatch {
            name: Some("B".to_string()),
            keys: Some(BTreeMap::from([(49, Action::Keyboard { usage: 0x2A })])),
            ..ProfilePatch::default()
        };
        patch.apply_to(&mut profile);
        assert_eq!(profile.name, "B");
        assert_eq!(profile.keys.len(), 1);
        assert_eq!(profile.color, "#112233");
    }

    #[test]
    fn settings_patch_applies_nested_http() {
        let mut settings = eweadn_config::Settings::default();
        let patch = SettingsPatch {
            theme: Some(ThemeMode::Dark),
            http: Some(HttpPatch {
                port: Some(9999),
                ..HttpPatch::default()
            }),
            ..SettingsPatch::default()
        };
        patch.apply_to(&mut settings);
        assert_eq!(settings.theme, ThemeMode::Dark);
        assert_eq!(settings.http.port, 9999);
        assert!(settings.http.enabled);
    }

    #[test]
    fn ipc_response_shape() {
        let response = IpcResponse::ok(serde_json::json!(1), serde_json::json!({"x": 1}));
        let value = serde_json::to_value(&response).unwrap();
        assert_eq!(value["ok"], true);
        assert_eq!(value["result"]["x"], 1);
        let error = IpcResponse::error(serde_json::json!(2), "boom");
        let value = serde_json::to_value(&error).unwrap();
        assert_eq!(value["ok"], false);
        assert_eq!(value["error"], "boom");
    }
}
