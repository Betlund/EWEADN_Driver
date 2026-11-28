//! Command line arguments for `eweadnd`.

use std::path::PathBuf;

use clap::Parser;

/// Background driver daemon for EWEADN X87 keyboards.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "eweadnd",
    version,
    about = "EWEADN X87 键盘 Linux 驱动守护进程",
    long_about = "独占 vendor HID 接口，维护配置方案并通过 Unix socket / HTTP 对外提供读写接口。\n\
                  通常由 systemd 用户服务启动；调试时可直接运行。"
)]
pub struct Args {
    /// Use the built-in firmware emulator instead of real hardware.
    #[arg(long, env = "EWEADN_MOCK")]
    pub mock: bool,

    /// Unix socket path (default: $XDG_RUNTIME_DIR/eweadn/daemon.sock).
    #[arg(long, env = "EWEADN_SOCKET", value_name = "PATH")]
    pub socket: Option<PathBuf>,

    /// Configuration file path (default: $XDG_CONFIG_HOME/eweadn/config.json).
    #[arg(long, env = "EWEADN_CONFIG", value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// HTTP API port on 127.0.0.1 (0 = ephemeral port, `off` = disabled).
    #[arg(long, value_name = "PORT")]
    pub http_port: Option<String>,

    /// Log filter (same syntax as RUST_LOG).
    #[arg(long, env = "EWEADN_LOG", default_value = "info")]
    pub log: String,

    /// Stay in the foreground (default; kept for systemd compatibility).
    #[arg(long, default_value_t = true, hide = true)]
    pub foreground: bool,
}

impl Args {
    /// Parse the HTTP port argument.
    pub fn http_port_mode(&self) -> Result<crate::daemon::HttpMode, String> {
        match self.http_port.as_deref() {
            None => Ok(crate::daemon::HttpMode::Auto),
            Some("off") | Some("disabled") => Ok(crate::daemon::HttpMode::Disabled),
            Some(value) => value
                .parse::<u16>()
                .map(crate::daemon::HttpMode::Fixed)
                .map_err(|_| format!("无效的 --http-port: {value}")),
        }
    }
}
