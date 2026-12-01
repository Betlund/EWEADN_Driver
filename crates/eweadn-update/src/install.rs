//! Download, verify and install a release tarball over the current binaries.

use crate::release::{Asset, Availability, UpdateState};
use crate::tools::{curl_download, ensure_tool, extract_tar, find_binaries, sha256_file, TempDir};
use crate::version::Version;
use crate::UpdateError;
use serde::Serialize;
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// Binaries shipped in the Linux release tarball.
pub const BINARIES: [&str; 3] = ["eweadn", "eweadnd", "eweadn-gui"];

/// Result of a successful install.
#[derive(Debug, Clone, Serialize)]
pub struct InstallReport {
    pub previous_version: String,
    pub version: String,
    pub tag: Option<String>,
    pub target_dir: String,
    pub installed: Vec<String>,
}

const KNOWN_ARCHES: [&str; 4] = ["x86_64", "aarch64", "arm64", "riscv64"];

fn arch_matches(name: &str, arch: &str) -> bool {
    match arch {
        "aarch64" | "arm64" => name.contains("aarch64") || name.contains("arm64"),
        other => name.contains(other),
    }
}

fn has_any_known_arch(name: &str) -> bool {
    KNOWN_ARCHES.iter().any(|arch| name.contains(arch))
}

fn is_non_linux_target(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("darwin")
        || lower.contains("macos")
        || lower.contains("windows")
        || lower.contains("win32")
        || lower.contains("win64")
}

/// Pick the Linux release tarball matching the current CPU architecture.
fn select_tarball(assets: &[Asset]) -> Option<&Asset> {
    select_tarball_for_arch(assets, std::env::consts::ARCH)
}

fn select_tarball_for_arch<'a>(assets: &'a [Asset], arch: &str) -> Option<&'a Asset> {
    let candidates: Vec<&Asset> = assets
        .iter()
        .filter(|asset| asset.name.ends_with(".tar.gz") && !asset.name.ends_with(".tar.gz.sha256"))
        .collect();
    candidates
        .iter()
        .copied()
        .find(|asset| asset.name.contains("linux") && arch_matches(&asset.name, arch))
        .or_else(|| {
            candidates
                .iter()
                .copied()
                .find(|asset| arch_matches(&asset.name, arch) && !is_non_linux_target(&asset.name))
        })
        .or_else(|| {
            candidates
                .iter()
                .copied()
                .find(|asset| !has_any_known_arch(&asset.name) && !is_non_linux_target(&asset.name))
        })
}

/// Pick the matching checksum file (`SHA256SUMS` is what the release workflow
/// uploads; a `<tarball>.sha256` sidecar is also accepted).
fn select_checksum<'a>(assets: &'a [Asset], tarball_name: &str) -> Option<&'a Asset> {
    assets
        .iter()
        .find(|asset| asset.name == "SHA256SUMS")
        .or_else(|| {
            assets
                .iter()
                .find(|asset| asset.name == format!("{tarball_name}.sha256"))
        })
        .or_else(|| assets.iter().find(|asset| asset.name.ends_with(".sha256")))
}

/// Extract the expected hash for `tarball_name` from a checksum file.
fn expected_checksum(path: &Path, tarball_name: &str) -> Result<String, UpdateError> {
    let text = std::fs::read_to_string(path)?;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let (Some(hash), Some(name)) = (parts.next(), parts.next()) else {
            continue;
        };
        let name = name.trim_start_matches('*');
        let matches = name == tarball_name
            || name.ends_with(&format!("/{tarball_name}"))
            || tarball_name.ends_with(&format!("/{name}"));
        if matches && hash.chars().all(|c| c.is_ascii_hexdigit()) && hash.len() == 64 {
            return Ok(hash.to_ascii_lowercase());
        }
    }
    // A `.sha256` sidecar often contains just the hash.
    let single = text.trim();
    if single.len() == 64 && single.chars().all(|c| c.is_ascii_hexdigit()) {
        return Ok(single.to_ascii_lowercase());
    }
    Err(UpdateError::ChecksumMissingEntry)
}

fn resolve_target_dir(explicit: Option<&Path>) -> Result<PathBuf, UpdateError> {
    let target = match explicit {
        Some(path) => path.to_path_buf(),
        None => std::env::current_exe()
            .map_err(|error| UpdateError::Install(format!("无法定位当前可执行文件: {error}")))?
            .parent()
            .ok_or_else(|| UpdateError::Install("当前可执行文件没有父目录".to_string()))?
            .to_path_buf(),
    };
    if !target.is_dir() {
        return Err(UpdateError::Install(format!(
            "目标目录不存在: {}",
            target.display()
        )));
    }
    if !target.join("eweadn").is_file() {
        return Err(UpdateError::Install(format!(
            "目标目录 {} 中没有 eweadn，拒绝覆盖（请用 --dir 指定安装目录）",
            target.display()
        )));
    }
    Ok(target)
}

struct StagedItem {
    name: &'static str,
    destination: PathBuf,
    backup: PathBuf,
    staged: PathBuf,
    had_existing: bool,
}

