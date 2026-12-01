//! Command implementations.

use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::time::{Duration, Instant};

use eweadn_proto::{catalog, keymap, Action, GameMode, LedEffect, Rgb};
use serde_json::{json, Value};

use crate::cli::{
    Cli, Commands, DaemonCommand, DeviceCommand, KeysCommand, LedCommand, PerformanceCommand,
    ProfilesCommand, ServiceCommand, UpdateCommand,
};
use crate::client::{self, CliError, Client};
use crate::names;
use crate::output::{format_timestamp, Output};

const SERVICE_UNIT: &str = "eweadnd.service";
const UDEV_RULE_PATH: &str = "/etc/udev/rules.d/99-eweadn.rules";

/// Execution context for one CLI invocation.
pub struct Context {
    /// Socket path of the daemon.
    pub socket: PathBuf,
    /// Output sink.
    pub output: Output,
    /// Whether mock mode is active.
    pub mock: bool,
}

impl Context {
    /// Build the context from parsed arguments.
    pub fn new(cli: &Cli) -> Context {
        let socket = cli.socket.clone().unwrap_or_else(|| {
            if cli.mock {
                mock_socket_path()
            } else {
                eweadn_config::paths::default_socket_path()
            }
        });
        Context {
            socket,
            output: Output::new(cli.json, cli.no_color),
            mock: cli.mock,
        }
    }

    fn client(&self) -> Result<Client, CliError> {
        client::ensure_daemon(&self.socket, self.mock)?;
        Client::connect(&self.socket)
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, CliError> {
        self.client()?.call(method, params)
    }
}

fn mock_socket_path() -> PathBuf {
    if let Some(path) = std::env::var_os("EWEADN_MOCK_SOCKET") {
        return PathBuf::from(path);
    }
    eweadn_config::paths::runtime_dir().join("mock.sock")
}

/// Dispatch one CLI command.
pub fn dispatch(context: &Context, command: Commands) -> Result<(), CliError> {
    match command {
        Commands::Status => status(context),
        Commands::Device { command } => device(context, command),
        Commands::Profiles { command } => profiles(context, command),
        Commands::Keys { command } => keys(context, command),
        Commands::Led { command } => led(context, command),
        Commands::Performance { command } => performance(context, command),
        Commands::Daemon { command } => daemon(context, command),
        Commands::Service { command } => service(context, command),
        Commands::Discover => discover(context),
        Commands::Doctor => doctor(context),
        Commands::Api => api(context),
        Commands::Subscribe => subscribe(context),
        Commands::Update { command } => update(context, command),
        Commands::Version => version(context),
    }
}

// ---------------------------------------------------------------------------
// status / version / api / subscribe / discover
// ---------------------------------------------------------------------------

fn status(context: &Context) -> Result<(), CliError> {
    let status = context.call("status", Value::Null)?;
    if context.output.json {
        context.output.print_json(&status);
        return Ok(());
    }
    let output = &context.output;
    let daemon = &status["daemon"];
    let device = &status["device"];
    let apply = &status["apply"];
    let version = text(&daemon["version"], "?");
    let uptime = daemon["uptime_s"].as_u64().unwrap_or(0);
    let mock = daemon["mock"].as_bool().unwrap_or(false);
    output.line(format!(
        "{} {}   {}",
        output.bold("EWEADN X87 Linux 驱动"),
        output.dim(&format!("v{version}")),
        output.dim(&format!(
            "运行 {}{}",
            format_duration(uptime),
            if mock { " · 模拟模式" } else { "" }
        ))
    ));
    output.blank();
    output.kv("守护进程", daemon["socket_path"].as_str().unwrap_or("-"));
    let http = &daemon["http"];
    output.kv(
        "HTTP API",
        if http["enabled"].as_bool().unwrap_or(false) {
            format!("http://{}", text(&http["addr"], "-"))
        } else {
            "未启用".to_string()
        },
    );

    let state = text(&device["state"], "unknown");
    let state_label = match state.as_str() {
        "ready" => output.green("已连接"),
        "connecting" => output.yellow("连接中"),
        "error" => output.red("异常"),
        _ => output.dim("未连接"),
    };
    let mut device_line = state_label;
    if let Some(node) = device["node"].as_str() {
        device_line.push_str(&format!(" · {}", output.dim(node)));
    }
    if let Some(transport) = device["transport"].as_str() {
        device_line.push_str(&format!(" · {transport}"));
    }
    output.kv("设备", device_line);
    if let Some(info) = device["info"].as_object() {
        output.kv(
            "型号",
            format!(
                "{} · 固件 {} · {}",
                text(&info["model"], "?"),
                text(&info["firmware_version"], "?"),
                battery_text(&Value::Object(info.clone()))
            ),
        );
    } else if let Some(detail) = device["detail"].as_str() {
        output.kv("设备详情", detail);
    }

    let active_id = status["active_profile_id"].as_str().unwrap_or("");
    let profiles = status["profiles"].as_array().cloned().unwrap_or_default();
    let active_name = profiles
        .iter()
        .find(|profile| profile["active"] == true)
        .and_then(|profile| profile["name"].as_str())
        .unwrap_or(active_id);
    let overrides = profiles
        .iter()
        .find(|profile| profile["active"] == true)
        .and_then(|profile| profile["overrides_count"].as_u64())
        .unwrap_or(0);
    let hardware = &device["hardware"];
    let led = &hardware["led"];
    let mode = &hardware["game_mode"];
    let mut profile_line = format!("{} ({}) · {} 个按键改写", active_name, active_id, overrides);
    if led.is_object() {
        let mode_name = catalog()
            .lighting_mode(led["mode"].as_u64().unwrap_or(0) as u8)
            .map(|mode| mode.name.clone())
            .unwrap_or_else(|| "?".to_string());
        profile_line.push_str(&format!(" · 灯效 {mode_name}"));
    }
    if let Some(rate) = mode["report_rate"].as_u64() {
        let hz = eweadn_proto::polling_rate_hz(rate as u8).unwrap_or(0);
        profile_line.push_str(&format!(" · 回报率 {hz} Hz"));
    }
    output.kv("当前方案", profile_line);

    let apply_state = text(&apply["state"], "idle");
    let apply_line = if apply_state == "success" {
        format!(
            "{} · {} ms · {}",
            output.green("成功"),
            apply["last_duration_ms"].as_u64().unwrap_or(0),
            format_timestamp(apply["last_applied_at_ms"].as_u64().unwrap_or(0))
        )
    } else if apply_state == "error" {
        format!(
            "{}: {}",
            output.red("失败"),
            text(&apply["error"], "未知错误")
        )
    } else if apply_state == "applying" {
        format!(
            "{} ({}%)",
            output.yellow("应用中"),
            (apply["progress"].as_f64().unwrap_or(0.0) * 100.0).round() as u32
        )
    } else {
        "空闲".to_string()
    };
    output.kv("应用状态", apply_line);

    if !profiles.is_empty() {
        let names: Vec<String> = profiles
            .iter()
            .map(|profile| {
                let name = text(&profile["name"], "?");
                if profile["active"] == true {
                    format!("{}*", output.cyan(&name))
                } else {
                    name
                }
            })
            .collect();
        output.kv("配置方案", names.join(" / "));
    }
    Ok(())
}

fn device(context: &Context, command: DeviceCommand) -> Result<(), CliError> {
    match command {
        DeviceCommand::Show => {
            let value = context.call("device_state", Value::Null)?;
            if context.output.json {
                context.output.print_json(&value);
                return Ok(());
            }
            print_device(&context.output, &value["device"]);
            Ok(())
        }
        DeviceCommand::Refresh => {
            let value = context.call("device_refresh", Value::Null)?;
            if context.output.json {
                context.output.print_json(&value);
                return Ok(());
            }
            print_device(&context.output, &value["device"]);
            context.output.success("设备状态已刷新");
            Ok(())
        }
        DeviceCommand::Reset { yes } => {
            if !yes
                && !confirm(
                    "恢复出厂设置会清除键盘上的所有自定义键位与灯效。输入 RESET 确认: ",
                    "RESET",
                )?
            {
                context.output.warn("已取消");
                return Ok(());
            }
            let value = context.call("device_factory_reset", json!({"confirm": true}))?;
            if context.output.json {
                context.output.print_json(&value);
            } else {
                context.output.success("已恢复出厂设置");
                if value["hardware"].is_object() {
                    print_hardware(&context.output, &value["hardware"]);
                }
            }
            Ok(())
        }
        DeviceCommand::Keys => {
            let value = context.call("device_keys", Value::Null)?;
            if context.output.json {
                context.output.print_json(&value);
                return Ok(());
            }
            print_device_keys(&context.output, &value);
            Ok(())
        }
    }
}

fn print_device(output: &Output, device: &Value) {
    output.heading("设备信息");
    output.kv(
        "状态",
        text(&device["detail"], &text(&device["state"], "?")),
    );
    if let Some(node) = device["node"].as_str() {
        output.kv("设备节点", node);
    }
    if let Some(transport) = device["transport"].as_str() {
        output.kv("连接方式", transport);
    }
    if let Some(info) = device["info"].as_object() {
        output.kv(
            "USB ID",
            format!(
                "{:04x}:{:04x}",
                info.get("vendor_id").and_then(Value::as_u64).unwrap_or(0),
                info.get("product_id").and_then(Value::as_u64).unwrap_or(0)
            ),
        );
        output.kv("型号", text(&info["model"], "?"));
        output.kv("固件版本", text(&info["firmware_version"], "?"));
        output.kv("工作模式", text(&info["work_mode_name"], "?"));
        output.kv("电量", battery_text(&Value::Object(info.clone())));
        output.kv(
            "固件状态",
            if info.get("firmware_status").and_then(Value::as_u64) == Some(0) {
                "正常".to_string()
            } else {
                "异常（建议刷写固件）".to_string()
            },
        );
        output.kv(
            "框架/灯效版本",
            format!(
                "{} / {}",
                info.get("frame_version")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                info.get("lighting_version")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
            ),
        );
    }
    if device["hardware"].is_object() {
        print_hardware(output, &device["hardware"]);
    }
    if let Some(error) = device["last_error"].as_str() {
        output.warn(&format!("最近错误: {error}"));
    }
}

fn print_hardware(output: &Output, hardware: &Value) {
    output.blank();
    output.heading("当前硬件配置");
    let led = &hardware["led"];
    if led.is_object() {
        let mode = led["mode"].as_u64().unwrap_or(0) as u8;
        let name = catalog()
            .lighting_mode(mode)
            .map(|mode| mode.name.clone())
            .unwrap_or_else(|| format!("0x{mode:02X}"));
        output.kv(
            "灯效",
            format!(
                "{name} · RGB({},{},{}) · 亮度 {}/5 · 速度 {}/5",
                led["rgb"]["r"].as_u64().unwrap_or(0),
                led["rgb"]["g"].as_u64().unwrap_or(0),
                led["rgb"]["b"].as_u64().unwrap_or(0),
                led["brightness"].as_u64().unwrap_or(0),
                led["speed"].as_u64().unwrap_or(0),
            ),
        );
    }
    let mode = &hardware["game_mode"];
    if mode.is_object() {
        let rate = mode["report_rate"].as_u64().unwrap_or(0) as u8;
        output.kv(
            "性能",
            format!(
                "回报率 {} Hz · 消抖 {}/5 · 无线休眠 {} 分钟 · Win 锁 {} · 系统 {}",
                eweadn_proto::polling_rate_hz(rate).unwrap_or(0),
                mode["debounce_level"].as_u64().unwrap_or(0),
                mode["sleep_time_min"].as_u64().unwrap_or(0),
                if mode["win_lock"].as_bool().unwrap_or(false) {
                    "开"
                } else {
                    "关"
                },
                if mode["system_mode"].as_u64() == Some(1) {
                    "macOS"
                } else {
                    "Windows"
                },
            ),
        );
    }
    if let Some(count) = hardware["keys_overridden"].as_u64() {
        output.kv("按键改写", format!("{count} 个"));
    }
}

fn version(context: &Context) -> Result<(), CliError> {
    let value = json!({
        "name": "eweadn",
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": {
            "keyboard": "huafenda87",
            "usb_ids": ["0c45:8006", "0c45:fefe"],
            "usage_page": "0xff68:0x61",
        },
        "catalog": {
            "physical_keys": keymap().keys().count(),
            "keyboard_actions": catalog().keyboard.len(),
            "consumer_actions": catalog().consumer.len(),
            "mouse_actions": catalog().mouse.len(),
            "func_actions": catalog().func.len(),
            "lighting_modes": catalog().lighting_modes.len(),
        }
    });
    if context.output.json {
        context.output.print_json(&value);
    } else {
        println!("eweadn {}", env!("CARGO_PKG_VERSION"));
        println!("协议: huafenda87 (0c45:8006 / 0c45:fefe, usage page 0xff68)");
        println!(
            "键位目录: {} 个物理键 / {} 个功能动作 / {} 种灯效",
            keymap().keys().count(),
            catalog().keyboard.len() + catalog().consumer.len() + catalog().func.len(),
            catalog().lighting_modes.len()
        );
    }
    Ok(())
}

