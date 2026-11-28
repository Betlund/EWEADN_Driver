//! Persistent IPC connection to `eweadnd` with automatic reconnection.
//!
//! The supervisor thread owns the socket, forwards pushed events to the Tauri
//! layer and executes request/reply calls from Tauri commands one at a time.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

/// Call timeout for one daemon method.
const CALL_TIMEOUT: Duration = Duration::from_secs(25);
/// Subscribe request id (events carry no id).
const SUBSCRIBE_ID: u64 = 0;

/// Event produced by the bridge for the Tauri layer.
#[derive(Debug, Clone)]
pub enum BridgeEvent {
    /// The daemon connection was established.
    Connected,
    /// The daemon connection was lost.
    Disconnected(String),
    /// An event pushed by the daemon (`{"event": ..., "data": ...}`).
    Daemon(Value),
}

struct BridgeRequest {
    method: String,
    params: Value,
    reply: Sender<Result<Value, String>>,
}

/// Handle used by Tauri commands.
#[derive(Clone)]
pub struct BridgeHandle {
    request_tx: Arc<Mutex<Sender<BridgeRequest>>>,
}

impl BridgeHandle {
    /// Start the supervisor thread.
    pub fn new(socket: impl Into<PathBuf>) -> (BridgeHandle, Receiver<BridgeEvent>) {
        let socket = socket.into();
        let (request_tx, request_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("eweadn-gui-bridge".to_string())
            .spawn(move || supervisor(socket, request_rx, event_tx))
            .expect("failed to spawn IPC bridge thread");
        (
            BridgeHandle {
                request_tx: Arc::new(Mutex::new(request_tx)),
            },
            event_rx,
        )
    }

    /// Execute one daemon method.
    pub fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.request_tx
            .lock()
            .expect("bridge sender lock poisoned")
            .send(BridgeRequest {
                method: method.to_string(),
                params,
                reply: reply_tx,
            })
            .map_err(|_| "驱动接口通道已关闭".to_string())?;
        match reply_rx.recv_timeout(CALL_TIMEOUT) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => Err("等待守护进程响应超时".to_string()),
            Err(RecvTimeoutError::Disconnected) => Err("驱动接口通道已关闭".to_string()),
        }
    }
}