fn replace_binaries(
    found: &HashMap<&'static str, PathBuf>,
    target_dir: &Path,
) -> Result<Vec<String>, UpdateError> {
    // 1) Stage every new binary next to its destination first.
    let mut staged: Vec<StagedItem> = Vec::new();
    for name in BINARIES {
        let source = found
            .get(name)
            .ok_or_else(|| UpdateError::MissingBinary(name.to_string()))?;
        let destination = target_dir.join(name);
        let staging = target_dir.join(format!(".{name}.eweadn-new"));
        let backup = target_dir.join(format!(".{name}.eweadn-old"));
        if let Err(error) = std::fs::copy(source, &staging) {
            for item in &staged {
                let _ = std::fs::remove_file(&item.staged);
            }
            return Err(UpdateError::Install(format!(
                "无法复制 {name} 到 {}: {error}",
                target_dir.display()
            )));
        }
        std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755))?;
        staged.push(StagedItem {
            name,
            had_existing: destination.is_file(),
            destination,
            backup,
            staged: staging,
        });
    }

    // 2) Atomically swap, restoring the old files if anything fails.
    for (index, item) in staged.iter().enumerate() {
        if item.had_existing {
            let _ = std::fs::remove_file(&item.backup);
            if let Err(error) = std::fs::rename(&item.destination, &item.backup) {
                rollback(&staged, index);
                return Err(UpdateError::Install(format!(
                    "无法备份旧版本 {}: {error}",
                    item.name
                )));
            }
        }
        if let Err(error) = std::fs::rename(&item.staged, &item.destination) {
            if item.had_existing {
                let _ = std::fs::rename(&item.backup, &item.destination);
            }
            rollback(&staged, index);
            return Err(UpdateError::Install(format!(
                "无法替换 {}: {error}",
                item.name
            )));
        }
    }

    // 3) Success: remove backups, leave no temporary files behind.
    let installed = staged.iter().map(|item| item.name.to_string()).collect();
    for item in &staged {
        let _ = std::fs::remove_file(&item.backup);
    }
    Ok(installed)
}

fn rollback(staged: &[StagedItem], activated: usize) {
    for item in staged.iter().take(activated).rev() {
        let _ = std::fs::remove_file(&item.destination);
        if item.had_existing {
            let _ = std::fs::rename(&item.backup, &item.destination);
        }
    }
    for item in staged.iter().skip(activated) {
        let _ = std::fs::remove_file(&item.staged);
    }
}

/// Install from an already downloaded archive. Kept separate so it can be
/// exercised without network access in tests.
pub fn install_archive(
    archive: &Path,
    checksum_file: &Path,
    tarball_name: &str,
    target_dir: Option<&Path>,
    previous_version: &str,
    latest: &Version,
    tag: Option<String>,
) -> Result<InstallReport, UpdateError> {
    let expected = expected_checksum(checksum_file, tarball_name)?;
    let actual = sha256_file(archive)?;
    if !expected.eq_ignore_ascii_case(&actual) {
        return Err(UpdateError::ChecksumMismatch { expected, actual });
    }
    let temp = TempDir::new("eweadn-update-extract")?;
    let extract = temp.path().join("extract");
    extract_tar(archive, &extract)?;
    let found = find_binaries(&extract, &BINARIES)?;
    let target_dir = resolve_target_dir(target_dir)?;
    let installed = replace_binaries(&found, &target_dir)?;
    Ok(InstallReport {
        previous_version: previous_version.to_string(),
        version: latest.to_string(),
        tag,
        target_dir: target_dir.display().to_string(),
        installed,
    })
}

