//! Read-only sysfs discovery of the EWEADN X87 vendor HID interface.
//!
//! The keyboard exposes three HID interfaces; only the third one
//! (`8-4:1.2` on the reference machine, usage page `0xFF68`, usage `0x61`)
//! carries the configuration protocol.  Discovery never opens `/dev/hidraw*`
//! so it is safe to run while the daemon owns the device.

use std::path::{Path, PathBuf};

use serde::Serialize;

use eweadn_proto::{PID_DONGLE_24G, PID_WIRED, VENDOR_ID, VENDOR_USAGE, VENDOR_USAGE_PAGE};

use crate::error::HidError;

/// Default sysfs root for hidraw devices.
pub const SYSFS_HIDRAW: &str = "/sys/class/hidraw";
/// Default devtmpfs root.
pub const DEV_ROOT: &str = "/dev";
/// Stable symlink created by the packaged udev rule.
pub const STABLE_SYMLINK: &str = "eweadn-hidraw";

/// Transport variant deduced from the USB product id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportKind {
    /// Wired USB connection.
    Wired,
    /// 2.4 GHz receiver.
    Usb24G,
    /// Unknown / unsupported product id.
    Unknown,
}

impl TransportKind {
    /// Human readable name.
    pub fn label(self) -> &'static str {
        match self {
            TransportKind::Wired => "wired",
            TransportKind::Usb24G => "2.4G",
            TransportKind::Unknown => "unknown",
        }
    }
}

/// Metadata of one discovered vendor HID interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiscoveredDevice {
    /// `/dev/hidrawN` path (or the stable symlink if present).
    pub node: PathBuf,
    /// Stable `/dev/eweadn-hidraw` symlink, when the udev rule is installed.
    pub stable_node: Option<PathBuf>,
    /// hidraw device name (`hidraw3`).
    pub hidraw_name: String,
    /// Resolved sysfs path.
    pub sysfs_path: PathBuf,
    /// USB vendor id.
    pub vendor_id: u16,
    /// USB product id.
    pub product_id: u16,
    /// HID name from sysfs (`SONIX X87`).
    pub hid_name: String,
    /// HID physical path from sysfs (`usb-.../input2`).
    pub hid_phys: String,
    /// Top level usage page from the report descriptor.
    pub usage_page: u16,
    /// Top level usage from the report descriptor.
    pub usage: u16,
    /// Whether the interface uses numbered reports.
    pub uses_report_ids: bool,
    /// Report ID byte prepended on hidraw writes (`0` for unnumbered reports).
    pub report_id: u8,
    /// Wired / 2.4G.
    pub transport: TransportKind,
    /// Whether the `/dev` node currently exists.
    pub node_present: bool,
}

impl DiscoveredDevice {
    /// Preferred node path: stable symlink when available.
    pub fn preferred_node(&self) -> &Path {
        self.stable_node.as_deref().unwrap_or(&self.node)
    }

    /// Whether this is a wired connection.
    pub fn is_wired(&self) -> bool {
        self.transport == TransportKind::Wired
    }
}

/// Discover devices under the default sysfs and devtmpfs roots.
pub fn discover() -> Vec<DiscoveredDevice> {
    discover_in(Path::new(SYSFS_HIDRAW), Path::new(DEV_ROOT))
}

/// Filter out sibling Huafenda keyboards that share `0c45:8006` or `0c45:fefe`.
pub fn is_supported_hid_name(transport: TransportKind, hid_name: &str) -> bool {
    let upper = hid_name.trim().to_ascii_uppercase();
    const REJECTED: [&str; 10] = [
        "SMART875", "X75", "M98", "X87 V2", "X87V2", "X87S", "X87-S", "X87 HE", "X87HE", "NEON",
    ];
    if REJECTED.iter().any(|token| upper.contains(token)) {
        return false;
    }
    match transport {
        TransportKind::Wired => upper.is_empty() || upper == "X87" || upper.ends_with(" X87"),
        TransportKind::Usb24G => true,
        TransportKind::Unknown => false,
    }
}

/// Read-only check for a wired X87 running legacy firmware (no `0xFF68:0x61` interface).
pub fn has_legacy_wired_x87() -> bool {
    has_legacy_wired_x87_in(Path::new(SYSFS_HIDRAW))
}

