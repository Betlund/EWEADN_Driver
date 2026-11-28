//! Single-instance lock for a control socket.
//!
//! Two daemons must never fight over the same `/dev/hidrawN`.  The socket bind
//! already prevents two daemons using the same socket *path*, but a stale or
//! unlinked socket file could be replaced while an older daemon is still alive
//! and holding the device lock.  A dedicated flock next to the socket makes the
//! failure explicit and points at the process that owns the instance.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

/// Held for the lifetime of the daemon process.
#[derive(Debug)]
pub struct InstanceLock {
    file: File,
    path: PathBuf,
}

impl InstanceLock {
    /// Try to take the lock belonging to `socket_path`.
    ///
    /// On conflict the pid written by the owning daemon is included in the
    /// returned error so logs and the GUI can tell the user what to stop.
    pub fn acquire(socket_path: &Path) -> Result<InstanceLock, String> {
        let path = lock_path(socket_path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("创建 {} 失败: {error}", parent.display()))?;
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&path)
            .map_err(|error| format!("打开实例锁 {} 失败: {error}", path.display()))?;

        let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if result != 0 {
            let mut owner = String::new();
            let _ = file.read_to_string(&mut owner);
            let owner = owner.trim();
            let message = if owner.is_empty() {
                "另一个 eweadnd 正在使用相同的 socket".to_string()
            } else {
                format!("另一个 eweadnd 正在运行（pid {owner}）")
            };
            return Err(format!(
                "{message}；使用 `eweadn daemon clean` 清理残留实例后重试"
            ));
        }

        let _ = file.set_len(0);
        let _ = file.seek(SeekFrom::Start(0));
        let _ = writeln!(file, "{}", std::process::id());
        let _ = file.flush();
        Ok(InstanceLock { file, path })
    }

    /// Path of the lock file (useful for diagnostics).
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // The advisory lock is released when the file is closed; never delete
        // the file here, otherwise a third instance could race in between.
        let _ = unsafe { libc::flock(self.file.as_raw_fd(), libc::LOCK_UN) };
    }
}

/// `<socket>.lock`
pub fn lock_path(socket_path: &Path) -> PathBuf {
    let mut name = socket_path.file_name().unwrap_or_default().to_os_string();
    name.push(".lock");
    socket_path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_instance_is_rejected_and_names_owner() {
        let dir = std::env::temp_dir().join(format!("eweadn-instance-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("daemon.sock");
        let first = InstanceLock::acquire(&socket).expect("first lock");
        let error = InstanceLock::acquire(&socket).unwrap_err();
        assert!(error.contains(&std::process::id().to_string()), "{error}");
        drop(first);
        InstanceLock::acquire(&socket).expect("lock after release");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lock_path_is_next_to_socket() {
        assert_eq!(
            lock_path(Path::new("/run/user/1000/eweadn/daemon.sock")),
            PathBuf::from("/run/user/1000/eweadn/daemon.sock.lock")
        );
    }
}
