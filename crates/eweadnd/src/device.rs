//! Device session creation and hardware state decoding.

use eweadn_hid::discovery::{DiscoveredDevice, TransportKind};
use eweadn_hid::{HidBackend, HidError, HidrawDevice, MockDevice, Session};
use eweadn_proto::{GameMode, KeyTable, LedEffect};

use crate::types::{DeviceKeysView, HardwareState, KeyOverrideView};

/// A freshly opened device session plus discovery metadata.
pub struct OpenedDevice {
    /// Raw report backend.
    pub backend: Box<dyn HidBackend>,
    /// Discovery metadata for real hardware.
    pub discovered: Option<DiscoveredDevice>,
}

/// Open the first supported keyboard, or the mock firmware.
pub fn open_device(mock: bool) -> Result<OpenedDevice, HidError> {
    if mock {
        return Ok(OpenedDevice {
            backend: Box::new(MockDevice::new()),
            discovered: None,
        });
    }
    let discovered = eweadn_hid::discovery::discover_one()?;
    let backend = HidrawDevice::open(
        discovered.preferred_node(),
        discovered.uses_report_ids,
        discovered.report_id,
    )?;
    Ok(OpenedDevice {
        backend: Box::new(backend),
        discovered: Some(discovered),
    })
}

/// Device node label for the UI.
pub fn node_label(opened: &OpenedDevice) -> Option<String> {
    if let Some(discovered) = &opened.discovered {
        return Some(discovered.preferred_node().display().to_string());
    }
    Some(opened.backend.description())
}

/// Transport label (`wired` / `2.4G`) for the UI.
pub fn transport_label(opened: &OpenedDevice) -> Option<String> {
    if let Some(discovered) = &opened.discovered {
        return Some(
            match discovered.transport {
                TransportKind::Wired => "wired",
                TransportKind::Usb24G => "2.4G",
                TransportKind::Unknown => "unknown",
            }
            .to_string(),
        );
    }
    Some("mock".to_string())
}

/// USB ids for the UI.
pub fn usb_ids(opened: &OpenedDevice) -> (Option<u16>, Option<u16>) {
    match &opened.discovered {
        Some(discovered) => (Some(discovered.vendor_id), Some(discovered.product_id)),
        // The mock keyboard reports the same ids as the wired device.
        None => (Some(eweadn_proto::VENDOR_ID), Some(eweadn_proto::PID_WIRED)),
    }
}

/// Read the complete hardware configuration (LED, performance, key table).
pub fn read_hardware(
    session: &mut Session<Box<dyn HidBackend>>,
) -> Result<HardwareState, HidError> {
    let led = read_led(session)?;
    let game_mode = read_game_mode(session)?;
    let keys = read_keys(session)?;
    Ok(HardwareState {
        led,
        game_mode,
        keys_overridden: overridden_count(&keys),
        key_table_hash: key_table_hash(&keys),
    })
}

/// Read only the LED effect.
pub fn read_led(session: &mut Session<Box<dyn HidBackend>>) -> Result<LedEffect, HidError> {
    session.led_effect()
}

/// Read only the performance configuration.
pub fn read_game_mode(session: &mut Session<Box<dyn HidBackend>>) -> Result<GameMode, HidError> {
    session.game_mode()
}

/// Read only the key table.
pub fn read_keys(session: &mut Session<Box<dyn HidBackend>>) -> Result<KeyTable, HidError> {
    session.key_table()
}

/// Number of physical keys whose action differs from the factory default.
pub fn overridden_count(table: &KeyTable) -> usize {
    let default = KeyTable::factory_default();
    table
        .changed_slots(&default)
        .into_iter()
        .filter(|slot| eweadn_proto::keymap().is_physical(*slot))
        .count()
}

