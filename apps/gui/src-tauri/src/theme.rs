//! Follow the desktop light/dark preference.
//!
//! Primary source is the XDG desktop portal setting
//! `org.freedesktop.appearance color-scheme` (works on KDE Plasma 6, GNOME and
//! most other desktops).  When the portal is unavailable we fall back to the
//! GTK theme name, `gsettings` and the KDE colour scheme configuration.

use std::ops::Deref;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use eweadn_config::ThemeMode;
use serde::Serialize;

/// Current theme resolution result.
#[derive(Debug, Clone, Serialize)]
pub struct ThemeSnapshot {
    /// `"dark"` or `"light"`.
    pub effective: String,
    /// Where the value came from: `portal`, `gtk`, `gsettings`, `kde`, `config`.
    pub source: String,
    /// User override (`auto`, `light`, `dark`).
    pub override_mode: ThemeMode,
}

impl Default for ThemeSnapshot {
    fn default() -> Self {
        ThemeSnapshot {
            effective: "dark".to_string(),
            source: "config".to_string(),
            override_mode: ThemeMode::Auto,
        }
    }
}

/// Shared theme state.
#[derive(Clone)]
pub struct ThemeState {
    snapshot: Arc<RwLock<ThemeSnapshot>>,
    override_mode: Arc<RwLock<ThemeMode>>,
}

impl ThemeState {
    /// Start the watcher thread.
    pub fn start(initial_override: ThemeMode) -> (ThemeState, Receiver<ThemeSnapshot>) {
        let (system_theme, source) = detect_system_theme();
        let effective = match initial_override {
            ThemeMode::Light => "light".to_string(),
            ThemeMode::Dark => "dark".to_string(),
            ThemeMode::Auto => system_theme,
        };
        let snapshot = ThemeSnapshot {
            effective,
            source: if initial_override == ThemeMode::Auto {
                source
            } else {
                "override".to_string()
            },
            override_mode: initial_override,
        };
        let state = ThemeState {
            snapshot: Arc::new(RwLock::new(snapshot)),
            override_mode: Arc::new(RwLock::new(initial_override)),
        };
        let (tx, rx) = mpsc::channel();
        let watcher_state = state.clone();
        std::thread::Builder::new()
            .name("eweadn-gui-theme".to_string())
            .spawn(move || watcher(watcher_state, tx))
            .expect("failed to spawn theme watcher");
        (state, rx)
    }

    /// Current snapshot.
    pub fn snapshot(&self) -> ThemeSnapshot {
        self.snapshot.read().expect("theme lock poisoned").clone()
    }

    /// Set the override and return the new effective theme.
    pub fn set_override(&self, mode: ThemeMode) -> ThemeSnapshot {
        *self.override_mode.write().expect("theme lock poisoned") = mode;
        let (system, source) = detect_system_theme();
        let effective = match mode {
            ThemeMode::Light => "light".to_string(),
            ThemeMode::Dark => "dark".to_string(),
            ThemeMode::Auto => system,
        };
        let snapshot = ThemeSnapshot {
            effective,
            source: if mode == ThemeMode::Auto {
                source
            } else {
                "override".to_string()
            },
            override_mode: mode,
        };
        *self.snapshot.write().expect("theme lock poisoned") = snapshot.clone();
        snapshot
    }

    fn refresh(&self) -> Option<ThemeSnapshot> {
        let mode = *self.override_mode.read().expect("theme lock poisoned");
        let (system, source) = detect_system_theme();
        let effective = match mode {
            ThemeMode::Light => "light".to_string(),
            ThemeMode::Dark => "dark".to_string(),
            ThemeMode::Auto => system,
        };
        let snapshot = ThemeSnapshot {
            effective,
            source: if mode == ThemeMode::Auto {
                source
            } else {
                "override".to_string()
            },
            override_mode: mode,
        };
        let changed = {
            let current = self.snapshot.read().expect("theme lock poisoned");
            current.effective != snapshot.effective || current.source != snapshot.source
        };
        if changed {
            *self.snapshot.write().expect("theme lock poisoned") = snapshot.clone();
            Some(snapshot)
        } else {
            None
        }
    }
}

