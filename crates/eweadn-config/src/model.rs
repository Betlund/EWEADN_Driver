//! Persisted configuration model: profiles, settings and the root document.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use eweadn_proto::catalog::catalog;
use eweadn_proto::{Action, GameMode, KeyTable, LedEffect, Macro, Rgb};
use serde::{Deserialize, Serialize};

/// Schema version of `config.json`.
pub const CONFIG_SCHEMA: u32 = 3;

/// Physical slot of the `Menu` key in the 87-key TKL layout.
pub const MENU_SLOT: u8 = 86;
/// Physical slot of the left Win key in the 87-key TKL layout.
pub const WIN_SLOT: u8 = 81;
/// ScrollLock usage: unbound in Overwatch, used to neutralize the Win key.
const OVERWATCH_WIN_USAGE: u8 = 0x47;
/// Current Overwatch preset description.
const OVERWATCH_DESCRIPTION: &str =
    "标准布局；= 与左 Alt 互换、Win 键等效禁用、Menu 已禁用，适合守望先锋";
/// Earlier built-in Overwatch descriptions eligible for the schema-3 refresh.
const LEGACY_OVERWATCH_DESCRIPTIONS: [&str; 2] = [
    "标准布局；= 与左 Alt 互换，适合守望先锋",
    "标准布局；= 与左 Alt 互换、Menu 已禁用，适合守望先锋",
];
/// Default loopback HTTP API port.
pub const DEFAULT_HTTP_PORT: u16 = 8765;
/// Longest accepted profile name.
pub const MAX_NAME_LEN: usize = 64;
/// Longest accepted profile description.
pub const MAX_DESCRIPTION_LEN: usize = 256;

/// Errors produced by the configuration layer.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// I/O failure with the involved path.
    #[error("无法访问配置文件 {path}: {source}")]
    Io {
        /// Path involved.
        path: PathBuf,
        /// Underlying error.
        source: std::io::Error,
    },
    /// JSON parsing failure.
    #[error("配置文件 JSON 格式错误: {0}")]
    Json(#[from] serde_json::Error),
    /// Both the main file and its backup are unusable.
    #[error("配置文件 {0} 已损坏，且没有可用备份")]
    Corrupt(PathBuf),
    /// Semantic validation failure.
    #[error("配置校验失败: {0}")]
    Invalid(String),
    /// Referenced profile does not exist.
    #[error("配置方案不存在: {0}")]
    ProfileNotFound(String),
    /// Refusing to delete the last profile.
    #[error("不能删除最后一个配置方案")]
    LastProfile,
    /// Profile name is empty.
    #[error("方案名称不能为空")]
    EmptyName,
}

/// Theme preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    /// Follow the desktop light/dark preference.
    #[default]
    Auto,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

/// Loopback HTTP API settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpSettings {
    /// Whether the HTTP API listener is enabled.
    pub enabled: bool,
    /// Loopback port.
    pub port: u16,
    /// Optional bearer token; empty means no authentication.
    pub token: String,
}

impl Default for HttpSettings {
    fn default() -> Self {
        HttpSettings {
            enabled: true,
            port: DEFAULT_HTTP_PORT,
            token: String::new(),
        }
    }
}

impl HttpSettings {
    fn repair(&mut self) {
        if self.port == 0 {
            self.port = DEFAULT_HTTP_PORT;
        }
        self.token = self.token.trim().to_string();
        if self.token.len() > 256 {
            self.token.truncate(256);
        }
    }
}

/// Driver settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Theme preference.
    #[serde(default)]
    pub theme: ThemeMode,
    /// Re-apply the active profile whenever the keyboard is (re)connected.
    #[serde(default = "default_true")]
    pub apply_on_connect: bool,
    /// HTTP API configuration.
    #[serde(default)]
    pub http: HttpSettings,
}

fn default_true() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemeMode::Auto,
            apply_on_connect: true,
            http: HttpSettings::default(),
        }
    }
}

impl Settings {
    fn repair(&mut self) {
        self.http.repair();
    }
}

/// Information about the profile that was last written to the keyboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AppliedProfile {
    /// Profile id, if anything was applied.
    #[serde(default)]
    pub profile_id: Option<String>,
    /// Unix epoch milliseconds of the last successful apply.
    #[serde(default)]
    pub applied_at_ms: u64,
    /// Duration of the last apply in milliseconds.
    #[serde(default)]
    pub duration_ms: u64,
}