/// Download and install the release described by `availability`.
pub fn install(
    availability: &Availability,
    target_dir: Option<&Path>,
) -> Result<InstallReport, UpdateError> {
    if availability.state != UpdateState::Available {
        return Err(UpdateError::NotAvailable);
    }
    let latest = availability
        .latest()
        .ok_or_else(|| UpdateError::Version("latest".to_string()))?;
    ensure_tool("curl")?;
    ensure_tool("tar")?;
    ensure_tool("sha256sum")?;
    let tarball = select_tarball(&availability.assets).ok_or(UpdateError::MissingAsset)?;
    let checksum_asset =
        select_checksum(&availability.assets, &tarball.name).ok_or(UpdateError::MissingChecksum)?;

    let temp = TempDir::new("eweadn-update-download")?;
    let archive = temp.path().join("release.tar.gz");
    let checksum_file = temp.path().join("SHA256SUMS");
    curl_download(&tarball.browser_download_url, &archive)?;
    curl_download(&checksum_asset.browser_download_url, &checksum_file)?;
    install_archive(
        &archive,
        &checksum_file,
        &tarball.name,
        target_dir,
        &availability.current_version,
        &latest,
        availability.tag.clone(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::TempDir;

    fn asset(name: &str) -> Asset {
        Asset {
            name: name.to_string(),
            browser_download_url: format!("https://example.invalid/{name}"),
            size: 1,
        }
    }

    #[test]
    fn prefers_matching_arch_tarball() {
        let assets = vec![
            asset("eweadn-0.2.0-aarch64-unknown-linux-gnu.tar.gz"),
            asset("eweadn-0.2.0-x86_64-unknown-linux-gnu.tar.gz"),
            asset("SHA256SUMS"),
        ];
        assert_eq!(
            select_tarball_for_arch(&assets, "x86_64").unwrap().name,
            "eweadn-0.2.0-x86_64-unknown-linux-gnu.tar.gz"
        );
        assert_eq!(
            select_tarball_for_arch(&assets, "aarch64").unwrap().name,
            "eweadn-0.2.0-aarch64-unknown-linux-gnu.tar.gz"
        );
    }

    #[test]
    fn rejects_foreign_arch_when_current_arch_missing() {
        let assets = vec![
            asset("eweadn-0.2.0-aarch64-unknown-linux-gnu.tar.gz"),
            asset("SHA256SUMS"),
        ];
        assert!(select_tarball_for_arch(&assets, "x86_64").is_none());

        let untagged = vec![asset("eweadn-0.2.0.tar.gz"), asset("SHA256SUMS")];
        assert_eq!(
            select_tarball_for_arch(&untagged, "x86_64").unwrap().name,
            "eweadn-0.2.0.tar.gz"
        );
    }

    #[test]
    fn selects_checksum_assets() {
        let tarball = "eweadn-0.2.0-x86_64-unknown-linux-gnu.tar.gz";
        let assets = vec![asset(tarball), asset("SHA256SUMS")];
        assert_eq!(
            select_checksum(&assets, tarball).unwrap().name,
            "SHA256SUMS"
        );

        let sidecar = vec![asset(tarball), asset(&format!("{tarball}.sha256"))];
        assert_eq!(
            select_checksum(&sidecar, tarball).unwrap().name,
            format!("{tarball}.sha256")
        );
    }

    #[test]
    fn parses_sha256sums_entries() {
        let dir = TempDir::new("eweadn-update-checksum-test").unwrap();
        let path = dir.path().join("SHA256SUMS");
        std::fs::write(
            &path,
            "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03  eweadn-0.2.0-x86_64-unknown-linux-gnu.tar.gz\n",
        )
        .unwrap();
        assert_eq!(
            expected_checksum(&path, "eweadn-0.2.0-x86_64-unknown-linux-gnu.tar.gz").unwrap(),
            "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03"
        );
        assert!(expected_checksum(&path, "missing.tar.gz").is_err());
    }

    #[test]
    fn installs_from_archive_and_replaces_binaries() {
        let work = TempDir::new("eweadn-update-install-test").unwrap();
        let stage = work.path().join("stage/eweadn-0.2.0");
        std::fs::create_dir_all(&stage).unwrap();
        for name in BINARIES {
            std::fs::write(stage.join(name), format!("new-{name}")).unwrap();
        }
        let archive = work.path().join("release.tar.gz");
        let status = std::process::Command::new("tar")
            .args(["-czf"])
            .arg(&archive)
            .arg("-C")
            .arg(work.path().join("stage"))
            .arg("eweadn-0.2.0")
            .status()
            .unwrap();
        assert!(status.success());

        let checksum = sha256_file(&archive).unwrap();
        let checksum_file = work.path().join("SHA256SUMS");
        std::fs::write(&checksum_file, format!("{checksum}  release.tar.gz\n")).unwrap();

        let target = work.path().join("bin");
        std::fs::create_dir_all(&target).unwrap();
        for name in BINARIES {
            std::fs::write(target.join(name), format!("old-{name}")).unwrap();
        }

        let report = install_archive(
            &archive,
            &checksum_file,
            "release.tar.gz",
            Some(&target),
            "0.1.0",
            &Version::parse("0.2.0").unwrap(),
            Some("v0.2.0".to_string()),
        )
        .unwrap();
        assert_eq!(report.version, "0.2.0");
        assert_eq!(report.installed.len(), 3);
        for name in BINARIES {
            assert_eq!(
                std::fs::read_to_string(target.join(name)).unwrap(),
                format!("new-{name}")
            );
            assert!(!target.join(format!(".{name}.eweadn-old")).exists());
            let mode = std::fs::metadata(target.join(name))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o755);
        }
    }

    #[test]
    fn rejects_checksum_mismatch() {
        let work = TempDir::new("eweadn-update-bad-checksum-test").unwrap();
        let archive = work.path().join("release.tar.gz");
        std::fs::write(&archive, b"not a real archive").unwrap();
        let checksum_file = work.path().join("SHA256SUMS");
        std::fs::write(
            &checksum_file,
            "0000000000000000000000000000000000000000000000000000000000000000  release.tar.gz\n",
        )
        .unwrap();
        let error = install_archive(
            &archive,
            &checksum_file,
            "release.tar.gz",
            Some(work.path()),
            "0.1.0",
            &Version::parse("0.2.0").unwrap(),
            None,
        )
        .unwrap_err();
        assert!(matches!(error, UpdateError::ChecksumMismatch { .. }));
    }
}