fn watcher(state: ThemeState, sender: Sender<ThemeSnapshot>) {
    let _ = sender.send(state.snapshot());
    loop {
        std::thread::sleep(Duration::from_secs(2));
        if let Some(snapshot) = state.refresh() {
            if sender.send(snapshot).is_err() {
                return;
            }
        }
    }
}

fn detect_system_theme() -> (String, String) {
    if let Some(value) = portal_color_scheme() {
        let effective = match value {
            1 => "dark",
            2 => "light",
            _ => "light",
        };
        return (effective.to_string(), "portal".to_string());
    }
    if let Ok(theme) = std::env::var("GTK_THEME") {
        let lower = theme.to_lowercase();
        if lower.contains("dark") {
            return ("dark".to_string(), "gtk".to_string());
        }
        if lower.contains("light") {
            return ("light".to_string(), "gtk".to_string());
        }
    }
    if let Some(dark) = gsettings_dark() {
        return (
            if dark { "dark" } else { "light" }.to_string(),
            "gsettings".to_string(),
        );
    }
    if let Some(dark) = kde_dark() {
        return (
            if dark { "dark" } else { "light" }.to_string(),
            "kde".to_string(),
        );
    }
    ("light".to_string(), "fallback".to_string())
}

fn portal_color_scheme() -> Option<u32> {
    static CONNECTION: std::sync::OnceLock<Option<zbus::blocking::Connection>> =
        std::sync::OnceLock::new();
    let connection = CONNECTION.get_or_init(|| {
        // A failed connection is cached as None for the lifetime of the process;
        // the theme watcher then keeps using the fallbacks.
        zbus::blocking::Connection::session().ok()
    });
    let connection = connection.as_ref()?;
    let reply = connection
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "ReadOne",
            &("org.freedesktop.appearance", "color-scheme"),
        )
        .ok()?;
    let values: (zbus::zvariant::OwnedValue,) = reply.body().deserialize().ok()?;
    match values.0.deref() {
        zbus::zvariant::Value::U32(value) => Some(*value),
        zbus::zvariant::Value::U8(value) => Some(u32::from(*value)),
        zbus::zvariant::Value::I32(value) => u32::try_from(*value).ok(),
        _ => None,
    }
}

fn gsettings_dark() -> Option<bool> {
    let output = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.contains("prefer-dark") {
        Some(true)
    } else if text.contains("prefer-light") || text.contains("default") {
        Some(false)
    } else {
        None
    }
}

fn kde_dark() -> Option<bool> {
    let home = std::env::var_os("HOME")?;
    for relative in [".config/kdeglobals", ".config/kdedefaults/kdeglobals"] {
        let path = std::path::PathBuf::from(&home).join(relative);
        let Ok(contents) = std::fs::read_to_string(&path) else {
            continue;
        };
        for line in contents.lines() {
            if let Some((key, value)) = line.split_once('=') {
                if key.trim() == "ColorScheme" {
                    let lower = value.to_lowercase();
                    if lower.contains("dark") {
                        return Some(true);
                    }
                    if lower.contains("light") {
                        return Some(false);
                    }
                }
            }
        }
    }
    None
}

/// Parse a theme override string from the frontend.
pub fn parse_theme_mode(value: &str) -> Result<ThemeMode, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "auto" | "system" => Ok(ThemeMode::Auto),
        "light" => Ok(ThemeMode::Light),
        "dark" => Ok(ThemeMode::Dark),
        other => Err(format!("未知主题模式: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_mode_parsing() {
        assert_eq!(parse_theme_mode("auto").unwrap(), ThemeMode::Auto);
        assert_eq!(parse_theme_mode("Light").unwrap(), ThemeMode::Light);
        assert_eq!(parse_theme_mode("DARK").unwrap(), ThemeMode::Dark);
        assert!(parse_theme_mode("blue").is_err());
    }

    #[test]
    fn detection_produces_known_values() {
        let (effective, source) = detect_system_theme();
        assert!(effective == "dark" || effective == "light");
        assert!(!source.is_empty());
    }
}
