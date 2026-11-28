//! Atomic JSON persistence for [`Config`].

use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::model::{Config, ConfigError};

/// Loaded configuration plus its on-disk location.
#[derive(Debug)]
pub struct ConfigStore {
    path: PathBuf,
    config: Config,
    repairs: Vec<String>,
    needs_save: bool,
}

impl ConfigStore {
    /// Load the configuration from an explicit path.
    ///
    /// Missing files yield the starter configuration (marked as needing a
    /// save).  Invalid files are repaired when possible; if the main file is
    /// unreadable the `.bak` copy is tried before giving up.
    pub fn load(path: impl Into<PathBuf>) -> Result<ConfigStore, ConfigError> {
        let path = path.into();
        let mut repairs = Vec::new();
        let mut needs_save = false;

        let mut config = if path.exists() {
            match load_file(&path) {
                Ok(config) => config,
                Err(primary_error) => {
                    let backup = backup_path(&path);
                    match load_file(&backup) {
                        Ok(config) => {
                            repairs.push(format!(
                                "主配置损坏（{primary_error}），已从备份 {} 恢复",
                                backup.display()
                            ));
                            needs_save = true;
                            config
                        }
                        Err(_) => return Err(ConfigError::Corrupt(path)),
                    }
                }
            }
        } else {
            repairs.push("首次运行，已生成初始配置".to_string());
            needs_save = true;
            Config::starter()
        };

        repairs.extend(config.repair());
        config.validate()?;
        if !repairs.is_empty() {
            needs_save = true;
        }

        Ok(ConfigStore {
            path,
            config,
            repairs,
            needs_save,
        })
    }

    /// Load from the default XDG location.
    pub fn load_default() -> Result<ConfigStore, ConfigError> {
        ConfigStore::load(crate::paths::config_path())
    }

    /// Path of the configuration file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Read the configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Mutate the configuration.  Call [`ConfigStore::save`] afterwards.
    pub fn config_mut(&mut self) -> &mut Config {
        self.needs_save = true;
        &mut self.config
    }

    /// Human readable list of repairs applied while loading.
    pub fn repairs(&self) -> &[String] {
        &self.repairs
    }

    /// Whether the configuration should be written back to disk.
    pub fn needs_save(&self) -> bool {
        self.needs_save
    }

    /// Atomically write the configuration to disk.
    pub fn save(&mut self) -> Result<(), ConfigError> {
        self.config.validate()?;
        let directory = self.path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(directory).map_err(|source| ConfigError::Io {
            path: directory.to_path_buf(),
            source,
        })?;
        let _ = std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700));

        // Keep the previous good file around for crash recovery.
        if self.path.exists() {
            let backup = backup_path(&self.path);
            let _ = std::fs::copy(&self.path, backup);
        }

        let tmp = temporary_path(&self.path);
        let json = serde_json::to_vec_pretty(&self.config)?;
        let write_result = (|| -> std::io::Result<()> {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)?;
            file.write_all(&json)?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            std::fs::rename(&tmp, &self.path)?;
            // fsync the directory so the rename is durable.
            if let Ok(directory_file) = std::fs::File::open(directory) {
                let _ = directory_file.sync_all();
            }
            Ok(())
        })();
        write_result.map_err(|source| ConfigError::Io {
            path: self.path.clone(),
            source,
        })?;
        self.needs_save = false;
        Ok(())
    }
}

/// Path of the backup file next to `path`.
pub fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bak");
    path.with_file_name(name)
}

fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

fn load_file(path: &Path) -> Result<Config, ConfigError> {
    let bytes = std::fs::read(path).map_err(|source| ConfigError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let config: Config = serde_json::from_slice(&bytes)?;
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Profile, ThemeMode};

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> TempDir {
            let path = std::env::temp_dir().join(format!(
                "eweadn-config-test-{}-{}",
                std::process::id(),
                label
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            TempDir { path }
        }

        fn file(&self) -> PathBuf {
            self.path.join("eweadn").join("config.json")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn missing_file_creates_starter_config() {
        let dir = TempDir::new("missing");
        let store = ConfigStore::load(dir.file()).unwrap();
        assert_eq!(store.config().profiles.len(), 3);
        assert!(store.needs_save());
        assert!(!store.repairs().is_empty());
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = TempDir::new("roundtrip");
        let mut store = ConfigStore::load(dir.file()).unwrap();
        store.config_mut().profiles[0].name = "我的方案".to_string();
        store.config_mut().settings.theme = ThemeMode::Dark;
        let new_profile = Profile::new("副方案", "测试", "#00FF88");
        let id = new_profile.id.clone();
        store.config_mut().add_profile(new_profile).unwrap();
        store.save().unwrap();
        assert!(!store.needs_save());

        let reloaded = ConfigStore::load(dir.file()).unwrap();
        assert_eq!(reloaded.config().profiles.len(), 4);
        assert_eq!(reloaded.config().profiles[0].name, "我的方案");
        assert_eq!(reloaded.config().settings.theme, ThemeMode::Dark);
        assert!(reloaded.config().profile(&id).is_some());
        let mode = std::fs::metadata(dir.file()).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn backup_recovers_corrupt_file() {
        let dir = TempDir::new("recover");
        let mut store = ConfigStore::load(dir.file()).unwrap();
        store.config_mut().profiles[0].name = "备份里的方案".to_string();
        store.save().unwrap();
        // Second save creates the .bak of the previous content.
        store.config_mut().profiles[0].name = "最新方案".to_string();
        store.save().unwrap();
        std::fs::write(dir.file(), b"{not json").unwrap();

        let recovered = ConfigStore::load(dir.file()).unwrap();
        assert!(recovered.repairs().iter().any(|fix| fix.contains("备份")));
        assert_eq!(recovered.config().profiles[0].name, "备份里的方案");
        assert!(recovered.needs_save());
    }

    #[test]
    fn corrupt_file_without_backup_errors() {
        let dir = TempDir::new("corrupt");
        std::fs::create_dir_all(dir.file().parent().unwrap()).unwrap();
        std::fs::write(dir.file(), b"garbage").unwrap();
        assert!(matches!(
            ConfigStore::load(dir.file()),
            Err(ConfigError::Corrupt(_))
        ));
    }

    #[test]
    fn repair_fixes_missing_active_profile() {
        let dir = TempDir::new("repair");
        let mut store = ConfigStore::load(dir.file()).unwrap();
        // Write intentionally invalid JSON directly: save() validates first.
        store.config_mut().active_profile_id = "p_missing".to_string();
        std::fs::create_dir_all(dir.file().parent().unwrap()).unwrap();
        std::fs::write(
            dir.file(),
            serde_json::to_vec_pretty(store.config()).unwrap(),
        )
        .unwrap();
        let reloaded = ConfigStore::load(dir.file()).unwrap();
        assert!(reloaded
            .repairs()
            .iter()
            .any(|fix| fix.contains("当前方案不存在")));
        assert!(reloaded.config().active_profile().is_some());
    }

    #[test]
    fn backup_path_suffix() {
        assert_eq!(
            backup_path(Path::new("/tmp/x/config.json")),
            PathBuf::from("/tmp/x/config.json.bak")
        );
    }
}
