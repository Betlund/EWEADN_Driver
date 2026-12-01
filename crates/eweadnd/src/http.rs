//! Minimal HTTP/1.1 server for the JSON API.
//!
//! One request per connection (`Connection: close`), bounded header and body
//! sizes.  No external HTTP crate is used.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use crate::api::{self, Request, Response, MAX_BODY_BYTES};
use crate::daemon::Daemon;

/// Maximum accepted header block size.
const MAX_HEADER_BYTES: usize = 64 * 1024;
/// Socket timeout for slow clients.
const IO_TIMEOUT: Duration = Duration::from_secs(20);

/// Bind the HTTP listener.
pub fn bind(address: SocketAddr) -> std::io::Result<TcpListener> {
    let listener = TcpListener::bind(address)?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// Accept loop; runs until the daemon shuts down.
pub fn serve(listener: TcpListener, daemon: Arc<Daemon>) {
    loop {
        if daemon.shutdown.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
        match listener.accept() {
            Ok((stream, _peer)) => {
                let daemon = Arc::clone(&daemon);
                let spawned = std::thread::Builder::new()
                    .name("eweadnd-http-conn".to_string())
                    .spawn(move || {
                        if let Err(error) = handle_connection(stream, daemon) {
                            tracing::debug!("HTTP client error: {error}");
                        }
                    });
                if spawned.is_err() {
                    tracing::warn!("failed to spawn HTTP connection thread");
                }
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                tracing::warn!("HTTP accept failed: {error}");
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn handle_connection(mut stream: TcpStream, daemon: Arc<Daemon>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let reader_stream = stream.try_clone()?;
    let mut reader = BufReader::new(reader_stream);

    let response = match read_request(&mut reader) {
        Ok(Some(request)) => api::handle(&daemon, &request),
        Ok(None) => return Ok(()),
        Err(message) => Response::error(400, message),
    };
    write_response(&mut stream, &response)
}

fn read_request(reader: &mut BufReader<TcpStream>) -> Result<Option<Request>, String> {
    let mut request_line = String::new();
    let read = reader
        .read_line(&mut request_line)
        .map_err(|error| error.to_string())?;
    if read == 0 {
        return Ok(None);
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() != 3 {
        return Err("请求行格式错误".to_string());
    }
    let method = parts[0].to_string();
    let target = parts[1].to_string();
    let version = parts[2];
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err("仅支持 HTTP/1.1".to_string());
    }

    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    let mut header_bytes = 0usize;
    loop {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .map_err(|error| error.to_string())?;
        if read == 0 {
            return Err("请求头不完整".to_string());
        }
        header_bytes += read;
        if header_bytes > MAX_HEADER_BYTES {
            return Err("请求头过大".to_string());
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }

    let content_length = headers
        .get("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    if content_length > MAX_BODY_BYTES {
        return Err(format!("请求体超过 {MAX_BODY_BYTES} 字节限制"));
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader
            .read_exact(&mut body)
            .map_err(|error| error.to_string())?;
    }

    Ok(Some(Request::from_parts(method, &target, headers, body)))
}

fn status_text(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Unknown",
    }
}

fn write_response(stream: &mut TcpStream, response: &Response) -> std::io::Result<()> {
    let body = if response.status == 204 || response.body.is_null() {
        Vec::new()
    } else {
        serde_json::to_vec(&response.body).unwrap_or_default()
    };
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n",
        response.status,
        status_text(response.status),
        body.len()
    );
    for (name, value) in &response.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(&body)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::{start, HttpMode, StartOptions};

    fn http_get(port: u16, target: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect HTTP API");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let request =
            format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn http_health_and_status() {
        let directory = tempfile::tempdir().unwrap();
        let handle = start(StartOptions {
            mock: true,
            socket_path: directory.path().join("daemon.sock"),
            config_path: directory.path().join("config.json"),
            http: HttpMode::Fixed(0),
        })
        .unwrap();
        let address = handle.http_addr.expect("HTTP listener");
        // Wait until the mock device is ready.
        for _ in 0..100 {
            let ready = handle.daemon.cache.read().unwrap().device.state
                == crate::types::DeviceState::Ready;
            if ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let health = http_get(address.port(), "/v1/health");
        assert!(health.starts_with("HTTP/1.1 200 OK"), "{health}");
        assert!(health.contains("\"status\":\"ok\""), "{health}");

        let status = http_get(address.port(), "/v1/status");
        assert!(status.starts_with("HTTP/1.1 200 OK"), "{status}");
        assert!(status.contains("\"ready\""), "{status}");

        let unknown = http_get(address.port(), "/v1/does-not-exist");
        assert!(unknown.starts_with("HTTP/1.1 404"), "{unknown}");

        handle.shutdown();
    }

    #[test]
    fn oversized_body_is_rejected() {
        let directory = tempfile::tempdir().unwrap();
        let handle = start(StartOptions {
            mock: true,
            socket_path: directory.path().join("daemon.sock"),
            config_path: directory.path().join("config.json"),
            http: HttpMode::Fixed(0),
        })
        .unwrap();
        let address = handle.http_addr.expect("HTTP listener");
        let mut stream = TcpStream::connect(("127.0.0.1", address.port())).unwrap();
        let request = format!(
            "POST /v1/profiles HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            MAX_BODY_BYTES + 1
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 400"), "{response}");
        handle.shutdown();
    }
}