/// One-shot call on a fresh connection (used for shutdown / probes).
pub fn call_once(socket: &Path, method: &str, params: Value) -> Result<Value, String> {
    let stream =
        UnixStream::connect(socket).map_err(|error| format!("无法连接守护进程: {error}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|error| error.to_string())?;
    let mut writer = stream.try_clone().map_err(|error| error.to_string())?;
    let mut reader = BufReader::new(stream);
    let request = json!({ "id": 1, "method": method, "params": params });
    writer
        .write_all(request.to_string().as_bytes())
        .and_then(|_| writer.write_all(b"\n"))
        .map_err(|error| format!("写入守护进程失败: {error}"))?;
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|error| format!("读取守护进程响应失败: {error}"))?;
    if line.is_empty() {
        return Err("守护进程已关闭连接".to_string());
    }
    let value: Value = serde_json::from_str(line.trim()).map_err(|error| error.to_string())?;
    if value.get("ok").and_then(Value::as_bool).unwrap_or(false) {
        Ok(value.get("result").cloned().unwrap_or(Value::Null))
    } else {
        Err(value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("守护进程返回未知错误")
            .to_string())
    }
}

/// Whether a daemon is listening on the socket.
pub fn probe(socket: &Path) -> bool {
    UnixStream::connect(socket).is_ok()
}

fn supervisor(socket: PathBuf, request_rx: Receiver<BridgeRequest>, event_tx: Sender<BridgeEvent>) {
    loop {
        match UnixStream::connect(&socket) {
            Ok(stream) => {
                let _ = event_tx.send(BridgeEvent::Connected);
                let error = session(&stream, &request_rx, &event_tx);
                let _ = event_tx.send(BridgeEvent::Disconnected(
                    error.unwrap_or_else(|| "守护进程连接已关闭".to_string()),
                ));
            }
            Err(error) => {
                let _ = event_tx.send(BridgeEvent::Disconnected(format!(
                    "无法连接守护进程: {error}"
                )));
            }
        }
        // Reject requests while disconnected (with a short poll so reconnects
        // happen promptly once the daemon appears).
        let deadline = std::time::Instant::now() + Duration::from_millis(1200);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            match request_rx.recv_timeout(remaining.max(Duration::from_millis(10))) {
                Ok(request) => {
                    let _ = request.reply.send(Err(
                        "守护进程未运行：请先在设置页启动，或运行 eweadn daemon start".to_string(),
                    ));
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

type LineResult = Result<String, String>;

fn session(
    stream: &UnixStream,
    request_rx: &Receiver<BridgeRequest>,
    event_tx: &Sender<BridgeEvent>,
) -> Option<String> {
    let mut writer = match stream.try_clone() {
        Ok(writer) => writer,
        Err(error) => return Some(format!("复制 socket 失败: {error}")),
    };
    let reader_stream = match stream.try_clone() {
        Ok(reader) => reader,
        Err(error) => return Some(format!("复制 socket 失败: {error}")),
    };
    let (line_tx, line_rx) = mpsc::channel::<LineResult>();
    let reader = std::thread::Builder::new()
        .name("eweadn-gui-bridge-reader".to_string())
        .spawn(move || {
            let mut reader = BufReader::new(reader_stream);
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) => {
                        let _ = line_tx.send(Err("守护进程关闭了连接".to_string()));
                        return;
                    }
                    Ok(_) => {
                        if line_tx.send(Ok(line)).is_err() {
                            return;
                        }
                    }
                    Err(error) => {
                        let _ = line_tx.send(Err(format!("读取守护进程失败: {error}")));
                        return;
                    }
                }
            }
        });
    if reader.is_err() {
        return Some("无法创建读取线程".to_string());
    }

    // Subscribe to events.
    if write_line(
        &mut writer,
        &json!({ "id": SUBSCRIBE_ID, "method": "subscribe", "params": null }),
    )
    .is_err()
    {
        return Some("无法发送订阅请求".to_string());
    }

    loop {
        match request_rx.recv_timeout(Duration::from_millis(20)) {
            Ok(request) => {
                let request_id: u64 = next_id();
                if let Err(error) = write_line(
                    &mut writer,
                    &json!({ "id": request_id, "method": request.method, "params": request.params }),
                ) {
                    let _ = request.reply.send(Err(error.clone()));
                    return Some(error);
                }
                let deadline = std::time::Instant::now() + CALL_TIMEOUT;
                loop {
                    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                    if remaining.is_zero() {
                        let _ = request.reply.send(Err("等待守护进程响应超时".to_string()));
                        break;
                    }
                    match line_rx.recv_timeout(remaining) {
                        Ok(Ok(line)) => {
                            let value: Value = match serde_json::from_str(line.trim()) {
                                Ok(value) => value,
                                Err(error) => {
                                    let _ = request
                                        .reply
                                        .send(Err(format!("守护进程响应格式错误: {error}")));
                                    break;
                                }
                            };
                            if value.get("event").is_some() {
                                let _ = event_tx.send(BridgeEvent::Daemon(value));
                                continue;
                            }
                            if value.get("id").and_then(Value::as_u64) == Some(request_id) {
                                let result =
                                    if value.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                                        Ok(value.get("result").cloned().unwrap_or(Value::Null))
                                    } else {
                                        Err(value
                                            .get("error")
                                            .and_then(Value::as_str)
                                            .unwrap_or("守护进程返回未知错误")
                                            .to_string())
                                    };
                                let _ = request.reply.send(result);
                                break;
                            }
                            // Subscription ack or stale response: ignore.
                        }
                        Ok(Err(error)) => {
                            let _ = request.reply.send(Err(error.clone()));
                            return Some(error);
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            let _ = request.reply.send(Err("等待守护进程响应超时".to_string()));
                            break;
                        }
                        Err(RecvTimeoutError::Disconnected) => {
                            let _ = request.reply.send(Err("守护进程连接已关闭".to_string()));
                            return Some("守护进程连接已关闭".to_string());
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => loop {
                match line_rx.try_recv() {
                    Ok(Ok(line)) => {
                        if let Ok(value) = serde_json::from_str::<Value>(line.trim()) {
                            if value.get("event").is_some() {
                                let _ = event_tx.send(BridgeEvent::Daemon(value));
                            }
                        }
                    }
                    Ok(Err(error)) => return Some(error),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        return Some("守护进程连接已关闭".to_string())
                    }
                }
            },
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

fn write_line(writer: &mut UnixStream, value: &Value) -> Result<(), String> {
    writer
        .write_all(value.to_string().as_bytes())
        .and_then(|_| writer.write_all(b"\n"))
        .and_then(|_| writer.flush())
        .map_err(|error| format!("写入守护进程失败: {error}"))
}

fn next_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
