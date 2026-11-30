//! Daemon core: shared state, API dispatch and lifecycle.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use eweadn_config::{ConfigStore, Profile, ProfileSummary, Settings, ThemeMode};
use eweadn_proto::{GameMode, LedEffect};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::instance::InstanceLock;
use crate::types::{
    ActivationResult, ApplyState, CreateProfileInput, DeviceKeysView, DeviceRuntime, LightingState,
    ProfilePatch, SettingsPatch,
};
use crate::VERSION;

/// How long an API call waits for the device event loop.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
/// Maximum number of IPC subscribers.
const MAX_SUBSCRIBERS: usize = 64;

/// Reply channel type used by device-loop commands.
pub type Reply<T> = Sender<Result<T, String>>;

/// Commands executed by the device event loop.
pub enum Command {
    /// Re-read device info + hardware state.
    RefreshDevice(Reply<DeviceRuntime>),
    /// Read the full key table from the device.
    DeviceKeys(Reply<DeviceKeysView>),
    /// Write a LED effect directly to the device.
    SetLed {
        /// Effect to write.
        led: LedEffect,
        /// Resulting hardware state.
        reply: Reply<crate::types::HardwareState>,
    },
    /// Enable or disable the LEDs through the external lighting override.
    SetLightingEnabled {
        /// `false` turns the LEDs off, `true` restores the active profile LED.
        enabled: bool,
        /// Resulting lighting state.
        reply: Reply<LightingState>,
    },
    /// Write a performance configuration directly to the device.
    SetGameMode {
        /// Configuration to write.
        mode: GameMode,
        /// Resulting hardware state.
        reply: Reply<crate::types::HardwareState>,
    },
    /// Restore firmware defaults.
    FactoryReset(Reply<crate::types::HardwareState>),
    /// Apply a stored profile to the keyboard and mark it active.
    ActivateProfile {
        /// Profile id.
        id: String,
        /// Activation result.
        reply: Reply<ActivationResult>,
    },
    /// Create a new profile.
    CreateProfile {
        /// Profile input.
        input: CreateProfileInput,
        /// The created profile.
        reply: Reply<Profile>,
    },
    /// Partially update a profile.
    UpdateProfile {
        /// Profile id.
        id: String,
        /// Fields to update.
        patch: ProfilePatch,
        /// The updated profile.
        reply: Reply<Profile>,
    },
    /// Delete a profile.
    DeleteProfile {
        /// Profile id.
        id: String,
        /// Completion signal.
        reply: Reply<()>,
    },
    /// Import a profile from JSON.
    ImportProfile {
        /// Serialized profile.
        json: String,
        /// The imported profile.
        reply: Reply<Profile>,
    },
    /// Update driver settings.
    UpdateSettings {
        /// Fields to update.
        patch: SettingsPatch,
        /// The updated settings.
        reply: Reply<Settings>,
    },
    /// Stop the daemon.
    Shutdown,
}

/// HTTP listener mode requested at startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMode {
    /// Do not start the HTTP API.
    Disabled,
    /// Follow `settings.http`.
    Auto,
    /// Bind to this loopback port (0 = ephemeral).
    Fixed(u16),
}

/// Options for [`start`].
#[derive(Debug, Clone)]
pub struct StartOptions {
    /// Use the firmware emulator.
    pub mock: bool,
    /// Unix socket path.
    pub socket_path: PathBuf,
    /// Configuration file path.
    pub config_path: PathBuf,
    /// HTTP mode.
    pub http: HttpMode,
}

/// Mutable runtime cache owned by the device loop.
#[derive(Debug, Default)]
pub struct Cache {
    /// Device runtime information.
    pub device: DeviceRuntime,
    /// Last apply state.
    pub apply: ApplyState,
}

struct Subscriber {
    id: u64,
    sender: SyncSender<String>,
}