/// A named key map / lighting / performance profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    /// Stable id (`p_xxxxxxxx`).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Optional description.
    #[serde(default)]
    pub description: String,
    /// Accent color (`#RRGGBB`).
    #[serde(default = "default_profile_color")]
    pub color: String,
    /// Creation timestamp in ms.
    #[serde(default)]
    pub created_at_ms: u64,
    /// Last modification timestamp in ms.
    #[serde(default)]
    pub updated_at_ms: u64,
    /// Sparse key overrides: slot index -> action.
    #[serde(default)]
    pub keys: BTreeMap<u8, Action>,
    /// Lighting configuration.
    #[serde(default)]
    pub led: LedEffect,
    /// Performance / system configuration.
    #[serde(default)]
    pub performance: GameMode,
    /// Macros referenced by `Action::Macro` (reserved for a future release).
    #[serde(default)]
    pub macros: Vec<Macro>,
}

fn default_profile_color() -> String {
    "#7C8CFF".to_string()
}

/// Compact profile representation used by the dashboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSummary {
    /// Stable id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Optional description.
    pub description: String,
    /// Accent color.
    pub color: String,
    /// Creation timestamp.
    pub created_at_ms: u64,
    /// Last modification timestamp.
    pub updated_at_ms: u64,
    /// Number of remapped keys.
    pub overrides_count: usize,
    /// Whether this is the active profile.
    pub active: bool,
}

