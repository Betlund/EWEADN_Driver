//! XDG aware paths used by the daemon, CLI and GUI.

use std::path::PathBuf;

/// Environment override for the configuration file path.
pub const ENV_CONFIG: &str = "EWEADN_CONFIG";
/// Environment override for the daemon socket path.
pub const ENV_SOCKET: &str = "EWEADN_SOCKET";
/// Environment override for the runtime directory.
pub const ENV_RUNTIME: &str = "EWEADN_RUNTIME_DIR";

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn home_dir() -> PathBuf {
    env_path("HOME").unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// Configuration directory (`$XDG_CONFIG_HOME/eweadn`).
pub fn config_dir() -> PathBuf {
    if let Some(path) = env_path("XDG_CONFIG_HOME") {
        return path.join("eweadn");
    }
    home_dir().join(".config").join("eweadn")
}

/// Configuration file path (`config_dir()/config.json`).
pub fn config_path() -> PathBuf {
    env_path(ENV_CONFIG).unwrap_or_else(|| config_dir().join("config.json"))
}

/// State directory for logs (`$XDG_STATE_HOME/eweadn`).
pub fn state_dir() -> PathBuf {
    if let Some(path) = env_path("XDG_STATE_HOME") {
        return path.join("eweadn");
    }
    home_dir().join(".local").join("state").join("eweadn")
}

/// Daemon log file path.
pub fn log_path() -> PathBuf {
    state_dir().join("daemon.log")
}

/// Runtime directory for the control socket.
pub fn runtime_dir() -> PathBuf {
    if let Some(path) = env_path(ENV_RUNTIME) {
        return path;
    }
    if let Some(path) = env_path("XDG_RUNTIME_DIR") {
        return path.join("eweadn");
    }
    PathBuf::from(format!("/tmp/eweadn-{}", unsafe { libc::getuid() }))
}

/// Default Unix socket path used by `eweadnd` and its clients.
pub fn default_socket_path() -> PathBuf {
    env_path(ENV_SOCKET).unwrap_or_else(|| runtime_dir().join("daemon.sock"))
}

/// Directory that holds the installed systemd user units (for status display).
pub fn systemd_user_dir() -> PathBuf {
    if let Some(path) = env_path("XDG_CONFIG_HOME") {
        return path.join("systemd").join("user");
    }
    home_dir().join(".config").join("systemd").join("user")
}

/// Autostart entry directory used by desktop environments.
pub fn autostart_dir() -> PathBuf {
    if let Some(path) = env_path("XDG_CONFIG_HOME") {
        return path.join("autostart");
    }
    home_dir().join(".config").join("autostart")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_overrides_are_honoured() {
        // Use unique variable names impossible to hit concurrently by other tests.
        std::env::set_var(ENV_CONFIG, "/tmp/eweadn-test-config.json");
        assert_eq!(config_path(), PathBuf::from("/tmp/eweadn-test-config.json"));
        std::env::remove_var(ENV_CONFIG);
        std::env::set_var(ENV_SOCKET, "/tmp/eweadn-test.sock");
        assert_eq!(
            default_socket_path(),
            PathBuf::from("/tmp/eweadn-test.sock")
        );
        std::env::remove_var(ENV_SOCKET);
    }

    #[test]
    fn socket_lives_in_runtime_dir() {
        std::env::set_var(ENV_RUNTIME, "/tmp/eweadn-runtime-test");
        assert_eq!(
            default_socket_path(),
            PathBuf::from("/tmp/eweadn-runtime-test/daemon.sock")
        );
        std::env::remove_var(ENV_RUNTIME);
    }
}
