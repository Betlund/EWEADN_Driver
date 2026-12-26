//! Linux input-layer suppression for keys marked "禁用按键".
//!
//! The X87 firmware accepts slot writes and returns them from `GET_KEY`, but
//! some keys do not honour key-table remaps (the Menu/APP key is hard-wired on
//! firmware 1.23), while the vendor's `0x6B` "disable" usage is not reliably a
//! no-op either.  To make "禁用按键" work for every key, the daemon suppresses
//! the affected keys on the keyboard's evdev nodes while the profile is
//! applied, and restores the original keycodes afterwards.
//!
//! For a profile with disabled keys we intercept:
//! * each disabled key's factory HID usage (`0x70000 | usage`), so a
//!   hard-wired key such as Menu is still blocked;
//! * the vendor `0x6B` sentinel, so firmware that does apply the key-table
//!   write to F16 is blocked as well.
//!
//! This is per-device and reversible; it requires the daemon user to have
//! read/write access to `/dev/input/event*` (normally the `input` group).

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use tracing::{debug, info, warn};

/// HID Keyboard/Keypad usage page prefix used by evdev scancodes.
const HID_KEYBOARD_PAGE: u32 = 0x0007_0000;
/// Vendor "禁用按键" usage (F16 in the generic HID table).
const VENDOR_DISABLED_USAGE: u8 = 0x6B;
/// Linux keycode used by udev's `KEYBOARD_KEY_...=unknown` rule to ignore a key.
const KEY_UNKNOWN: u32 = 240;
/// Linux keycode that identifies a keyboard-capable event node.
const KEY_A: u32 = 30;

// _IOR('E', 0x04, unsigned int[2]) and _IOW('E', 0x04, unsigned int[2]).
const EVIOCGKEYCODE: libc::c_ulong = 0x8008_4504;
const EVIOCSKEYCODE: libc::c_ulong = 0x4008_4504;

/// One evdev node and the scancodes we changed on it.
struct NodeBinding {
    path: PathBuf,
    file: File,
    keys: Vec<(u32, u32)>,
}

/// Tracks the current disabled-key suppression at the Linux input layer.
pub(crate) struct DisabledKeyFilter {
    /// False for mock daemons and unit tests: never touch the host's real
    /// input devices.
    available: bool,
    active: bool,
    warned: bool,
    targets: Vec<u32>,
    bindings: Vec<NodeBinding>,
}

impl DisabledKeyFilter {
    pub(crate) fn new(available: bool) -> DisabledKeyFilter {
        DisabledKeyFilter {
            available,
            active: false,
            warned: false,
            targets: Vec::new(),
            bindings: Vec::new(),
        }
    }

    /// Replace the set of disabled factory HID usages.  Empty restores all
    /// original keycodes.  Idempotent; failures are logged and retried on the
    /// next profile application.
    pub(crate) fn set_disabled_usages(&mut self, usages: &[u8]) {
        if !self.available {
            return;
        }
        let targets = target_scancodes(usages);
        if targets.is_empty() {
            self.restore();
            self.targets.clear();
            self.active = false;
            return;
        }
        if self.active && self.targets == targets && !self.bindings.is_empty() {
            return;
        }
        self.restore();
        self.targets = targets.clone();
        let nodes = discover_nodes(&targets);
        if nodes.is_empty() {
            if !self.warned {
                warn!(
                    "未找到可写的 X87 键盘输入事件节点（/dev/input/event*）；禁用按键未在系统层生效，请确认当前用户属于 input 组"
                );
                self.warned = true;
            }
            self.active = false;
            return;
        }
        let mut applied = Vec::new();
        for node in nodes {
            let mut keys = Vec::new();
            let mut complete = true;
            for &(scancode, original) in &node.keys {
                if suppress(&node.file, scancode) {
                    keys.push((scancode, original));
                } else {
                    complete = false;
                    break;
                }
            }
            if !complete {
                for (scancode, original) in keys {
                    let _ = evdev_set_keycode(node.file.as_raw_fd(), scancode, original);
                }
                warn!(
                    node = %node.path.display(),
                    "无法在输入层屏蔽按键（需要 /dev/input/event* 读写权限）"
                );
                continue;
            }
            applied.push(NodeBinding {
                path: node.path,
                file: node.file,
                keys,
            });
        }
        if applied.is_empty() {
            self.warned = true;
            self.active = false;
            return;
        }
        info!(
            nodes = ?applied.iter().map(|n| n.path.display().to_string()).collect::<Vec<_>>(),
            scancodes = ?applied.iter().flat_map(|n| n.keys.iter().map(|(scan, _)| format!("{scan:#x}"))).collect::<Vec<_>>(),
            "已在 Linux 输入层屏蔽禁用按键"
        );
        self.bindings = applied;
        self.active = true;
        self.warned = false;
    }

    fn restore(&mut self) {
        for node in self.bindings.drain(..) {
            for (scancode, original) in node.keys {
                if let Err(error) = evdev_set_keycode(node.file.as_raw_fd(), scancode, original) {
                    debug!(
                        node = %node.path.display(),
                        %error,
                        "恢复按键原始键码失败（节点可能已断开）"
                    );
                }
            }
        }
    }
}