/// Shared daemon state.
pub struct Daemon {
    /// Start instant, used for uptime.
    pub started: Instant,
    /// Daemon version.
    pub version: &'static str,
    /// Whether the firmware emulator is active.
    pub mock: bool,
    /// Unix socket path.
    pub socket_path: PathBuf,
    /// Configuration file path.
    pub config_path: PathBuf,
    /// Configuration store.
    pub config: RwLock<ConfigStore>,
    /// Runtime cache.
    pub cache: RwLock<Cache>,
    /// Command channel into the device loop.
    pub command_tx: Sender<Command>,
    /// Shutdown flag.
    pub shutdown: AtomicBool,
    /// HTTP listener address, when active.
    http_addr: RwLock<Option<SocketAddr>>,
    subscribers: Mutex<Vec<Subscriber>>,
    next_subscriber: AtomicU64,
}

impl Daemon {
    fn new(
        config: ConfigStore,
        config_path: PathBuf,
        socket_path: PathBuf,
        mock: bool,
        command_tx: Sender<Command>,
        initial_device: DeviceRuntime,
    ) -> Arc<Daemon> {
        Arc::new(Daemon {
            started: Instant::now(),
            version: VERSION,
            mock,
            socket_path,
            config_path,
            config: RwLock::new(config),
            cache: RwLock::new(Cache {
                device: initial_device,
                apply: ApplyState::default(),
            }),
            command_tx,
            shutdown: AtomicBool::new(false),
            http_addr: RwLock::new(None),
            subscribers: Mutex::new(Vec::new()),
            next_subscriber: AtomicU64::new(1),
        })
    }

    /// Uptime in seconds.
    pub fn uptime_s(&self) -> u64 {
        self.started.elapsed().as_secs()
    }

    /// HTTP API address, when bound.
    pub fn http_addr(&self) -> Option<SocketAddr> {
        *self.http_addr.read().expect("http addr lock poisoned")
    }

    fn set_http_addr(&self, address: SocketAddr) {
        *self.http_addr.write().expect("http addr lock poisoned") = Some(address);
    }

    /// Bearer token required by the HTTP API, if configured.
    pub fn auth_token(&self) -> String {
        self.config
            .read()
            .expect("config lock poisoned")
            .config()
            .settings
            .http
            .token
            .clone()
    }

    /// Active profile id.
    pub fn active_profile_id(&self) -> String {
        self.config
            .read()
            .expect("config lock poisoned")
            .config()
            .active_profile_id
            .clone()
    }

    /// Build a profile summary list.
    fn summaries(&self) -> Vec<ProfileSummary> {
        let config = self.config.read().expect("config lock poisoned");
        let active = &config.config().active_profile_id;
        config
            .config()
            .profiles
            .iter()
            .map(|profile| profile.summary(profile.id == *active))
            .collect()
    }

    /// Full status document (also used by the GUI backend).
    pub fn status_value(&self) -> Value {
        let cache = self.cache.read().expect("cache lock poisoned");
        let config = self.config.read().expect("config lock poisoned");
        let http_addr = self.http_addr();
        let profiles = self.summaries_locked(&config);
        let daemon = json!({
            "running": true,
            "version": self.version,
            "pid": std::process::id(),
            "uptime_s": self.uptime_s(),
            "socket_path": self.socket_path.display().to_string(),
            "config_path": self.config_path.display().to_string(),
            "http": {
                "enabled": http_addr.is_some(),
                "addr": http_addr.map(|addr| addr.to_string()),
                "configured_port": config.config().settings.http.port,
            },
            "mock": self.mock,
        });
        json!({
            "schema": 1,
            "daemon": daemon,
            "device": cache.device,
            "active_profile_id": config.config().active_profile_id,
            "profiles": profiles,
            "settings": config.config().settings,
            "apply": cache.apply,
        })
    }

    fn summaries_locked(&self, config: &ConfigStore) -> Vec<ProfileSummary> {
        let active = &config.config().active_profile_id;
        config
            .config()
            .profiles
            .iter()
            .map(|profile| profile.summary(profile.id == *active))
            .collect()
    }

    // -- event bus -----------------------------------------------------------

