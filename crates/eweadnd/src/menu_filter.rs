//! Linux input-layer suppression for the hard-wired Menu key.
//!
//! The X87 firmware stores slot-86 key-table writes and `GET_KEY` reads them
//! back, but the physical Menu key keeps emitting its default HID usage even
//! when slot 86 is changed (verified on firmware 1.23 with both the vendor
//! "禁用按键" sentinel `0x6B` and a ScrollLock remap).  The vendor UI's
//! `⊠ 禁用按键` entry is therefore not honoured by this firmware.
//!
//! To make the Overwatch preset's disabled Menu real, the daemon remaps the
//! Menu scancode to `KEY_UNKNOWN` on the keyboard's evdev nodes while that
//! profile is applied, and restores the original keycode afterwards.  This is
//! per-device and reversible; it requires the daemon user to have read/write
//! access to `/dev/input/event*` (normally the `input` group).

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use tracing::{debug, info, warn};

/// Linux keycode for the Compose/Menu key (HID usage 0x65 maps here).
const KEY_COMPOSE: u32 = 127;
/// Linux keycode for the dedicated Menu key (some kernels use this instead).
const KEY_MENU: u32 = 139;
/// Keycode used by udev's `KEYBOARD_KEY_...=unknown` rules to ignore a key.
const KEY_UNKNOWN: u32 = 240;

// _IOR('E', 0x04, unsigned int[2]) and _IOW('E', 0x04, unsigned int[2]).
const EVIOCGKEYCODE: libc::c_ulong = 0x8008_4504;
const EVIOCSKEYCODE: libc::c_ulong = 0x4008_4504;

/// Scancode forms used by HID-evdev and boot-keyboard nodes for usage 0x65.
const MENU_SCANCODE_CANDIDATES: [u32; 2] = [0x0007_0065, 0x65];

/// A discovered Menu binding on one evdev node.
struct Binding {
    path: PathBuf,
    file: File,
    scancode: u32,
    original: u32,
}

/// Tracks whether the Menu key is currently suppressed at the input layer.
pub(crate) struct MenuFilter {
    /// False for mock daemons and unit tests: never touch the host's real
    /// input devices.
    available: bool,
    active: bool,
    warned: bool,
    bindings: Vec<Binding>,
}

impl MenuFilter {
    pub(crate) fn new(available: bool) -> MenuFilter {
        MenuFilter {
            available,
            active: false,
            warned: false,
            bindings: Vec::new(),
        }
    }

    /// Enable or restore Menu suppression.  Idempotent; failures are logged and
    /// retried on the next profile application.
    pub(crate) fn set_disabled(&mut self, disabled: bool) {
        if !self.available {
            return;
        }
        if disabled {
            if self.active && !self.bindings.is_empty() {
                return;
            }
            self.restore();
            let mut bindings = discover_bindings();
            if bindings.is_empty() {
                if !self.warned {
                    warn!(
                        "未找到可写的 X87 输入事件节点（/dev/input/event*）；Menu 系统层屏蔽未生效，请确认当前用户属于 input 组"
                    );
                    self.warned = true;
                }
                self.active = false;
                return;
            }
            let mut applied = Vec::new();
            for binding in bindings.drain(..) {
                let fd = binding.file.as_raw_fd();
                let mut suppressed = false;
                for keycode in [KEY_UNKNOWN, 0] {
                    if evdev_set_keycode(fd, binding.scancode, keycode).is_ok()
                        && evdev_get_keycode(fd, binding.scancode) == Some(keycode)
                    {
                        suppressed = true;
                        break;
                    }
                }
                match suppressed {
                    true => applied.push(binding),
                    false => {
                        warn!(
                            node = %binding.path.display(),
                            "无法在输入层屏蔽 Menu 键（需要 /dev/input/event* 读写权限）"
                        );
                        let _ = evdev_set_keycode(fd, binding.scancode, binding.original);
                        break;
                    }
                }
            }
            if applied.is_empty() {
                self.active = false;
                self.warned = true;
                return;
            }
            info!(
                nodes = ?applied.iter().map(|b| b.path.display().to_string()).collect::<Vec<_>>(),
                scancodes = ?applied.iter().map(|b| format!("{:#x}", b.scancode)).collect::<Vec<_>>(),
                "已在 Linux 输入层屏蔽 Menu 键"
            );
            self.bindings = applied;
            self.active = true;
        } else {
            self.restore();
            self.active = false;
        }
    }

