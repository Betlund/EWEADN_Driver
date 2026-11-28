//! Signal handling and systemd integration (`sd_notify`).

use std::sync::atomic::{AtomicBool, Ordering};

static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_signal(_signal: libc::c_int) {
    SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
}

/// Install SIGINT/SIGTERM handlers that request a clean shutdown.
pub fn install_signal_handlers() {
    unsafe {
        libc::signal(
            libc::SIGINT,
            handle_signal as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGTERM,
            handle_signal as *const () as libc::sighandler_t,
        );
        // Do not die when the controlling terminal goes away (systemd).
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
    }
}

/// Whether a termination signal was received.
pub fn shutdown_requested() -> bool {
    SHUTDOWN_REQUESTED.load(Ordering::SeqCst)
}

/// Send a `sd_notify` datagram (no-op when not running under systemd).
pub fn sd_notify(message: &str) {
    let Some(socket_path) = std::env::var_os("NOTIFY_SOCKET") else {
        return;
    };
    let bytes = message.as_bytes();
    let path = std::path::Path::new(&socket_path);
    if path.is_absolute() {
        if let Ok(socket) = std::os::unix::net::UnixDatagram::unbound() {
            let _ = socket.send_to(bytes, path);
        }
        return;
    }
    // Abstract namespace socket (starts with '@').
    let mut address = socket_path.to_string_lossy().replace('@', "\0");
    if !address.starts_with('\0') {
        address.insert(0, '\0');
    }
    unsafe {
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return;
        }
        let mut sockaddr: libc::sockaddr_un = std::mem::zeroed();
        sockaddr.sun_family = libc::AF_UNIX as libc::sa_family_t;
        let raw = address.as_bytes();
        let len = raw.len().min(sockaddr.sun_path.len() - 1);
        for (index, byte) in raw[..len].iter().enumerate() {
            sockaddr.sun_path[index] = *byte as libc::c_char;
        }
        let address_len = (std::mem::size_of::<libc::sa_family_t>() + len) as libc::socklen_t;
        let _ = libc::sendto(
            fd,
            bytes.as_ptr().cast(),
            bytes.len(),
            libc::MSG_NOSIGNAL,
            (&sockaddr as *const libc::sockaddr_un).cast(),
            address_len,
        );
        libc::close(fd);
    }
}

/// Convenience wrapper: send a `STATUS=` message.
pub fn sd_status(status: &str) {
    sd_notify(&format!("STATUS={status}"));
}

/// Local-time timer for tracing subscriber output.
pub struct LocalTime;

impl tracing_subscriber::fmt::time::FormatTime for LocalTime {
    fn format_time(
        &self,
        writer: &mut tracing_subscriber::fmt::format::Writer<'_>,
    ) -> std::fmt::Result {
        let now = std::time::SystemTime::now();
        let duration = now
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let seconds = duration.as_secs() as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let result = unsafe { libc::localtime_r(&seconds, &mut tm) };
        if result.is_null() {
            return write!(
                writer,
                "{}.{:03}",
                duration.as_secs(),
                duration.subsec_millis()
            );
        }
        write!(
            writer,
            "{:02}:{:02}:{:02}.{:03}",
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec,
            duration.subsec_millis()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notify_without_socket_is_noop() {
        // Ensure the environment does not leak a NOTIFY_SOCKET from a test runner.
        let previous = std::env::var_os("NOTIFY_SOCKET");
        std::env::remove_var("NOTIFY_SOCKET");
        sd_notify("READY=1");
        sd_status("idle");
        if let Some(previous) = previous {
            std::env::set_var("NOTIFY_SOCKET", previous);
        }
    }
}