    /// Register a subscriber for pushed events.
    pub fn add_subscriber(&self, sender: SyncSender<String>) -> Option<u64> {
        let mut subscribers = self.subscribers.lock().expect("subscriber lock poisoned");
        if subscribers.len() >= MAX_SUBSCRIBERS {
            return None;
        }
        let id = self.next_subscriber.fetch_add(1, Ordering::Relaxed);
        subscribers.push(Subscriber { id, sender });
        Some(id)
    }

    /// Remove a subscriber.
    pub fn remove_subscriber(&self, id: u64) {
        let mut subscribers = self.subscribers.lock().expect("subscriber lock poisoned");
        subscribers.retain(|subscriber| subscriber.id != id);
    }

    /// Broadcast an event to all subscribers.  Slow subscribers are dropped
    /// instead of blocking the driver.
    pub fn broadcast(&self, event: &str, data: Value) {
        let line = format!(
            "{}\n",
            serde_json::to_string(&json!({ "event": event, "data": data }))
                .unwrap_or_else(|_| "{\"event\":\"error\"}".to_string())
        );
        let mut subscribers = self.subscribers.lock().expect("subscriber lock poisoned");
        subscribers.retain(
            |subscriber| match subscriber.sender.try_send(line.clone()) {
                Ok(()) => true,
                Err(mpsc::TrySendError::Full(_)) => {
                    tracing::warn!("subscriber {} is too slow, dropping it", subscriber.id);
                    false
                }
                Err(mpsc::TrySendError::Disconnected(_)) => false,
            },
        );
    }

    /// Push the current device state.
    pub fn broadcast_device(&self) {
        let device = self
            .cache
            .read()
            .expect("cache lock poisoned")
            .device
            .clone();
        self.broadcast("device", json!({ "device": device }));
    }

    /// Push the current apply state.
    pub fn broadcast_apply(&self) {
        let apply = self
            .cache
            .read()
            .expect("cache lock poisoned")
            .apply
            .clone();
        self.broadcast("apply", json!({ "apply": apply }));
    }

    /// Push the current profile list.
    pub fn broadcast_config(&self) {
        let config = self.config.read().expect("config lock poisoned");
        self.broadcast(
            "config",
            json!({
                "active_profile_id": config.config().active_profile_id,
                "profiles": self.summaries_locked(&config),
            }),
        );
    }

    /// Push the current settings.
    pub fn broadcast_settings(&self) {
        let settings = self
            .config
            .read()
            .expect("config lock poisoned")
            .config()
            .settings
            .clone();
        self.broadcast("settings", json!({ "settings": settings }));
    }

    /// Update the cached device state and notify subscribers when it changed.
    pub fn update_device(&self, update: impl FnOnce(&mut DeviceRuntime)) -> bool {
        let mut cache = self.cache.write().expect("cache lock poisoned");
        let before = cache.device.clone();
        update(&mut cache.device);
        let changed = cache.device != before;
        drop(cache);
        if changed {
            self.broadcast_device();
        }
        changed
    }

    /// Update the apply state and notify subscribers.
    pub fn update_apply(&self, update: impl FnOnce(&mut ApplyState)) {
        let mut cache = self.cache.write().expect("cache lock poisoned");
        update(&mut cache.apply);
        drop(cache);
        self.broadcast_apply();
    }

    // -- request helpers -----------------------------------------------------

