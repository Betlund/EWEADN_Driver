//! HTTP JSON API router.
//!
//! The API is versioned under `/v1`, binds to loopback only and optionally
//! requires a bearer token.  Write endpoints are intentionally not CORS
//! enabled: browser cross-origin requests are rejected, so a malicious website
//! cannot silently reconfigure the keyboard.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::daemon::Daemon;

/// Maximum accepted JSON body size.
pub const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

/// Parsed HTTP request.
#[derive(Debug, Clone)]
pub struct Request {
    /// HTTP method in upper case.
    pub method: String,
    /// Path segments with percent decoding applied.
    pub segments: Vec<String>,
    /// Lower-case query parameters.
    pub query: BTreeMap<String, String>,
    /// Lower-case header names.
    pub headers: BTreeMap<String, String>,
    /// Raw request body.
    pub body: Vec<u8>,
}

impl Request {
    /// Parse the path and query string of a request.
    pub fn from_parts(
        method: impl Into<String>,
        target: &str,
        headers: BTreeMap<String, String>,
        body: Vec<u8>,
    ) -> Request {
        let (path, query_string) = target.split_once('?').unwrap_or((target, ""));
        let segments = path
            .split('/')
            .filter(|segment| !segment.is_empty())
            .map(percent_decode)
            .collect();
        let mut query = BTreeMap::new();
        for pair in query_string.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            query.insert(percent_decode(key), percent_decode(value));
        }
        Request {
            method: method.into().to_ascii_uppercase(),
            segments,
            query,
            headers,
            body,
        }
    }

    /// Whether a flag query parameter is truthy.
    pub fn query_flag(&self, key: &str) -> bool {
        self.query
            .get(key)
            .map(|value| matches!(value.as_str(), "1" | "true" | "yes" | "on"))
            .unwrap_or(false)
    }

    /// Deserialize the JSON body (empty body decodes to `T::default()` when
    /// `T: Default`).
    pub fn json_body<T: DeserializeOwned>(&self) -> Result<T, String> {
        serde_json::from_slice(&self.body).map_err(|error| format!("请求 JSON 无效: {error}"))
    }

    /// Header lookup.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    fn content_type_is_json(&self) -> bool {
        self.header("content-type")
            .map(|value| value.to_ascii_lowercase().starts_with("application/json"))
            .unwrap_or(false)
    }
}

/// HTTP response.
#[derive(Debug, Clone)]
pub struct Response {
    /// Status code.
    pub status: u16,
    /// JSON body.
    pub body: Value,
    /// Extra headers (name, value).
    pub headers: Vec<(&'static str, String)>,
}

impl Response {
    /// JSON success response.
    pub fn ok(body: Value) -> Response {
        Response {
            status: 200,
            body,
            headers: Vec::new(),
        }
    }

    /// JSON error response.
    pub fn error(status: u16, message: impl Into<String>) -> Response {
        let mut response = Response {
            status,
            body: json!({ "error": message.into() }),
            headers: Vec::new(),
        };
        if status == 401 {
            response
                .headers
                .push(("WWW-Authenticate", "Bearer".to_string()));
        }
        if status == 405 {
            response
                .headers
                .push(("Allow", "GET, POST, PATCH, DELETE".to_string()));
        }
        response
    }