    fn restore(&mut self) {
        for binding in self.bindings.drain(..) {
            if let Err(error) =
                evdev_set_keycode(binding.file.as_raw_fd(), binding.scancode, binding.original)
            {
                debug!(
                    node = %binding.path.display(),
                    %error,
                    "恢复 Menu 键原始键码失败（节点可能已断开）"
                );
            }
        }
    }
}

impl Drop for MenuFilter {
    fn drop(&mut self) {
        self.restore();
    }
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

/// Pick the scancode that currently produces the Menu key.
///
/// Pure helper so the matching rules can be unit-tested without evdev access.
fn pick_menu_binding<F>(mut query: F) -> Option<(u32, u32)>
where
    F: FnMut(u32) -> Option<u32>,
{
    let is_menu = |keycode: u32| keycode == KEY_COMPOSE || keycode == KEY_MENU;
    for scancode in MENU_SCANCODE_CANDIDATES {
        if let Some(keycode) = query(scancode) {
            if is_menu(keycode) {
                return Some((scancode, keycode));
            }
        }
    }
    // Fallback for event nodes whose scancode layout differs from the HID
    // usage-page form (raw usage 0..0xff) or uses a different HID page offset.
    for scancode in (0..=0xFFu32).chain(0x70000..=0x70080u32) {
        if let Some(keycode) = query(scancode) {
            if is_menu(keycode) {
                return Some((scancode, keycode));
            }
        }
    }
    None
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

fn open_event(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_CLOEXEC)
        .open(path)
}

fn discover_bindings() -> Vec<Binding> {
    let mut bindings = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/input") else {
        return bindings;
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
        if !is_x87_node(&event_dir) {
            continue;
        }
        let path = PathBuf::from("/dev/input").join(name);
        let Ok(file) = open_event(&path) else {
            debug!(node = %path.display(), "无法打开 X87 输入事件节点");
            continue;
        };
        let fd = file.as_raw_fd();
        let Some((scancode, original)) =
            pick_menu_binding(|scancode| evdev_get_keycode(fd, scancode))
        else {
            debug!(node = %path.display(), "该节点未找到 Menu 键扫描码");
            continue;
        };
        bindings.push(Binding {
            path,
            file,
            scancode,
            original,
        });
    }
    bindings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_hid_usage_scancode_for_menu() {
        let binding = pick_menu_binding(|scancode| match scancode {
            0x70065 => Some(KEY_COMPOSE),
            0x70004 => Some(30),
            _ => None,
        });
        assert_eq!(binding, Some((0x70065, KEY_COMPOSE)));
    }

    #[test]
    fn picks_raw_usage_scancode_for_menu() {
        let binding = pick_menu_binding(|scancode| match scancode {
            0x65 => Some(KEY_MENU),
            _ => None,
        });
        assert_eq!(binding, Some((0x65, KEY_MENU)));
    }

    #[test]
    fn ignores_unrelated_keys() {
        let binding = pick_menu_binding(|scancode| match scancode {
            0x70004 => Some(30),
            0x70047 => Some(70),
            _ => None,
        });
        assert_eq!(binding, None);
    }

    #[test]
    fn mock_filter_is_inert() {
        let mut filter = MenuFilter::new(false);
        filter.set_disabled(true);
        assert!(!filter.active);
        filter.set_disabled(false);
        assert!(!filter.active);
    }
}