    /// Send a command to the device loop and wait for its reply.
    pub fn request<T>(&self, build: impl FnOnce(Reply<T>) -> Command) -> Result<T, String> {
        let (tx, rx) = mpsc::channel();
        self.command_tx
            .send(build(tx))
            .map_err(|_| "驱动内部通道已关闭".to_string())?;
        match rx.recv_timeout(REQUEST_TIMEOUT) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => Err(error),
            Err(RecvTimeoutError::Timeout) => Err("等待键盘响应超时".to_string()),
            Err(RecvTimeoutError::Disconnected) => Err("驱动内部通道已断开".to_string()),
        }
    }

    // -- API dispatch --------------------------------------------------------

    /// Execute one API method.  Both the Unix socket server and the HTTP server
    /// use this function, so they expose exactly the same semantics.
    pub fn dispatch(&self, method: &str, params: Value) -> Result<Value, String> {
        match method {
            "hello" => Ok(json!({
                "name": "eweadnd",
                "version": self.version,
                "schema": 1,
                "pid": std::process::id(),
                "uptime_s": self.uptime_s(),
                "mock": self.mock,
                "socket_path": self.socket_path.display().to_string(),
                "config_path": self.config_path.display().to_string(),
                "http": {
                    "enabled": self.http_addr().is_some(),
                    "addr": self.http_addr().map(|addr| addr.to_string()),
                },
            })),
            "status" => Ok(self.status_value()),
            "profiles_list" => Ok(json!({ "profiles": self.summaries() })),
            "profile_get" => {
                let id = require_str(&params, "id")?;
                let config = self.config.read().expect("config lock poisoned");
                let profile = config
                    .config()
                    .profile(&id)
                    .ok_or_else(|| format!("配置方案不存在: {id}"))?;
                Ok(serde_json::to_value(profile).map_err(|error| error.to_string())?)
            }
            "profile_export" => {
                let id = require_str(&params, "id")?;
                let config = self.config.read().expect("config lock poisoned");
                let profile = config
                    .config()
                    .profile(&id)
                    .ok_or_else(|| format!("配置方案不存在: {id}"))?;
                let json =
                    serde_json::to_string_pretty(profile).map_err(|error| error.to_string())?;
                Ok(json!({ "json": json }))
            }
            "settings_get" => {
                let settings = self
                    .config
                    .read()
                    .expect("config lock poisoned")
                    .config()
                    .settings
                    .clone();
                Ok(serde_json::to_value(settings).map_err(|error| error.to_string())?)
            }
            "device_state" => {
                let device = self
                    .cache
                    .read()
                    .expect("cache lock poisoned")
                    .device
                    .clone();
                Ok(json!({ "device": device }))
            }
            "device_refresh" => {
                let device = self.request(Command::RefreshDevice)?;
                Ok(json!({ "device": device }))
            }
            "device_keys" => {
                let keys = self.request(Command::DeviceKeys)?;
                Ok(serde_json::to_value(keys).map_err(|error| error.to_string())?)
            }
            "device_set_led" => {
                let led: LedEffect = require_param(&params, "led")?;
                led.validate().map_err(|error| error.to_string())?;
                let hardware = self.request(|reply| Command::SetLed { led, reply })?;
                Ok(json!({ "hardware": hardware }))
            }
            "lighting_set_enabled" => {
                let enabled: bool = require_param(&params, "enabled")?;
                let state = self.request(|reply| Command::SetLightingEnabled { enabled, reply })?;
                Ok(serde_json::to_value(state).map_err(|error| error.to_string())?)
            }
            "lighting_state" => {
                let cache = self.cache.read().expect("cache lock poisoned");
                let config = self.config.read().expect("config lock poisoned");
                let profile_led = config
                    .config()
                    .active_profile()
                    .map(|profile| profile.led.clone());
                let hardware = cache.device.hardware.clone();
                Ok(json!({
                    "lighting_disabled": cache.device.lighting_disabled,
                    "led": hardware.as_ref().map(|state| state.led.clone()),
                    "profile_led": profile_led,
                    "hardware": hardware,
                }))
            }
            "device_set_game_mode" => {
                let mode: GameMode = require_param(&params, "game_mode")?;
                mode.validate().map_err(|error| error.to_string())?;
                let hardware = self.request(|reply| Command::SetGameMode { mode, reply })?;
                Ok(json!({ "hardware": hardware }))
            }
            "device_factory_reset" => {
                if !params
                    .get("confirm")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    return Err("恢复出厂设置需要 confirm=true".to_string());
                }
                let hardware = self.request(Command::FactoryReset)?;
                Ok(json!({ "hardware": hardware }))
            }
            "profile_create" => {
                let input: CreateProfileInput = optional_params(&params)?;
                let profile = self.request(|reply| Command::CreateProfile { input, reply })?;
                Ok(serde_json::to_value(profile).map_err(|error| error.to_string())?)
            }
            "profile_update" => {
                let id = require_str(&params, "id")?;
                let patch: ProfilePatch = require_param(&params, "patch")?;
                let profile = self.request(|reply| Command::UpdateProfile { id, patch, reply })?;
                Ok(serde_json::to_value(profile).map_err(|error| error.to_string())?)
            }
            "profile_delete" => {
                let id = require_str(&params, "id")?;
                self.request(|reply| Command::DeleteProfile { id, reply })?;
                Ok(json!({ "ok": true }))
            }
            "profile_import" => {
                let json = require_str(&params, "json")?;
                let profile = self.request(|reply| Command::ImportProfile { json, reply })?;
                Ok(serde_json::to_value(profile).map_err(|error| error.to_string())?)
            }
            "profile_activate" => {
                let id = require_str(&params, "id")?;
                let result = self.request(|reply| Command::ActivateProfile { id, reply })?;
                Ok(serde_json::to_value(result).map_err(|error| error.to_string())?)
            }
            "settings_update" => {
                let patch: SettingsPatch = require_param(&params, "patch")?;
                let settings = self.request(|reply| Command::UpdateSettings { patch, reply })?;
                Ok(serde_json::to_value(settings).map_err(|error| error.to_string())?)
            }
            "daemon_shutdown" => {
                self.shutdown.store(true, Ordering::SeqCst);
                let _ = self.command_tx.send(Command::Shutdown);
                Ok(json!({ "ok": true, "message": "守护进程正在退出" }))
            }
            "theme_effective" => Ok(json!({ "theme": self.theme_hint() })),
            other => Err(format!("未知命令: {other}")),
        }
    }

    /// Best-effort theme hint derived from the environment (the GUI backend
    /// does the authoritative portal based detection).
    pub fn theme_hint(&self) -> &'static str {
        let override_theme = self
            .config
            .read()
            .expect("config lock poisoned")
            .config()
            .settings
            .theme;
        match override_theme {
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
            ThemeMode::Auto => {
                if std::env::var("GTK_THEME")
                    .map(|theme| theme.to_lowercase().contains("dark"))
                    .unwrap_or(false)
                {
                    "dark"
                } else {
                    "auto"
                }
            }
        }
    }
}