impl Profile {
    /// Create a profile with factory defaults and a freshly generated id.
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        color: impl Into<String>,
    ) -> Profile {
        let now = crate::now_ms();
        Profile {
            id: generate_profile_id(),
            name: name.into(),
            description: description.into(),
            color: color.into(),
            created_at_ms: now,
            updated_at_ms: now,
            keys: BTreeMap::new(),
            led: LedEffect::default(),
            performance: GameMode::default(),
            macros: Vec::new(),
        }
    }

    /// Built-in "CS 模式": A/D SOCD pair, red breathing lighting.
    pub fn cs_mode() -> Profile {
        let mut profile = Profile::new("CS模式", "A / D 冲突消除（中立），红色呼吸灯", "#FF5C7A");
        profile.keys.insert(
            49,
            Action::Socd {
                mode: 4,
                peer: Some(51),
                first: Some(49),
            },
        );
        profile.keys.insert(
            51,
            Action::Socd {
                mode: 4,
                peer: Some(49),
                first: Some(49),
            },
        );
        profile.led = LedEffect {
            mode: 0x07,
            rgb: Rgb::new(255, 60, 90),
            brightness: 4,
            speed: 4,
            ..LedEffect::default()
        };
        profile
    }

    /// Built-in "守望先锋模式": `=`/Left Alt swapped, Win neutralized, Menu disabled.
    pub fn overwatch_mode() -> Profile {
        let mut profile = Profile::new("守望先锋模式", OVERWATCH_DESCRIPTION, "#FF9F43");
        // Slot 28 is the `=`/`+` key, slot 82 is Left Alt.  Each receives the
        // action of the other key.
        profile.keys.insert(28, Action::Keyboard { usage: 0xE2 });
        profile.keys.insert(82, Action::Keyboard { usage: 0x2E });
        // The Win key opens the desktop menu and steals focus from games.  Map
        // it to ScrollLock (not bound in Overwatch); verified on real hardware.
        profile.keys.insert(
            WIN_SLOT,
            Action::Keyboard {
                usage: OVERWATCH_WIN_USAGE,
            },
        );
        // The vendor's "禁用按键" action (HID usage 0x6B) suppresses Menu so
        // accidental presses cannot open context menus or leave a game.
        profile.keys.insert(MENU_SLOT, Action::disabled());
        profile
    }

    /// Compact summary for the dashboard.
    pub fn summary(&self, active: bool) -> ProfileSummary {
        ProfileSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            description: self.description.clone(),
            color: self.color.clone(),
            created_at_ms: self.created_at_ms,
            updated_at_ms: self.updated_at_ms,
            overrides_count: self.keys.len(),
            active,
        }
    }

    /// Whether this profile asks for the Menu key to be disabled.
    ///
    /// The X87 firmware stores slot-86 writes but keeps the physical Menu key
    /// hard-wired, so the daemon enforces this marker at the Linux input layer
    /// (see `eweadnd`'s menu filter) instead of relying on the key table.
    pub fn disables_menu(&self) -> bool {
        self.keys.get(&MENU_SLOT).is_some_and(Action::is_disabled)
    }

    /// Factory HID usages of the physical keys this profile marks disabled.
    ///
    /// `eweadnd` suppresses these usages (plus the vendor `0x6B` sentinel) at
    /// the Linux input layer while the profile is applied; writing `0x6B` into
    /// the firmware table alone is not reliable for every key.
    pub fn disabled_key_usages(&self) -> Vec<u8> {
        let keymap = eweadn_proto::keymap();
        let mut usages: Vec<u8> = self
            .keys
            .iter()
            .filter(|(_, action)| action.is_disabled())
            .filter_map(|(slot, _)| {
                keymap
                    .key(*slot)
                    .and_then(|key| u8::try_from(key.usage).ok())
            })
            .collect();
        usages.sort_unstable();
        usages.dedup();
        usages
    }

    /// Build the full 128-slot firmware table for this profile.
    pub fn key_table(&self) -> Result<KeyTable, ConfigError> {
        KeyTable::with_overrides(&self.keys)
            .map_err(|error| ConfigError::Invalid(format!("按键表编码失败: {error}")))
    }

    /// Validate names, colors, key overrides and hardware settings.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.name.trim().is_empty() {
            return Err(ConfigError::EmptyName);
        }
        if self.name.chars().count() > MAX_NAME_LEN {
            return Err(ConfigError::Invalid(format!(
                "方案名称过长（最多 {MAX_NAME_LEN} 个字符）"
            )));
        }
        if self.description.chars().count() > MAX_DESCRIPTION_LEN {
            return Err(ConfigError::Invalid(format!(
                "方案描述过长（最多 {MAX_DESCRIPTION_LEN} 个字符）"
            )));
        }
        if Rgb::from_hex(&self.color).is_none() {
            return Err(ConfigError::Invalid(format!(
                "方案颜色不是合法的 #RRGGBB: {}",
                self.color
            )));
        }
        let keymap = eweadn_proto::keymap();
        for (slot, action) in &self.keys {
            if !keymap.is_remappable(*slot) {
                return Err(ConfigError::Invalid(format!(
                    "槽位 {slot} 不允许改键（物理键 {}）",
                    keymap.slot_label(*slot)
                )));
            }
            if let Action::Socd {
                peer: Some(peer), ..
            } = action
            {
                if peer == slot {
                    return Err(ConfigError::Invalid(format!(
                        "槽位 {slot}（{}）的 SOCD 不能与自身配对",
                        keymap.slot_label(*slot)
                    )));
                }
            }
            action.validate().map_err(|error| {
                ConfigError::Invalid(format!(
                    "槽位 {slot}（{}）的动作无效: {error}",
                    keymap.slot_label(*slot)
                ))
            })?;
        }
        self.led
            .validate()
            .map_err(|error| ConfigError::Invalid(format!("灯效配置无效: {error}")))?;
        self.performance
            .validate()
            .map_err(|error| ConfigError::Invalid(format!("性能配置无效: {error}")))?;
        let mut macro_ids = BTreeSet::new();
        for mac in &self.macros {
            if !macro_ids.insert(mac.id) {
                return Err(ConfigError::Invalid(format!("宏编号重复: {}", mac.id)));
            }
            if mac.actions.is_empty() {
                return Err(ConfigError::Invalid(format!("宏 {} 没有动作", mac.id)));
            }
        }
        // Ensure the key overrides can actually be encoded.
        self.key_table()?;
        Ok(())
    }

    /// Touch the modification timestamp.
    pub fn touch(&mut self) {
        self.updated_at_ms = crate::now_ms();
    }

    /// Restore every key to its factory default.
    pub fn reset_keys(&mut self) {
        self.keys.clear();
        self.touch();
    }

    /// Count of actions that are not factory defaults.
    pub fn overrides_count(&self) -> usize {
        self.keys.len()
    }
}

/// Root configuration document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Schema version.
    pub schema: u32,
    /// Id of the profile that is (or should be) written to the keyboard.
    pub active_profile_id: String,
    /// All profiles.
    pub profiles: Vec<Profile>,
    /// Driver settings.
    #[serde(default)]
    pub settings: Settings,
    /// Last applied profile bookkeeping.
    #[serde(default)]
    pub applied: AppliedProfile,
}

