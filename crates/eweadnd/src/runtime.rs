//! Single-threaded device event loop: owns the HID session and serializes all
//! configuration mutations.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eweadn_config::{Profile, Settings};
use eweadn_hid::{HidBackend, HidError, Session};
use eweadn_proto::{ops, GameMode, KeyTable, LedEffect, Response};
use serde_json::json;

use crate::daemon::{Command, Daemon};
use crate::key_filter::DisabledKeyFilter;
use crate::types::{
    ActivationResult, ApplyPhase, CreateProfileInput, DeviceRuntime, DeviceState, HardwareState,
    LightingState, ProfilePatch, SettingsPatch,
};

/// How often the loop wakes up while connected.
const POLL_INTERVAL: Duration = Duration::from_millis(100);
/// Delay between connection attempts.
const RECONNECT_INTERVAL: Duration = Duration::from_millis(1000);
/// Battery / status polling interval.
const DEVICE_INFO_POLL: Duration = Duration::from_secs(10);
/// Per-report response timeout.
const SESSION_TIMEOUT: Duration = Duration::from_millis(500);
/// Retries per report fragment.
const SESSION_RETRIES: u32 = 1;
/// Give up applying a profile after this long.
const APPLY_BUDGET: Duration = Duration::from_secs(12);

/// Cached content of the last successful apply, used to skip redundant writes.
struct AppliedCache {
    profile_id: String,
    table: KeyTable,
    led: LedEffect,
    mode: GameMode,
    macros: Vec<eweadn_proto::Macro>,
}

enum ApplyError {
    Hid(HidError),
    Config(String),
}

struct Runtime {
    daemon: Arc<Daemon>,
    rx: Receiver<Command>,
    session: Option<Session<Box<dyn HidBackend>>>,
    applied: Option<AppliedCache>,
    last_applied_had_macros: bool,
    last_info_poll: Instant,
    last_connect_attempt: Option<Instant>,
    key_filter: DisabledKeyFilter,
}

/// Entry point for the device loop thread.
pub fn run(daemon: Arc<Daemon>, rx: Receiver<Command>) {
    let key_filter = DisabledKeyFilter::new(!daemon.mock);
    let mut runtime = Runtime {
        daemon,
        rx,
        session: None,
        applied: None,
        // Unknown at startup: firmware may still hold macros from a previous
        // driver run, so the first apply should clear them when needed.
        last_applied_had_macros: true,
        last_info_poll: Instant::now(),
        last_connect_attempt: None,
        key_filter,
    };
    runtime.event_loop();
}