fn require_str(params: &Value, key: &str) -> Result<String, String> {
    params
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("缺少参数 `{key}`"))
}

fn require_param<T: DeserializeOwned>(params: &Value, key: &str) -> Result<T, String> {
    let value = params.get(key).ok_or_else(|| format!("缺少参数 `{key}`"))?;
    serde_json::from_value(value.clone()).map_err(|error| format!("参数 `{key}` 无效: {error}"))
}

fn optional_params<T: DeserializeOwned + Default>(params: &Value) -> Result<T, String> {
    if params.is_null() {
        return Ok(T::default());
    }
    serde_json::from_value(params.clone()).map_err(|error| format!("参数无效: {error}"))
}

/// A running daemon instance.
pub struct DaemonHandle {
    /// Shared daemon state (useful for tests).
    pub daemon: Arc<Daemon>,
    /// Unix socket path.
    pub socket_path: PathBuf,
    /// HTTP listener address, when active.
    pub http_addr: Option<SocketAddr>,
    /// Configuration file path.
    pub config_path: PathBuf,
    /// Single-instance lock; released when the handle is dropped.
    _instance_lock: InstanceLock,
    runtime: Option<std::thread::JoinHandle<()>>,
    ipc: Option<std::thread::JoinHandle<()>>,
    http: Option<std::thread::JoinHandle<()>>,
}

