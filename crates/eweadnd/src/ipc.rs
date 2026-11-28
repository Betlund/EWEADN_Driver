//! Newline-delimited JSON protocol over a Unix socket.
//!
//! One request per line:
//!
//! ```json
//! {"id": 1, "method": "status", "params": null}
//! ```
//!
//! One response per line:
//!
//! ```json
//! {"id": 1, "ok": true, "result": {...}}
//! ```
//!
//! Clients may send `{"id": 2, "method": "subscribe"}` once to receive pushed
//! events; the connection then carries `{"event": "...", "data": {...}}` lines.
//! All other methods can be called on one-shot connections.

use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::Arc;

use crate::daemon::Daemon;
use crate::types::{IpcRequest, IpcResponse};

/// Maximum accepted request line length.
const MAX_LINE_BYTES: usize = 1024 * 1024;
/// Maximum concurrent IPC connections.
const MAX_CONNECTIONS: usize = 64;
/// Per-subscriber outbound queue length.
const SUBSCRIBER_QUEUE: usize = 512;

/// Bind the control socket, replacing a stale socket file when safe.
pub fn bind(path: &Path) -> std::io::Result<UnixListener> {
    crate::daemon::prepare_socket_path(path)?;
    if path.exists() {
        match UnixStream::connect(path) {
            Ok(_) => {
                return Err(std::io::Error::new(
                    ErrorKind::AddrInUse,
                    "另一个 eweadnd 已在使用该 socket",
                ))
            }
            Err(_) => {
                let _ = fs::remove_file(path);
            }
        }
    }
    let listener = UnixListener::bind(path)?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// Accept loop; runs until the daemon is shut down.
pub fn serve(listener: UnixListener, daemon: Arc<Daemon>) {
    let active = Arc::new(AtomicUsize::new(0));
    loop {
        if daemon.shutdown.load(Ordering::SeqCst) {
            break;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                if active.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
                    tracing::warn!("too many IPC connections, rejecting client");
                    drop(stream);
                    continue;
                }
                active.fetch_add(1, Ordering::SeqCst);
                let daemon = Arc::clone(&daemon);
                let active_for_thread = Arc::clone(&active);
                let spawned = std::thread::Builder::new()
                    .name("eweadnd-ipc-conn".to_string())
                    .spawn(move || {
                        if let Err(error) = handle_client(stream, daemon) {
                            tracing::debug!("IPC client error: {error}");
                        }
                        active_for_thread.fetch_sub(1, Ordering::SeqCst);
                    });
                if spawned.is_err() {
                    active.fetch_sub(1, Ordering::SeqCst);
                }
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(error) => {
                tracing::warn!("IPC accept failed: {error}");
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
}

fn handle_client(stream: UnixStream, daemon: Arc<Daemon>) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    let reader_stream = stream.try_clone()?;
    let mut reader = BufReader::new(reader_stream);
    let (tx, rx) = sync_channel::<String>(SUBSCRIBER_QUEUE);

    let writer = std::thread::Builder::new()
        .name("eweadnd-ipc-writer".to_string())
        .spawn(move || {
            let mut stream = stream;
            for line in rx {
                if stream.write_all(line.as_bytes()).is_err() {
                    break;
                }
                let _ = stream.flush();
            }
        })?;

    let mut subscriber_id: Option<u64> = None;
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) => {
                tracing::debug!("IPC read error: {error}");
                break;
            }
        }
        if line.trim().is_empty() {
            continue;
        }
        if line.len() > MAX_LINE_BYTES {
            send_line(
                &tx,
                &IpcResponse::error(serde_json::Value::Null, "请求过大"),
            );
            break;
        }
        let request: IpcRequest = match serde_json::from_str(line.trim()) {
            Ok(request) => request,
            Err(error) => {
                send_line(
                    &tx,
                    &IpcResponse::error(
                        serde_json::Value::Null,
                        format!("请求 JSON 无效: {error}"),
                    ),
                );
                continue;
            }
        };

        if request.method == "subscribe" {
            if subscriber_id.is_none() {
                match daemon.add_subscriber(tx.clone()) {
                    Some(id) => {
                        subscriber_id = Some(id);
                        send_line(
                            &tx,
                            &IpcResponse::ok(request.id, serde_json::json!({"subscribed": true})),
                        );
                    }
                    None => {
                        send_line(&tx, &IpcResponse::error(request.id, "订阅者数量已达上限"));
                    }
                }
            } else {
                send_line(
                    &tx,
                    &IpcResponse::ok(request.id, serde_json::json!({"subscribed": true})),
                );
            }
            continue;
        }

        let response = match daemon.dispatch(&request.method, request.params) {
            Ok(result) => IpcResponse::ok(request.id.clone(), result),
            Err(error) => IpcResponse::error(request.id.clone(), error),
        };
        if tx.send(format_line(&response)).is_err() {
            break;
        }
    }

    if let Some(id) = subscriber_id {
        daemon.remove_subscriber(id);
    }
    drop(tx);
    let _ = writer.join();
    Ok(())
}

fn format_line(response: &IpcResponse) -> String {
    let mut line = serde_json::to_string(response)
        .unwrap_or_else(|_| "{\"id\":null,\"ok\":false,\"error\":\"序列化失败\"}".to_string());
    line.push('\n');
    line
}

fn send_line(tx: &SyncSender<String>, response: &IpcResponse) {
    let _ = tx.try_send(format_line(response));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_socket_is_replaced() {
        let dir = std::env::temp_dir().join(format!("eweadn-ipc-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("daemon.sock");
        // Create a stale socket file: bind then drop the listener without a peer.
        {
            let listener = UnixListener::bind(&path).unwrap();
            drop(listener);
        }
        assert!(path.exists());
        let listener = bind(&path).unwrap();
        drop(listener);
        assert!(path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn active_socket_is_rejected() {
        let dir = std::env::temp_dir().join(format!("eweadn-ipc-test2-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("daemon.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let error = bind(&path).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AddrInUse);
        drop(listener);
        let _ = fs::remove_dir_all(&dir);
    }
}