/// Variant of [`has_legacy_wired_x87`] for explicit sysfs roots (tests).
pub fn has_legacy_wired_x87_in(sysfs_root: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(sysfs_root) else {
        return false;
    };
    let mut saw_wired_x87 = false;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("hidraw") {
            continue;
        }
        let device_dir = entry.path().join("device");
        let Ok(uevent) = std::fs::read_to_string(device_dir.join("uevent")) else {
            continue;
        };
        let fields = parse_uevent(&uevent);
        let Some((vendor_id, product_id)) = fields.get("HID_ID").and_then(|v| parse_hid_id(v))
        else {
            continue;
        };
        if vendor_id != VENDOR_ID || product_id != PID_WIRED {
            continue;
        }
        let hid_name = fields.get("HID_NAME").map(String::as_str).unwrap_or("");
        if hid_name.trim().is_empty() || !is_supported_hid_name(TransportKind::Wired, hid_name) {
            continue;
        }
        saw_wired_x87 = true;
        if let Ok(descriptor) = std::fs::read(device_dir.join("report_descriptor")) {
            let parsed = parse_descriptor(&descriptor);
            if parsed.usage_page == VENDOR_USAGE_PAGE && parsed.usage == VENDOR_USAGE {
                return false;
            }
        }
    }
    saw_wired_x87
}

/// Discover devices under explicit roots (used by tests).
pub fn discover_in(sysfs_root: &Path, dev_root: &Path) -> Vec<DiscoveredDevice> {
    let mut candidates = Vec::new();
    let entries = match std::fs::read_dir(sysfs_root) {
        Ok(entries) => entries,
        Err(error) => {
            tracing::debug!("cannot scan {}: {error}", sysfs_root.display());
            return candidates;
        }
    };

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("hidraw") {
            continue;
        }
        let device_dir = entry.path().join("device");
        let uevent = match std::fs::read_to_string(device_dir.join("uevent")) {
            Ok(text) => text,
            Err(_) => continue,
        };
        let descriptor = match std::fs::read(device_dir.join("report_descriptor")) {
            Ok(bytes) => bytes,
            Err(_) => continue,
        };
        let fields = parse_uevent(&uevent);
        let Some((vendor_id, product_id)) =
            fields.get("HID_ID").and_then(|value| parse_hid_id(value))
        else {
            continue;
        };
        if vendor_id != VENDOR_ID {
            continue;
        }
        let transport = match product_id {
            PID_WIRED => TransportKind::Wired,
            PID_DONGLE_24G => TransportKind::Usb24G,
            _ => continue,
        };
        let hid_name = fields.get("HID_NAME").cloned().unwrap_or_default();
        if !is_supported_hid_name(transport, &hid_name) {
            tracing::debug!(hidraw = %name, hid_name = %hid_name, "ignoring sibling Huafenda device");
            continue;
        }
        let parsed = parse_descriptor(&descriptor);
        let hid_phys = fields.get("HID_PHYS").cloned().unwrap_or_default();
        let vendor_interface =
            parsed.usage_page == VENDOR_USAGE_PAGE && parsed.usage == VENDOR_USAGE;
        if !vendor_interface {
            continue;
        }
        let devnode = dev_root.join(&name);
        let stable = dev_root.join(STABLE_SYMLINK);
        let stable_node = match std::fs::read_link(&stable) {
            Ok(target) if target.file_name() == Some(name.as_ref()) => Some(stable.clone()),
            _ => None,
        };
        candidates.push(DiscoveredDevice {
            node: devnode.clone(),
            stable_node,
            hidraw_name: name,
            sysfs_path: entry.path(),
            vendor_id,
            product_id,
            hid_name,
            hid_phys,
            usage_page: parsed.usage_page,
            usage: parsed.usage,
            uses_report_ids: parsed.uses_report_ids,
            report_id: if parsed.uses_report_ids {
                parsed.report_id
            } else {
                0
            },
            transport,
            node_present: devnode.exists(),
        });
    }

    // Prefer wired connections over 2.4G dongles, then name order.
    candidates.sort_by_key(|device| (!device.is_wired(), device.hidraw_name.clone()));
    candidates
}