impl Default for Config {
    fn default() -> Self {
        Config::starter()
    }
}

impl Config {
    /// Build a configuration with three ready-to-use starter profiles.
    pub fn starter() -> Config {
        let mut default = Profile::new("默认方案", "全部按键保持出厂设置，白色常亮", "#7C8CFF");
        default.led = LedEffect::default();

        let cs = Profile::cs_mode();
        let overwatch = Profile::overwatch_mode();

        let mut office = Profile::new("办公方案", "暖色低亮度常亮，无线休眠 10 分钟", "#F2B84B");
        office.led = LedEffect {
            mode: 0x01,
            rgb: Rgb::new(255, 214, 170),
            brightness: 2,
            ..LedEffect::default()
        };
        office.performance.sleep_time_min = 10;
        office.performance.debounce_level = 2;

        let active_profile_id = default.id.clone();
        Config {
            schema: CONFIG_SCHEMA,
            active_profile_id,
            profiles: vec![default, cs, overwatch, office],
            settings: Settings::default(),
            applied: AppliedProfile::default(),
        }
    }

    /// Active profile, if it exists.
    pub fn active_profile(&self) -> Option<&Profile> {
        self.profiles
            .iter()
            .find(|profile| profile.id == self.active_profile_id)
    }

    /// Mutable active profile, if it exists.
    pub fn active_profile_mut(&mut self) -> Option<&mut Profile> {
        let id = self.active_profile_id.clone();
        self.profiles.iter_mut().find(|profile| profile.id == id)
    }