impl Runtime {
    fn event_loop(&mut self) {
        self.daemon.broadcast_device();
        loop {
            if self.shutdown_requested() {
                break;
            }
            if self.session.is_none() {
                self.try_connect();
            }
            if self.session.is_none() {
                match self.rx.recv_timeout(RECONNECT_INTERVAL) {
                    Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                    Ok(command) => {
                        if !self.handle_command_offline(command) {
                            break;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                }
                continue;
            }

            match self.rx.recv_timeout(POLL_INTERVAL) {
                Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(command) => {
                    if !self.handle_command(command) {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if self.shutdown_requested() {
                break;
            }
            if self.session.is_some() {
                self.poll_notifications();
            }
            if self.session.is_some() && self.last_info_poll.elapsed() >= DEVICE_INFO_POLL {
                self.poll_device_info();
            }
        }
        self.drop_session();
        self.daemon.broadcast("shutdown", json!({}));
    }

    fn shutdown_requested(&self) -> bool {
        self.daemon
            .shutdown
            .load(std::sync::atomic::Ordering::SeqCst)
            || crate::sys::shutdown_requested()
    }

    // -- connection ----------------------------------------------------------

    fn try_connect(&mut self) {
        if let Some(last) = self.last_connect_attempt {
            if last.elapsed() < RECONNECT_INTERVAL {
                return;
            }
        }
        self.last_connect_attempt = Some(Instant::now());

        let opened = match crate::device::open_device(self.daemon.mock) {
            Ok(opened) => opened,
            Err(error) => {
                let disconnected = matches!(
                    error,
                    HidError::NotFound
                        | HidError::NodeMissing { .. }
                        | HidError::PermissionDenied { .. }
                );
                let mut detail = match error.hint() {
                    Some(hint) => format!("{error}；{hint}"),
                    None => error.to_string(),
                };
                if matches!(error, HidError::Busy { .. }) {
                    // Another process holds the device flock.  Name the holder
                    // instead of leaving the user with a generic error.
                    let holders = crate::device::find_hidraw_holders(Some(std::process::id()));
                    if !holders.is_empty() {
                        detail.push_str("；占用设备的进程: ");
                        detail.push_str(&crate::device::describe_hidraw_holders(&holders));
                    }
                    let daemons = crate::device::find_daemon_processes(Some(std::process::id()));
                    if !daemons.is_empty() {
                        detail.push_str("；其它 eweadnd 进程: ");
                        detail.push_str(
                            &daemons
                                .iter()
                                .map(|(pid, name)| format!("{pid}({name})"))
                                .collect::<Vec<_>>()
                                .join(", "),
                        );
                    }
                    detail.push_str("；可运行 `eweadn daemon clean` 清理残留实例");
                }
                let detail_for_state = detail.clone();
                let changed = self.daemon.update_device(move |device| {
                    device.state = if disconnected {
                        DeviceState::Disconnected
                    } else {
                        DeviceState::Error
                    };
                    device.detail = crate::device::short_detail(detail_for_state.clone());
                    device.last_error = Some(detail_for_state);
                    device.info = None;
                    device.hardware = None;
                });
                if changed {
                    tracing::warn!(detail = %detail, "无法打开键盘设备");
                }
                return;
            }
        };

        let node = crate::device::node_label(&opened);
        let transport = crate::device::transport_label(&opened);
        let (vendor_id, product_id) = crate::device::usb_ids(&opened);
        self.daemon.update_device(|device| {
            device.state = DeviceState::Connecting;
            device.detail = "正在读取键盘信息…".to_string();
            device.node = node;
            device.transport = transport;
            device.vendor_id = vendor_id;
            device.product_id = product_id;
            device.last_error = None;
        });

        let mut session =
            Session::new(opened.backend).with_options(SESSION_TIMEOUT, SESSION_RETRIES);
        let info = match session.device_info() {
            Ok(info) => info,
            Err(error) => {
                self.daemon.update_device(|device| {
                    device.state = DeviceState::Error;
                    device.detail =
                        crate::device::short_detail(format!("读取设备信息失败: {error}"));
                    device.last_error = Some(error.to_string());
                });
                return;
            }
        };
        if (product_id == Some(eweadn_proto::PID_DONGLE_24G) || info.work_mode == 2)
            && info.product != 5
        {
            if info.product == 0 {
                self.daemon.update_device(|device| {
                    device.state = DeviceState::Disconnected;
                    device.detail = "2.4G 接收器已就绪，等待键盘唤醒连接".to_string();
                    device.info = None;
                    device.hardware = None;
                    device.last_error = None;
                });
            } else {
                let message = format!(
                    "检测到不兼容的 2.4G 键盘型号（product={}，经典 X87 期望 5），已拒绝写入",
                    info.product
                );
                self.daemon.update_device(|device| {
                    device.state = DeviceState::Error;
                    device.detail = crate::device::short_detail(message.clone());
                    device.info = Some(info);
                    device.hardware = None;
                    device.last_error = Some(message);
                });
            }
            return;
        }
        if !info.firmware_healthy() {
            let message = "键盘固件状态异常（firmware_status != 0），已拒绝自动写入".to_string();
            self.daemon.update_device(|device| {
                device.state = DeviceState::Error;
                device.detail = message.clone();
                device.info = Some(info);
                device.hardware = None;
                device.last_error = Some(message);
            });
            return;
        }
        let hardware = match crate::device::read_hardware(&mut session) {
            Ok(hardware) => hardware,
            Err(error) => {
                self.daemon.update_device(|device| {
                    device.state = DeviceState::Error;
                    device.detail =
                        crate::device::short_detail(format!("读取键盘配置失败: {error}"));
                    device.last_error = Some(error.to_string());
                });
                return;
            }
        };

        self.session = Some(session);
        self.applied = None;
        self.last_info_poll = Instant::now();
        self.daemon.update_device(|device| {
            device.state = DeviceState::Ready;
            device.detail = "已连接".to_string();
            device.info = Some(info.clone());
            device.hardware = Some(hardware);
            device.last_error = None;
            device.last_seen_at_ms = eweadn_config::now_ms();
        });
        tracing::info!(
            node = ?self.daemon.cache.read().expect("cache lock").device.node,
            model = %info.model,
            firmware = %info.firmware_version,
            "键盘已连接"
        );
        crate::sys::sd_status("键盘已连接");
        self.apply_on_connect();
    }

    fn apply_on_connect(&mut self) {
        let (enabled, profile) = {
            let config = self.daemon.config.read().expect("config lock poisoned");
            let enabled = config.config().settings.apply_on_connect;
            let profile = config.config().active_profile().cloned();
            (enabled, profile)
        };
        let override_off = self
            .daemon
            .cache
            .read()
            .expect("cache lock")
            .device
            .lighting_disabled;
        if !enabled {
            self.key_filter.set_disabled_usages(&[]);
            if override_off {
                // External lighting override still applies even when automatic
                // profile application is disabled.
                let _ = self.set_lighting_enabled(false);
            }
            self.daemon.update_apply(|apply| {
                apply.state = ApplyPhase::Idle;
                apply.profile_id = Some(self.daemon.active_profile_id());
                apply.step = None;
                apply.progress = 0.0;
                apply.error = None;
            });
            return;
        }
        let Some(profile) = profile else {
            if override_off {
                let _ = self.set_lighting_enabled(false);
            }
            return;
        };
        tracing::info!(profile = %profile.name, "连接后应用当前配置方案");
        if let Err(error) = self.apply_profile(&profile) {
            tracing::warn!("连接后应用配置失败: {error}");
        }
    }

    fn drop_session(&mut self) {
        self.session = None;
        self.applied = None;
        self.key_filter.set_disabled_usages(&[]);
        // Keep `last_applied_had_macros`: the firmware macro table survives a
        // USB reconnect, so the next apply must still know whether to clear it.
    }

    fn mark_disconnected(&mut self, detail: impl Into<String>) {
        let detail = detail.into();
        self.drop_session();
        self.daemon.update_device(|device| {
            device.state = DeviceState::Disconnected;
            device.detail = crate::device::short_detail(detail.clone());
            device.last_error = Some(detail.clone());
            device.hardware = None;
            device.info = None;
        });
        crate::sys::sd_status("等待键盘连接");
        tracing::warn!("{detail}");
    }

    fn handle_device_error(&mut self, error: HidError, operation: &str) {
        if error.is_disconnect() {
            self.mark_disconnected(format!("{operation}失败: 设备已断开"));
        } else {
            tracing::warn!("{operation}失败: {error}");
            self.daemon.update_device(|device| {
                device.last_error = Some(format!("{operation}: {error}"));
                device.detail = crate::device::short_detail(format!("{operation}: {error}"));
            });
        }
    }

    // -- idle polling --------------------------------------------------------

    fn poll_notifications(&mut self) {
        let mut events = Vec::new();
        let mut disconnect = None;
        if let Some(session) = self.session.as_mut() {
            for _ in 0..16 {
                match session.backend_mut().read_report(Duration::from_millis(0)) {
                    Ok(None) => break,
                    Ok(Some(raw)) => {
                        if let Ok(response) = Response::parse(&raw) {
                            if response.is_notification() {
                                events.push(response);
                            }
                        }
                    }
                    Err(error) => {
                        if error.is_disconnect() {
                            disconnect = Some(error);
                        }
                        break;
                    }
                }
            }
        }
        for event in events {
            self.handle_notification(event);
        }
        if let Some(error) = disconnect {
            self.handle_device_error(error, "读取设备通知");
        }
    }

    fn handle_notification(&mut self, response: Response) {
        tracing::debug!(
            cmd = format!("{:02X}", response.cmd),
            sub = format!("{:02X}", response.len_or_type),
            "设备通知"
        );
        match (response.cmd, response.len_or_type) {
            (0xFC, 0x04) => self.mark_disconnected("2.4G 无线连接已断开"),
            (0xFC, 0x05) => {
                self.applied = None;
                self.daemon.update_apply(|apply| {
                    apply.state = ApplyPhase::Idle;
                    apply.step = None;
                    apply.progress = 0.0;
                });
            }
            (0xFC, 0x06) => {
                self.daemon.update_device(|device| {
                    device.detail = "键盘已休眠，唤醒后将继续工作".to_string();
                });
            }
            _ => {}
        }
    }

    fn poll_device_info(&mut self) {
        self.last_info_poll = Instant::now();
        let info = match self.session.as_mut() {
            Some(session) => session.device_info(),
            None => return,
        };
        match info {
            Ok(info) => {
                self.daemon.update_device(|device| {
                    device.info = Some(info);
                    device.last_seen_at_ms = eweadn_config::now_ms();
                    if device.state == DeviceState::Ready {
                        device.detail = "已连接".to_string();
                    }
                });
            }
            Err(error) => self.handle_device_error(error, "轮询设备状态"),
        }
    }

    // -- command handling ----------------------------------------------------

    fn handle_command_offline(&mut self, command: Command) -> bool {
        match command {
            Command::Shutdown => false,
            Command::RefreshDevice(reply) => {
                let device = self.daemon.cache.read().expect("cache lock").device.clone();
                let _ = reply.send(Ok(device));
                true
            }
            Command::DeviceKeys(reply) => {
                let _ = reply.send(Err("键盘未连接".to_string()));
                true
            }
            Command::SetLed { reply, .. } => {
                let _ = reply.send(Err("键盘未连接".to_string()));
                true
            }
            Command::SetLightingEnabled { enabled, reply } => {
                let _ = reply.send(self.set_lighting_enabled(enabled));
                true
            }
            Command::SetGameMode { reply, .. } => {
                let _ = reply.send(Err("键盘未连接".to_string()));
                true
            }
            Command::FactoryReset(reply) => {
                let _ = reply.send(Err("键盘未连接".to_string()));
                true
            }
            Command::ActivateProfile { id, reply } => {
                let result = self.activate_profile_offline(id);
                let _ = reply.send(result);
                true
            }
            Command::CreateProfile { input, reply } => {
                let _ = reply.send(self.create_profile(input));
                true
            }
            Command::UpdateProfile { id, patch, reply } => {
                let _ = reply.send(self.update_profile(&id, patch));
                true
            }
            Command::DeleteProfile { id, reply } => {
                let _ = reply.send(self.delete_profile(&id));
                true
            }
            Command::ImportProfile { json, reply } => {
                let _ = reply.send(self.import_profile(&json));
                true
            }
            Command::UpdateSettings { patch, reply } => {
                let _ = reply.send(self.update_settings(patch));
                true
            }
        }
    }

    fn handle_command(&mut self, command: Command) -> bool {
        match command {
            Command::Shutdown => false,
            Command::RefreshDevice(reply) => {
                let _ = reply.send(self.refresh_device());
                true
            }
            Command::DeviceKeys(reply) => {
                let result = self.read_device_keys();
                let _ = reply.send(result);
                true
            }
            Command::SetLed { led, reply } => {
                let result = self.set_led(&led);
                let _ = reply.send(result);
                true
            }
            Command::SetLightingEnabled { enabled, reply } => {
                let result = self.set_lighting_enabled(enabled);
                let _ = reply.send(result);
                true
            }
            Command::SetGameMode { mode, reply } => {
                let result = self.set_game_mode(mode);
                let _ = reply.send(result);
                true
            }
            Command::FactoryReset(reply) => {
                let result = self.factory_reset();
                let _ = reply.send(result);
                true
            }
            Command::ActivateProfile { id, reply } => {
                let result = self.activate_profile(&id);
                let _ = reply.send(result);
                true
            }
            Command::CreateProfile { input, reply } => {
                let _ = reply.send(self.create_profile(input));
                true
            }
            Command::UpdateProfile { id, patch, reply } => {
                let _ = reply.send(self.update_profile(&id, patch));
                true
            }
            Command::DeleteProfile { id, reply } => {
                let _ = reply.send(self.delete_profile(&id));
                true
            }
            Command::ImportProfile { json, reply } => {
                let _ = reply.send(self.import_profile(&json));
                true
            }
            Command::UpdateSettings { patch, reply } => {
                let _ = reply.send(self.update_settings(patch));
                true
            }
        }
    }

    // -- device operations ---------------------------------------------------

    fn refresh_device(&mut self) -> Result<DeviceRuntime, String> {
        if self.session.is_none() {
            return Ok(self.daemon.cache.read().expect("cache lock").device.clone());
        }
        let mut session = self.session.take().expect("session checked above");
        let result = (|| -> Result<(eweadn_proto::DeviceInfo, HardwareState), HidError> {
            let info = session.device_info()?;
            let hardware = crate::device::read_hardware(&mut session)?;
            Ok((info, hardware))
        })();
        match result {
            Ok((info, hardware)) => {
                self.session = Some(session);
                self.last_info_poll = Instant::now();
                self.daemon.update_device(|device| {
                    device.state = DeviceState::Ready;
                    device.detail = "已连接".to_string();
                    device.info = Some(info);
                    device.hardware = Some(hardware);
                    device.last_error = None;
                    device.last_seen_at_ms = eweadn_config::now_ms();
                });
                Ok(self.daemon.cache.read().expect("cache lock").device.clone())
            }
            Err(error) => {
                let disconnect = error.is_disconnect();
                if !disconnect {
                    self.session = Some(session);
                }
                let message = error.to_string();
                self.handle_device_error(error, "刷新设备状态");
                Err(message)
            }
        }
    }

    fn read_device_keys(&mut self) -> Result<crate::types::DeviceKeysView, String> {
        let mut session = match self.session.take() {
            Some(session) => session,
            None => return Err("键盘未连接".to_string()),
        };
        let result = session.key_table();
        self.session = Some(session);
        match result {
            Ok(table) => Ok(crate::device::keys_view(&table)),
            Err(error) => {
                let message = error.to_string();
                self.handle_device_error(error, "读取按键表");
                Err(message)
            }
        }
    }

    fn set_led(&mut self, led: &LedEffect) -> Result<HardwareState, String> {
        let outcome = {
            let session = match self.session.as_mut() {
                Some(session) => session,
                None => return Err("键盘未连接".to_string()),
            };
            session.write_plan(&ops::write_led_effect(led), "SET_LED_EFFECT")
        };
        match outcome {
            Ok(_) => {
                // The hardware no longer matches the cached profile apply state.
                self.applied = None;
                let mut hardware = self
                    .daemon
                    .cache
                    .read()
                    .expect("cache lock")
                    .device
                    .hardware
                    .clone()
                    .ok_or_else(|| "设备状态未知".to_string())?;
                hardware.led = led.clone();
                self.daemon.update_device(|device| {
                    device.hardware = Some(hardware.clone());
                    device.lighting_disabled = false;
                    device.last_seen_at_ms = eweadn_config::now_ms();
                });
                Ok(hardware)
            }
            Err(error) => {
                let message = error.to_string();
                self.handle_device_error(error, "设置灯效");
                Err(message)
            }
        }
    }

    fn is_wireless_24g(&self) -> bool {
        self.daemon
            .cache
            .read()
            .expect("cache lock")
            .device
            .info
            .as_ref()
            .is_some_and(|info| info.work_mode == 2)
    }

    fn set_game_mode(&mut self, mode: GameMode) -> Result<HardwareState, String> {
        mode.validate().map_err(|error| error.to_string())?;
        let wireless_24g = self.is_wireless_24g();
        enum SetModeOutcome {
            Done {
                hardware: GameMode,
                reenumerated: bool,
            },
            Hid(HidError),
            Invalid(String),
        }
        let outcome = {
            let session = match self.session.as_mut() {
                Some(session) => session,
                None => return Err("键盘未连接".to_string()),
            };
            match session.read_payload(&ops::read_game_mode(), ops::GAME_MODE_SIZE, "GET_GAME_MODE")
            {
                Ok(base) => {
                    let mut payload = [0u8; 56];
                    payload.copy_from_slice(&base[..56]);
                    let prev_rate = GameMode::decode(&payload).map(|prev| prev.report_rate).ok();
                    if wireless_24g && prev_rate.is_some_and(|rate| rate != mode.report_rate) {
                        SetModeOutcome::Invalid(
                            "经典 X87 在 2.4G 无线模式下不支持修改回报率，请使用 USB 有线连接"
                                .to_string(),
                        )
                    } else {
                        mode.write_into(&mut payload);
                        match GameMode::decode(&payload) {
                            Ok(decoded) => {
                                let rate_changed = !wireless_24g
                                    && prev_rate.is_some_and(|rate| rate != decoded.report_rate);
                                let frame = ops::write_game_mode(&payload)[0];
                                match session.write_potentially_reenumerating(
                                    &frame,
                                    rate_changed,
                                    "SET_GAME_MODE",
                                ) {
                                    Ok(reenumerated) => SetModeOutcome::Done {
                                        hardware: decoded,
                                        reenumerated,
                                    },
                                    Err(error) => SetModeOutcome::Hid(error),
                                }
                            }
                            Err(error) => SetModeOutcome::Invalid(error.to_string()),
                        }
                    }
                }
                Err(error) => SetModeOutcome::Hid(error),
            }
        };
        match outcome {
            SetModeOutcome::Done {
                hardware: effective,
                reenumerated,
            } => {
                self.applied = None;
                let mut hardware = self
                    .daemon
                    .cache
                    .read()
                    .expect("cache lock")
                    .device
                    .hardware
                    .clone()
                    .ok_or_else(|| "设备状态未知".to_string())?;
                hardware.game_mode = effective;
                self.daemon.update_device(|device| {
                    device.hardware = Some(hardware.clone());
                    device.lighting_disabled = false;
                    device.last_seen_at_ms = eweadn_config::now_ms();
                });
                if reenumerated {
                    self.mark_disconnected("回报率已更新，等待键盘 USB 重新枚举");
                }
                Ok(hardware)
            }
            SetModeOutcome::Invalid(message) => Err(message),
            SetModeOutcome::Hid(error) => {
                let message = error.to_string();
                self.handle_device_error(error, "设置性能参数");
                Err(message)
            }
        }
    }

    fn factory_reset(&mut self) -> Result<HardwareState, String> {
        // Reset first, then re-read state; optionally re-apply the active profile.
        if self.session.is_none() {
            return Err("键盘未连接".to_string());
        }
        let mut session = self.session.take().expect("session checked above");
        let reset_result = session.fire_and_forget(
            &ops::factory_reset(ops::FactoryReset::All),
            Duration::from_millis(150),
        );
        if let Err(error) = reset_result {
            self.session = Some(session);
            let message = error.to_string();
            self.handle_device_error(error, "恢复出厂设置");
            return Err(message);
        }
        let read_result = (|| -> Result<(eweadn_proto::DeviceInfo, HardwareState), HidError> {
            std::thread::sleep(Duration::from_millis(100));
            let info = session.device_info()?;
            let hardware = crate::device::read_hardware(&mut session)?;
            Ok((info, hardware))
        })();
        self.session = Some(session);
        self.applied = None;
        self.last_applied_had_macros = false;
        self.key_filter.set_disabled_usages(&[]);
        self.daemon.update_device(|device| {
            device.lighting_disabled = false;
        });
        match read_result {
            Ok((info, hardware)) => {
                self.daemon.update_device(|device| {
                    device.info = Some(info);
                    device.hardware = Some(hardware.clone());
                    device.last_seen_at_ms = eweadn_config::now_ms();
                });
                let apply_on_connect = self
                    .daemon
                    .config
                    .read()
                    .expect("config lock")
                    .config()
                    .settings
                    .apply_on_connect;
                if apply_on_connect {
                    let profile = self
                        .daemon
                        .config
                        .read()
                        .expect("config lock")
                        .config()
                        .active_profile()
                        .cloned();
                    if let Some(profile) = profile {
                        if let Err(error) = self.apply_profile(&profile) {
                            tracing::warn!("恢复出厂后重新应用方案失败: {error}");
                        }
                    }
                }
                let hardware = self
                    .daemon
                    .cache
                    .read()
                    .expect("cache lock")
                    .device
                    .hardware
                    .clone()
                    .unwrap_or(hardware);
                Ok(hardware)
            }
            Err(error) => {
                let message = error.to_string();
                self.handle_device_error(error, "恢复出厂设置后读取状态");
                Err(message)
            }
        }
    }

    fn set_lighting_enabled(&mut self, enabled: bool) -> Result<LightingState, String> {
        let disabled = !enabled;
        // The hardware LED no longer matches the cached apply state either way.
        self.applied = None;
        self.daemon.update_device(|device| {
            device.lighting_disabled = disabled;
            device.last_seen_at_ms = eweadn_config::now_ms();
        });

        let effect = if enabled {
            let config = self.daemon.config.read().expect("config lock poisoned");
            config
                .config()
                .active_profile()
                .map(|profile| profile.led.clone())
                .unwrap_or_default()
        } else {
            LedEffect::off()
        };

        let outcome = {
            let Some(session) = self.session.as_mut() else {
                let hardware = self
                    .daemon
                    .cache
                    .read()
                    .expect("cache lock")
                    .device
                    .hardware
                    .clone();
                return Ok(LightingState {
                    lighting_disabled: disabled,
                    hardware,
                });
            };
            session.write_plan(&ops::write_led_effect(&effect), "SET_LED_EFFECT")
        };

        match outcome {
            Ok(_) => {
                let mut hardware = self
                    .daemon
                    .cache
                    .read()
                    .expect("cache lock")
                    .device
                    .hardware
                    .clone()
                    .ok_or_else(|| "设备状态未知".to_string())?;
                hardware.led = effect;
                self.daemon.update_device(|device| {
                    device.hardware = Some(hardware.clone());
                    device.lighting_disabled = disabled;
                    device.last_seen_at_ms = eweadn_config::now_ms();
                });
                Ok(LightingState {
                    lighting_disabled: disabled,
                    hardware: Some(hardware),
                })
            }
            Err(error) => {
                let message = error.to_string();
                self.handle_device_error(
                    error,
                    if enabled {
                        "恢复灯效"
                    } else {
                        "关闭灯效"
                    },
                );
                Err(message)
            }
        }
    }

    fn clear_lighting_override(&mut self) {
        self.applied = None;
        self.daemon.update_device(|device| {
            device.lighting_disabled = false;
        });
    }

    // -- profile application -------------------------------------------------

    fn set_apply_progress(&self, state: ApplyPhase, step: &str, progress: f32) {
        self.daemon.update_apply(|apply| {
            apply.state = state;
            apply.step = Some(step.to_string());
            apply.progress = progress;
            if state == ApplyPhase::Applying {
                apply.error = None;
            }
        });
    }

    fn sync_disabled_key_filter(&mut self, profile: &Profile) {
        let usages = profile.disabled_key_usages();
        self.key_filter.set_disabled_usages(&usages);
    }

    fn apply_profile(&mut self, profile: &Profile) -> Result<u64, String> {
        let table = profile.key_table().map_err(|error| error.to_string())?;
        let lighting_disabled = self
            .daemon
            .cache
            .read()
            .expect("cache lock")
            .device
            .lighting_disabled;
        let effective_led = if lighting_disabled {
            LedEffect::off()
        } else {
            profile.led.clone()
        };
        let started = Instant::now();
        self.daemon.update_apply(|apply| {
            apply.state = ApplyPhase::Applying;
            apply.profile_id = Some(profile.id.clone());
            apply.step = Some("keys".to_string());
            apply.progress = 0.0;
            apply.error = None;
        });

        let skip = self.applied.as_ref().is_some_and(|cache| {
            cache.profile_id == profile.id
                && cache.table == table
                && cache.led == effective_led
                && cache.mode == profile.performance
                && cache.macros == profile.macros
        });
        if skip {
            let duration = started.elapsed().as_millis() as u64;
            self.record_applied(&profile.id, duration);
            self.daemon.update_apply(|apply| {
                apply.state = ApplyPhase::Success;
                apply.step = Some("done".to_string());
                apply.progress = 1.0;
                apply.last_applied_at_ms = eweadn_config::now_ms();
                apply.last_duration_ms = duration;
                apply.error = None;
            });
            self.sync_disabled_key_filter(profile);
            tracing::info!(profile = %profile.name, "配置方案内容未变化，跳过写入");
            return Ok(duration);
        }

        let wireless_24g = self.is_wireless_24g();
        let prev_had_macros = self.last_applied_had_macros
            || self
                .applied
                .as_ref()
                .is_some_and(|cache| !cache.macros.is_empty());
        let Some(mut session) = self.session.take() else {
            self.daemon.update_apply(|apply| {
                apply.state = ApplyPhase::Error;
                apply.error = Some("键盘未连接".to_string());
            });
            return Err("键盘未连接".to_string());
        };
        let outcome = self.apply_with_session(
            &mut session,
            profile,
            &table,
            &effective_led,
            prev_had_macros,
            wireless_24g,
            started,
        );
        match outcome {
            Ok((duration, reenumerated)) => {
                self.last_applied_had_macros = !profile.macros.is_empty();
                self.record_applied(&profile.id, duration);
                self.daemon.update_apply(|apply| {
                    apply.state = ApplyPhase::Success;
                    apply.step = Some("done".to_string());
                    apply.progress = 1.0;
                    apply.last_applied_at_ms = eweadn_config::now_ms();
                    apply.last_duration_ms = duration;
                    apply.error = None;
                });
                if reenumerated {
                    self.mark_disconnected("回报率已更新，等待键盘 USB 重新枚举");
                } else {
                    self.session = Some(session);
                    self.applied = Some(AppliedCache {
                        profile_id: profile.id.clone(),
                        table,
                        led: effective_led.clone(),
                        mode: profile.performance.clone(),
                        macros: profile.macros.clone(),
                    });
                    self.sync_disabled_key_filter(profile);
                }
                Ok(duration)
            }
            Err(ApplyError::Hid(error)) => {
                let disconnect = error.is_disconnect();
                let message = error.to_string();
                if !disconnect {
                    self.session = Some(session);
                }
                self.daemon.update_apply(|apply| {
                    apply.state = ApplyPhase::Error;
                    apply.error = Some(message.clone());
                });
                if disconnect {
                    self.mark_disconnected(format!("应用配置时设备断开: {message}"));
                } else {
                    tracing::warn!("应用配置失败: {message}");
                }
                Err(message)
            }
            Err(ApplyError::Config(message)) => {
                self.session = Some(session);
                self.daemon.update_apply(|apply| {
                    apply.state = ApplyPhase::Error;
                    apply.error = Some(message.clone());
                });
                Err(message)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_with_session(
        &mut self,
        session: &mut Session<Box<dyn HidBackend>>,
        profile: &Profile,
        table: &KeyTable,
        led: &LedEffect,
        prev_had_macros: bool,
        wireless_24g: bool,
        started: Instant,
    ) -> Result<(u64, bool), ApplyError> {
        let budget_check = |started: Instant| -> Result<(), ApplyError> {
            if started.elapsed() > APPLY_BUDGET {
                Err(ApplyError::Config(format!(
                    "应用超时（已用 {:?}）",
                    started.elapsed()
                )))
            } else {
                Ok(())
            }
        };

        self.set_apply_progress(ApplyPhase::Applying, "keys", 0.05);
        budget_check(started)?;
        session
            .write_plan(&ops::write_key_table(table), "SET_KEY")
            .map_err(ApplyError::Hid)?;

        if !profile.macros.is_empty() || prev_had_macros {
            budget_check(started)?;
            self.set_apply_progress(ApplyPhase::Applying, "macros", 0.55);
            let frames = eweadn_proto::macros::build_set_macro_frames(&profile.macros)
                .map_err(|error| ApplyError::Config(error.to_string()))?;
            session
                .write_plan(&frames, "SET_MACRO")
                .map_err(ApplyError::Hid)?;
        }

        self.set_apply_progress(ApplyPhase::Applying, "led", 0.72);
        budget_check(started)?;
        session
            .write_plan(&ops::write_led_effect(led), "SET_LED_EFFECT")
            .map_err(ApplyError::Hid)?;

        // Write SET_GAME_MODE last because changing wired report_rate triggers
        // immediate USB re-enumeration on classic X87 firmware.
        self.set_apply_progress(ApplyPhase::Applying, "performance", 0.88);
        budget_check(started)?;
        let mut mode_payload = [0u8; 56];
        let base = session
            .read_payload(&ops::read_game_mode(), ops::GAME_MODE_SIZE, "GET_GAME_MODE")
            .map_err(ApplyError::Hid)?;
        mode_payload.copy_from_slice(&base[..56]);
        let prev_rate = GameMode::decode(&mode_payload)
            .map(|prev| prev.report_rate)
            .ok();
        profile.performance.write_into(&mut mode_payload);
        if wireless_24g {
            mode_payload[5] = base[5];
        }
        let effective_mode = GameMode::decode(&mode_payload)
            .map_err(|error| ApplyError::Config(error.to_string()))?;
        let rate_changed =
            !wireless_24g && prev_rate.is_some_and(|rate| rate != effective_mode.report_rate);
        let frame = ops::write_game_mode(&mode_payload)[0];
        let reenumerated = session
            .write_potentially_reenumerating(&frame, rate_changed, "SET_GAME_MODE")
            .map_err(ApplyError::Hid)?;

        let hardware = HardwareState {
            led: led.clone(),
            game_mode: effective_mode,
            keys_overridden: crate::device::overridden_count(table),
            key_table_hash: crate::device::key_table_hash(table),
        };
        self.daemon.update_device(|device| {
            device.state = DeviceState::Ready;
            device.hardware = Some(hardware);
            device.last_seen_at_ms = eweadn_config::now_ms();
        });
        let duration = started.elapsed().as_millis() as u64;
        tracing::info!(
            profile = %profile.name,
            duration_ms = duration,
            reenumerated,
            "配置方案已写入键盘"
        );
        Ok((duration, reenumerated))
    }

    fn record_applied(&mut self, profile_id: &str, duration_ms: u64) {
        let mut config = self.daemon.config.write().expect("config lock poisoned");
        config.config_mut().applied.profile_id = Some(profile_id.to_string());
        config.config_mut().applied.applied_at_ms = eweadn_config::now_ms();
        config.config_mut().applied.duration_ms = duration_ms;
        if let Err(error) = config.save() {
            tracing::warn!("保存应用状态失败: {error}");
        }
    }

    fn activate_profile(&mut self, id: &str) -> Result<ActivationResult, String> {
        let profile = {
            let config = self.daemon.config.read().expect("config lock poisoned");
            config
                .config()
                .profile(id)
                .cloned()
                .ok_or_else(|| format!("配置方案不存在: {id}"))?
        };
        self.set_active_profile_id(id)?;
        // Explicit activation always restores the profile's own lighting.
        self.clear_lighting_override();
        if self.session.is_none() {
            return self.activate_profile_offline_result(id);
        }
        let duration = self.apply_profile(&profile)?;
        Ok(ActivationResult {
            applied: true,
            duration_ms: duration,
            reason: None,
            active_profile_id: id.to_string(),
        })
    }

    fn activate_profile_offline(&mut self, id: String) -> Result<ActivationResult, String> {
        {
            let config = self.daemon.config.read().expect("config lock poisoned");
            if config.config().profile(&id).is_none() {
                return Err(format!("配置方案不存在: {id}"));
            }
        }
        self.set_active_profile_id(&id)?;
        self.clear_lighting_override();
        self.activate_profile_offline_result(&id)
    }

    fn activate_profile_offline_result(&self, id: &str) -> Result<ActivationResult, String> {
        self.daemon.update_apply(|apply| {
            apply.state = ApplyPhase::Idle;
            apply.profile_id = Some(id.to_string());
            apply.step = None;
            apply.progress = 0.0;
            apply.error = None;
        });
        Ok(ActivationResult {
            applied: false,
            duration_ms: 0,
            reason: Some("键盘未连接，将在连接后自动应用".to_string()),
            active_profile_id: id.to_string(),
        })
    }

    fn set_active_profile_id(&mut self, id: &str) -> Result<(), String> {
        let mut config = self.daemon.config.write().expect("config lock poisoned");
        config
            .config_mut()
            .set_active(id)
            .map_err(|error| error.to_string())?;
        config
            .save()
            .map_err(|error| format!("保存配置失败: {error}"))?;
        drop(config);
        self.daemon.broadcast_config();
        Ok(())
    }

    // -- configuration mutations --------------------------------------------

    fn create_profile(&mut self, input: CreateProfileInput) -> Result<Profile, String> {
        let mut config = self.daemon.config.write().expect("config lock poisoned");
        let mut profile = match input.duplicate_of {
            Some(source_id) => {
                let source = config
                    .config()
                    .profile(&source_id)
                    .cloned()
                    .ok_or_else(|| format!("配置方案不存在: {source_id}"))?;
                let mut profile = source.clone();
                profile.id = eweadn_config::model::generate_profile_id();
                profile.name = input
                    .name
                    .unwrap_or_else(|| format!("{} 副本", source.name));
                profile.description = input.description.unwrap_or(source.description);
                profile.color = input.color.unwrap_or(source.color);
                profile
            }
            None => Profile::new(
                input.name.unwrap_or_else(|| "新方案".to_string()),
                input.description.unwrap_or_default(),
                input.color.unwrap_or_else(|| "#7C8CFF".to_string()),
            ),
        };
        let now = eweadn_config::now_ms();
        profile.created_at_ms = now;
        profile.updated_at_ms = now;
        profile.name = unique_profile_name(&config, &profile.name, None);
        let created = config
            .config_mut()
            .add_profile(profile)
            .map_err(|error| error.to_string())?;
        config
            .save()
            .map_err(|error| format!("保存配置失败: {error}"))?;
        drop(config);
        self.daemon.broadcast_config();
        Ok(created)
    }

    fn update_profile(&mut self, id: &str, patch: ProfilePatch) -> Result<Profile, String> {
        let hardware_changed = patch.keys.is_some()
            || patch.led.is_some()
            || patch.performance.is_some()
            || patch.macros.is_some();
        let was_applied = self
            .applied
            .as_ref()
            .is_some_and(|cache| cache.profile_id == id);
        let mut config = self.daemon.config.write().expect("config lock poisoned");
        let updated = {
            let profile = config
                .config_mut()
                .profile_mut(id)
                .ok_or_else(|| format!("配置方案不存在: {id}"))?;
            patch.apply_to(profile);
            profile.touch();
            profile.validate().map_err(|error| error.to_string())?;
            profile.clone()
        };
        config
            .save()
            .map_err(|error| format!("保存配置失败: {error}"))?;
        drop(config);
        if hardware_changed {
            if was_applied {
                self.applied = None;
            }
            self.daemon.update_apply(|apply| {
                if apply.profile_id.as_deref() == Some(id) && apply.state == ApplyPhase::Success {
                    apply.state = ApplyPhase::Idle;
                    apply.step = None;
                    apply.progress = 0.0;
                }
            });
            if was_applied {
                self.sync_disabled_key_filter(&updated);
            }
        }
        self.daemon.broadcast_config();
        Ok(updated)
    }

    fn delete_profile(&mut self, id: &str) -> Result<(), String> {
        let mut config = self.daemon.config.write().expect("config lock poisoned");
        config
            .config_mut()
            .remove_profile(id)
            .map_err(|error| error.to_string())?;
        config
            .save()
            .map_err(|error| format!("保存配置失败: {error}"))?;
        drop(config);
        self.daemon.broadcast_config();
        Ok(())
    }

    fn import_profile(&mut self, json: &str) -> Result<Profile, String> {
        let parsed: Profile =
            serde_json::from_str(json).map_err(|error| format!("方案 JSON 无效: {error}"))?;
        let mut config = self.daemon.config.write().expect("config lock poisoned");
        let mut profile = parsed;
        profile.id = eweadn_config::model::generate_profile_id();
        let now = eweadn_config::now_ms();
        profile.created_at_ms = now;
        profile.updated_at_ms = now;
        profile.name = unique_profile_name(&config, &profile.name, None);
        let imported = config
            .config_mut()
            .add_profile(profile)
            .map_err(|error| error.to_string())?;
        config
            .save()
            .map_err(|error| format!("保存配置失败: {error}"))?;
        drop(config);
        self.daemon.broadcast_config();
        Ok(imported)
    }

    fn update_settings(&mut self, patch: SettingsPatch) -> Result<Settings, String> {
        let mut config = self.daemon.config.write().expect("config lock poisoned");
        patch.apply_to(&mut config.config_mut().settings);
        if config.config().settings.http.port == 0 {
            config.config_mut().settings.http.port = eweadn_config::DEFAULT_HTTP_PORT;
        }
        config
            .save()
            .map_err(|error| format!("保存配置失败: {error}"))?;
        let settings = config.config().settings.clone();
        drop(config);
        self.daemon.broadcast_settings();
        if settings.http.enabled && self.daemon.http_addr().is_none() {
            tracing::warn!("HTTP API 配置已更新，但需要重启守护进程才能生效");
        }
        Ok(settings)
    }
}

fn unique_profile_name(
    config: &eweadn_config::ConfigStore,
    base: &str,
    ignore_id: Option<&str>,
) -> String {
    let base = base.trim();
    if base.is_empty() {
        return "未命名方案".to_string();
    }
    let existing: Vec<&str> = config
        .config()
        .profiles
        .iter()
        .filter(|profile| Some(profile.id.as_str()) != ignore_id)
        .map(|profile| profile.name.as_str())
        .collect();
    if !existing.contains(&base) {
        return base.to_string();
    }
    for suffix in 2..=999 {
        let candidate = format!("{base} {suffix}");
        if !existing.contains(&candidate.as_str()) {
            return candidate;
        }
    }
    format!("{base} {}", eweadn_config::now_ms())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_names_get_suffix() {
        let dir =
            std::env::temp_dir().join(format!("eweadn-runtime-name-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let mut store = eweadn_config::ConfigStore::load(&path).unwrap();
        store.config_mut().profiles[0].name = "测试".to_string();
        assert_eq!(unique_profile_name(&store, "测试", None), "测试 2");
        assert_eq!(unique_profile_name(&store, "新名字", None), "新名字");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
