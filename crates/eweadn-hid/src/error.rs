//! Error type shared by the HID transport and session layers.

use std::path::PathBuf;

/// Errors produced while talking to the keyboard.
#[derive(Debug, thiserror::Error)]
pub enum HidError {
    /// No supported device is connected (or none is visible to this process).
    #[error("未找到 EWEADN X87 键盘（0c45:8006 / 0c45:fefe）")]
    NotFound,

    /// The device node exists but cannot be opened because of permissions.
    #[error("{path}: 权限不足，无法打开设备节点（{hint}）")]
    PermissionDenied {
        /// Device node path.
        path: PathBuf,
        /// Human readable remedy.
        hint: String,
    },

    /// The device node does not exist (sysfs sees it but `/dev` does not).
    #[error("{path}: 设备节点不存在（设备可能已拔出或 hidraw 模块未加载）")]
    NodeMissing {
        /// Device node path.
        path: PathBuf,
    },

    /// Another process already owns the device.
    #[error("{path}: 设备已被其他进程独占（另一个 eweadnd 正在运行？）")]
    Busy {
        /// Device node path.
        path: PathBuf,
    },

    /// Underlying I/O error.
    #[error("HID I/O 错误: {0}")]
    Io(#[from] std::io::Error),

    /// The device went away during an operation.
    #[error("设备已断开")]
    Disconnected,

    /// A response was not received in time.
    #[error("等待 {operation} 响应超时（{elapsed:?}）")]
    Timeout {
        /// Operation name used in logs.
        operation: String,
        /// Time spent waiting.
        elapsed: std::time::Duration,
    },

    /// A malformed or unexpected report was received.
    #[error("协议错误: {0}")]
    Protocol(String),

    /// The firmware returned fewer bytes than requested.
    #[error("设备返回数据不完整: 期望 {expected} 字节，实际 {actual} 字节")]
    ShortResponse {
        /// Expected payload size.
        expected: usize,
        /// Received payload size.
        actual: usize,
    },
}

impl HidError {
    /// Whether the error is fatal for the current device session (the device has
    /// to be reopened) rather than a transient protocol problem.
    pub fn is_disconnect(&self) -> bool {
        match self {
            HidError::Disconnected | HidError::NotFound => true,
            HidError::Io(error) => matches!(
                error.raw_os_error(),
                Some(libc::ENODEV) | Some(libc::EIO) | Some(libc::ESHUTDOWN)
            ),
            _ => false,
        }
    }

    /// A short, user facing remedy hint for the CLI/GUI.
    pub fn hint(&self) -> Option<String> {
        match self {
            HidError::PermissionDenied { hint, .. } => Some(hint.clone()),
            HidError::NodeMissing { .. } => {
                Some("确认键盘已插好，并检查 /sys/class/hidraw 是否列出该设备".to_string())
            }
            HidError::Busy { .. } => Some("结束其它 eweadnd/eweadn 进程后重试".to_string()),
            HidError::NotFound => {
                Some("插好键盘后运行 `eweadn doctor` 检查设备与 udev 规则".to_string())
            }
            _ => None,
        }
    }
}
