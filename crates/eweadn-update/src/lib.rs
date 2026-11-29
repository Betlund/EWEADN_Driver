//! Self-update support for the EWEADN X87 Linux driver.
//!
//! The release artifacts live on GitHub releases; this crate compares the
//! installed version with the latest release, downloads and verifies the
//! tarball, and atomically replaces the installed binaries.  Restarting the
//! daemon/GUI afterwards is the caller's job so that the CLI and the Tauri
//! backend can each use their existing service-management paths.

mod install;
mod release;
mod tools;
mod version;

pub use install::{install, install_archive, BINARIES};
pub use release::{api_base, check, check_default, Asset, Availability, UpdateState};
pub use version::Version;

use thiserror::Error;

/// Repository used for update checks unless overridden.
pub const DEFAULT_REPO: &str = "Betlund/EWEADN_Driver";

/// Configured GitHub repository (`owner/name`).
pub fn repo() -> String {
    std::env::var("EWEADN_UPDATE_REPO")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_REPO.to_string())
}

/// Version of the running driver build.
pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Errors surfaced to the CLI and the GUI.
#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("缺少系统命令 {0}，请先安装 curl / tar / coreutils")]
    ToolMissing(&'static str),
    #[error("网络请求失败: {0}")]
    Http(String),
    #[error("GitHub 返回 HTTP {status}: {message}")]
    HttpStatus { status: u16, message: String },
    #[error("无法解析 GitHub 返回的数据: {0}")]
    Json(String),
    #[error("无法解析版本号「{0}」")]
    Version(String),
    #[error("当前已经是最新版本，无需更新")]
    NotAvailable,
    #[error("发布中没有可用的 Linux 安装包（.tar.gz）")]
    MissingAsset,
    #[error("发布缺少校验文件 SHA256SUMS，出于安全考虑已中止；请从项目主页手动更新")]
    MissingChecksum,
    #[error("校验文件中找不到安装包的 SHA-256 记录")]
    ChecksumMissingEntry,
    #[error("校验失败：期望 {expected}，实际 {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("解压安装包失败: {0}")]
    Extract(String),
    #[error("安装包中缺少可执行文件: {0}")]
    MissingBinary(String),
    #[error("安装失败: {0}")]
    Install(String),
    #[error("文件操作失败: {0}")]
    Io(#[from] std::io::Error),
}
