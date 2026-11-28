//! Unix socket client used by the CLI.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// CLI errors.
#[derive(Debug, thiserror::Error)]
pub enum CliError {
    /// The daemon is not reachable and cannot be auto-started.
    #[error("守护进程未运行（{path}）。{hint}")]
    DaemonUnavailable {
        /// Socket path.
        path: PathBuf,
        /// Remedy hint.
        hint: String,
    },
    /// Connection failure.
    #[error("无法连接守护进程 {path}: {source}")]
    Connect {
        /// Socket path.
        path: PathBuf,
        /// Underlying error.
        source: std::io::Error,
    },
    /// Protocol I/O failure.
    #[error("与守护进程通信失败: {0}")]
    Io(#[from] std::io::Error),
    /// The daemon answered with an error.
    #[error("{0}")]
    Remote(String),
    /// Malformed response.
    #[error("响应格式错误: {0}")]
    Json(#[from] serde_json::Error),
    /// Other user facing error.
    #[error("{0}")]
    Other(String),
}

impl CliError {
    /// Create a generic error.
    pub fn other(message: impl Into<String>) -> CliError {
        CliError::Other(message.into())
    }
}

/// Persistent connection to the daemon.
pub struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    next_id: u64,
}

impl Client {
    /// Connect to the daemon socket.
    pub fn connect(path: &Path) -> Result<Client, CliError> {
        let stream = UnixStream::connect(path).map_err(|source| CliError::Connect {
            path: path.to_path_buf(),
            source,
        })?;
        let writer = stream.try_clone()?;
        Ok(Client {
            reader: BufReader::new(stream),
            writer,
            next_id: 1,
        })
    }

    /// Call one API method.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, CliError> {
        let id = self.next_id;
        self.next_id += 1;
        let request = json!({ "id": id, "method": method, "params": params });
        self.writer.write_all(request.to_string().as_bytes())?;
        self.writer.write_all(b"\n")?;
        self.writer.flush()?;
        loop {
            let mut line = String::new();
            let read = self.reader.read_line(&mut line)?;
            if read == 0 {
                return Err(CliError::other("守护进程已关闭连接"));
            }
            let value: Value = serde_json::from_str(line.trim())?;
            if value.get("event").is_some() {
                continue;
            }
            if value.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if value.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                return Ok(value.get("result").cloned().unwrap_or(Value::Null));
            }
            return Err(CliError::Remote(
                value
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("未知错误")
                    .to_string(),
            ));
        }
    }

    /// Subscribe to pushed events.
    pub fn subscribe(&mut self) -> Result<(), CliError> {
        self.call("subscribe", Value::Null)?;
        Ok(())
    }

    /// Read the next event line (blocking).
    pub fn read_event(&mut self) -> Result<Option<Value>, CliError> {
        self.reader.get_ref().set_read_timeout(None)?;
        let mut line = String::new();
        let read = self.reader.read_line(&mut line)?;
        if read == 0 {
            return Ok(None);
        }
        let value: Value = serde_json::from_str(line.trim())?;
        if value.get("event").is_some() {
            Ok(Some(value))
        } else {
            Ok(None)
        }
    }
}

/// One-shot method call (opens a connection, calls, closes).
pub fn call_once(path: &Path, method: &str, params: Value) -> Result<Value, CliError> {
    let mut client = Client::connect(path)?;
    client.call(method, params)
}

/// Check whether a daemon is listening on the socket.
pub fn probe(path: &Path) -> bool {
    UnixStream::connect(path).is_ok()
}

/// Make sure a daemon is reachable.  In mock mode a mock daemon is started
/// automatically; otherwise a helpful error is returned.
pub fn ensure_daemon(path: &Path, mock: bool) -> Result<(), CliError> {
    if probe(path) {
        return Ok(());
    }
    if !mock {
        return Err(CliError::DaemonUnavailable {
            path: path.to_path_buf(),
            hint: "运行 `eweadn daemon start` 或 `systemctl --user start eweadnd` 后重试"
                .to_string(),
        });
    }
    spawn_mock_daemon(path)?;
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if probe(path) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(CliError::other(format!(
        "模拟守护进程启动超时（socket: {}）",
        path.display()
    )))
}

/// Stop a mock daemon started for `--mock` workflows.
#[allow(dead_code)]
pub fn stop_mock_daemon(path: &Path) -> Result<(), CliError> {
    if !probe(path) {
        return Ok(());
    }
    let _ = call_once(path, "daemon_shutdown", Value::Null);
    Ok(())
}

fn mock_config_path() -> PathBuf {
    eweadn_config::paths::config_dir().join("mock-config.json")
}

fn spawn_mock_daemon(socket: &Path) -> Result<(), CliError> {
    let binary = find_daemon_binary()?;
    let config = mock_config_path();
    if let Some(parent) = config.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let log = eweadn_config::paths::state_dir().join("mock-daemon.log");
    if let Some(parent) = log.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let log_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .ok();
    let stdout = log_file
        .as_ref()
        .and_then(|file| file.try_clone().ok())
        .map(Stdio::from)
        .unwrap_or_else(Stdio::null);
    let stderr = log_file.map(Stdio::from).unwrap_or_else(Stdio::null);
    let mut command = Command::new(binary);
    command
        .arg("--mock")
        .arg("--socket")
        .arg(socket)
        .arg("--config")
        .arg(&config)
        .arg("--http-port")
        .arg("off")
        .arg("--log")
        .arg("info")
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr);
    command
        .spawn()
        .map_err(|error| CliError::other(format!("无法启动模拟守护进程: {error}")))?;
    Ok(())
}

/// Locate the `eweadnd` binary next to this executable or on `PATH`.
pub fn find_daemon_binary() -> Result<PathBuf, CliError> {
    if let Some(path) = std::env::var_os("EWEADND_BIN") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Ok(path);
        }
    }
    if let Ok(current) = std::env::current_exe() {
        if let Some(parent) = current.parent() {
            let candidate = parent.join("eweadnd");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&paths) {
            let candidate = directory.join("eweadnd");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(CliError::other(
        "找不到 eweadnd 可执行文件（可设置 EWEADND_BIN 或先 cargo build）",
    ))
}
