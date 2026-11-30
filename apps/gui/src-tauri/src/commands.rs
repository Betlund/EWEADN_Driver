//! Tauri command handlers exposed to the web frontend.

use std::io::Write;
use std::process::{Command, Stdio};

use eweadn_config::{Config, ConfigStore, ProfileSummary};
use serde_json::{json, Value};
use tauri::State;

use crate::bridge::BridgeHandle;
use crate::process::{self, GuiPaths};
use crate::theme::{self, ThemeState};

/// Shared application state.
pub struct AppState {
    /// Resolved daemon socket / config paths.
    pub paths: GuiPaths,
    /// IPC bridge to the daemon.
    pub bridge: BridgeHandle,
    /// Theme watcher state.
    pub theme: ThemeState,
    /// Ports for the bridge event thread (taken in setup).
    pub bridge_events:
        std::sync::Mutex<Option<std::sync::mpsc::Receiver<crate::bridge::BridgeEvent>>>,
    /// Ports for the theme event thread (taken in setup).
    pub theme_events: std::sync::Mutex<Option<std::sync::mpsc::Receiver<theme::ThemeSnapshot>>>,
}

impl AppState {
    /// Build the managed state.
    pub fn new(
        paths: GuiPaths,
        bridge: BridgeHandle,
        bridge_events: std::sync::mpsc::Receiver<crate::bridge::BridgeEvent>,
        theme: ThemeState,
        theme_events: std::sync::mpsc::Receiver<theme::ThemeSnapshot>,
    ) -> AppState {
        AppState {
            paths,
            bridge,
            theme,
            bridge_events: std::sync::Mutex::new(Some(bridge_events)),
            theme_events: std::sync::Mutex::new(Some(theme_events)),
        }
    }
}

/// Capabilities reported to the frontend (classic X87 firmware limits).
fn capabilities() -> Value {
    json!({
        "remap": true,
        "fn_layer": false,
        "macros": false,
        "advanced_keys": ["socd"],
        "custom_led": false,
        "lighting_moods": true,
    })
}

fn summaries(config: &Config) -> Vec<ProfileSummary> {
    let active = &config.active_profile_id;
    config
        .profiles
        .iter()
        .map(|profile| profile.summary(profile.id == *active))
        .collect()
}

fn offline_config(path: &std::path::Path) -> Config {
    ConfigStore::load(path)
        .map(|store| store.config().clone())
        .unwrap_or_else(|_| Config::starter())
}

/// Build the snapshot shared by the command and the event loop.
pub fn build_snapshot(state: &AppState) -> Value {
    match state.bridge.call("status", Value::Null) {
        Ok(mut status) => {
            status["capabilities"] = capabilities();
            status
        }
        Err(error) => {
            let config = offline_config(&state.paths.config);
            json!({
                "schema": 1,
                "daemon": {
                    "running": false,
                    "version": Value::Null,
                    "pid": Value::Null,
                    "uptime_s": 0,
                    "socket_path": state.paths.socket.display().to_string(),
                    "config_path": state.paths.config.display().to_string(),
                    "http": { "enabled": false, "addr": Value::Null, "configured_port": 8765 },
                    "mock": state.paths.mock,
                    "error": error,
                },
                "device": {
                    "state": "disconnected",
                    "detail": "驱动守护进程未运行",
                    "node": Value::Null,
                    "transport": Value::Null,
                    "vendor_id": Value::Null,
                    "product_id": Value::Null,
                    "info": Value::Null,
                    "hardware": Value::Null,
                    "last_error": Value::Null,
                    "last_seen_at_ms": 0,
                },
                "active_profile_id": config.active_profile_id,
                "profiles": summaries(&config),
                "settings": config.settings,
                "apply": {
                    "state": "idle",
                    "profile_id": Value::Null,
                    "step": Value::Null,
                    "progress": 0.0,
                    "error": Value::Null,
                    "last_applied_at_ms": 0,
                    "last_duration_ms": 0,
                },
                "capabilities": capabilities(),
            })
        }
    }
}

fn app_info_value(state: &AppState) -> Value {
    let hello = state.bridge.call("hello", Value::Null).ok();
    let theme = state.theme.snapshot();
    json!({
        "name": "EWEADN X87 控制中心",
        "version": env!("CARGO_PKG_VERSION"),
        "daemon_version": hello.as_ref().and_then(|hello| hello["version"].as_str()).unwrap_or(""),
        "socket_path": state.paths.socket.display().to_string(),
        "config_path": state.paths.config.display().to_string(),
        "http_addr": hello.as_ref().and_then(|hello| hello["http"]["addr"].as_str()),
        "mock": state.paths.mock,
        "theme": {
            "effective": theme.effective,
            "source": theme.source,
            "override": theme.override_mode,
        },
        "service": process::service_status(&state.paths),
    })
}