impl Drop for DisabledKeyFilter {
    fn drop(&mut self) {
        self.restore();
    }
}

/// Build the evdev scancodes to suppress for a set of disabled factory usages.
fn target_scancodes(usages: &[u8]) -> Vec<u32> {
    if usages.is_empty() {
        return Vec::new();
    }
    let mut targets = BTreeSet::new();
    for &usage in usages {
        targets.insert(HID_KEYBOARD_PAGE | u32::from(usage));
        // Some non-HID evdev nodes use the bare usage as scancode.
        targets.insert(u32::from(usage));
    }
    // Firmware that does honour the key-table write emits the vendor sentinel.
    targets.insert(HID_KEYBOARD_PAGE | u32::from(VENDOR_DISABLED_USAGE));
    targets.into_iter().collect()
}

fn suppress(file: &File, scancode: u32) -> bool {
    let fd = file.as_raw_fd();
    for keycode in [KEY_UNKNOWN, 0] {
        if evdev_set_keycode(fd, scancode, keycode).is_ok()
            && evdev_get_keycode(fd, scancode) == Some(keycode)
        {
            return true;
        }
    }
    false
}

/// Query `EVIOCGKEYCODE` for a scancode; `None` when the node does not know it.
fn evdev_get_keycode(fd: libc::c_int, scancode: u32) -> Option<u32> {
    let mut args = [scancode, 0u32];
    let result = unsafe { libc::ioctl(fd, EVIOCGKEYCODE as _, args.as_mut_ptr()) };
    if result < 0 {
        None
    } else {
        Some(args[1])
    }
}

fn evdev_set_keycode(fd: libc::c_int, scancode: u32, keycode: u32) -> io::Result<()> {
    let mut args = [scancode, keycode];
    let result = unsafe { libc::ioctl(fd, EVIOCSKEYCODE as _, args.as_mut_ptr()) };
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn is_x87_node(event_dir: &Path) -> bool {
    let device = event_dir.join("device");
    let read = |name: &str| {
        fs::read_to_string(device.join(name))
            .map(|value| value.trim().to_ascii_lowercase())
            .unwrap_or_default()
    };
    let vendor = read("id/vendor");
    let product = read("id/product");
    let name = read("name");
    let is_product = matches!(product.as_str(), "8006" | "fefe");
    // The same USB IDs are shared with SMART875 / X75 / M98 siblings; restrict
    // the OS-level filter to event nodes whose HID product name says X87.
    vendor == "0c45" && is_product && name.contains("x87")
}

/// Whether the node advertises the main keyboard key range (skip consumer,
/// system, mouse and vendor nodes, which share the same HID device).
fn claims_keyboard(event_dir: &Path) -> bool {
    let raw = fs::read_to_string(event_dir.join("device/capabilities/key")).unwrap_or_default();
    let words: Vec<u64> = raw
        .split_whitespace()
        .filter_map(|word| u64::from_str_radix(word, 16).ok())
        .collect();
    // sysfs prints the bitmap high word first.
    let low = words.last().copied().unwrap_or(0);
    (low >> KEY_A) & 1 != 0
}

fn open_event(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_CLOEXEC)
        .open(path)
}

fn discover_nodes(targets: &[u32]) -> Vec<NodeBinding> {
    let mut nodes = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/input") else {
        return nodes;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name.starts_with("event") {
            continue;
        }
        let event_dir = entry.path();
        if !is_x87_node(&event_dir) || !claims_keyboard(&event_dir) {
            continue;
        }
        let path = PathBuf::from("/dev/input").join(name);
        let Ok(file) = open_event(&path) else {
            debug!(node = %path.display(), "无法打开 X87 输入事件节点");
            continue;
        };
        let fd = file.as_raw_fd();
        let mut keys = Vec::new();
        for &scancode in targets {
            if let Some(original) = evdev_get_keycode(fd, scancode).filter(|code| *code != 0) {
                keys.push((scancode, original));
            }
        }
        if !keys.is_empty() {
            nodes.push(NodeBinding { path, file, keys });
        }
    }
    nodes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_cover_factory_usage_and_vendor_sentinel() {
        let targets = target_scancodes(&[0x04, 0x65]);
        assert!(targets.contains(&0x70004));
        assert!(targets.contains(&0x70065));
        assert!(targets.contains(&0x7006B));
        assert!(targets.contains(&0x04));
        assert!(targets.contains(&0x65));
        let unique: BTreeSet<u32> = targets.iter().copied().collect();
        assert_eq!(unique.len(), targets.len());
    }

    #[test]
    fn empty_usage_list_has_no_targets() {
        assert!(target_scancodes(&[]).is_empty());
    }

    #[test]
    fn mock_filter_is_inert() {
        let mut filter = DisabledKeyFilter::new(false);
        filter.set_disabled_usages(&[0x65]);
        assert!(!filter.active);
        filter.set_disabled_usages(&[]);
        assert!(!filter.active);
    }
}