/// FNV-1a hash of the encoded key table.
pub fn key_table_hash(table: &KeyTable) -> String {
    let payload = table.encode();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in payload {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Build the diagnostic view of a key table.
pub fn keys_view(table: &KeyTable) -> DeviceKeysView {
    let keymap = eweadn_proto::keymap();
    let default = KeyTable::factory_default();
    let slots = table.slots().iter().map(|slot| slot.to_bytes()).collect();
    let mut overridden = Vec::new();
    for slot in table.changed_slots(&default) {
        if !keymap.is_physical(slot) {
            continue;
        }
        if let Some(action) = table.action(slot) {
            overridden.push(KeyOverrideView {
                slot,
                label: keymap.slot_label(slot),
                action,
            });
        }
    }
    DeviceKeysView {
        slots,
        overridden,
        key_table_hash: key_table_hash(table),
    }
}

/// Trim the trailing whitespace of a state detail and clamp its length.
pub fn short_detail(detail: impl Into<String>) -> String {
    let detail = detail.into();
    let trimmed = detail.trim();
    if trimmed.chars().count() > 160 {
        trimmed.chars().take(160).collect::<String>() + "…"
    } else {
        trimmed.to_string()
    }
}

// ---------------------------------------------------------------------------
// /proc based diagnostics
// ---------------------------------------------------------------------------

/// One process that currently owns an open hidraw file descriptor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidrawHolder {
    /// Process id.
    pub pid: u32,
    /// Process name (`comm`).
    pub name: String,
    /// Device path the descriptor points at.
    pub target: String,
}

fn current_uid() -> u32 {
    unsafe { libc::geteuid() }
}

fn proc_pids() -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .collect()
}

fn pid_comm(pid: u32) -> String {
    std::fs::read_to_string(format!("/proc/{pid}/comm"))
        .map(|text| text.trim().to_string())
        .unwrap_or_else(|_| format!("pid {pid}"))
}

fn pid_uid(pid: u32) -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(format!("/proc/{pid}"))
        .ok()
        .map(|metadata| metadata.uid())
}

fn pid_exe_name(pid: u32) -> Option<String> {
    let path = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let name = path.file_name()?.to_string_lossy().to_string();
    Some(name.trim_end_matches(" (deleted)").to_string())
}

/// Find running `eweadnd` processes owned by the current user.
pub fn find_daemon_processes(exclude_pid: Option<u32>) -> Vec<(u32, String)> {
    let uid = current_uid();
    let mut result = Vec::new();
    for pid in proc_pids() {
        if Some(pid) == exclude_pid || pid_uid(pid) != Some(uid) {
            continue;
        }
        let name = pid_comm(pid);
        let exe = pid_exe_name(pid).unwrap_or_default();
        let is_daemon = exe == "eweadnd" || name == "eweadnd";
        if is_daemon {
            result.push((pid, name));
        }
    }
    result.sort_by_key(|(pid, _)| *pid);
    result
}

/// Find processes (of the current user) that hold a hidraw device open.
pub fn find_hidraw_holders(exclude_pid: Option<u32>) -> Vec<HidrawHolder> {
    use std::collections::BTreeSet;

    let uid = current_uid();
    let mut holders = Vec::new();
    let mut seen = BTreeSet::new();
    for pid in proc_pids() {
        if Some(pid) == exclude_pid || pid_uid(pid) != Some(uid) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(target) = std::fs::read_link(entry.path()) else {
                continue;
            };
            let target = target.to_string_lossy().to_string();
            if !target.contains("hidraw") {
                continue;
            }
            if seen.insert((pid, target.clone())) {
                holders.push(HidrawHolder {
                    pid,
                    name: pid_comm(pid),
                    target,
                });
            }
        }
    }
    holders.sort_by_key(|holder| (holder.pid, holder.target.clone()));
    holders
}

/// Compact human readable holder list, e.g. `pid 1234 (eweadnd) -> /dev/hidraw3`.
pub fn describe_hidraw_holders(holders: &[HidrawHolder]) -> String {
    holders
        .iter()
        .map(|holder| format!("pid {} ({}) -> {}", holder.pid, holder.name, holder.target))
        .collect::<Vec<_>>()
        .join("；")
}