    /// Response without a body.
    pub fn no_content(status: u16) -> Response {
        Response {
            status,
            body: Value::Null,
            headers: Vec::new(),
        }
    }
}

/// Route a parsed request.
pub fn handle(daemon: &Daemon, request: &Request) -> Response {
    if request.method == "OPTIONS" {
        // Deliberately no CORS headers: browsers must not call the driver API.
        return Response::no_content(204);
    }

    if let Some(host) = request.header("host") {
        if !is_loopback_host(host) {
            return Response::error(403, "HTTP API 仅允许本机回环地址访问");
        }
    }

    let token = daemon.auth_token();
    let has_origin = request.header("origin").is_some();
    let path_is_health = request.segments == ["v1", "health"];
    if !token.is_empty() && !path_is_health && !bearer_matches(request, &token) {
        return Response::error(401, "需要 Authorization: Bearer <token>");
    }
    if has_origin && !path_is_health {
        return Response::error(
            403,
            "出于安全原因，HTTP API 拒绝浏览器跨源请求；请通过本机 CLI 或守护进程使用",
        );
    }

    match (request.method.as_str(), request.segments.as_slice()) {
        ("GET", []) => Response::ok(index()),
        ("GET", [v1, health]) if v1 == "v1" && health == "health" => {
            let status = daemon.status_value();
            Response::ok(json!({
                "status": "ok",
                "version": daemon.version,
                "pid": std::process::id(),
                "uptime_s": daemon.uptime_s(),
                "device_state": status["device"]["state"],
            }))
        }
        ("GET", [v1, status]) if v1 == "v1" && status == "status" => {
            Response::ok(daemon.status_value())
        }
        ("GET", [v1, name]) if v1 == "v1" && name == "catalog" => Response::ok(catalog_value()),
        ("GET", [v1, device]) if v1 == "v1" && device == "device" => {
            call(daemon, "device_state", Value::Null)
        }
        ("POST", [v1, device, refresh])
            if v1 == "v1" && device == "device" && refresh == "refresh" =>
        {
            call(daemon, "device_refresh", Value::Null)
        }
        ("GET", [v1, device, keys]) if v1 == "v1" && device == "device" && keys == "keys" => {
            call(daemon, "device_keys", Value::Null)
        }
        ("POST", [v1, device, reset])
            if v1 == "v1" && device == "device" && reset == "factory-reset" =>
        {
            let params = json!({ "confirm": request.query_flag("confirm") });
            call(daemon, "device_factory_reset", params)
        }
        ("GET", [v1, led]) if v1 == "v1" && led == "led" => {
            call(daemon, "lighting_state", Value::Null)
        }
        ("POST", [v1, led]) if v1 == "v1" && led == "led" => match request.json_body::<Value>() {
            Ok(body) => call(daemon, "device_set_led", json!({ "led": body })),
            Err(error) => Response::error(400, error),
        },
        ("POST", [v1, led, action]) if v1 == "v1" && led == "led" && action == "off" => {
            call(daemon, "lighting_set_enabled", json!({ "enabled": false }))
        }
        ("POST", [v1, led, action]) if v1 == "v1" && led == "led" && action == "on" => {
            call(daemon, "lighting_set_enabled", json!({ "enabled": true }))
        }
        ("GET", [v1, performance]) if v1 == "v1" && performance == "performance" => {
            match daemon.dispatch("device_state", Value::Null) {
                Ok(device) => Response::ok(json!({
                    "game_mode": device
                        .pointer("/device/hardware/game_mode")
                        .cloned()
                        .unwrap_or(Value::Null)
                })),
                Err(error) => Response::error(503, error),
            }
        }
        ("POST", [v1, performance]) if v1 == "v1" && performance == "performance" => {
            match request.json_body::<Value>() {
                Ok(body) => call(daemon, "device_set_game_mode", json!({ "game_mode": body })),
                Err(error) => Response::error(400, error),
            }
        }
        ("GET", [v1, profiles]) if v1 == "v1" && profiles == "profiles" => {
            call(daemon, "profiles_list", Value::Null)
        }
        ("POST", [v1, profiles]) if v1 == "v1" && profiles == "profiles" => {
            if !request.body.is_empty() && !request.content_type_is_json() {
                return Response::error(415, "Content-Type 必须是 application/json");
            }
            match request.json_body::<Value>() {
                Ok(body) => call(daemon, "profile_create", body),
                Err(_) => call(daemon, "profile_create", Value::Null),
            }
        }
        ("POST", [v1, profiles, import])
            if v1 == "v1" && profiles == "profiles" && import == "import" =>
        {
            let params = match serde_json::from_slice::<Value>(&request.body) {
                Ok(Value::Object(map)) if map.contains_key("json") => Value::Object(map),
                Ok(other) => json!({ "json": other.to_string() }),
                Err(error) => return Response::error(400, format!("请求 JSON 无效: {error}")),
            };
            call(daemon, "profile_import", params)
        }
        ("GET", [v1, profiles, id]) if v1 == "v1" && profiles == "profiles" => {
            call(daemon, "profile_get", json!({ "id": id }))
        }
        ("PATCH", [v1, profiles, id]) if v1 == "v1" && profiles == "profiles" => {
            if !request.content_type_is_json() {
                return Response::error(415, "Content-Type 必须是 application/json");
            }
            match request.json_body::<Value>() {
                Ok(patch) => call(
                    daemon,
                    "profile_update",
                    json!({ "id": id, "patch": patch }),
                ),
                Err(error) => Response::error(400, error),
            }
        }
        ("DELETE", [v1, profiles, id]) if v1 == "v1" && profiles == "profiles" => {
            call(daemon, "profile_delete", json!({ "id": id }))
        }
        ("POST", [v1, profiles, id, activate])
            if v1 == "v1" && profiles == "profiles" && activate == "activate" =>
        {
            call(daemon, "profile_activate", json!({ "id": id }))
        }
        ("GET", [v1, profiles, id, export])
            if v1 == "v1" && profiles == "profiles" && export == "export" =>
        {
            call(daemon, "profile_export", json!({ "id": id }))
        }
        ("GET", [v1, settings]) if v1 == "v1" && settings == "settings" => {
            call(daemon, "settings_get", Value::Null)
        }
        ("PATCH", [v1, settings]) if v1 == "v1" && settings == "settings" => {
            if !request.content_type_is_json() {
                return Response::error(415, "Content-Type 必须是 application/json");
            }
            match request.json_body::<Value>() {
                Ok(patch) => call(daemon, "settings_update", json!({ "patch": patch })),
                Err(error) => Response::error(400, error),
            }
        }
        ("POST", [v1, daemon_path, shutdown])
            if v1 == "v1" && daemon_path == "daemon" && shutdown == "shutdown" =>
        {
            if !request.query_flag("confirm") {
                return Response::error(400, "需要 confirm=true");
            }
            call(daemon, "daemon_shutdown", Value::Null)
        }
        (method, segments) => {
            let known = segments.first().map(String::as_str) == Some("v1");
            if known {
                Response::error(404, format!("未知接口: {method} /{}", segments.join("/")))
            } else {
                Response::error(404, "未知路径，请访问 / 查看接口索引")
            }
        }
    }
}

fn is_loopback_host(host: &str) -> bool {
    let host = host.trim();
    if let Some(after_open) = host.strip_prefix('[') {
        let Some((addr, rest)) = after_open.split_once(']') else {
            return false;
        };
        let port_ok = rest.is_empty()
            || rest
                .strip_prefix(':')
                .is_some_and(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()));
        return port_ok && addr == "::1";
    }
    let name = match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    name.eq_ignore_ascii_case("127.0.0.1") || name.eq_ignore_ascii_case("localhost")
}

