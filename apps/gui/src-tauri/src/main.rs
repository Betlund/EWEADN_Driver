//! EWEADN X87 desktop control panel (Tauri v2 backend).
//!
//! The frontend lives in `apps/gui/ui` and is bundled into this binary.  The
//! backend proxies commands to the `eweadnd` daemon over its Unix socket,
//! follows the desktop light/dark preference and manages the systemd user
//! service.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod commands;
mod process;
mod theme;

use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use serde_json::Value;
use tauri::{Emitter, Manager};

use commands::AppState;

fn main() {
    let paths = process::resolve_paths();
    let initial_theme = eweadn_config::ConfigStore::load(&paths.config)
        .map(|store| store.config().settings.theme)
        .unwrap_or_default();
    let (bridge, bridge_events) = bridge::BridgeHandle::new(paths.socket.clone());
    let (theme_state, theme_events) = theme::ThemeState::start(initial_theme);
    let state = AppState::new(paths, bridge, bridge_events, theme_state, theme_events);

    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::snapshot,
            commands::catalog,
            commands::profile_get,
            commands::profile_create,
            commands::profile_update,
            commands::profile_delete,
            commands::profile_activate,
            commands::profile_export,
            commands::profile_import,
            commands::settings_update,
            commands::device_read_state,
            commands::device_set_led,
            commands::lighting_set_enabled,
            commands::device_set_game_mode,
            commands::device_factory_reset,
            commands::service_status,
            commands::service_control,
            commands::daemon_start,
            commands::update_check,
            commands::update_install,
            commands::restart_app,
            commands::theme_set_override,
            commands::theme_info,
            commands::open_url,
            commands::log_line,
        ])
        .setup(|app| {
            let (bridge_rx, theme_rx) = {
                let state = app.state::<AppState>();
                let bridge_rx = state
                    .bridge_events
                    .lock()
                    .expect("bridge event lock poisoned")
                    .take();
                let theme_rx = state
                    .theme_events
                    .lock()
                    .expect("theme event lock poisoned")
                    .take();
                (bridge_rx, theme_rx)
            };
            if let Some(rx) = bridge_rx {
                let handle = app.handle().clone();
                std::thread::Builder::new()
                    .name("eweadn-gui-events".to_string())
                    .spawn(move || bridge_event_loop(handle, rx))?;
            }
            if let Some(rx) = theme_rx {
                let handle = app.handle().clone();
                std::thread::Builder::new()
                    .name("eweadn-gui-theme-events".to_string())
                    .spawn(move || theme_event_loop(handle, rx))?;
            }

            // Make sure the driver daemon is running (best effort, in the
            // background so the window opens instantly).
            {
                let handle = app.handle().clone();
                std::thread::Builder::new()
                    .name("eweadn-gui-daemon-start".to_string())
                    .spawn(move || {
                        let paths = handle.state::<AppState>().paths.clone();
                        if !process::probe(&paths.socket) {
                            if let Err(error) = process::ensure_daemon(&paths) {
                                eprintln!("eweadn-gui: {error}");
                            }
                        }
                        // Push a first snapshot once the daemon had a moment to
                        // come up (the frontend also requests one on load).
                        std::thread::sleep(Duration::from_millis(400));
                        emit_snapshot(&handle);
                    })?;
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running the EWEADN X87 control panel");
}

fn emit_snapshot(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    let snapshot: Value = commands::build_snapshot(&state);
    let _ = app.emit("app://snapshot", snapshot);
}

fn bridge_event_loop(
    app: tauri::AppHandle,
    receiver: std::sync::mpsc::Receiver<bridge::BridgeEvent>,
) {
    let mut pending = false;
    loop {
        match receiver.recv_timeout(Duration::from_millis(40)) {
            Ok(event) => match event {
                bridge::BridgeEvent::Connected => {
                    let _ = app.emit(
                        "app://toast",
                        serde_json::json!({"level": "success", "message": "已连接驱动守护进程"}),
                    );
                    pending = true;
                }
                bridge::BridgeEvent::Disconnected(message) => {
                    let _ = app.emit(
                        "app://toast",
                        serde_json::json!({"level": "error", "message": message}),
                    );
                    pending = true;
                }
                bridge::BridgeEvent::Daemon(_event) => {
                    pending = true;
                }
            },
            Err(RecvTimeoutError::Timeout) => {
                if pending {
                    pending = false;
                    emit_snapshot(&app);
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn theme_event_loop(
    app: tauri::AppHandle,
    receiver: std::sync::mpsc::Receiver<theme::ThemeSnapshot>,
) {
    while let Ok(snapshot) = receiver.recv() {
        let _ = app.emit("app://theme", snapshot);
    }
}