/// Check GitHub Releases for a newer driver build.
#[tauri::command]
pub async fn update_check() -> Result<Value, String> {
    let availability = tauri::async_runtime::spawn_blocking(eweadn_update::check_default)
        .await
        .map_err(|error| format!("更新检查任务失败: {error}"))?
        .map_err(|error| error.to_string())?;
    serde_json::to_value(&availability).map_err(|error| error.to_string())
}

/// Download, verify and install the latest release, then restart the daemon.
#[tauri::command]
pub async fn update_install(state: State<'_, AppState>) -> Result<Value, String> {
    let paths = state.paths.clone();
    let availability = tauri::async_runtime::spawn_blocking(eweadn_update::check_default)
        .await
        .map_err(|error| format!("更新检查任务失败: {error}"))?
        .map_err(|error| error.to_string())?;
    if !availability.available() {
        return Ok(json!({
            "updated": false,
            "state": availability.state,
            "current_version": availability.current_version,
            "latest_version": availability.latest_version,
        }));
    }
    let report =
        tauri::async_runtime::spawn_blocking(move || eweadn_update::install(&availability, None))
            .await
            .map_err(|error| format!("更新安装任务失败: {error}"))?
            .map_err(|error| error.to_string())?;

    process::service_control("restart", &paths).map_err(|error| {
        format!(
            "可执行文件已更新到 {}，但重启守护进程失败: {error}",
            report.version
        )
    })?;
    Ok(json!({
        "updated": true,
        "version": report.version,
        "previous_version": report.previous_version,
        "tag": report.tag,
        "target_dir": report.target_dir,
        "installed": report.installed,
        "daemon_restarted": true,
        "restart_required": true,
        "detail": format!("已更新到 {}，重启控制面板后生效", report.version),
    }))
}

/// Relaunch the GUI process (used after installing an update).
#[tauri::command]
pub fn restart_app(app: tauri::AppHandle) {
    app.request_restart();
}

/// Static application + daemon information.
#[tauri::command]
pub async fn app_info(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(app_info_value(&state))
}

/// Full snapshot (also pushed through the `app://snapshot` event).
#[tauri::command]
pub async fn snapshot(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(build_snapshot(&state))
}

/// Embedded key map and action catalog.
#[tauri::command]
pub fn catalog() -> Result<Value, String> {
    let keymap: Value =
        serde_json::from_str(eweadn_proto::keymap_json()).map_err(|error| error.to_string())?;
    let actions: Value =
        serde_json::from_str(eweadn_proto::catalog_json()).map_err(|error| error.to_string())?;
    Ok(json!({ "keymap": keymap, "actions": actions }))
}

/// Read (or fall back to the on-disk copy of) a profile.
fn profile_from_disk(state: &AppState, id: &str) -> Result<Value, String> {
    let config = offline_config(&state.paths.config);
    config
        .profile(id)
        .cloned()
        .map(|profile| serde_json::to_value(profile).unwrap_or(Value::Null))
        .ok_or_else(|| format!("配置方案不存在: {id}"))
}

/// Read one profile.
#[tauri::command]
pub async fn profile_get(state: State<'_, AppState>, id: String) -> Result<Value, String> {
    match state.bridge.call("profile_get", json!({"id": id})) {
        Ok(profile) => Ok(profile),
        Err(_) => profile_from_disk(&state, &id),
    }
}

/// Create a profile.
#[tauri::command]
pub async fn profile_create(
    state: State<'_, AppState>,
    name: Option<String>,
    description: Option<String>,
    color: Option<String>,
    duplicate_of: Option<String>,
) -> Result<Value, String> {
    state.bridge.call(
        "profile_create",
        json!({
            "name": name,
            "description": description,
            "color": color,
            "duplicate_of": duplicate_of,
        }),
    )
}

/// Partially update a profile.
#[tauri::command]
pub async fn profile_update(
    state: State<'_, AppState>,
    id: String,
    patch: Value,
) -> Result<Value, String> {
    state
        .bridge
        .call("profile_update", json!({"id": id, "patch": patch}))
}

/// Delete a profile.
#[tauri::command]
pub async fn profile_delete(state: State<'_, AppState>, id: String) -> Result<Value, String> {
    state.bridge.call("profile_delete", json!({"id": id}))
}

/// Activate a profile and write it to the keyboard.
#[tauri::command]
pub async fn profile_activate(state: State<'_, AppState>, id: String) -> Result<Value, String> {
    state.bridge.call("profile_activate", json!({"id": id}))
}

/// Export a profile as JSON text.
#[tauri::command]
pub async fn profile_export(state: State<'_, AppState>, id: String) -> Result<Value, String> {
    match state.bridge.call("profile_export", json!({"id": id})) {
        Ok(value) => Ok(value),
        Err(_) => {
            let profile = profile_from_disk(&state, &id)?;
            let json = serde_json::to_string_pretty(&profile).map_err(|error| error.to_string())?;
            Ok(json!({ "json": json }))
        }
    }
}

/// Import a profile from JSON text.
#[tauri::command]
pub async fn profile_import(state: State<'_, AppState>, json: String) -> Result<Value, String> {
    state.bridge.call("profile_import", json!({ "json": json }))
}