impl DaemonHandle {
    /// Ask the daemon to stop and wait for its threads.
    pub fn shutdown(mut self) {
        self.daemon.shutdown.store(true, Ordering::SeqCst);
        let _ = self.daemon.command_tx.send(Command::Shutdown);
        // Keep the receiver alive until the runtime thread is joined.
        if let Some(handle) = self.runtime.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.ipc.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.http.take() {
            let _ = handle.join();
        }
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

/// Start a daemon instance.
pub fn start(options: StartOptions) -> Result<DaemonHandle, Box<dyn std::error::Error>> {
    // Refuse to start a second instance early: two daemons on the same socket
    // would otherwise race for /dev/hidrawN and the loser would report a
    // confusing "device busy" error.
    let instance_lock = InstanceLock::acquire(&options.socket_path)
        .map_err(|message| std::io::Error::new(std::io::ErrorKind::AddrInUse, message))?;
    let mut store = ConfigStore::load(&options.config_path)?;
    if store.needs_save() {
        store.save()?;
    }
    for repair in store.repairs() {
        tracing::info!("配置修复: {repair}");
    }

    // Bind every listener before spawning threads so a startup failure cannot
    // leave half-initialized threads behind.
    let ipc_listener = crate::ipc::bind(&options.socket_path).map_err(|error| {
        format!(
            "无法绑定控制 socket {}: {error}（是否已有 eweadnd 在运行？）",
            options.socket_path.display()
        )
    })?;

    let http_port = match options.http {
        HttpMode::Disabled => None,
        HttpMode::Auto => {
            let settings = &store.config().settings.http;
            settings.enabled.then_some(settings.port)
        }
        HttpMode::Fixed(port) => Some(port),
    };
    let http_listener = match http_port {
        Some(port) => match crate::http::bind((std::net::Ipv4Addr::LOCALHOST, port).into()) {
            Ok(listener) => Some(listener),
            Err(error) if matches!(options.http, HttpMode::Auto) => {
                tracing::warn!(
                    "HTTP API 无法绑定 127.0.0.1:{port}: {error}（守护进程继续运行，可在设置中更换端口）"
                );
                None
            }
            Err(error) => return Err(format!("无法绑定 HTTP API 127.0.0.1:{port}: {error}").into()),
        },
        None => None,
    };
    let http_addr = http_listener
        .as_ref()
        .map(std::net::TcpListener::local_addr)
        .transpose()?;

    let initial_device = if options.mock {
        DeviceRuntime {
            state: crate::types::DeviceState::Connecting,
            detail: "正在连接模拟键盘…".to_string(),
            ..DeviceRuntime::default()
        }
    } else {
        DeviceRuntime::disconnected("正在检测键盘…")
    };
    let (command_tx, command_rx) = mpsc::channel();
    let daemon = Daemon::new(
        store,
        options.config_path.clone(),
        options.socket_path.clone(),
        options.mock,
        command_tx,
        initial_device,
    );
    if let Some(address) = http_addr {
        daemon.set_http_addr(address);
    }

    let ipc = {
        let daemon = Arc::clone(&daemon);
        std::thread::Builder::new()
            .name("eweadnd-ipc".to_string())
            .spawn(move || crate::ipc::serve(ipc_listener, daemon))?
    };
    let http = match http_listener {
        Some(listener) => {
            let daemon = Arc::clone(&daemon);
            Some(
                std::thread::Builder::new()
                    .name("eweadnd-http".to_string())
                    .spawn(move || crate::http::serve(listener, daemon))?,
            )
        }
        None => None,
    };
    let runtime = {
        let daemon = Arc::clone(&daemon);
        std::thread::Builder::new()
            .name("eweadnd-device".to_string())
            .spawn(move || crate::runtime::run(daemon, command_rx))?
    };

    tracing::info!(
        socket = %daemon.socket_path.display(),
        http = ?http_addr,
        mock = daemon.mock,
        "eweadnd 已启动"
    );
    crate::sys::sd_notify("READY=1");
    crate::sys::sd_status("等待键盘连接");

    Ok(DaemonHandle {
        daemon,
        socket_path: options.socket_path,
        http_addr,
        config_path: options.config_path,
        _instance_lock: instance_lock,
        runtime: Some(runtime),
        ipc: Some(ipc),
        http,
    })
}

/// Create the parent directory of the control socket with 0700 permissions.
pub fn prepare_socket_path(path: &std::path::Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    Ok(())
}