    /// Find a profile by id.
    pub fn profile(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|profile| profile.id == id)
    }

    /// Mutable profile lookup.
    pub fn profile_mut(&mut self, id: &str) -> Option<&mut Profile> {
        self.profiles.iter_mut().find(|profile| profile.id == id)
    }

    /// Append a profile after validating it.
    pub fn add_profile(&mut self, mut profile: Profile) -> Result<Profile, ConfigError> {
        if profile.id.is_empty() || self.profile(&profile.id).is_some() {
            profile.id = generate_profile_id();
        }
        profile.validate()?;
        let now = crate::now_ms();
        if profile.created_at_ms == 0 {
            profile.created_at_ms = now;
        }
        profile.updated_at_ms = now;
        let summary = profile.clone();
        self.profiles.push(profile);
        Ok(summary)
    }

    /// Delete a profile.  The last profile cannot be removed and deleting the
    /// active one switches to the first remaining profile.
    pub fn remove_profile(&mut self, id: &str) -> Result<Profile, ConfigError> {
        if self.profiles.len() <= 1 {
            return Err(ConfigError::LastProfile);
        }
        let index = self
            .profiles
            .iter()
            .position(|profile| profile.id == id)
            .ok_or_else(|| ConfigError::ProfileNotFound(id.to_string()))?;
        let removed = self.profiles.remove(index);
        if self.active_profile_id == id {
            self.active_profile_id = self.profiles[0].id.clone();
        }
        Ok(removed)
    }

    /// Validate the whole document.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.schema != CONFIG_SCHEMA {
            return Err(ConfigError::Invalid(format!(
                "不支持的配置版本 {}（期望 {}）",
                self.schema, CONFIG_SCHEMA
            )));
        }
        if self.profiles.is_empty() {
            return Err(ConfigError::Invalid("配置中没有任何方案".to_string()));
        }
        let mut ids = BTreeSet::new();
        for profile in &self.profiles {
            if !ids.insert(profile.id.clone()) {
                return Err(ConfigError::Invalid(format!(
                    "方案 id 重复: {}",
                    profile.id
                )));
            }
            profile.validate()?;
        }
        if self.active_profile().is_none() {
            return Err(ConfigError::Invalid(format!(
                "当前方案 {} 不存在",
                self.active_profile_id
            )));
        }
        Ok(())
    }

    /// Best-effort repair of a loaded configuration; returns human readable
    /// descriptions of everything that was fixed.
    pub fn repair(&mut self) -> Vec<String> {
        let mut fixes = Vec::new();
        let previous_schema = self.schema;
        let mut seen = BTreeSet::new();
        self.profiles.retain(|profile| {
            if !seen.insert(profile.id.clone()) {
                fixes.push(format!("删除重复的方案 id {}", profile.id));
                return false;
            }
            if let Err(error) = profile.validate() {
                fixes.push(format!("删除无效的方案「{}」: {error}", profile.name));
                return false;
            }
            true
        });
        if self.profiles.is_empty() {
            let starter = Config::starter();
            self.profiles = starter.profiles;
            fixes.push("配置为空，已重新生成初始方案".to_string());
        }
        // One-time migration of the built-in starter profiles:
        //  * rename the old "游戏方案" to "CS模式"
        //  * make sure the "守望先锋模式" preset exists
        let has_cs = self.profiles.iter().any(|profile| profile.name == "CS模式");
        if !has_cs {
            if let Some(profile) = self
                .profiles
                .iter_mut()
                .find(|profile| profile.name == "游戏方案")
            {
                profile.name = "CS模式".to_string();
                profile.touch();
                fixes.push("内置方案「游戏方案」已重命名为「CS模式」".to_string());
            }
        }
        if !self
            .profiles
            .iter()
            .any(|profile| profile.name == "守望先锋模式")
        {
            // Keep the starter order (default, CS, Overwatch, office) for
            // configurations that were created before this preset existed.
            let insert_at = self
                .profiles
                .iter()
                .position(|profile| profile.name == "CS模式")
                .map(|index| index + 1)
                .unwrap_or(self.profiles.len());
            self.profiles.insert(insert_at, Profile::overwatch_mode());
            fixes.push("已添加内置方案「守望先锋模式」".to_string());
        }

        // One-time upgrades of the built-in Overwatch preset:
        //  * schema 1 -> 2: disable Menu
        //  * schema 2 -> 3: neutralize Win (opens the desktop menu in games)
        // Only touch slots without explicit overrides, and only once so a user
        // who later resets them keeps their choice.
        if previous_schema < CONFIG_SCHEMA {
            if let Some(profile) = self
                .profiles
                .iter_mut()
                .find(|profile| profile.name == "守望先锋模式")
            {
                if previous_schema < 2 {
                    if let std::collections::btree_map::Entry::Vacant(entry) =
                        profile.keys.entry(MENU_SLOT)
                    {
                        entry.insert(Action::disabled());
                        profile.touch();
                        fixes.push("内置方案「守望先锋模式」已禁用 Menu 键".to_string());
                    }
                }
                if previous_schema < 3 {
                    if let std::collections::btree_map::Entry::Vacant(entry) =
                        profile.keys.entry(WIN_SLOT)
                    {
                        entry.insert(Action::Keyboard {
                            usage: OVERWATCH_WIN_USAGE,
                        });
                        profile.touch();
                        fixes.push("内置方案「守望先锋模式」已禁用 Win 键".to_string());
                    }
                    if LEGACY_OVERWATCH_DESCRIPTIONS.contains(&profile.description.as_str()) {
                        profile.description = OVERWATCH_DESCRIPTION.to_string();
                        profile.touch();
                    }
                }
            }
            fixes.push(format!(
                "配置 schema 已从 {previous_schema} 升级到 {CONFIG_SCHEMA}"
            ));
            self.schema = CONFIG_SCHEMA;
        }

        if self.active_profile().is_none() {
            self.active_profile_id = self.profiles[0].id.clone();
            fixes.push(format!(
                "当前方案不存在，已切换到「{}」",
                self.profiles[0].name
            ));
        }
        self.settings.repair();
        if self
            .applied
            .profile_id
            .as_deref()
            .is_some_and(|id| !self.profiles.iter().any(|profile| profile.id == id))
        {
            self.applied = AppliedProfile::default();
        }
        fixes
    }

    /// Set the active profile by id.
    pub fn set_active(&mut self, id: &str) -> Result<(), ConfigError> {
        if self.profile(id).is_none() {
            return Err(ConfigError::ProfileNotFound(id.to_string()));
        }
        self.active_profile_id = id.to_string();
        Ok(())
    }
}

/// Generate a short random profile id (`p_xxxxxxxx`).
pub fn generate_profile_id() -> String {
    let mut bytes = [0u8; 4];
    let filled = std::fs::File::open("/dev/urandom")
        .and_then(|mut file| std::io::Read::read_exact(&mut file, &mut bytes))
        .is_ok();
    if !filled {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.subsec_nanos())
            .unwrap_or(0);
        bytes = nanos.to_le_bytes();
    }
    format!(
        "p_{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3]
    )
}

