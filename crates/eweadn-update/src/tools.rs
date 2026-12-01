//! Process and filesystem helpers shared by the release-check and install code.
//!
//! The updater intentionally uses the system `curl`, `tar` and `sha256sum`
//! binaries instead of pulling a TLS/HTTP stack into the driver: every Linux
//! desktop that can run the GUI already has them, and it keeps the updater small
//! and easy to audit.

use crate::UpdateError;
use std::collections::HashMap;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

pub const USER_AGENT: &str = concat!("eweadn-update/", env!("CARGO_PKG_VERSION"));

pub fn ensure_tool(name: &'static str) -> Result<(), UpdateError> {
    match Command::new(name)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        Ok(_) => Ok(()),
        Err(_) => Err(UpdateError::ToolMissing(name)),
    }
}

fn github_token() -> Option<String> {
    ["EWEADN_UPDATE_TOKEN", "GITHUB_TOKEN", "GH_TOKEN"]
        .into_iter()
        .find_map(|name| {
            std::env::var(name)
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
}

fn apply_proto_guard(command: &mut Command, url: &str) {
    if url.starts_with("https://") {
        command.args(["--proto", "=https"]);
    }
}

fn apply_api_headers(command: &mut Command) {
    command
        .arg("--header")
        .arg("Accept: application/vnd.github+json");
    command
        .arg("--header")
        .arg(format!("User-Agent: {USER_AGENT}"));
    if let Some(token) = github_token() {
        command
            .arg("--header")
            .arg(format!("Authorization: Bearer {token}"));
    }
}

fn apply_download_headers(command: &mut Command) {
    // Public release asset downloads redirect to external CDNs; omit
    // Authorization so GitHub tokens are never leaked across redirects.
    command
        .arg("--header")
        .arg(format!("User-Agent: {USER_AGENT}"));
}

/// GET a URL and return `(status_code, body)`.
pub fn curl_get(url: &str) -> Result<(u16, String), UpdateError> {
    ensure_tool("curl")?;
    let temp = TempDir::new("eweadn-update-response")?;
    let tmp = temp.path().join("body.json");
    let mut command = Command::new("curl");
    command
        .args([
            "--silent",
            "--show-error",
            "--location",
            "--max-time",
            "60",
            "--output",
        ])
        .arg(&tmp)
        .args(["--write-out", "%{http_code}"]);
    apply_proto_guard(&mut command, url);
    apply_api_headers(&mut command);
    command.arg(url);
    let output = command
        .output()
        .map_err(|error| UpdateError::Http(format!("无法执行 curl: {error}")))?;
    let status = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<u16>()
        .unwrap_or(0);
    let body = std::fs::read_to_string(&tmp).unwrap_or_default();
    if !output.status.success() && status == 0 {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(UpdateError::Http(if message.is_empty() {
            "curl 请求失败（检查网络连接）".to_string()
        } else {
            message
        }));
    }
    Ok((status, body))
}

/// Download a URL to `destination`, failing on HTTP errors.
pub fn curl_download(url: &str, destination: &Path) -> Result<(), UpdateError> {
    ensure_tool("curl")?;
    let mut command = Command::new("curl");
    command.args([
        "--fail",
        "--location",
        "--silent",
        "--show-error",
        "--max-time",
        "600",
        "--retry",
        "2",
        "--output",
    ]);
    command.arg(destination);
    apply_proto_guard(&mut command, url);
    apply_download_headers(&mut command);
    command.arg(url);
    let output = command
        .output()
        .map_err(|error| UpdateError::Http(format!("无法执行 curl: {error}")))?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(UpdateError::Http(if message.is_empty() {
            format!("下载失败: {url}")
        } else {
            message
        }));
    }
    Ok(())
}

pub fn sha256_file(path: &Path) -> Result<String, UpdateError> {
    ensure_tool("sha256sum")?;
    let output = Command::new("sha256sum")
        .arg(path)
        .output()
        .map_err(|error| UpdateError::Install(format!("无法执行 sha256sum: {error}")))?;
    if !output.status.success() {
        return Err(UpdateError::Install(format!(
            "sha256sum 失败: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase())
}

pub fn extract_tar(tarball: &Path, destination: &Path) -> Result<(), UpdateError> {
    ensure_tool("tar")?;
    std::fs::create_dir_all(destination)?;
    let output = Command::new("tar")
        .args(["-xzf"])
        .arg(tarball)
        .arg("-C")
        .arg(destination)
        .args(["--no-same-owner"])
        .output()
        .map_err(|error| UpdateError::Extract(format!("无法执行 tar: {error}")))?;
    if !output.status.success() {
        return Err(UpdateError::Extract(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    Ok(())
}

/// Recursively locate update binaries inside the extracted release directory.
///
/// Release tarballs put the files at the top level, but accepting one wrapper
/// directory makes hand-made test archives convenient.  The shallowest match
/// wins.
pub fn find_binaries(
    root: &Path,
    names: &[&'static str],
) -> Result<HashMap<&'static str, PathBuf>, UpdateError> {
    let mut found: HashMap<&'static str, PathBuf> = HashMap::new();
    collect_binaries(root, names, &mut found, 0)?;
    let mut missing = Vec::new();
    for name in names {
        if !found.contains_key(name) {
            missing.push(*name);
        }
    }
    if !missing.is_empty() {
        return Err(UpdateError::MissingBinary(missing.join(", ")));
    }
    Ok(found)
}

fn collect_binaries(
    directory: &Path,
    names: &[&'static str],
    found: &mut HashMap<&'static str, PathBuf>,
    depth: usize,
) -> Result<(), UpdateError> {
    if depth > 3 {
        return Ok(());
    }
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if path.is_dir() {
            collect_binaries(&path, names, found, depth + 1)?;
        } else if let Some(name) = names.iter().find(|name| **name == file_name) {
            let replace = match found.get(name) {
                Some(existing) => path.components().count() < existing.components().count(),
                None => true,
            };
            if replace {
                found.insert(name, path);
            }
        }
    }
    Ok(())
}

fn random_u64() -> u64 {
    let mut bytes = [0u8; 8];
    if std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .is_ok()
    {
        return u64::from_le_bytes(bytes);
    }
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0)
        ^ u64::from(std::process::id())
}

pub fn unique_temp_dir(prefix: &str) -> Result<PathBuf, UpdateError> {
    let base = std::env::temp_dir();
    let mut builder = std::fs::DirBuilder::new();
    builder.mode(0o700);
    for attempt in 0..32u32 {
        let path = base.join(format!(
            "{prefix}-{}-{:016x}",
            std::process::id(),
            random_u64().wrapping_add(u64::from(attempt))
        ));
        match builder.create(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(UpdateError::Install("无法创建安全临时目录".to_string()))
}

/// Best-effort temporary directory cleanup.
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(prefix: &str) -> Result<TempDir, UpdateError> {
        Ok(TempDir {
            path: unique_temp_dir(prefix)?,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_of_known_content_matches() {
        let dir = TempDir::new("eweadn-update-sha-test").unwrap();
        let file = dir.path().join("hello.txt");
        std::fs::write(&file, b"hello\n").unwrap();
        assert_eq!(
            sha256_file(&file).unwrap(),
            "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03"
        );
    }

    #[test]
    fn finds_binaries_in_wrapper_directory() {
        let dir = TempDir::new("eweadn-update-find-test").unwrap();
        let wrapper = dir.path().join("eweadn-0.2.0");
        std::fs::create_dir_all(&wrapper).unwrap();
        for name in ["eweadn", "eweadnd", "eweadn-gui"] {
            std::fs::write(wrapper.join(name), b"bin").unwrap();
        }
        let found = find_binaries(dir.path(), &["eweadn", "eweadnd", "eweadn-gui"]).unwrap();
        assert_eq!(found.len(), 3);
    }

    #[test]
    fn missing_binaries_are_reported() {
        let dir = TempDir::new("eweadn-update-missing-test").unwrap();
        std::fs::write(dir.path().join("eweadn"), b"bin").unwrap();
        let error = find_binaries(dir.path(), &["eweadn", "eweadnd"]).unwrap_err();
        assert!(error.to_string().contains("eweadnd"));
    }
}