fn api(context: &Context) -> Result<(), CliError> {
    let hello = context.call("hello", Value::Null)?;
    let http = &hello["http"];
    if context.output.json {
        context.output.print_json(&json!({
            "socket": hello["socket_path"],
            "http_enabled": http["enabled"],
            "http_base": http["addr"].as_str().map(|addr| format!("http://{addr}")),
            "schema": hello["schema"],
        }));
        return Ok(());
    }
    let output = &context.output;
    output.heading("对外接口");
    output.kv("Unix socket", text(&hello["socket_path"], "-"));
    output.kv(
        "HTTP API",
        if http["enabled"].as_bool().unwrap_or(false) {
            format!("http://{}", text(&http["addr"], "-"))
        } else {
            "未启用（设置中开启或使用 --http-port）".to_string()
        },
    );
    output.kv("协议", "新行分隔 JSON（Unix socket）/ HTTP JSON（/v1）");
    output.blank();
    output.line("常用端点:");
    for endpoint in [
        "GET  /v1/health",
        "GET  /v1/status",
        "GET  /v1/profiles",
        "POST /v1/profiles/{id}/activate",
        "GET  /v1/led",
        "POST /v1/led",
        "GET  /v1/performance",
        "POST /v1/performance",
        "GET  /v1/catalog",
    ] {
        output.line(format!("  {endpoint}"));
    }
    output.blank();
    output.line("示例:");
    output.line("  curl -s http://127.0.0.1:8765/v1/status | jq .device.info");
    output.line("  curl -s -X POST http://127.0.0.1:8765/v1/profiles/<id>/activate");
    Ok(())
}

fn subscribe(context: &Context) -> Result<(), CliError> {
    let mut client = context.client()?;
    client.subscribe()?;
    context
        .output
        .line(context.output.dim("已订阅事件流，Ctrl-C 退出"));
    while let Some(event) = client.read_event()? {
        println!(
            "{}",
            serde_json::to_string(&event).unwrap_or_else(|_| "{}".to_string())
        );
        let _ = std::io::stdout().flush();
    }
    Ok(())
}

