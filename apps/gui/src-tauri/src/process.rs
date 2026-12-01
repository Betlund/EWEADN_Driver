//! Daemon lifecycle and systemd user service helpers for the GUI.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::bridge;

/// Resolved paths and modes for this GUI process.
#[derive(Debug, Clone)]
pub struct GuiPaths {
    /// Daemon control socket.
    pub socket: PathBuf,
    /// Daemon configuration file.
    pub config: PathBuf,
    /// Whether to run against the firmware emulator.
    pub mock: bool,
}

/// Resolve paths from the environment (same overrides as the daemon / CLI).
pub fn resolve_paths() -> GuiPaths {
    let mock = std::env::var("EWEADN_MOCK")
        .map(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            )
        })
        .unwrap_or(false);
    let socket = std::env::var_os("EWEADN_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            if mock {
                eweadn_config::paths::runtime_dir().join("mock.sock")
            } else {
                eweadn_config::paths::default_socket_path()
            }
        });
    let config = std::env::var_os("EWEADN_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            if mock {
                eweadn_config::paths::config_dir().join("mock-config.json")
            } else {
                eweadn_config::paths::config_path()
            }
        });
    GuiPaths {
        socket,
        config,
        mock,
    }
}

/// Locate the `eweadnd` binary.
pub fn find_daemon_binary() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("EWEADND_BIN") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Ok(current) = std::env::current_exe() {
        if let Some(parent) = current.parent() {
            let candidate = parent.join("eweadnd");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(home) = home {
        let candidate = home.join(".local").join("bin").join("eweadnd");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    for directory in ["/usr/local/bin", "/usr/bin"] {
        let candidate = PathBuf::from(directory).join("eweadnd");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&paths) {
            let candidate = directory.join("eweadnd");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Whether a daemon is reachable.
pub fn probe(socket: &Path) -> bool {
    bridge::probe(socket)
}

/// Pre-create config and state directories with 0700 so `ProtectHome=read-only`
/// bind-mounts `ReadWritePaths` cleanly on a fresh install.
fn ensure_daemon_dirs(paths: &GuiPaths) {
    use std::os::unix::fs::DirBuilderExt;
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    for dir in [
        Some(eweadn_config::paths::config_dir()),
        Some(eweadn_config::paths::state_dir()),
        paths.config.parent().map(Path::to_path_buf),
    ]
    .into_iter()
    .flatten()
    {
        let _ = builder.create(&dir);
    }
}

/// Start the daemon if it is not running yet.
///
/// Returns how it was started: `already-running`, `systemd` or `process`.
pub fn ensure_daemon(paths: &GuiPaths) -> Result<String, String> {
    if probe(&paths.socket) {
        return Ok("already-running".to_string());
    }
    ensure_daemon_dirs(paths);
    if systemd_unit_installed() && !paths.mock {
        // Never fall back to a second plain-process daemon here: two daemons
        // would race for the keyboard device and one would report "busy".
        systemctl(&["start", SERVICE_UNIT])?;
        return wait_for_socket(&paths.socket, Duration::from_secs(10))
            .map(|()| "systemd".to_string());
    }
    let binary = find_daemon_binary().ok_or_else(|| {
        "找不到 eweadnd 可执行文件：请先运行 install.sh 或 cargo build".to_string()
    })?;
    if let Some(parent) = paths.config.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let log_path = eweadn_config::paths::state_dir().join("daemon.log");
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .ok();
    let stdout = log
        .as_ref()
        .and_then(|file| file.try_clone().ok())
        .map(std::process::Stdio::from)
        .unwrap_or_else(std::process::Stdio::null);
    let stderr = log
        .map(std::process::Stdio::from)
        .unwrap_or_else(std::process::Stdio::null);
    let mut command = Command::new(&binary);
    command
        .arg("--socket")
        .arg(&paths.socket)
        .arg("--config")
        .arg(&paths.config)
        .arg("--log")
        .arg("info")
        .stdin(std::process::Stdio::null())
        .stdout(stdout)
        .stderr(stderr);
    if paths.mock {
        command.arg("--mock");
        command.arg("--http-port").arg("off");
    }
    command
        .spawn()
        .map_err(|error| format!("启动 eweadnd 失败: {error}"))?;
    wait_for_socket(&paths.socket, Duration::from_secs(10))?;
    Ok("process".to_string())
}

fn wait_for_socket(socket: &Path, timeout: Duration) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if probe(socket) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!(
        "等待守护进程启动超时（{}）。可查看 {} 或运行 `eweadn doctor`",
        socket.display(),
        eweadn_config::paths::state_dir()
            .join("daemon.log")
            .display()
    ))
}

/// Ask the daemon to shut down through its IPC API.
pub fn shutdown_daemon(socket: &Path) -> Result<(), String> {
    bridge::call_once(socket, "daemon_shutdown", Value::Null)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// systemd user service
// ---------------------------------------------------------------------------

const SERVICE_UNIT: &str = "eweadnd.service";
const UDEV_RULE_PATH: &str = "/etc/udev/rules.d/99-eweadn.rules";

/// Installed systemd unit path.
pub fn systemd_unit_path() -> PathBuf {
    eweadn_config::paths::systemd_user_dir().join(SERVICE_UNIT)
}

/// Whether the unit file exists.
pub fn systemd_unit_installed() -> bool {
    systemd_unit_path().exists()
}

/// Whether the unit is enabled.
pub fn systemd_enabled() -> bool {
    systemctl_query(&["is-enabled", SERVICE_UNIT]).as_deref() == Some("enabled")
}

/// Whether the unit is active.
pub fn systemd_active() -> bool {
    systemctl_query(&["is-active", SERVICE_UNIT]).as_deref() == Some("active")
}

/// Whether lingering (start before login) is enabled for this user.
pub fn linger_enabled() -> bool {
    let user = std::env::var("USER").unwrap_or_default();
    match Command::new("loginctl")
        .args(["show-user", &user, "-p", "Linger"])
        .output()
    {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).trim() == "Linger=yes"
        }
        _ => false,
    }
}

/// Whether the packaged udev rule is installed.
pub fn udev_rule_installed() -> bool {
    Path::new(UDEV_RULE_PATH).exists()
}

fn run_command(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| format!("无法执行 {program}: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(format!("{program} {} 失败: {stderr}", args.join(" ")))
    }
}

fn systemctl(args: &[&str]) -> Result<String, String> {
    let mut prefixed = vec!["--user"];
    prefixed.extend_from_slice(args);
    run_command("systemctl", &prefixed)
}

fn systemctl_query(args: &[&str]) -> Option<String> {
    let mut prefixed = vec!["--user"];
    prefixed.extend_from_slice(args);
    let output = Command::new("systemctl").args(&prefixed).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Snapshot of the service / auto-start state for the settings page.
pub fn service_status(paths: &GuiPaths) -> Value {
    json!({
        "daemon_running": probe(&paths.socket),
        "daemon_active": systemd_active(),
        "daemon_enabled": systemd_enabled(),
        "autostart_enabled": systemd_enabled(),
        "unit_installed": systemd_unit_installed(),
        "unit_path": systemd_unit_path().display().to_string(),
        "linger_enabled": linger_enabled(),
        "udev_rule_installed": udev_rule_installed(),
        "udev_rule_path": UDEV_RULE_PATH,
        "mock": paths.mock,
        "socket_path": paths.socket.display().to_string(),
        "daemon_binary": find_daemon_binary().map(|path| path.display().to_string()),
    })
}

/// Execute a service control action requested by the settings page.
pub fn service_control(action: &str, paths: &GuiPaths) -> Result<Value, String> {
    match action {
        "start" => {
            ensure_daemon(paths)?;
        }
        "stop" => {
            if systemd_unit_installed() && systemd_active() && !paths.mock {
                systemctl(&["stop", SERVICE_UNIT])?;
            } else if probe(&paths.socket) {
                shutdown_daemon(&paths.socket)?;
                let deadline = Instant::now() + Duration::from_secs(5);
                while Instant::now() < deadline {
                    if !probe(&paths.socket) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
        "restart" => {
            ensure_daemon_dirs(paths);
            if systemd_unit_installed() && !paths.mock {
                systemctl(&["restart", SERVICE_UNIT])?;
                wait_for_socket(&paths.socket, Duration::from_secs(8))?;
            } else {
                if probe(&paths.socket) {
                    let _ = shutdown_daemon(&paths.socket);
                    std::thread::sleep(Duration::from_millis(400));
                }
                ensure_daemon(paths)?;
            }
        }
        "enable_autostart" => {
            ensure_daemon_dirs(paths);
            if !systemd_unit_installed() {
                return Err("systemd 用户服务尚未安装，请先点击「安装开机自启动」".to_string());
            }
            systemctl(&["enable", SERVICE_UNIT])?;
        }
        "disable_autostart" => {
            if systemd_unit_installed() {
                systemctl(&["disable", SERVICE_UNIT])?;
            }
        }
        "clean" => {
            clean_leftovers(paths);
        }
        "install_user" => {
            install_user_unit(paths)?;
        }
        "uninstall_user" => {
            uninstall_user_unit()?;
        }
        other => return Err(format!("未知服务操作: {other}")),
    }
    Ok(service_status(paths))
}

// ---------------------------------------------------------------------------
// leftover instance cleanup
// ---------------------------------------------------------------------------

fn proc_pids() -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .collect()
}

fn owned_by_me(pid: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(format!("/proc/{pid}"))
        .map(|metadata| metadata.uid() == unsafe { libc::geteuid() })
        .unwrap_or(false)
}

fn daemon_processes() -> Vec<u32> {
    let current = std::process::id();
    let mut pids = Vec::new();
    for pid in proc_pids() {
        if pid == current || !owned_by_me(pid) {
            continue;
        }
        let name = std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .map(|text| text.trim().to_string())
            .unwrap_or_default();
        let exe = std::fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .and_then(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().to_string())
            })
            .unwrap_or_default()
            .trim_end_matches(" (deleted)")
            .to_string();
        if exe == "eweadnd" || name == "eweadnd" {
            pids.push(pid);
        }
    }
    pids.sort_unstable();
    pids
}

/// Stop every leftover daemon of this user and release a stale socket.
fn clean_leftovers(paths: &GuiPaths) {
    if systemd_unit_installed() {
        let _ = systemctl(&["stop", SERVICE_UNIT]);
    }
    if probe(&paths.socket) {
        let _ = shutdown_daemon(&paths.socket);
    }
    let pids = daemon_processes();
    for pid in &pids {
        unsafe {
            libc::kill(*pid as libc::pid_t, libc::SIGTERM);
        }
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !daemon_processes().is_empty() {
        std::thread::sleep(Duration::from_millis(100));
    }
    for pid in daemon_processes() {
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGKILL);
        }
    }
    std::thread::sleep(Duration::from_millis(300));
    if !probe(&paths.socket) && paths.socket.exists() {
        let _ = std::fs::remove_file(&paths.socket);
    }
}

/// Write the systemd user unit, reload, enable and start it.
pub fn install_user_unit(paths: &GuiPaths) -> Result<(), String> {
    ensure_daemon_dirs(paths);
    let binary = find_daemon_binary()
        .ok_or_else(|| "找不到 eweadnd 可执行文件，无法安装自启动服务".to_string())?;
    let binary = std::fs::canonicalize(&binary).unwrap_or(binary);
    let unit_path = systemd_unit_path();
    if let Some(parent) = unit_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("创建 {} 失败: {error}", parent.display()))?;
    }
    let mut exec_args = format!(
        "{} --socket {} --config {} --log info",
        binary.display(),
        paths.socket.display(),
        paths.config.display()
    );
    if paths.mock {
        exec_args.push_str(" --mock --http-port off");
    }
    let hardening: String = if paths.mock {
        "NoNewPrivileges=yes\n".to_string()
    } else {
        let mut rw = String::from("%t/eweadn");
        for dir in [
            eweadn_config::paths::config_dir(),
            eweadn_config::paths::state_dir(),
        ] {
            rw.push(' ');
            rw.push('-');
            rw.push_str(&dir.display().to_string());
        }
        if let Some(parent) = paths.config.parent() {
            let p = parent.display().to_string();
            if !p.ends_with("/eweadn") {
                rw.push(' ');
                rw.push_str(&p);
            }
        }
        format!(
            "NoNewPrivileges=yes\n\
             PrivateTmp=yes\n\
             ProtectSystem=strict\n\
             ProtectHome=read-only\n\
             RuntimeDirectory=eweadn\n\
             RuntimeDirectoryMode=0700\n\
             ReadWritePaths={rw}\n\
             RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6\n\
             LockPersonality=yes\n\
             MemoryDenyWriteExecute=yes\n"
        )
    };
    let unit = format!(
        "[Unit]\n\
         Description=EWEADN X87 keyboard driver daemon\n\
         Documentation=https://github.com/Betlund/EWEADN_Driver\n\
         After=default.target\n\
         \n\
         [Service]\n\
         Type=notify\n\
         Environment=EWEADN_LOG=info\n\
         ExecStart={exec_args}\n\
         Restart=on-failure\n\
         RestartSec=2\n\
         {hardening}\n\
         [Install]\n\
         WantedBy=default.target\n"
    );
    std::fs::write(&unit_path, unit)
        .map_err(|error| format!("写入 {} 失败: {error}", unit_path.display()))?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", SERVICE_UNIT])?;
    let _ = systemctl(&["restart", SERVICE_UNIT]);
    let _ = wait_for_socket(&paths.socket, Duration::from_secs(6));
    Ok(())
}

/// Disable and remove the systemd user unit.
pub fn uninstall_user_unit() -> Result<(), String> {
    if systemd_unit_installed() {
        let _ = systemctl(&["disable", "--now", SERVICE_UNIT]);
        std::fs::remove_file(systemd_unit_path())
            .map_err(|error| format!("删除 unit 失败: {error}"))?;
        let _ = systemctl(&["daemon-reload"]);
    }
    Ok(())
}