/// Discover exactly one device or return [`HidError::NotFound`].
pub fn discover_one() -> Result<DiscoveredDevice, HidError> {
    discover().into_iter().next().ok_or(HidError::NotFound)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct DescriptorInfo {
    usage_page: u16,
    usage: u16,
    uses_report_ids: bool,
    report_id: u8,
}

/// Parse the top-level usage page, usage and report-id usage of a HID descriptor.
fn parse_descriptor(descriptor: &[u8]) -> DescriptorInfo {
    let mut info = DescriptorInfo::default();
    let mut index = 0usize;
    let mut found_page = false;
    let mut found_usage = false;

    while index < descriptor.len() {
        let prefix = descriptor[index];
        if prefix == 0xFE {
            // Long item: prefix, data size, long item tag, data...
            if index + 2 >= descriptor.len() {
                break;
            }
            let data_len = descriptor[index + 1] as usize;
            index += 3 + data_len;
            continue;
        }
        let size_code = prefix & 0x03;
        let data_len = match size_code {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 4,
        };
        let item_type = (prefix >> 2) & 0x03;
        let tag = (prefix >> 4) & 0x0F;
        let start = index + 1;
        let end = start + data_len;
        if end > descriptor.len() {
            break;
        }
        let value = descriptor[start..end]
            .iter()
            .enumerate()
            .fold(0u32, |acc, (shift, byte)| {
                acc | (u32::from(*byte) << (shift * 8))
            });
        match (item_type, tag) {
            (1, 0) if !found_page => {
                info.usage_page = value as u16;
                found_page = true;
            }
            (2, 0) if !found_usage => {
                info.usage = value as u16;
                found_usage = true;
            }
            (1, 8) => {
                info.uses_report_ids = true;
                if info.report_id == 0 {
                    info.report_id = value as u8;
                }
            }
            _ => {}
        }
        index = end;
    }
    info
}

fn parse_uevent(text: &str) -> std::collections::BTreeMap<String, String> {
    let mut fields = std::collections::BTreeMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.split_once('=') {
            fields.insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    fields
}

fn parse_hid_id(text: &str) -> Option<(u16, u16)> {
    let mut parts = text.split(':');
    let _bus = parts.next()?;
    let vendor = u16::from_str_radix(parts.next()?.trim_start_matches("0x"), 16).ok()?;
    let product = u16::from_str_radix(parts.next()?.trim_start_matches("0x"), 16).ok()?;
    Some((vendor, product))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct TempTree {
        root: PathBuf,
    }

    impl TempTree {
        fn new(label: &str) -> TempTree {
            let root = std::env::temp_dir().join(format!(
                "eweadn-hid-discovery-{}-{}",
                std::process::id(),
                label
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("sys")).unwrap();
            fs::create_dir_all(root.join("dev")).unwrap();
            TempTree { root }
        }

        fn add(&self, name: &str, uevent: &str, descriptor: &[u8]) {
            let device = self.root.join("sys").join(name).join("device");
            fs::create_dir_all(&device).unwrap();
            fs::write(device.join("uevent"), uevent).unwrap();
            fs::write(device.join("report_descriptor"), descriptor).unwrap();
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn vendor_descriptor(report_ids: bool) -> Vec<u8> {
        let mut descriptor = vec![
            0x06, 0x68, 0xFF, // usage page 0xFF68
            0x09, 0x61, // usage 0x61
            0xA1, 0x01, // collection application
        ];
        if report_ids {
            descriptor.extend_from_slice(&[0x85, 0x05]);
        }
        descriptor.extend_from_slice(&[
            0x09, 0x62, // input
            0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x40, 0x81,
            0x02, // input 64 bytes
            0x09, 0x63, // output
            0x95, 0x40, 0x91, 0x02, // output 64 bytes
            0xC0,
        ]);
        descriptor
    }

    fn keyboard_descriptor() -> Vec<u8> {
        vec![
            0x05, 0x01, // usage page generic desktop
            0x09, 0x06, // usage keyboard
            0xA1, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01,
            0x95, 0x08, 0x81, 0x02, 0x95, 0x01, 0x75, 0x08, 0x81, 0x01, 0x95, 0x05, 0x75, 0x01,
            0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02, 0x95, 0x01, 0x75, 0x03, 0x91, 0x01,
            0x95, 0x06, 0x75, 0x08, 0x15, 0x00, 0x25, 0x65, 0x05, 0x07, 0x19, 0x00, 0x29, 0x65,
            0x81, 0x00, 0xC0,
        ]
    }

    fn uevent(pid: u16, phys: &str) -> String {
        format!(
            "HID_ID=0003:{:08X}:{:08X}\nHID_NAME=SONIX X87\nHID_PHYS={phys}\n",
            u32::from(VENDOR_ID),
            u32::from(pid)
        )
    }

    #[test]
    fn finds_only_the_vendor_interface() {
        let tree = TempTree::new("vendor");
        tree.add(
            "hidraw1",
            &format!(
                "HID_ID=0003:{:08X}:{:08X}\nHID_NAME=SONIX X87\nHID_PHYS=usb-0000:18:00.0-4/input0\n",
                u32::from(VENDOR_ID),
                u32::from(PID_WIRED)
            ),
            &keyboard_descriptor(),
        );
        tree.add(
            "hidraw3",
            &uevent(PID_WIRED, "usb-0000:18:00.0-4/input2"),
            &vendor_descriptor(false),
        );
        let devices = discover_in(&tree.root.join("sys"), &tree.root.join("dev"));
        assert_eq!(devices.len(), 1);
        let device = &devices[0];
        assert_eq!(device.hidraw_name, "hidraw3");
        assert_eq!(device.transport, TransportKind::Wired);
        assert_eq!(device.usage_page, VENDOR_USAGE_PAGE);
        assert_eq!(device.usage, VENDOR_USAGE);
        assert!(!device.uses_report_ids);
        assert_eq!(device.hid_phys, "usb-0000:18:00.0-4/input2");
        assert!(!device.node_present);
    }

    #[test]
    fn detects_report_ids_and_24g_transport() {
        let tree = TempTree::new("24g");
        tree.add(
            "hidraw5",
            &uevent(PID_DONGLE_24G, "usb-0000:18:00.0-5/input2"),
            &vendor_descriptor(true),
        );
        let devices = discover_in(&tree.root.join("sys"), &tree.root.join("dev"));
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].transport, TransportKind::Usb24G);
        assert!(devices[0].uses_report_ids);
        assert_eq!(devices[0].report_id, 5);
    }

    #[test]
    fn rejects_non_vendor_input2_and_sibling_boards() {
        let tree = TempTree::new("reject");
        tree.add(
            "hidraw4",
            &uevent(PID_WIRED, "usb-0000:18:00.0-4/input2"),
            &keyboard_descriptor(),
        );
        tree.add(
            "hidraw6",
            &format!(
                "HID_ID=0003:{:08X}:{:08X}\nHID_NAME=SONIX SMART875\nHID_PHYS=usb-0000:18:00.0-6/input2\n",
                u32::from(VENDOR_ID),
                u32::from(PID_WIRED)
            ),
            &vendor_descriptor(false),
        );
        tree.add(
            "hidraw7",
            &format!(
                "HID_ID=0003:{:08X}:{:08X}\nHID_NAME=MUSE-M98\nHID_PHYS=usb-0000:18:00.0-7/input2\n",
                u32::from(VENDOR_ID),
                u32::from(PID_DONGLE_24G)
            ),
            &vendor_descriptor(true),
        );
        let devices = discover_in(&tree.root.join("sys"), &tree.root.join("dev"));
        assert!(devices.is_empty());
        assert!(has_legacy_wired_x87_in(&tree.root.join("sys")));
    }

    #[test]
    fn stable_symlink_is_preferred() {
        let tree = TempTree::new("stable");
        tree.add(
            "hidraw3",
            &uevent(PID_WIRED, "usb-0000:18:00.0-4/input2"),
            &vendor_descriptor(false),
        );
        fs::write(tree.root.join("dev").join("hidraw3"), []).unwrap();
        std::os::unix::fs::symlink("hidraw3", tree.root.join("dev").join(STABLE_SYMLINK)).unwrap();
        let devices = discover_in(&tree.root.join("sys"), &tree.root.join("dev"));
        assert_eq!(devices.len(), 1);
        assert!(devices[0].node_present);
        assert_eq!(
            devices[0].preferred_node(),
            tree.root.join("dev").join(STABLE_SYMLINK)
        );
    }

    #[test]
    fn descriptor_parser_handles_long_items() {
        let mut descriptor = vec![0xFE, 0x03, 0x00, b'x', b'y', b'z'];
        descriptor.extend_from_slice(&[0x06, 0x68, 0xFF, 0x09, 0x61, 0x85, 0x01]);
        let info = parse_descriptor(&descriptor);
        assert_eq!(info.usage_page, 0xFF68);
        assert_eq!(info.usage, 0x61);
        assert!(info.uses_report_ids);
    }

    #[test]
    fn hid_id_parsing() {
        assert_eq!(
            parse_hid_id("0003:00000C45:00008006"),
            Some((0x0C45, 0x8006))
        );
        assert_eq!(parse_hid_id("garbage"), None);
    }

    #[test]
    fn real_sysfs_is_scan_safe() {
        // Running on a non-Linux or without hidraw must simply yield no devices.
        let devices = discover_in(Path::new("/sys/class/hidraw"), Path::new("/dev"));
        for device in devices {
            assert_eq!(device.vendor_id, VENDOR_ID);
        }
    }
}