fn discover(context: &Context) -> Result<(), CliError> {
    let devices = eweadn_hid::discover();
    let value =
        serde_json::to_value(&devices).map_err(|error| CliError::other(error.to_string()))?;
    if context.output.json {
        context.output.print_json(&value);
        return Ok(());
    }
    let output = &context.output;
    output.heading("已发现的 EWEADN 厂商接口");
    if devices.is_empty() {
        output.line("  (未找到。确认键盘已插入，或检查 /sys/class/hidraw)");
        return Ok(());
    }
    for device in devices {
        output.line(format!(
            "  {}  {:04x}:{:04x}  usage={:04x}:{:02x}  transport={}  node={}  present={}",
            output.bold(&device.hidraw_name),
            device.vendor_id,
            device.product_id,
            device.usage_page,
            device.usage,
            device.transport.label(),
            device.node.display(),
            if device.node_present { "yes" } else { "no" },
        ));
        if let Some(stable) = &device.stable_node {
            output.line(format!("      稳定链接: {}", stable.display()));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// profiles
// ---------------------------------------------------------------------------

fn profiles(context: &Context, command: ProfilesCommand) -> Result<(), CliError> {
    match command {
        ProfilesCommand::List => {
            let value = context.call("profiles_list", Value::Null)?;
            if context.output.json {
                context.output.print_json(&value);
                return Ok(());
            }
            let output = &context.output;
            output.heading("配置方案");
            for profile in value["profiles"].as_array().cloned().unwrap_or_default() {
                let active = profile["active"].as_bool().unwrap_or(false);
                let marker = if active {
                    output.cyan("●")
                } else {
                    output.dim("○")
                };
                output.line(format!(
                    "  {marker} {:<18} {} {}",
                    text(&profile["name"], "?"),
                    output.dim(&format!(
                        "{} 个改键",
                        profile["overrides_count"].as_u64().unwrap_or(0)
                    )),
                    if active {
                        output.cyan("(当前)")
                    } else {
                        String::new()
                    }
                ));
                if let Some(description) = profile["description"].as_str() {
                    if !description.is_empty() {
                        output.line(format!("      {}", output.dim(description)));
                    }
                }
            }
            Ok(())
        }
        ProfilesCommand::Show { target } => {
            let id = resolve_profile(context, &target)?;
            let profile = context.call("profile_get", json!({"id": id}))?;
            if context.output.json {
                context.output.print_json(&profile);
            } else {
                print_profile(&context.output, &profile);
            }
            Ok(())
        }
        ProfilesCommand::Use { target } => {
            let id = resolve_profile(context, &target)?;
            let profile = context.call("profile_get", json!({"id": id}))?;
            let name = text(&profile["name"], &id);
            let result = context.call("profile_activate", json!({"id": id}))?;
            if context.output.json {
                context.output.print_json(&result);
                return Ok(());
            }
            if result["applied"].as_bool().unwrap_or(false) {
                context.output.success(&format!(
                    "已切换到「{name}」并写入键盘（{} ms）",
                    result["duration_ms"].as_u64().unwrap_or(0)
                ));
            } else {
                context.output.warn(&format!(
                    "已设为当前方案「{name}」，{}",
                    result["reason"].as_str().unwrap_or("键盘未连接")
                ));
            }
            Ok(())
        }
        ProfilesCommand::Create {
            name,
            from,
            color,
            description,
        } => {
            let duplicate_of = match from {
                Some(target) => Some(resolve_profile(context, &target)?),
                None => None,
            };
            let profile = context.call(
                "profile_create",
                json!({
                    "name": name,
                    "description": description,
                    "color": color,
                    "duplicate_of": duplicate_of,
                }),
            )?;
            if context.output.json {
                context.output.print_json(&profile);
            } else {
                context.output.success(&format!(
                    "已创建方案「{}」（{}）",
                    text(&profile["name"], "?"),
                    text(&profile["id"], "?")
                ));
            }
            Ok(())
        }
        ProfilesCommand::Update {
            target,
            name,
            description,
            color,
        } => {
            let id = resolve_profile(context, &target)?;
            let mut patch = serde_json::Map::new();
            if let Some(name) = name {
                patch.insert("name".to_string(), Value::String(name));
            }
            if let Some(description) = description {
                patch.insert("description".to_string(), Value::String(description));
            }
            if let Some(color) = color {
                patch.insert("color".to_string(), Value::String(color));
            }
            let profile = context.call(
                "profile_update",
                json!({"id": id, "patch": Value::Object(patch)}),
            )?;
            if context.output.json {
                context.output.print_json(&profile);
            } else {
                context
                    .output
                    .success(&format!("已更新方案「{}」", text(&profile["name"], "?")));
            }
            Ok(())
        }
        ProfilesCommand::Delete { target, yes } => {
            let id = resolve_profile(context, &target)?;
            if !yes && !confirm("确认删除该配置方案？输入 yes 确认: ", "yes")? {
                context.output.warn("已取消");
                return Ok(());
            }
            let result = context.call("profile_delete", json!({"id": id}))?;
            if context.output.json {
                context.output.print_json(&result);
            } else {
                context.output.success("配置方案已删除");
            }
            Ok(())
        }
        ProfilesCommand::Export { target, output } => {
            let id = resolve_profile(context, &target)?;
            let value = context.call("profile_export", json!({"id": id}))?;
            let json_text = value["json"].as_str().unwrap_or("{}").to_string();
            match output {
                Some(path) => {
                    std::fs::write(&path, format!("{json_text}\n")).map_err(|error| {
                        CliError::other(format!("写入 {} 失败: {error}", path.display()))
                    })?;
                    context
                        .output
                        .success(&format!("已导出到 {}", path.display()));
                }
                None => println!("{json_text}"),
            }
            Ok(())
        }
        ProfilesCommand::Import { file } => {
            let json_text = if file == "-" {
                let mut buffer = String::new();
                std::io::stdin()
                    .read_to_string(&mut buffer)
                    .map_err(|error| CliError::other(format!("读取 stdin 失败: {error}")))?;
                buffer
            } else {
                std::fs::read_to_string(&file)
                    .map_err(|error| CliError::other(format!("读取 {file} 失败: {error}")))?
            };
            serde_json::from_str::<Value>(&json_text)
                .map_err(|error| CliError::other(format!("方案 JSON 无效: {error}")))?;
            let profile = context.call("profile_import", json!({"json": json_text}))?;
            if context.output.json {
                context.output.print_json(&profile);
            } else {
                context.output.success(&format!(
                    "已导入方案「{}」（{}）",
                    text(&profile["name"], "?"),
                    text(&profile["id"], "?")
                ));
            }
            Ok(())
        }
    }
}

fn print_profile(output: &Output, profile: &Value) {
    output.heading(&format!("配置方案: {}", text(&profile["name"], "?")));
    output.kv("ID", text(&profile["id"], "-"));
    output.kv("描述", text(&profile["description"], "-"));
    output.kv("颜色", text(&profile["color"], "-"));
    output.kv(
        "更新时间",
        format_timestamp(profile["updated_at_ms"].as_u64().unwrap_or(0)),
    );
    print_overrides(output, profile);
    if let Some(led) = profile["led"].as_object() {
        let mode = led.get("mode").and_then(Value::as_u64).unwrap_or(0) as u8;
        let name = catalog()
            .lighting_mode(mode)
            .map(|mode| mode.name.clone())
            .unwrap_or_else(|| format!("0x{mode:02X}"));
        output.kv(
            "灯效",
            format!(
                "{name} RGB({},{},{}) 亮度 {}/5 速度 {}/5",
                led["rgb"]["r"].as_u64().unwrap_or(0),
                led["rgb"]["g"].as_u64().unwrap_or(0),
                led["rgb"]["b"].as_u64().unwrap_or(0),
                led["brightness"].as_u64().unwrap_or(0),
                led["speed"].as_u64().unwrap_or(0),
            ),
        );
    }
    if let Some(mode) = profile["performance"].as_object() {
        let rate = mode.get("report_rate").and_then(Value::as_u64).unwrap_or(0) as u8;
        output.kv(
            "性能",
            format!(
                "回报率 {} Hz · 消抖 {}/5 · 休眠 {} 分钟 · Win 锁 {} · {}",
                eweadn_proto::polling_rate_hz(rate).unwrap_or(0),
                mode.get("debounce_level")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                mode.get("sleep_time_min")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                if mode
                    .get("win_lock")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    "开"
                } else {
                    "关"
                },
                if mode.get("system_mode").and_then(Value::as_u64) == Some(1) {
                    "macOS"
                } else {
                    "Windows"
                },
            ),
        );
    }
}

fn resolve_profile(context: &Context, target: &str) -> Result<String, CliError> {
    let value = context.call("profiles_list", Value::Null)?;
    let profiles = value["profiles"].as_array().cloned().unwrap_or_default();
    names::resolve_profile(&profiles, target).map_err(CliError::other)
}

fn active_profile(context: &Context) -> Result<(String, Value), CliError> {
    let value = context.call("profiles_list", Value::Null)?;
    let profiles = value["profiles"].as_array().cloned().unwrap_or_default();
    let active = profiles
        .iter()
        .find(|profile| profile["active"] == true)
        .cloned()
        .ok_or_else(|| CliError::other("当前没有激活的配置方案"))?;
    let id = text(&active["id"], "");
    let profile = context.call("profile_get", json!({"id": id}))?;
    Ok((id, profile))
}

// ---------------------------------------------------------------------------
// keys
// ---------------------------------------------------------------------------

fn keys(context: &Context, command: KeysCommand) -> Result<(), CliError> {
    match command {
        KeysCommand::Show { device } => {
            if device {
                let value = context.call("device_keys", Value::Null)?;
                if context.output.json {
                    context.output.print_json(&value);
                    return Ok(());
                }
                print_device_keys(&context.output, &value);
                return Ok(());
            }
            let (id, profile) = active_profile(context)?;
            if context.output.json {
                context.output.print_json(&profile);
                return Ok(());
            }
            let output = &context.output;
            output.heading(&format!(
                "当前方案按键（{} · {}）",
                text(&profile["name"], "?"),
                id
            ));
            print_overrides(output, &profile);
            Ok(())
        }
        KeysCommand::Set {
            key,
            action,
            no_apply,
        } => {
            let (id, profile) = active_profile(context)?;
            let slot = names::key_slot(&key).map_err(CliError::other)?;
            if keymap().fixed_slots.contains(&slot) {
                return Err(CliError::other(format!(
                    "{} 键由固件固定，无法改键",
                    names::slot_label(slot)
                )));
            }
            let action: Action = names::action(&action).map_err(CliError::other)?;
            action
                .validate()
                .map_err(|error| CliError::other(format!("动作无效: {error}")))?;
            let mut keys = profile["keys"].as_object().cloned().unwrap_or_default();
            let written_action = update_keys_with_action(&mut keys, slot, action)?;
            let updated =
                context.call("profile_update", json!({"id": id, "patch": {"keys": keys}}))?;
            let mut applied = false;
            let mut duration = 0u64;
            if !no_apply {
                let result = context.call("profile_activate", json!({"id": id}))?;
                applied = result["applied"].as_bool().unwrap_or(false);
                duration = result["duration_ms"].as_u64().unwrap_or(0);
            }
            if context.output.json {
                context.output.print_json(&updated);
                return Ok(());
            }
            context.output.success(&format!(
                "{} → {}（{}）{}",
                names::slot_label(slot),
                names::describe_action(&written_action),
                text(&profile["name"], "?"),
                if applied {
                    format!("，已写入键盘 {duration} ms")
                } else if no_apply {
                    "，未下发到键盘".to_string()
                } else {
                    "，键盘未连接".to_string()
                }
            ));
            Ok(())
        }
        KeysCommand::Reset { key, all, no_apply } => {
            let (id, profile) = active_profile(context)?;
            let mut keys = profile["keys"].as_object().cloned().unwrap_or_default();
            if all {
                keys.clear();
            } else if let Some(key) = key {
                let slot = names::key_slot(&key).map_err(CliError::other)?;
                remove_key_and_unlink_socd(&mut keys, slot);
            } else {
                return Err(CliError::other("请提供 --key <按键> 或 --all"));
            }
            let updated =
                context.call("profile_update", json!({"id": id, "patch": {"keys": keys}}))?;
            if !no_apply {
                let _ = context.call("profile_activate", json!({"id": id}))?;
            }
            if context.output.json {
                context.output.print_json(&updated);
            } else if all {
                context.output.success("已恢复全部按键为出厂设置");
            } else {
                context.output.success("已恢复该按键为出厂设置");
            }
            Ok(())
        }
    }
}

fn unlink_socd_peer(keys: &mut serde_json::Map<String, Value>, target_slot: u8) {
    let key = target_slot.to_string();
    let Some(old_val) = keys.get(&key).cloned() else {
        return;
    };
    let Ok(Action::Socd {
        peer: Some(peer_slot),
        ..
    }) = serde_json::from_value::<Action>(old_val)
    else {
        return;
    };
    let peer_key = peer_slot.to_string();
    let Some(peer_val) = keys.get(&peer_key).cloned() else {
        return;
    };
    if let Ok(Action::Socd {
        mode,
        peer: Some(back),
        ..
    }) = serde_json::from_value::<Action>(peer_val)
    {
        if back == target_slot {
            if let Ok(val) = serde_json::to_value(Action::Socd {
                mode,
                peer: None,
                first: None,
            }) {
                keys.insert(peer_key, val);
            }
        }
    }
}

fn remove_key_and_unlink_socd(keys: &mut serde_json::Map<String, Value>, slot: u8) {
    unlink_socd_peer(keys, slot);
    keys.remove(&slot.to_string());
}

fn update_keys_with_action(
    keys: &mut serde_json::Map<String, Value>,
    slot: u8,
    action: Action,
) -> Result<Action, CliError> {
    let to_val =
        |a: &Action| serde_json::to_value(a).map_err(|error| CliError::other(error.to_string()));
    let Action::Socd { mode, peer, .. } = action else {
        unlink_socd_peer(keys, slot);
        keys.insert(slot.to_string(), to_val(&action)?);
        return Ok(action);
    };
    let target_peer = match peer {
        Some(p) if p == slot => return Err(CliError::other("SOCD 不能与自身配对")),
        Some(p) => Some(p),
        None => {
            let existing_peer = keys
                .get(&slot.to_string())
                .and_then(|v| serde_json::from_value::<Action>(v.clone()).ok())
                .and_then(|a| match a {
                    Action::Socd { peer: Some(p), .. } if p != slot => Some(p),
                    _ => None,
                });
            existing_peer.or_else(|| {
                keys.iter().find_map(|(k, v)| {
                    let s = k.parse::<u8>().ok()?;
                    if s == slot {
                        return None;
                    }
                    match serde_json::from_value::<Action>(v.clone()).ok()? {
                        Action::Socd {
                            mode: m,
                            peer: None,
                            ..
                        } if m == mode => Some(s),
                        _ => None,
                    }
                })
            })
        }
    };
    if let Some(peer_slot) = target_peer {
        unlink_socd_peer(keys, slot);
        unlink_socd_peer(keys, peer_slot);
        let first_slot = Some(slot);
        let a = Action::Socd {
            mode,
            peer: Some(peer_slot),
            first: first_slot,
        };
        let b = Action::Socd {
            mode,
            peer: Some(slot),
            first: first_slot,
        };
        keys.insert(slot.to_string(), to_val(&a)?);
        keys.insert(peer_slot.to_string(), to_val(&b)?);
        Ok(a)
    } else {
        unlink_socd_peer(keys, slot);
        let a = Action::Socd {
            mode,
            peer: None,
            first: None,
        };
        keys.insert(slot.to_string(), to_val(&a)?);
        Ok(a)
    }
}

fn print_device_keys(output: &Output, value: &Value) {
    output.heading("键盘当前按键表");
    output.kv("指纹", text(&value["key_table_hash"], "-"));
    let overridden = value["overridden"].as_array().cloned().unwrap_or_default();
    if overridden.is_empty() {
        output.line("  (全部为出厂键位)");
    }
    for item in overridden {
        let label = serde_json::from_value::<Action>(item["action"].clone())
            .map(|action| names::describe_action(&action))
            .unwrap_or_else(|_| "?".to_string());
        output.line(format!("  {} → {label}", text(&item["label"], "?")));
    }
}

fn print_overrides(output: &Output, profile: &Value) {
    let keys = profile["keys"].as_object().cloned().unwrap_or_default();
    if keys.is_empty() {
        output.line("  (全部为出厂键位)");
        return;
    }
    let mut entries: Vec<(u8, String)> = keys
        .iter()
        .filter_map(|(slot, action)| {
            let slot = slot.parse::<u8>().ok()?;
            let action: Action = serde_json::from_value(action.clone()).ok()?;
            Some((slot, names::describe_action(&action)))
        })
        .collect();
    entries.sort_by_key(|(slot, _)| *slot);
    for (slot, label) in entries {
        output.line(format!("  {:<8} → {}", keymap().slot_label(slot), label));
    }
}

// ---------------------------------------------------------------------------
// led / performance
// ---------------------------------------------------------------------------

fn led(context: &Context, command: LedCommand) -> Result<(), CliError> {
    match command {
        LedCommand::Get => {
            let value = context.call("device_state", Value::Null)?;
            let led = value["device"]["hardware"]["led"].clone();
            if context.output.json {
                context.output.print_json(&led);
                return Ok(());
            }
            if !led.is_object() {
                return Err(CliError::other("键盘未连接，无法读取灯效"));
            }
            print_led(&context.output, &led);
            Ok(())
        }
        LedCommand::Off => {
            let result = context.call("lighting_set_enabled", json!({"enabled": false}))?;
            if context.output.json {
                context.output.print_json(&result);
            } else {
                context
                    .output
                    .success("灯效已关闭（外部控制；重新开启或应用方案后恢复）");
            }
            Ok(())
        }
        LedCommand::On => {
            let result = context.call("lighting_set_enabled", json!({"enabled": true}))?;
            if context.output.json {
                context.output.print_json(&result);
            } else {
                context.output.success("灯效已恢复为当前方案");
            }
            Ok(())
        }
        LedCommand::Set {
            mode,
            rgb,
            secondary_rgb,
            brightness,
            speed,
            color_mode,
            backward,
            forward,
            save,
        } => {
            let current = context.call("device_state", Value::Null)?;
            let led_value = current["device"]["hardware"]["led"].clone();
            if !led_value.is_object() {
                return Err(CliError::other("键盘未连接，无法设置灯效"));
            }
            let mut effect: LedEffect = serde_json::from_value(led_value)
                .map_err(|error| CliError::other(format!("无法解析当前灯效: {error}")))?;
            if let Some(mode) = mode {
                effect.mode = names::lighting_mode(&mode).map_err(CliError::other)?;
            }
            if let Some(rgb) = rgb {
                effect.rgb = names::rgb(&rgb).map_err(CliError::other)?;
            }
            if let Some(rgb) = secondary_rgb {
                effect.secondary_rgb = names::rgb(&rgb).map_err(CliError::other)?;
            }
            if let Some(brightness) = brightness {
                effect.brightness = brightness;
            }
            if let Some(speed) = speed {
                effect.speed = speed;
            }
            if let Some(color_mode) = color_mode {
                effect.color_mode = color_mode;
            }
            if backward {
                effect.backward = true;
            } else if forward {
                effect.backward = false;
            }
            effect
                .validate()
                .map_err(|error| CliError::other(error.to_string()))?;
            let result = context.call("device_set_led", json!({"led": effect}))?;
            if save {
                let (id, _) = active_profile(context)?;
                let _ = context.call(
                    "profile_update",
                    json!({"id": id, "patch": {"led": effect}}),
                )?;
            }
            if context.output.json {
                context.output.print_json(&result);
            } else {
                context.output.success(&format!(
                    "灯效已更新: {} · RGB({},{},{}) · 亮度 {}/5 · 速度 {}/5{}",
                    catalog()
                        .lighting_mode(effect.mode)
                        .map(|mode| mode.name.clone())
                        .unwrap_or_else(|| format!("0x{:02X}", effect.mode)),
                    effect.rgb.r,
                    effect.rgb.g,
                    effect.rgb.b,
                    effect.brightness,
                    effect.speed,
                    if save {
                        "（已保存到当前方案）"
                    } else {
                        ""
                    }
                ));
            }
            Ok(())
        }
    }
}

fn print_led(output: &Output, led: &Value) {
    let mode = led["mode"].as_u64().unwrap_or(0) as u8;
    output.heading("当前灯效");
    output.kv(
        "模式",
        format!(
            "{} ({})",
            catalog()
                .lighting_mode(mode)
                .map(|mode| mode.name.clone())
                .unwrap_or_else(|| "未知".to_string()),
            mode
        ),
    );
    output.kv(
        "主色",
        format!(
            "RGB({},{},{}) {}",
            led["rgb"]["r"].as_u64().unwrap_or(0),
            led["rgb"]["g"].as_u64().unwrap_or(0),
            led["rgb"]["b"].as_u64().unwrap_or(0),
            Rgb::new(
                led["rgb"]["r"].as_u64().unwrap_or(0) as u8,
                led["rgb"]["g"].as_u64().unwrap_or(0) as u8,
                led["rgb"]["b"].as_u64().unwrap_or(0) as u8
            )
            .to_hex()
        ),
    );
    output.kv(
        "副色",
        format!(
            "RGB({},{},{})",
            led["secondary_rgb"]["r"].as_u64().unwrap_or(0),
            led["secondary_rgb"]["g"].as_u64().unwrap_or(0),
            led["secondary_rgb"]["b"].as_u64().unwrap_or(0),
        ),
    );
    output.kv(
        "亮度/速度",
        format!(
            "{}/5 · {}/5",
            led["brightness"].as_u64().unwrap_or(0),
            led["speed"].as_u64().unwrap_or(0)
        ),
    );
    output.kv(
        "颜色模式",
        if led["color_mode"].as_u64() == Some(1) {
            "幻彩/RGB"
        } else {
            "单色"
        },
    );
}

fn performance(context: &Context, command: PerformanceCommand) -> Result<(), CliError> {
    match command {
        PerformanceCommand::Get => {
            let value = context.call("device_state", Value::Null)?;
            let mode = value["device"]["hardware"]["game_mode"].clone();
            if context.output.json {
                context.output.print_json(&mode);
                return Ok(());
            }
            if !mode.is_object() {
                return Err(CliError::other("键盘未连接，无法读取性能设置"));
            }
            print_performance(&context.output, &mode);
            Ok(())
        }
        PerformanceCommand::Set {
            report_rate,
            sleep,
            debounce,
            win_lock,
            system,
            save,
        } => {
            let current = context.call("device_state", Value::Null)?;
            let mode_value = current["device"]["hardware"]["game_mode"].clone();
            if !mode_value.is_object() {
                return Err(CliError::other("键盘未连接，无法设置性能参数"));
            }
            let mut mode: GameMode = serde_json::from_value(mode_value)
                .map_err(|error| CliError::other(format!("无法解析当前性能配置: {error}")))?;
            if let Some(hz) = report_rate {
                mode.report_rate = names::report_rate_value(hz).map_err(CliError::other)?;
            }
            if let Some(sleep) = sleep {
                mode.sleep_time_min = sleep;
            }
            if let Some(debounce) = debounce {
                mode.debounce_level = debounce;
            }
            if let Some(win_lock) = win_lock {
                mode.win_lock = win_lock.value();
            }
            if let Some(system) = system {
                mode.system_mode = match system.to_lowercase().as_str() {
                    "win" | "windows" => 0,
                    "mac" | "macos" => 1,
                    other => return Err(CliError::other(format!("未知系统模式: {other}"))),
                };
            }
            mode.validate()
                .map_err(|error| CliError::other(error.to_string()))?;
            let result = context.call("device_set_game_mode", json!({"game_mode": mode}))?;
            if save {
                let (id, _) = active_profile(context)?;
                let _ = context.call(
                    "profile_update",
                    json!({"id": id, "patch": {"performance": mode}}),
                )?;
            }
            if context.output.json {
                context.output.print_json(&result);
            } else {
                context.output.success(&format!(
                    "性能设置已更新: 回报率 {} Hz · 消抖 {}/5 · 休眠 {} 分钟 · Win 锁 {}{}",
                    eweadn_proto::polling_rate_hz(mode.report_rate).unwrap_or(0),
                    mode.debounce_level,
                    mode.sleep_time_min,
                    if mode.win_lock { "开" } else { "关" },
                    if save {
                        "（已保存到当前方案）"
                    } else {
                        ""
                    }
                ));
            }
            Ok(())
        }
    }
}

fn print_performance(output: &Output, mode: &Value) {
    output.heading("当前性能设置");
    let rate = mode["report_rate"].as_u64().unwrap_or(0) as u8;
    output.kv(
        "回报率",
        format!("{} Hz", eweadn_proto::polling_rate_hz(rate).unwrap_or(0)),
    );
    output.kv(
        "消抖",
        format!("{}/5", mode["debounce_level"].as_u64().unwrap_or(0)),
    );
    output.kv(
        "无线休眠",
        format!("{} 分钟", mode["sleep_time_min"].as_u64().unwrap_or(0)),
    );
    output.kv(
        "Win 锁",
        if mode["win_lock"].as_bool().unwrap_or(false) {
            "开启"
        } else {
            "关闭"
        },
    );
    output.kv(
        "系统模式",
        if mode["system_mode"].as_u64() == Some(1) {
            "macOS"
        } else {
            "Windows"
        },
    );
}

// ---------------------------------------------------------------------------
// daemon / service / doctor
// ---------------------------------------------------------------------------

fn daemon(context: &Context, command: DaemonCommand) -> Result<(), CliError> {
    match command {
        DaemonCommand::Status => {
            let running = client::probe(&context.socket);
            let mut hello = Value::Null;
            if running {
                hello = client::call_once(&context.socket, "hello", Value::Null)?;
            }
            let unit = systemd_unit_installed();
            let value = json!({
                "running": running,
                "socket": context.socket.display().to_string(),
                "pid": hello.get("pid").cloned().unwrap_or(Value::Null),
                "version": hello.get("version").cloned().unwrap_or(Value::Null),
                "mock": hello.get("mock").cloned().unwrap_or(Value::Null),
                "http": hello.get("http").cloned().unwrap_or(Value::Null),
                "systemd_unit_installed": unit,
            });
            if context.output.json {
                context.output.print_json(&value);
                return Ok(());
            }
            let output = &context.output;
            if running {
                output.success(&format!(
                    "守护进程运行中 · pid {} · v{} · {}",
                    hello["pid"].as_u64().unwrap_or(0),
                    text(&hello["version"], "?"),
                    text(&hello["socket_path"], "-")
                ));
                let http = &hello["http"];
                if http["enabled"].as_bool().unwrap_or(false) {
                    output.kv("HTTP API", format!("http://{}", text(&http["addr"], "-")));
                }
            } else {
                output.warn("守护进程未运行");
                output.kv("socket", context.socket.display().to_string());
                output.kv(
                    "启动",
                    if unit {
                        "systemctl --user start eweadnd".to_string()
                    } else {
                        "eweadn daemon start".to_string()
                    },
                );
                let pids = eweadnd_processes();
                if !pids.is_empty() {
                    output.warn(&format!(
                        "检测到残留 eweadnd 进程: {}（运行 `eweadn daemon clean` 清理）",
                        pids.iter()
                            .map(|pid| pid.to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                let holders = hidraw_holders();
                if !holders.is_empty() {
                    output.warn(&format!("hidraw 被占用: {}", holders.join("；")));
                }
            }
            Ok(())
        }
        DaemonCommand::Start => {
            if client::probe(&context.socket) {
                context.output.success("守护进程已在运行");
                return Ok(());
            }
            if systemd_unit_installed() {
                run_systemctl(&["start", SERVICE_UNIT])?;
            } else {
                spawn_daemon_process(context)?;
            }
            wait_for_daemon(&context.socket, Duration::from_secs(8))?;
            context.output.success("守护进程已启动");
            Ok(())
        }
        DaemonCommand::Stop => {
            if !client::probe(&context.socket) {
                if systemd_unit_installed() && systemd_active() {
                    run_systemctl(&["stop", SERVICE_UNIT])?;
                    context.output.success("systemd 服务已停止");
                } else {
                    context.output.warn("守护进程未运行");
                }
                return Ok(());
            }
            let _ = client::call_once(&context.socket, "daemon_shutdown", Value::Null);
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if !client::probe(&context.socket) {
                    context.output.success("守护进程已停止");
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            context
                .output
                .warn("守护进程未在 5 秒内退出，可尝试 systemctl --user stop eweadnd");
            Ok(())
        }
        DaemonCommand::Restart => {
            if client::probe(&context.socket) {
                let _ = client::call_once(&context.socket, "daemon_shutdown", Value::Null);
                std::thread::sleep(Duration::from_millis(300));
            }
            if systemd_unit_installed() {
                run_systemctl(&["restart", SERVICE_UNIT])?;
            } else {
                spawn_daemon_process(context)?;
            }
            wait_for_daemon(&context.socket, Duration::from_secs(8))?;
            context.output.success("守护进程已重启");
            Ok(())
        }
        DaemonCommand::Clean => {
            let output = &context.output;
            // 1) stop the systemd unit when installed
            if systemd_unit_installed() {
                let _ = run_systemctl(&["stop", SERVICE_UNIT]);
            }
            // 2) ask the reachable daemon to shut down cleanly
            if client::probe(&context.socket) {
                let _ = client::call_once(&context.socket, "daemon_shutdown", Value::Null);
            }
            // 3) terminate leftover eweadnd processes of this user
            let mut pids = eweadnd_processes();
            pids.retain(|pid| *pid != std::process::id() as u32);
            if pids.is_empty() {
                output.success("没有发现残留的 eweadnd 进程");
            } else {
                output.warn(&format!(
                    "正在结束残留进程: {}",
                    pids.iter()
                        .map(|pid| pid.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
                for pid in &pids {
                    unsafe {
                        libc::kill(*pid as libc::pid_t, libc::SIGTERM);
                    }
                }
                let deadline = Instant::now() + Duration::from_secs(3);
                while Instant::now() < deadline && !eweadnd_processes().is_empty() {
                    std::thread::sleep(Duration::from_millis(100));
                }
                let remaining = eweadnd_processes();
                for pid in &remaining {
                    unsafe {
                        libc::kill(*pid as libc::pid_t, libc::SIGKILL);
                    }
                }
                if remaining.is_empty() {
                    output.success("残留进程已全部结束");
                } else {
                    output.warn(&format!(
                        "仍有进程未退出: {}",
                        remaining
                            .iter()
                            .map(|pid| pid.to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            }
            // 4) remove a stale socket file if nothing is listening anymore
            if !client::probe(&context.socket) && context.socket.exists() {
                let _ = std::fs::remove_file(&context.socket);
            }
            // 5) report device holders that are not eweadnd
            let holders = hidraw_holders();
            if !holders.is_empty() {
                output.warn(&format!(
                    "仍有其它进程占用 hidraw 设备: {}",
                    holders.join("；")
                ));
            } else {
                output.success("hidraw 设备已释放");
            }
            output.line("现在可以运行 `eweadn daemon start` 或 `systemctl --user start eweadnd` 重新启动驱动");
            Ok(())
        }
        DaemonCommand::Log { lines } => {
            let output = ProcessCommand::new("journalctl")
                .args([
                    "--user",
                    "-u",
                    SERVICE_UNIT,
                    "-n",
                    &lines.to_string(),
                    "--no-pager",
                ])
                .output();
            match output {
                Ok(result) if result.status.success() => {
                    print!("{}", String::from_utf8_lossy(&result.stdout));
                    Ok(())
                }
                _ => {
                    let log = eweadn_config::paths::log_path();
                    if log.exists() {
                        let text = std::fs::read_to_string(&log)
                            .map_err(|error| CliError::other(format!("读取日志失败: {error}")))?;
                        let collected: Vec<&str> = text.lines().rev().take(lines).collect();
                        for line in collected.into_iter().rev() {
                            println!("{line}");
                        }
                        Ok(())
                    } else {
                        Err(CliError::other(
                            "没有可用的日志：服务未通过 systemd 运行，且没有日志文件",
                        ))
                    }
                }
            }
        }
    }
}

fn service(context: &Context, command: ServiceCommand) -> Result<(), CliError> {
    match command {
        ServiceCommand::Status => {
            let installed = systemd_unit_installed();
            let enabled = systemd_enabled();
            let active = systemd_active();
            let linger = linger_enabled();
            let udev = udev_rule_installed();
            let value = json!({
                "unit_installed": installed,
                "unit_path": systemd_unit_path().display().to_string(),
                "enabled": enabled,
                "active": active,
                "linger_enabled": linger,
                "udev_rule_installed": udev,
            });
            if context.output.json {
                context.output.print_json(&value);
                return Ok(());
            }
            let output = &context.output;
            output.heading("开机自启动状态");
            output.check(
                installed,
                "systemd 用户服务",
                &systemd_unit_path().display().to_string(),
            );
            output.check(
                enabled,
                "开机自启动",
                if enabled {
                    "已启用"
                } else {
                    "未启用（eweadn service enable）"
                },
            );
            output.check(active, "服务状态", if active { "运行中" } else { "未运行" });
            output.check(
                linger,
                "登录前启动 (linger)",
                if linger {
                    "已开启"
                } else {
                    "未开启（loginctl enable-linger）"
                },
            );
            output.check(
                udev,
                "udev 规则",
                if udev {
                    "已安装"
                } else {
                    "未安装（见 install.sh）"
                },
            );
            Ok(())
        }
        ServiceCommand::Enable => {
            run_systemctl(&["enable", SERVICE_UNIT])?;
            context.output.success("已设置开机自启动");
            Ok(())
        }
        ServiceCommand::Disable => {
            run_systemctl(&["disable", SERVICE_UNIT])?;
            context.output.success("已取消开机自启动");
            Ok(())
        }
        ServiceCommand::Start => {
            run_systemctl(&["start", SERVICE_UNIT])?;
            context.output.success("服务已启动");
            Ok(())
        }
        ServiceCommand::Stop => {
            run_systemctl(&["stop", SERVICE_UNIT])?;
            context.output.success("服务已停止");
            Ok(())
        }
        ServiceCommand::Restart => {
            run_systemctl(&["restart", SERVICE_UNIT])?;
            context.output.success("服务已重启");
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// doctor
// ---------------------------------------------------------------------------

struct DoctorCheck {
    label: String,
    state: CheckState,
    detail: String,
    hint: Option<String>,
}

impl DoctorCheck {
    fn new(
        label: impl Into<String>,
        state: CheckState,
        detail: impl Into<String>,
        hint: Option<String>,
    ) -> DoctorCheck {
        DoctorCheck {
            label: label.into(),
            state,
            detail: detail.into(),
            hint,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CheckState {
    Ok,
    Warn,
    Fail,
    Info,
}

impl serde::Serialize for DoctorCheck {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("DoctorCheck", 4)?;
        state.serialize_field("label", &self.label)?;
        state.serialize_field(
            "state",
            match self.state {
                CheckState::Ok => "ok",
                CheckState::Warn => "warn",
                CheckState::Fail => "fail",
                CheckState::Info => "info",
            },
        )?;
        state.serialize_field("detail", &self.detail)?;
        state.serialize_field("hint", &self.hint)?;
        state.end()
    }
}

fn doctor(context: &Context) -> Result<(), CliError> {
    let mut checks: Vec<DoctorCheck> = Vec::new();
    let socket = context.socket.clone();
    let running = client::probe(&socket);
    let hello = if running {
        client::call_once(&socket, "hello", Value::Null).ok()
    } else {
        None
    };
    checks.push(DoctorCheck::new(
        "守护进程",
        if running {
            CheckState::Ok
        } else {
            CheckState::Warn
        },
        if running {
            format!("运行中（{}）", socket.display())
        } else {
            "未运行".to_string()
        },
        Some("运行 `eweadn daemon start` 或 `systemctl --user start eweadnd`".to_string()),
    ));
    if let Some(hello) = &hello {
        checks.push(DoctorCheck::new(
            "版本",
            CheckState::Ok,
            format!(
                "eweadnd {}{}",
                hello["version"].as_str().unwrap_or("?"),
                if hello["mock"].as_bool().unwrap_or(false) {
                    "（模拟模式）"
                } else {
                    ""
                }
            ),
            None,
        ));
        let http = &hello["http"];
        checks.push(DoctorCheck::new(
            "HTTP API",
            if http["enabled"].as_bool().unwrap_or(false) {
                CheckState::Ok
            } else {
                CheckState::Info
            },
            if http["enabled"].as_bool().unwrap_or(false) {
                format!("http://{}", http["addr"].as_str().unwrap_or("-"))
            } else {
                "未启用".to_string()
            },
            Some("在设置中开启 HTTP API，或使用 eweadnd --http-port".to_string()),
        ));
    }

    if running {
        if let Ok(status) = client::call_once(&socket, "status", Value::Null) {
            let device = &status["device"];
            let state = device["state"].as_str().unwrap_or("unknown");
            let detail = device["detail"].as_str().unwrap_or("");
            let node = device["node"].as_str().unwrap_or("-");
            match state {
                "ready" => {
                    let firmware = device["info"]["firmware_version"].as_str().unwrap_or("?");
                    let model = device["info"]["model"].as_str().unwrap_or("EWEADN X87");
                    checks.push(DoctorCheck::new(
                        "设备连接",
                        CheckState::Ok,
                        format!("{model} · 固件 {firmware} · {node}"),
                        None,
                    ));
                }
                "error" => checks.push(DoctorCheck::new(
                    "设备连接",
                    CheckState::Fail,
                    detail.to_string(),
                    Some(
                        "运行 `eweadn daemon clean` 后重启服务；仍失败请查看 `eweadn daemon log`"
                            .to_string(),
                    ),
                )),
                _ => checks.push(DoctorCheck::new(
                    "设备连接",
                    CheckState::Warn,
                    if detail.is_empty() {
                        state.to_string()
                    } else {
                        format!("{state}: {detail}")
                    },
                    Some("插好键盘，并确认 udev 权限规则已生效".to_string()),
                )),
            }
        }
    }

    let devices = eweadn_hid::discover();
    if devices.is_empty() {
        if eweadn_hid::discovery::has_legacy_wired_x87() {
            checks.push(DoctorCheck::new(
                "设备发现",
                CheckState::Fail,
                "检测到有线 X87，但缺少 0xFF68:0x61 厂商接口（固件版本过旧）".to_string(),
                Some(
                    "旧版有线固件不提供 0xFF68:0x61 通道，无法安全改键；请先在官方工具中升级到 1.23 及以上固件"
                        .to_string(),
                ),
            ));
        } else {
            checks.push(DoctorCheck::new(
                "设备发现",
                CheckState::Fail,
                "没有找到 0c45:8006 / 0c45:fefe 的厂商接口".to_string(),
                Some("确认键盘已插好；2.4G 模式请检查接收器".to_string()),
            ));
        }
    } else {
        for device in &devices {
            checks.push(DoctorCheck::new(
                "设备发现",
                CheckState::Ok,
                format!(
                    "{} {:04x}:{:04x} ({}) usage={:04x}:{:02x}",
                    device.hidraw_name,
                    device.vendor_id,
                    device.product_id,
                    device.transport.label(),
                    device.usage_page,
                    device.usage
                ),
                None,
            ));
            checks.push(DoctorCheck::new(
                "设备节点",
                if device.node_present {
                    CheckState::Ok
                } else {
                    CheckState::Fail
                },
                format!(
                    "{} ({})",
                    device.node.display(),
                    if device.node_present {
                        "存在"
                    } else {
                        "不存在"
                    }
                ),
                Some("设备已枚举但 /dev 节点缺失：检查 hidraw 内核模块与 udev".to_string()),
            ));
            checks.push(DoctorCheck::new(
                "稳定链接",
                if device.stable_node.is_some() {
                    CheckState::Ok
                } else {
                    CheckState::Warn
                },
                match &device.stable_node {
                    Some(path) => path.display().to_string(),
                    None => "/dev/eweadn-hidraw 不存在".to_string(),
                },
                Some(
                    "运行 `./install.sh --system`（需要 root）重新加载 udev 规则，或执行 \
                     `udevadm trigger --subsystem-match=hidraw`；该链接仅方便调试，驱动不依赖它"
                        .to_string(),
                ),
            ));
        }
    }

    let udev = udev_rule_installed();
    checks.push(DoctorCheck::new(
        "udev 权限规则",
        if udev {
            CheckState::Ok
        } else {
            CheckState::Warn
        },
        if udev {
            UDEV_RULE_PATH.to_string()
        } else {
            format!("未安装（{UDEV_RULE_PATH} 不存在）")
        },
        Some("运行 sudo ./install.sh --system 安装规则并把用户加入 eweadn 组".to_string()),
    ));

    let group = eweadn_group_status();
    checks.push(match group {
        GroupStatus::Active => DoctorCheck::new(
            "用户组",
            CheckState::Ok,
            "当前登录会话已具备 eweadn 组权限".to_string(),
            None,
        ),
        GroupStatus::PendingRelogin => DoctorCheck::new(
            "用户组",
            CheckState::Warn,
            "已加入 eweadn 组，但当前登录会话尚未生效（请注销并重新登录）".to_string(),
            Some("注销桌面并重新登录后，当前会话才会继承 eweadn 组权限".to_string()),
        ),
        GroupStatus::Missing => DoctorCheck::new(
            "用户组",
            CheckState::Warn,
            "当前用户不在 eweadn 组".to_string(),
            Some("运行 sudo ./install.sh --system 加入 eweadn 组，并注销重新登录".to_string()),
        ),
    });

    let config_path = hello
        .as_ref()
        .and_then(|hello| hello["config_path"].as_str())
        .map(PathBuf::from)
        .unwrap_or_else(eweadn_config::paths::config_path);
    match eweadn_config::ConfigStore::load(&config_path) {
        Ok(store) => {
            let mode = std::fs::metadata(store.path())
                .ok()
                .map(|meta| {
                    use std::os::unix::fs::PermissionsExt;
                    meta.permissions().mode() & 0o777
                })
                .unwrap_or(0);
            checks.push(DoctorCheck::new(
                "配置文件",
                CheckState::Ok,
                format!(
                    "{}（{} 个方案，权限 {:o}）",
                    config_path.display(),
                    store.config().profiles.len(),
                    mode
                ),
                if mode & 0o077 != 0 {
                    Some("配置文件权限过宽，建议 chmod 600".to_string())
                } else {
                    None
                },
            ));
        }
        Err(error) => {
            checks.push(DoctorCheck::new(
                "配置文件",
                CheckState::Fail,
                format!("{}: {error}", config_path.display()),
                Some("删除损坏的配置文件后重新启动守护进程".to_string()),
            ));
        }
    }

    let unit = systemd_unit_installed();
    checks.push(DoctorCheck::new(
        "systemd 用户服务",
        if unit {
            CheckState::Ok
        } else {
            CheckState::Warn
        },
        if unit {
            systemd_unit_path().display().to_string()
        } else {
            "未安装".to_string()
        },
        Some("./install.sh（勿使用 sudo）可安装 systemd 用户自启动服务".to_string()),
    ));
    let enabled = systemd_enabled();
    checks.push(DoctorCheck::new(
        "开机自启动",
        if enabled {
            CheckState::Ok
        } else {
            CheckState::Warn
        },
        if enabled {
            "已启用".to_string()
        } else {
            "未启用".to_string()
        },
        Some("运行 `eweadn service enable` 启用".to_string()),
    ));
    let linger = linger_enabled();
    checks.push(DoctorCheck::new(
        "登录前启动 (linger)",
        if linger {
            CheckState::Ok
        } else {
            CheckState::Info
        },
        if linger {
            "已开启".to_string()
        } else {
            "未开启（仅登录后自动启动）".to_string()
        },
        Some("loginctl enable-linger 可让服务在登录前启动".to_string()),
    ));

    let daemon_pids = eweadnd_processes();
    let running_pid = hello
        .as_ref()
        .and_then(|hello| hello["pid"].as_u64())
        .map(|pid| pid as u32);
    let extra_pids: Vec<u32> = daemon_pids
        .iter()
        .copied()
        .filter(|pid| Some(*pid) != running_pid)
        .collect();
    if extra_pids.is_empty() {
        checks.push(DoctorCheck::new(
            "驱动实例",
            CheckState::Ok,
            if daemon_pids.len() <= 1 {
                format!("{} 个 eweadnd 进程", daemon_pids.len())
            } else {
                format!("检测到 {} 个 eweadnd 进程", daemon_pids.len())
            },
            None,
        ));
    } else {
        checks.push(DoctorCheck::new(
            "驱动实例",
            CheckState::Fail,
            format!(
                "发现 {} 个多余的 eweadnd 进程: {}",
                extra_pids.len(),
                extra_pids
                    .iter()
                    .map(|pid| pid.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Some("运行 `eweadn daemon clean` 结束残留实例后重启服务".to_string()),
        ));
    }
    let holders = hidraw_holders();
    let holder_conflicts: Vec<&String> = holders
        .iter()
        .filter(|line| {
            // Lines look like "1234 (eweadnd) -> /dev/hidraw3"; ignore our daemons.
            let pid = line
                .split_whitespace()
                .next()
                .and_then(|value| value.parse::<u32>().ok());
            match pid {
                Some(pid) => !daemon_pids.contains(&pid),
                None => true,
            }
        })
        .collect();
    if holder_conflicts.is_empty() {
        checks.push(DoctorCheck::new(
            "hidraw 占用",
            CheckState::Ok,
            "没有其它进程占用键盘设备".to_string(),
            None,
        ));
    } else {
        checks.push(DoctorCheck::new(
            "hidraw 占用",
            CheckState::Fail,
            format!(
                "以下进程占用 hidraw: {}",
                holder_conflicts
                    .iter()
                    .map(|line| line.as_str())
                    .collect::<Vec<_>>()
                    .join("；")
            ),
            Some("运行 `eweadn daemon clean` 或结束上述进程后重试".to_string()),
        ));
    }

    if context.output.json {
        let value =
            serde_json::to_value(&checks).map_err(|error| CliError::other(error.to_string()))?;
        context.output.print_json(&value);
        return Ok(());
    }
    let output = &context.output;
    output.heading("环境诊断");
    let mut failures = 0usize;
    let mut warnings = 0usize;
    for check in &checks {
        let mark = match check.state {
            CheckState::Ok => output.green("✓"),
            CheckState::Warn => {
                warnings += 1;
                output.yellow("!")
            }
            CheckState::Fail => {
                failures += 1;
                output.red("✗")
            }
            CheckState::Info => output.blue("i"),
        };
        output.line(format!("  {mark} {:<22} {}", check.label, check.detail));
        if let Some(hint) = &check.hint {
            if check.state != CheckState::Ok {
                output.line(format!("      {}", output.dim(hint)));
            }
        }
    }
    output.blank();
    if failures > 0 {
        output.error(&format!("发现 {failures} 个问题、{warnings} 个警告"));
        std::process::exit(1);
    } else if warnings > 0 {
        output.warn(&format!("发现 {warnings} 个警告，驱动可以工作但建议修复"));
    } else {
        output.success("一切正常，驱动已就绪");
    }
    Ok(())
}

/// Human readable battery / power state.
///
/// Wired firmware often reports `battery_level=0` together with
/// `charge_status=full`; `battery_percent` from the daemon normalizes that to
/// 100 and this helper turns it into user facing text.
fn battery_text(info: &Value) -> String {
    let full = info.get("charge_status").and_then(Value::as_u64) == Some(2);
    let charging = info.get("charge_status").and_then(Value::as_u64) == Some(1);
    let wired = info.get("work_mode").and_then(Value::as_u64) == Some(0);
    let level = info
        .get("battery_percent")
        .and_then(Value::as_u64)
        .map(|value| value.min(100));
    if wired {
        // USB does not carry battery capacity data; do not invent a percentage.
        return if charging {
            "USB 供电 · 充电中".to_string()
        } else {
            "USB 供电（电量不可读）".to_string()
        };
    }
    match level {
        Some(level) => {
            if full {
                format!("已充满 · {level}%")
            } else if charging {
                format!("充电中 · {level}%")
            } else {
                format!("{level}%")
            }
        }
        None => {
            if full {
                "已充满".to_string()
            } else if charging {
                "充电中".to_string()
            } else {
                "未读取".to_string()
            }
        }
    }
}

// ---------------------------------------------------------------------------
// update
// ---------------------------------------------------------------------------

fn update(context: &Context, command: UpdateCommand) -> Result<(), CliError> {
    match command {
        UpdateCommand::Check { repo } => update_check(context, repo),
        UpdateCommand::Install {
            repo,
            dir,
            no_restart,
            yes,
        } => update_install(context, repo, dir, no_restart, yes),
    }
}

fn update_check(context: &Context, repo: Option<String>) -> Result<(), CliError> {
    let repo = repo.unwrap_or_else(eweadn_update::repo);
    let availability = eweadn_update::check(&repo, eweadn_update::current_version())
        .map_err(|error| CliError::other(error.to_string()))?;
    let value = serde_json::to_value(&availability)
        .map_err(|error| CliError::other(format!("无法序列化更新信息: {error}")))?;
    if context.output.json {
        let mut value = value;
        if let Value::Object(ref mut map) = value {
            map.insert("repo".to_string(), Value::String(repo));
        }
        context.output.print_json(&value);
        return Ok(());
    }
    let output = &context.output;
    output.heading("软件更新");
    output.kv("仓库", repo);
    output.kv("当前版本", availability.current_version.clone());
    match availability.state {
        eweadn_update::UpdateState::NoReleases => {
            output.warn("该仓库尚未发布任何 Release，暂时无法通过 GitHub 更新");
        }
        eweadn_update::UpdateState::UpToDate => {
            output.success(&format!(
                "已是最新版本{}",
                availability
                    .latest_version
                    .as_deref()
                    .map(|version| format!("（{version}）"))
                    .unwrap_or_default()
            ));
        }
        eweadn_update::UpdateState::Available => {
            output.warn(&format!(
                "发现新版本 {}（当前 {}）",
                availability.latest_version.as_deref().unwrap_or("?"),
                availability.current_version
            ));
            if let Some(url) = &availability.url {
                output.kv("发布页", url);
            }
            for asset in &availability.assets {
                output.kv("资产", &asset.name);
            }
            output.line("");
            output.line("安装更新：eweadn update install --yes");
        }
    }
    Ok(())
}

fn update_install(
    context: &Context,
    repo: Option<String>,
    dir: Option<PathBuf>,
    no_restart: bool,
    yes: bool,
) -> Result<(), CliError> {
    if !yes {
        return Err(CliError::other(
            "更新会替换当前的 eweadn / eweadnd / eweadn-gui；确认后请加 --yes",
        ));
    }
    let repo = repo.unwrap_or_else(eweadn_update::repo);
    let availability = eweadn_update::check(&repo, eweadn_update::current_version())
        .map_err(|error| CliError::other(error.to_string()))?;
    if !availability.available() {
        if context.output.json {
            context.output.print_json(&serde_json::json!({
                "repo": repo,
                "updated": false,
                "state": availability.state,
                "current_version": availability.current_version,
                "latest_version": availability.latest_version,
            }));
        } else {
            context.output.success("已经是最新版本，无需更新");
        }
        return Ok(());
    }
    if !context.output.json {
        context.output.line(format!(
            "正在下载并校验 {}（当前 {}）…",
            availability.latest_version.as_deref().unwrap_or("?"),
            availability.current_version
        ));
    }
    let report = eweadn_update::install(&availability, dir.as_deref())
        .map_err(|error| CliError::other(error.to_string()))?;

    let mut restart_message = None;
    if !no_restart {
        restart_message = Some(restart_daemon_after_update(context)?);
    }
    if context.output.json {
        context.output.print_json(&serde_json::json!({
            "repo": repo,
            "updated": true,
            "version": report.version,
            "previous_version": report.previous_version,
            "tag": report.tag,
            "target_dir": report.target_dir,
            "installed": report.installed,
            "daemon_restart": restart_message,
        }));
    } else {
        context.output.success(&format!(
            "已安装 {}（原 {}）到 {}",
            report.version, report.previous_version, report.target_dir
        ));
        if let Some(message) = restart_message {
            context.output.success(&message);
        } else {
            context.output.warn("已跳过守护进程重启（--no-restart）");
        }
        context
            .output
            .line("桌面界面需要关闭后重新打开才能使用新版本。");
    }
    Ok(())
}

fn restart_daemon_after_update(context: &Context) -> Result<String, CliError> {
    if systemd_unit_installed() {
        run_systemctl(&["restart", SERVICE_UNIT])?;
        wait_for_daemon(&context.socket, Duration::from_secs(12))?;
        return Ok("已重启 systemd 用户服务 eweadnd".to_string());
    }
    if client::probe(&context.socket) {
        let _ = client::call_once(&context.socket, "daemon_shutdown", Value::Null);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && client::probe(&context.socket) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    spawn_daemon_process(context)?;
    wait_for_daemon(&context.socket, Duration::from_secs(10))?;
    Ok("已重启守护进程".to_string())
}

// ---------------------------------------------------------------------------
// /proc diagnostics
// ---------------------------------------------------------------------------

fn proc_pids() -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
        .collect()
}

fn process_owned_by_me(pid: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(format!("/proc/{pid}"))
        .map(|metadata| metadata.uid() == unsafe { libc::geteuid() })
        .unwrap_or(false)
}

fn eweadnd_processes() -> Vec<u32> {
    let current = std::process::id();
    let mut pids = Vec::new();
    for pid in proc_pids() {
        if pid == current || !process_owned_by_me(pid) {
            continue;
        }
        let name = std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .map(|text| text.trim().to_string())
            .unwrap_or_default();
        let exe = std::fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .and_then(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().to_string())
            })
            .unwrap_or_default();
        let exe = exe.trim_end_matches(" (deleted)").to_string();
        if exe == "eweadnd" || name == "eweadnd" {
            pids.push(pid);
        }
    }
    pids.sort_unstable();
    pids
}

/// Human readable "pid (comm) -> /dev/hidrawN" lines for current user.
fn hidraw_holders() -> Vec<String> {
    let mut lines = Vec::new();
    for pid in proc_pids() {
        if !process_owned_by_me(pid) {
            continue;
        }
        let name = std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .map(|text| text.trim().to_string())
            .unwrap_or_else(|_| "?".to_string());
        let Ok(entries) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
            continue;
        };
        for entry in entries.flatten() {
            if let Ok(target) = std::fs::read_link(entry.path()) {
                let target = target.to_string_lossy().to_string();
                if target.contains("hidraw") {
                    let line = format!("{pid} ({name}) -> {target}");
                    if !lines.contains(&line) {
                        lines.push(line);
                    }
                }
            }
        }
    }
    lines.sort();
    lines
}

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

fn text(value: &Value, fallback: &str) -> String {
    value
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| fallback.to_string())
}

fn format_duration(seconds: u64) -> String {
    if seconds < 60 {
        return format!("{seconds}秒");
    }
    let minutes = seconds / 60;
    let hours = minutes / 60;
    let days = hours / 24;
    if days > 0 {
        format!("{days}天{}小时", hours % 24)
    } else if hours > 0 {
        format!("{hours}小时{}分", minutes % 60)
    } else {
        format!("{minutes}分{}秒", seconds % 60)
    }
}

fn confirm(prompt: &str, expected: &str) -> Result<bool, CliError> {
    if !std::io::stdin().is_terminal() {
        return Err(CliError::other(
            "非交互式环境，请追加 --yes 明确确认（写入设备属于危险操作）",
        ));
    }
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|error| CliError::other(format!("读取输入失败: {error}")))?;
    Ok(line.trim().eq_ignore_ascii_case(expected))
}

fn spawn_daemon_process(context: &Context) -> Result<(), CliError> {
    let binary = client::find_daemon_binary()?;
    let mut command = ProcessCommand::new(binary);
    command
        .arg("--socket")
        .arg(&context.socket)
        .arg("--log")
        .arg("info")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if context.mock {
        command.arg("--mock");
    }
    command
        .spawn()
        .map_err(|error| CliError::other(format!("无法启动 eweadnd: {error}")))?;
    Ok(())
}

fn wait_for_daemon(socket: &Path, timeout: Duration) -> Result<(), CliError> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if client::probe(socket) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(CliError::other(format!(
        "等待守护进程启动超时（{}），请查看 `eweadn daemon log`",
        socket.display()
    )))
}

fn udev_rule_installed() -> bool {
    Path::new(UDEV_RULE_PATH).exists()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GroupStatus {
    Active,
    PendingRelogin,
    Missing,
}

fn eweadn_group_status() -> GroupStatus {
    let Some(target) = group_id_named("eweadn") else {
        return GroupStatus::Missing;
    };
    if unsafe { libc::getegid() } == target {
        return GroupStatus::Active;
    }
    let count = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    if count > 0 {
        let mut groups = vec![0 as libc::gid_t; count as usize];
        let got = unsafe { libc::getgroups(count, groups.as_mut_ptr()) };
        if got > 0 && groups[..got as usize].contains(&target) {
            return GroupStatus::Active;
        }
    }
    if let Ok(contents) = std::fs::read_to_string("/etc/group") {
        if let Some(line) = contents.lines().find(|line| line.starts_with("eweadn:")) {
            let user = std::env::var("USER")
                .or_else(|_| std::env::var("LOGNAME"))
                .unwrap_or_default();
            if !user.is_empty()
                && line
                    .rsplit_once(':')
                    .map(|(_, members)| members.split(',').any(|member| member == user))
                    .unwrap_or(false)
            {
                return GroupStatus::PendingRelogin;
            }
        }
    }
    GroupStatus::Missing
}

fn group_id_named(name: &str) -> Option<libc::gid_t> {
    let contents = std::fs::read_to_string("/etc/group").ok()?;
    for line in contents.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        if fields.len() >= 3 && fields[0] == name {
            return fields[2].parse().ok();
        }
    }
    None
}

fn systemd_unit_path() -> PathBuf {
    eweadn_config::paths::systemd_user_dir().join(SERVICE_UNIT)
}

fn systemd_unit_installed() -> bool {
    systemd_unit_path().exists()
}

fn ensure_systemd_daemon_dirs() {
    use std::os::unix::fs::DirBuilderExt;
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    let _ = builder.create(eweadn_config::paths::config_dir());
    let _ = builder.create(eweadn_config::paths::state_dir());
}

fn run_systemctl(args: &[&str]) -> Result<(), CliError> {
    if !systemd_unit_installed() {
        return Err(CliError::other(format!(
            "systemd 用户服务未安装（{}）。请先运行 install.sh",
            systemd_unit_path().display()
        )));
    }
    if args
        .iter()
        .any(|arg| matches!(*arg, "start" | "restart" | "enable"))
    {
        ensure_systemd_daemon_dirs();
    }
    let output = ProcessCommand::new("systemctl")
        .arg("--user")
        .args(args)
        .output()
        .map_err(|error| CliError::other(format!("无法执行 systemctl: {error}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(CliError::other(format!(
            "systemctl --user {} 失败: {}",
            args.join(" "),
            stderr.trim()
        )));
    }
    Ok(())
}

fn systemctl_query(args: &[&str]) -> Option<String> {
    let output = ProcessCommand::new("systemctl")
        .arg("--user")
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn systemd_enabled() -> bool {
    systemctl_query(&["is-enabled", SERVICE_UNIT]).as_deref() == Some("enabled")
}

fn systemd_active() -> bool {
    systemctl_query(&["is-active", SERVICE_UNIT]).as_deref() == Some("active")
}

fn linger_enabled() -> bool {
    let user = std::env::var("USER").unwrap_or_default();
    let output = ProcessCommand::new("loginctl")
        .args(["show-user", &user, "-p", "Linger"])
        .output();
    match output {
        Ok(result) if result.status.success() => {
            String::from_utf8_lossy(&result.stdout).trim() == "Linger=yes"
        }
        _ => false,
    }
}