/// Validate an arbitrary action before accepting it from an API client.
pub fn validate_action(slot: u8, action: &Action) -> Result<(), ConfigError> {
    let keymap = eweadn_proto::keymap();
    if !keymap.is_remappable(slot) {
        return Err(ConfigError::Invalid(format!(
            "槽位 {slot}（{}）不允许改键",
            keymap.slot_label(slot)
        )));
    }
    if let Action::Socd {
        peer: Some(peer), ..
    } = action
    {
        if *peer == slot {
            return Err(ConfigError::Invalid("SOCD 不能与自身配对".to_string()));
        }
    }
    action
        .validate()
        .map_err(|error| ConfigError::Invalid(format!("动作无效: {error}")))
}

/// Catalog helpers re-exported for the CLI.
pub fn action_catalog_json() -> &'static str {
    eweadn_proto::catalog_json()
}

/// Number of lighting modes known to the catalog.
pub fn lighting_mode_count() -> usize {
    catalog().lighting_modes.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use eweadn_proto::KeySlot;

    #[test]
    fn starter_config_is_valid() {
        let config = Config::starter();
        config.validate().unwrap();
        assert_eq!(config.profiles.len(), 4);
        assert_eq!(config.active_profile().unwrap().name, "默认方案");
        let names: Vec<&str> = config
            .profiles
            .iter()
            .map(|profile| profile.name.as_str())
            .collect();
        assert_eq!(
            names,
            vec!["默认方案", "CS模式", "守望先锋模式", "办公方案"]
        );
        let cs = &config.profiles[1];
        assert_eq!(cs.keys.len(), 2);
        assert_eq!(cs.led.mode, 0x07);
        let overwatch = &config.profiles[2];
        assert_eq!(overwatch.keys.len(), 4);
        assert_eq!(config.profiles[3].performance.sleep_time_min, 10);
    }

    #[test]
    fn starter_overwatch_profile_swaps_equals_and_left_alt() {
        let profile = Profile::overwatch_mode();
        assert!(profile.disables_menu());
        assert_eq!(profile.disabled_key_usages(), vec![101]);
        assert!(!Profile::cs_mode().disables_menu());
        let table = profile.key_table().unwrap();
        // `=` (slot 28) now sends Left Alt (0xE2), Left Alt (slot 82) sends `=` (0x2E).
        assert_eq!(table.slot(28).unwrap().param2, 0xE2);
        assert_eq!(table.slot(82).unwrap().param2, 0x2E);
        // Win (slot 81) is neutralized with ScrollLock, which Overwatch does
        // not bind (so pressing it cannot open the desktop menu).
        assert_eq!(table.slot(81).unwrap(), KeySlot::new(2, 0, 0x47, 0));
        // Menu (slot 86) uses the vendor "禁用按键" sentinel.
        assert_eq!(table.slot(86).unwrap(), KeySlot::new(2, 0, 0x6B, 0));
        // Everything else stays at the factory default.
        assert_eq!(
            table.slot(17).unwrap(),
            eweadn_proto::keymap().key(17).unwrap().default
        );
    }

    #[test]
    fn profile_reports_disabled_key_default_usages() {
        let mut profile = Profile::cs_mode();
        profile.keys.insert(49, Action::disabled()); // A -> 0x04
        profile.keys.insert(86, Action::disabled()); // Menu -> 0x65
        profile.keys.insert(81, Action::disabled()); // Win -> 0xE3
        assert_eq!(profile.disabled_key_usages(), vec![0x04, 0x65, 0xE3]);
    }

    fn legacy_schema_1_overwatch() -> Config {
        let mut config = Config::starter();
        config.schema = 1;
        let overwatch = config
            .profiles
            .iter_mut()
            .find(|profile| profile.name == "守望先锋模式")
            .unwrap();
        overwatch.keys.remove(&MENU_SLOT);
        overwatch.keys.remove(&WIN_SLOT);
        overwatch.description = "标准布局；= 与左 Alt 互换，适合守望先锋".to_string();
        config
    }

    #[test]
    fn repair_upgrades_schema_1_overwatch_preset_once() {
        let mut config = legacy_schema_1_overwatch();
        let fixes = config.repair();
        assert_eq!(config.schema, CONFIG_SCHEMA);
        let overwatch = config
            .profiles
            .iter()
            .find(|profile| profile.name == "守望先锋模式")
            .unwrap();
        assert_eq!(overwatch.keys.get(&MENU_SLOT), Some(&Action::disabled()));
        assert_eq!(
            overwatch.keys.get(&WIN_SLOT),
            Some(&Action::Keyboard { usage: 0x47 })
        );
        assert_eq!(overwatch.description, OVERWATCH_DESCRIPTION);
        assert!(fixes.iter().any(|fix| fix.contains("Menu")));
        assert!(fixes.iter().any(|fix| fix.contains("Win")));
        assert!(fixes.iter().any(|fix| fix.contains("schema")));
        config.validate().unwrap();

        // A user who later resets Menu after the one-time upgrade keeps it.
        config
            .profiles
            .iter_mut()
            .find(|profile| profile.name == "守望先锋模式")
            .unwrap()
            .keys
            .remove(&MENU_SLOT);
        let fixes = config.repair();
        assert!(!config
            .profiles
            .iter()
            .find(|profile| profile.name == "守望先锋模式")
            .unwrap()
            .keys
            .contains_key(&MENU_SLOT));
        assert!(fixes.is_empty());
    }

    #[test]
    fn repair_upgrades_schema_2_overwatch_win_once() {
        let mut config = Config::starter();
        config.schema = 2;
        let overwatch = config
            .profiles
            .iter_mut()
            .find(|profile| profile.name == "守望先锋模式")
            .unwrap();
        overwatch.keys.remove(&WIN_SLOT);
        overwatch.description = "标准布局；= 与左 Alt 互换、Menu 已禁用，适合守望先锋".to_string();
        let fixes = config.repair();
        assert_eq!(config.schema, CONFIG_SCHEMA);
        let overwatch = config
            .profiles
            .iter()
            .find(|profile| profile.name == "守望先锋模式")
            .unwrap();
        assert_eq!(
            overwatch.keys.get(&WIN_SLOT),
            Some(&Action::Keyboard { usage: 0x47 })
        );
        assert!(overwatch.disables_menu());
        assert_eq!(overwatch.description, OVERWATCH_DESCRIPTION);
        assert!(fixes.iter().any(|fix| fix.contains("Win")));

        // Removing Win after the upgrade must not be undone on the next load.
        config
            .profiles
            .iter_mut()
            .find(|profile| profile.name == "守望先锋模式")
            .unwrap()
            .keys
            .remove(&WIN_SLOT);
        let fixes = config.repair();
        assert!(!config
            .profiles
            .iter()
            .find(|profile| profile.name == "守望先锋模式")
            .unwrap()
            .keys
            .contains_key(&WIN_SLOT));
        assert!(fixes.is_empty());
    }

    #[test]
    fn repair_keeps_custom_win_action_during_upgrade() {
        let mut config = Config::starter();
        config.schema = 2;
        let overwatch = config
            .profiles
            .iter_mut()
            .find(|profile| profile.name == "守望先锋模式")
            .unwrap();
        overwatch
            .keys
            .insert(WIN_SLOT, Action::Keyboard { usage: 0x04 });
        let fixes = config.repair();
        let overwatch = config
            .profiles
            .iter()
            .find(|profile| profile.name == "守望先锋模式")
            .unwrap();
        assert_eq!(
            overwatch.keys.get(&WIN_SLOT),
            Some(&Action::Keyboard { usage: 0x04 })
        );
        assert!(!fixes.iter().any(|fix| fix.contains("Win")));
        config.validate().unwrap();
    }

    #[test]
    fn repair_keeps_custom_menu_action_during_upgrade() {
        let mut config = legacy_schema_1_overwatch();
        config
            .profiles
            .iter_mut()
            .find(|profile| profile.name == "守望先锋模式")
            .unwrap()
            .keys
            .insert(MENU_SLOT, Action::Keyboard { usage: 0x04 });
        let fixes = config.repair();
        let overwatch = config
            .profiles
            .iter()
            .find(|profile| profile.name == "守望先锋模式")
            .unwrap();
        assert_eq!(
            overwatch.keys.get(&MENU_SLOT),
            Some(&Action::Keyboard { usage: 0x04 })
        );
        assert!(!fixes.iter().any(|fix| fix.contains("Menu")));
        config.validate().unwrap();
    }

    #[test]
    fn repair_migrates_legacy_starter_profiles() {
        let mut config = Config::starter();
        // Simulate a configuration created by the first release.
        config
            .profiles
            .retain(|profile| profile.name != "守望先锋模式");
        config.profiles[1].name = "游戏方案".to_string();
        let fixes = config.repair();
        assert!(config
            .profiles
            .iter()
            .any(|profile| profile.name == "CS模式"));
        assert!(!config
            .profiles
            .iter()
            .any(|profile| profile.name == "游戏方案"));
        assert!(config
            .profiles
            .iter()
            .any(|profile| profile.name == "守望先锋模式"));
        assert!(fixes.iter().any(|fix| fix.contains("CS模式")));
        let names: Vec<&str> = config
            .profiles
            .iter()
            .map(|profile| profile.name.as_str())
            .collect();
        assert_eq!(
            names,
            vec!["默认方案", "CS模式", "守望先锋模式", "办公方案"]
        );
        config.validate().unwrap();
        // Running repair twice must not duplicate the new profile.
        let count = config.profiles.len();
        config.repair();
        assert_eq!(config.profiles.len(), count);
    }

    #[test]
    fn profile_key_table_applies_overrides() {
        let config = Config::starter();
        let cs = &config.profiles[1];
        let table = cs.key_table().unwrap();
        assert_eq!(table.slot(49).unwrap().page_type, 11);
        assert_eq!(table.slot(49).unwrap().param1, 4);
        // SOCD pair signature is written to both slots.
        assert_eq!(table.slot(49).unwrap(), table.slot(51).unwrap());
        // Untouched slots stay at their factory default.
        assert_eq!(
            table.slot(0).unwrap(),
            eweadn_proto::keymap().key(0).unwrap().default
        );
    }

    #[test]
    fn profile_validation_rejects_bad_slots_and_actions() {
        let mut profile = Profile::new("测试", "", "#7C8CFF");
        profile.keys.insert(85, Action::Keyboard { usage: 4 });
        assert!(profile.validate().is_err());
        profile.keys.clear();
        profile.keys.insert(127, Action::Keyboard { usage: 4 });
        assert!(profile.validate().is_err());
        profile.keys.clear();
        profile.keys.insert(49, Action::Keyboard { usage: 0xFE });
        assert!(profile.validate().is_err());
        profile.keys.clear();
        assert!(profile.validate().is_ok());
    }

    #[test]
    fn profile_validation_rejects_bad_metadata() {
        let mut profile = Profile::new("   ", "", "#7C8CFF");
        assert!(matches!(profile.validate(), Err(ConfigError::EmptyName)));
        profile.name = "ok".into();
        profile.color = "not-a-color".into();
        assert!(profile.validate().is_err());
        profile.color = "#112233".into();
        profile.led.brightness = 9;
        assert!(profile.validate().is_err());
        profile.led.brightness = 5;
        profile.performance.report_rate = 9;
        assert!(profile.validate().is_err());
        profile.performance.report_rate = 3;
        assert!(profile.validate().is_ok());
    }

    #[test]
    fn remove_profile_refuses_last_and_switches_active() {
        let mut config = Config::starter();
        let active = config.active_profile_id.clone();
        config.remove_profile(&active).unwrap();
        assert_ne!(config.active_profile_id, active);
        while config.profiles.len() > 1 {
            let id = config.profiles[0].id.clone();
            config.remove_profile(&id).unwrap();
        }
        let id = config.profiles[0].id.clone();
        assert!(matches!(
            config.remove_profile(&id),
            Err(ConfigError::LastProfile)
        ));
    }

    #[test]
    fn repair_removes_invalid_profiles() {
        let mut config = Config::starter();
        let mut broken = config.profiles[0].clone();
        broken.id = "p_broken".into();
        broken.name = "".into();
        config.profiles.push(broken);
        let fixes = config.repair();
        assert!(!fixes.is_empty());
        assert!(config.profile("p_broken").is_none());
        config.validate().unwrap();
    }

    #[test]
    fn profile_ids_are_unique_prefixes() {
        let mut seen = BTreeSet::new();
        for _ in 0..32 {
            let id = generate_profile_id();
            assert!(id.starts_with("p_"));
            assert_eq!(id.len(), 10);
            assert!(seen.insert(id));
        }
    }

    #[test]
    fn action_validation_helper() {
        assert!(validate_action(49, &Action::Keyboard { usage: 4 }).is_ok());
        assert!(validate_action(85, &Action::Keyboard { usage: 4 }).is_err());
        assert!(validate_action(49, &Action::Consumer { value: 0x7777 }).is_err());
    }
}