fn call(daemon: &Daemon, method: &str, params: Value) -> Response {
    match daemon.dispatch(method, params) {
        Ok(value) => Response::ok(value),
        Err(error) => Response::error(400, error),
    }
}

fn bearer_matches(request: &Request, token: &str) -> bool {
    let Some(header) = request.header("authorization") else {
        return false;
    };
    let Some(value) = header.strip_prefix("Bearer ") else {
        return false;
    };
    constant_time_eq(value.as_bytes(), token.as_bytes())
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0u8;
    for (a, b) in left.iter().zip(right.iter()) {
        difference |= a ^ b;
    }
    difference == 0
}

fn catalog_value() -> Value {
    static CATALOG: OnceLock<Value> = OnceLock::new();
    CATALOG
        .get_or_init(|| {
            let keymap: Value =
                serde_json::from_str(eweadn_proto::keymap_json()).unwrap_or(Value::Null);
            let actions: Value =
                serde_json::from_str(eweadn_proto::catalog_json()).unwrap_or(Value::Null);
            json!({ "keymap": keymap, "actions": actions })
        })
        .clone()
}

fn index() -> Value {
    json!({
        "name": "eweadn-driver",
        "schema": 1,
        "description": "前行者 EWEADN X87 键盘 Linux 驱动 HTTP JSON API（读写）",
        "auth": "可选 Authorization: Bearer <token>",
        "endpoints": [
            {"method": "GET",   "path": "/v1/health", "description": "存活检查（无需鉴权）"},
            {"method": "GET",   "path": "/v1/status", "description": "完整状态：设备、方案、设置、应用进度"},
            {"method": "GET",   "path": "/v1/catalog", "description": "键位 / 动作 / 灯效目录"},
            {"method": "GET",   "path": "/v1/device", "description": "设备状态与当前硬件配置"},
            {"method": "POST",  "path": "/v1/device/refresh", "description": "从键盘重新读取状态"},
            {"method": "GET",   "path": "/v1/device/keys", "description": "读取完整 128 槽按键表"},
            {"method": "POST",  "path": "/v1/device/factory-reset?confirm=true", "description": "恢复出厂设置"},
            {"method": "GET",   "path": "/v1/led", "description": "读取灯效（实际硬件 / 方案 / 外部关闭状态）"},
            {"method": "POST",  "path": "/v1/led", "description": "写入灯效（body 为 LedEffect，同时清除外部关闭状态）"},
            {"method": "POST",  "path": "/v1/led/off", "description": "外部关闭灯效（不改方案；重连/自动应用仍保持关闭）"},
            {"method": "POST",  "path": "/v1/led/on", "description": "恢复当前方案的灯效"},
            {"method": "GET",   "path": "/v1/performance", "description": "读取性能配置"},
            {"method": "POST",  "path": "/v1/performance", "description": "写入性能配置"},
            {"method": "GET",   "path": "/v1/profiles", "description": "列出配置方案"},
            {"method": "POST",  "path": "/v1/profiles", "description": "新建方案"},
            {"method": "GET",   "path": "/v1/profiles/{id}", "description": "读取方案"},
            {"method": "PATCH", "path": "/v1/profiles/{id}", "description": "修改方案"},
            {"method": "DELETE","path": "/v1/profiles/{id}", "description": "删除方案"},
            {"method": "POST",  "path": "/v1/profiles/{id}/activate", "description": "切换并下发方案"},
            {"method": "GET",   "path": "/v1/profiles/{id}/export", "description": "导出方案 JSON"},
            {"method": "POST",  "path": "/v1/profiles/import", "description": "导入方案"},
            {"method": "GET",   "path": "/v1/settings", "description": "读取设置"},
            {"method": "PATCH", "path": "/v1/settings", "description": "修改设置"},
            {"method": "POST",  "path": "/v1/daemon/shutdown?confirm=true", "description": "停止守护进程"}
        ]
    })
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let high = (bytes[index + 1] as char).to_digit(16);
                let low = (bytes[index + 2] as char).to_digit(16);
                if let (Some(high), Some(low)) = (high, low) {
                    output.push((high * 16 + low) as u8);
                    index += 3;
                    continue;
                }
                output.push(bytes[index]);
                index += 1;
            }
            b'+' => {
                output.push(b' ');
                index += 1;
            }
            byte => {
                output.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&output).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::{start, HttpMode, StartOptions};
    use std::sync::Arc;

    struct TestDaemon {
        handle: Option<crate::daemon::DaemonHandle>,
        directory: tempfile::TempDir,
    }

    impl TestDaemon {
        fn new() -> TestDaemon {
            let directory = tempfile::tempdir().unwrap();
            let options = StartOptions {
                mock: true,
                socket_path: directory.path().join("daemon.sock"),
                config_path: directory.path().join("config.json"),
                http: HttpMode::Disabled,
            };
            let handle = start(options).expect("daemon starts");
            let daemon = Arc::clone(&handle.daemon);
            // Wait until the mock device is ready and the initial profile applied.
            for _ in 0..100 {
                let ready =
                    daemon.cache.read().unwrap().device.state == crate::types::DeviceState::Ready;
                if ready {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            TestDaemon {
                handle: Some(handle),
                directory,
            }
        }

        fn daemon(&self) -> Arc<crate::daemon::Daemon> {
            Arc::clone(&self.handle.as_ref().unwrap().daemon)
        }
    }

    impl Drop for TestDaemon {
        fn drop(&mut self) {
            if let Some(handle) = self.handle.take() {
                handle.shutdown();
            }
            let _ = self.directory.path();
        }
    }

    fn request(method: &str, target: &str) -> Request {
        Request::from_parts(method, target, BTreeMap::new(), Vec::new())
    }

    fn json_request(method: &str, target: &str, body: &str) -> Request {
        let mut headers = BTreeMap::new();
        headers.insert("content-type".to_string(), "application/json".to_string());
        Request::from_parts(method, target, headers, body.as_bytes().to_vec())
    }

    #[test]
    fn health_and_index_work() {
        let test = TestDaemon::new();
        let daemon = test.daemon();
        let health = handle(&daemon, &request("GET", "/v1/health"));
        assert_eq!(health.status, 200);
        assert_eq!(health.body["status"], "ok");
        let index = handle(&daemon, &request("GET", "/"));
        assert_eq!(index.status, 200);
        assert_eq!(index.body["schema"], 1);
    }

    #[test]
    fn status_reports_connected_mock_device() {
        let test = TestDaemon::new();
        let daemon = test.daemon();
        let status = handle(&daemon, &request("GET", "/v1/status"));
        assert_eq!(status.status, 200);
        assert_eq!(status.body["device"]["state"], "ready");
        assert_eq!(status.body["device"]["info"]["model"], "EWEADN X87");
        assert!(status.body["profiles"].as_array().unwrap().len() >= 3);
        assert_eq!(
            status.body["profiles"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|profile| profile["active"] == true)
                .count(),
            1
        );
    }

    #[test]
    fn profile_crud_and_activation() {
        let test = TestDaemon::new();
        let daemon = test.daemon();
        let created = handle(
            &daemon,
            &json_request("POST", "/v1/profiles", r#"{"name":"HTTP 方案"}"#),
        );
        assert_eq!(created.status, 200, "{:?}", created.body);
        let id = created.body["id"].as_str().unwrap().to_string();
        assert_eq!(created.body["name"], "HTTP 方案");

        let updated = handle(
            &daemon,
            &json_request(
                "PATCH",
                &format!("/v1/profiles/{id}"),
                r#"{"description":"来自 HTTP","keys":{"49":{"type":"keyboard","usage":42}}}"#,
            ),
        );
        assert_eq!(updated.status, 200);
        assert_eq!(updated.body["description"], "来自 HTTP");
        assert_eq!(updated.body["keys"]["49"]["usage"], 42);

        let activated = handle(
            &daemon,
            &json_request("POST", &format!("/v1/profiles/{id}/activate"), "{}"),
        );
        assert_eq!(activated.status, 200, "{:?}", activated.body);
        assert_eq!(activated.body["applied"], true);
        assert_eq!(activated.body["active_profile_id"], id);

        let exported = handle(
            &daemon,
            &request("GET", &format!("/v1/profiles/{id}/export")),
        );
        assert!(exported.body["json"]
            .as_str()
            .unwrap()
            .contains("HTTP 方案"));

        let deleted = handle(&daemon, &request("DELETE", &format!("/v1/profiles/{id}")));
        assert_eq!(deleted.status, 200);
        let list = handle(&daemon, &request("GET", "/v1/profiles"));
        assert!(list.body["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .all(|profile| profile["id"] != id.as_str()));
    }

    #[test]
    fn led_and_performance_writes_reach_the_device() {
        let test = TestDaemon::new();
        let daemon = test.daemon();
        let led = handle(
            &daemon,
            &json_request(
                "POST",
                "/v1/led",
                r#"{"mode":7,"rgb":{"r":1,"g":2,"b":3},"secondary_rgb":{"r":0,"g":0,"b":0},
                    "color_mode":0,"brightness":3,"speed":4,"backward":false,"effect_mode_type":0}"#,
            ),
        );
        assert_eq!(led.status, 200, "{:?}", led.body);
        assert_eq!(led.body["hardware"]["led"]["mode"], 7);
        let read = handle(&daemon, &request("GET", "/v1/led"));
        assert_eq!(read.body["led"]["rgb"]["g"], 2);
        assert_eq!(read.body["lighting_disabled"], false);
        assert_eq!(read.body["profile_led"]["mode"], 1);

        // External lighting override: off keeps the profile untouched but
        // survives reconnects/apply-on-connect until /on.
        let off = handle(&daemon, &request("POST", "/v1/led/off"));
        assert_eq!(off.status, 200, "{:?}", off.body);
        assert_eq!(off.body["lighting_disabled"], true);
        assert_eq!(off.body["hardware"]["led"]["mode"], 0);
        let read = handle(&daemon, &request("GET", "/v1/led"));
        assert_eq!(read.body["lighting_disabled"], true);
        assert_eq!(read.body["led"]["mode"], 0);
        assert_eq!(read.body["profile_led"]["mode"], 1);

        let on = handle(&daemon, &request("POST", "/v1/led/on"));
        assert_eq!(on.status, 200, "{:?}", on.body);
        assert_eq!(on.body["lighting_disabled"], false);
        assert_eq!(on.body["hardware"]["led"]["mode"], 1);

        // A direct LED write also clears the external override.
        let _ = handle(&daemon, &request("POST", "/v1/led/off"));
        let direct = handle(
            &daemon,
            &json_request(
                "POST",
                "/v1/led",
                r#"{"mode":7,"rgb":{"r":1,"g":2,"b":3},"secondary_rgb":{"r":0,"g":0,"b":0},
                    "color_mode":0,"brightness":3,"speed":4,"backward":false,"effect_mode_type":0}"#,
            ),
        );
        assert_eq!(direct.status, 200, "{:?}", direct.body);
        let read = handle(&daemon, &request("GET", "/v1/led"));
        assert_eq!(read.body["lighting_disabled"], false);
        assert_eq!(read.body["led"]["mode"], 7);

        // Manually activating a profile is an explicit user action and must
        // clear the external override again.
        let _ = handle(&daemon, &request("POST", "/v1/led/off"));
        let status = handle(&daemon, &request("GET", "/v1/status"));
        let active = status.body["active_profile_id"]
            .as_str()
            .unwrap()
            .to_string();
        let activated = handle(
            &daemon,
            &request("POST", &format!("/v1/profiles/{active}/activate")),
        );
        assert_eq!(activated.status, 200, "{:?}", activated.body);
        let read = handle(&daemon, &request("GET", "/v1/led"));
        assert_eq!(read.body["lighting_disabled"], false);

        let performance = handle(
            &daemon,
            &json_request(
                "POST",
                "/v1/performance",
                r#"{"win_lock":false,"fn_switch":false,"sleep_time_min":5,"debounce_level":2,
                    "report_rate":2,"system_mode":0,"tft_display_time":0,"top_dead_zone":0,
                    "bottom_dead_zone":0,"scan_rate":0,"stability_mode":0,"auto_calibration":0}"#,
            ),
        );
        assert_eq!(performance.status, 200, "{:?}", performance.body);
        assert_eq!(performance.body["hardware"]["game_mode"]["report_rate"], 2);
    }

    #[test]
    fn auth_and_cors_protection() {
        let test = TestDaemon::new();
        let daemon = test.daemon();
        // Default: no token, plain local request works.
        assert_eq!(handle(&daemon, &request("GET", "/v1/status")).status, 200);
        // Browser origin is rejected while no token is configured.
        let mut headers = BTreeMap::new();
        headers.insert("origin".to_string(), "http://evil.example".to_string());
        let from_browser = Request::from_parts("GET", "/v1/status", headers, Vec::new());
        assert_eq!(handle(&daemon, &from_browser).status, 403);

        // Configure a token, then require it.
        let patched = handle(
            &daemon,
            &json_request("PATCH", "/v1/settings", r#"{"http":{"token":"s3cret"}}"#),
        );
        assert_eq!(patched.status, 200);
        assert_eq!(handle(&daemon, &request("GET", "/v1/status")).status, 401);
        let mut headers = BTreeMap::new();
        headers.insert("authorization".to_string(), "Bearer s3cret".to_string());
        let authorized = Request::from_parts("GET", "/v1/status", headers, Vec::new());
        assert_eq!(handle(&daemon, &authorized).status, 200);

        // Browser origin must remain blocked even with a valid Bearer token.
        let mut cors_with_token = BTreeMap::new();
        cors_with_token.insert("origin".to_string(), "http://evil.example".to_string());
        cors_with_token.insert("authorization".to_string(), "Bearer s3cret".to_string());
        let blocked = Request::from_parts("GET", "/v1/status", cors_with_token, Vec::new());
        assert_eq!(handle(&daemon, &blocked).status, 403);

        // Non-loopback Host headers (DNS rebinding) are rejected; loopback forms pass.
        let mut bad_host = BTreeMap::new();
        bad_host.insert("host".to_string(), "evil.example:8765".to_string());
        bad_host.insert("authorization".to_string(), "Bearer s3cret".to_string());
        assert_eq!(
            handle(
                &daemon,
                &Request::from_parts("GET", "/v1/status", bad_host, Vec::new())
            )
            .status,
            403
        );
        for host in ["127.0.0.1:8765", "localhost:8765", "[::1]:8765"] {
            let mut ok_host = BTreeMap::new();
            ok_host.insert("host".to_string(), host.to_string());
            ok_host.insert("authorization".to_string(), "Bearer s3cret".to_string());
            assert_eq!(
                handle(
                    &daemon,
                    &Request::from_parts("GET", "/v1/status", ok_host, Vec::new())
                )
                .status,
                200
            );
        }

        // Health stays unauthenticated and allows monitoring probes.
        let mut health_origin = BTreeMap::new();
        health_origin.insert("origin".to_string(), "http://evil.example".to_string());
        assert_eq!(
            handle(
                &daemon,
                &Request::from_parts("GET", "/v1/health", health_origin, Vec::new())
            )
            .status,
            200
        );
    }

    #[test]
    fn unknown_routes_return_404() {
        let test = TestDaemon::new();
        let daemon = test.daemon();
        assert_eq!(handle(&daemon, &request("GET", "/v1/nope")).status, 404);
        assert_eq!(handle(&daemon, &request("GET", "/nope")).status, 404);
        assert_eq!(
            handle(&daemon, &request("OPTIONS", "/v1/status")).status,
            204
        );
    }

    #[test]
    fn editing_active_profile_resets_apply_state_to_idle() {
        let test = TestDaemon::new();
        let daemon = test.daemon();
        let status = handle(&daemon, &request("GET", "/v1/status"));
        let active_id = status.body["active_profile_id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(status.body["apply"]["state"], "success");

        let updated = handle(
            &daemon,
            &json_request(
                "PATCH",
                &format!("/v1/profiles/{active_id}"),
                r#"{"keys":{"49":{"type":"keyboard","usage":29}}}"#,
            ),
        );
        assert_eq!(updated.status, 200);
        let status_after = handle(&daemon, &request("GET", "/v1/status"));
        assert_eq!(status_after.body["apply"]["state"], "idle");
    }

    #[test]
    fn device_keys_roundtrip() {
        let test = TestDaemon::new();
        let daemon = test.daemon();
        let keys = handle(&daemon, &request("GET", "/v1/device/keys"));
        assert_eq!(keys.status, 200);
        assert_eq!(keys.body["slots"].as_array().unwrap().len(), 128);
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("p_1%2F2"), "p_1/2");
        assert_eq!(percent_decode("100%"), "100%");
    }
}