/// Update driver settings.
#[tauri::command]
pub async fn settings_update(state: State<'_, AppState>, patch: Value) -> Result<Value, String> {
    if let Some(theme) = patch.get("theme").and_then(Value::as_str) {
        if let Ok(mode) = theme::parse_theme_mode(theme) {
            state.theme.set_override(mode);
        }
    }
    state
        .bridge
        .call("settings_update", json!({ "patch": patch }))
}

/// Re-read the device state from the keyboard.
#[tauri::command]
pub async fn device_read_state(state: State<'_, AppState>) -> Result<Value, String> {
    let value = state.bridge.call("device_refresh", Value::Null)?;
    let hardware = &value["device"]["hardware"];
    Ok(json!({
        "led": hardware["led"].clone(),
        "game_mode": hardware["game_mode"].clone(),
        "keys_overridden": hardware["keys_overridden"].clone(),
        "key_table_hash": hardware["key_table_hash"].clone(),
    }))
}

/// Write a lighting effect directly to the keyboard.
#[tauri::command]
pub async fn device_set_led(state: State<'_, AppState>, led: Value) -> Result<Value, String> {
    state.bridge.call("device_set_led", json!({ "led": led }))?;
    Ok(json!({ "ok": true }))
}

/// Turn the LEDs off or restore the active profile's lighting.
#[tauri::command]
pub async fn lighting_set_enabled(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<Value, String> {
    state
        .bridge
        .call("lighting_set_enabled", json!({ "enabled": enabled }))
}

/// Write performance settings directly to the keyboard.
#[tauri::command]
pub async fn device_set_game_mode(
    state: State<'_, AppState>,
    game_mode: Value,
) -> Result<Value, String> {
    state
        .bridge
        .call("device_set_game_mode", json!({ "game_mode": game_mode }))?;
    Ok(json!({ "ok": true }))
}

/// Restore firmware defaults.
#[tauri::command]
pub async fn device_factory_reset(
    state: State<'_, AppState>,
    confirm: bool,
) -> Result<Value, String> {
    state
        .bridge
        .call("device_factory_reset", json!({ "confirm": confirm }))?;
    Ok(json!({ "ok": true }))
}

/// systemd / auto-start status.
#[tauri::command]
pub fn service_status(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(process::service_status(&state.paths))
}

/// Control the daemon or the systemd user service.
#[tauri::command]
pub async fn service_control(state: State<'_, AppState>, action: String) -> Result<Value, String> {
    let status = process::service_control(&action, &state.paths)?;
    let detail = match action.as_str() {
        "start" => "守护进程已启动",
        "stop" => "守护进程已停止",
        "restart" => "守护进程已重启",
        "enable_autostart" => "已启用开机自启动",
        "disable_autostart" => "已取消开机自启动",
        "install_user" => "已安装并启动 systemd 用户服务",
        "uninstall_user" => "已移除 systemd 用户服务",
        "clean" => "已清理残留守护进程",
        other => other,
    };
    Ok(json!({ "ok": true, "status": status, "detail": detail }))
}

/// Start the daemon if needed.
#[tauri::command]
pub async fn daemon_start(state: State<'_, AppState>) -> Result<Value, String> {
    let detail = process::ensure_daemon(&state.paths)?;
    Ok(json!({ "ok": true, "detail": detail }))
}

/// Change the theme override (persisted through the daemon settings).
#[tauri::command]
pub async fn theme_set_override(state: State<'_, AppState>, mode: String) -> Result<Value, String> {
    let parsed = theme::parse_theme_mode(&mode)?;
    let _ = state
        .bridge
        .call("settings_update", json!({ "patch": { "theme": parsed } }));
    let snapshot = state.theme.set_override(parsed);
    Ok(json!({ "ok": true, "effective": snapshot.effective, "theme": snapshot }))
}

/// Current theme resolution.
#[tauri::command]
pub fn theme_info(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(serde_json::to_value(state.theme.snapshot()).unwrap_or(Value::Null))
}

/// Open a documentation / project link in the browser (https only).
#[tauri::command]
pub async fn open_url(url: String) -> Result<Value, String> {
    if !url.starts_with("https://") {
        return Err("只允许打开 https 链接".to_string());
    }
    let status = Command::new("xdg-open")
        .arg(&url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match status {
        Ok(status) if status.success() => Ok(json!({ "ok": true })),
        Ok(_) => Err("无法打开浏览器".to_string()),
        Err(error) => Err(format!("无法执行 xdg-open: {error}")),
    }
}

/// Write a line to the GUI log (diagnostics from the frontend).
#[tauri::command]
pub fn log_line(level: String, message: String) -> Result<(), String> {
    let log_path = eweadn_config::paths::state_dir().join("gui.log");
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
    {
        let _ = writeln!(file, "[{}] {level}: {message}", eweadn_config::now_ms());
    }
    Ok(())
}
