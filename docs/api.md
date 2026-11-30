# 对外接口

驱动守护进程 `eweadnd` 同时提供两种接口，二者读写同一份状态：

1. **Unix socket**：主接口，CLI 与 GUI 使用；新行分隔 JSON，支持事件推送；
2. **HTTP JSON API**：可选的 `127.0.0.1` 回环接口，方便脚本 / 看板 / 其他语言调用。

所有写操作都经过守护进程串行化，不存在并发写设备的可能。

- 协议版本：`schema: 1`（字段只增不改；破坏性变更会提升版本号）
- 错误：接口统一返回人类可读中文错误字符串；HTTP 用 4xx/5xx 状态码
- 时间戳：Unix epoch **毫秒**（`*_at_ms`）
- 颜色：`{"r":0..255,"g":0..255,"b":0..255}`

## 1. Unix socket

### 1.1 连接

| 项目 | 值 |
| --- | --- |
| 路径 | `$XDG_RUNTIME_DIR/eweadn/daemon.sock`（可用 `EWEADN_SOCKET` 覆盖） |
| 权限 | `0600`，父目录 `0700` |
| 编码 | UTF-8，新行分隔 JSON，一行一个消息 |
| 并发 | 最多 64 个连接；单行上限 1 MiB |

请求：

```json
{"id": 1, "method": "status", "params": null}
```

响应（同一连接、按 id 对应）：

```json
{"id": 1, "ok": true, "result": { ... }}
{"id": 2, "ok": false, "error": "配置方案不存在: p_xxx"}
```

订阅事件：

```json
{"id": 3, "method": "subscribe"}
```

订阅确认后，同一连接会持续收到：

```json
{"event": "apply", "data": {"apply": {"state": "applying", "step": "keys", "progress": 0.6, ...}}}
```

### 1.2 方法

| 方法 | 参数 | 返回 | 说明 |
| --- | --- | --- | --- |
| `hello` | – | `{name, version, schema, pid, uptime_s, mock, socket_path, config_path, http}` | 存活/版本探测 |
| `status` | – | `Snapshot` | 完整状态（见 §3） |
| `profiles_list` | – | `{profiles: [ProfileSummary]}` | 方案列表 |
| `profile_get` | `{id}` | `Profile` | 读取方案 |
| `profile_create` | `{name?, description?, color?, duplicate_of?}` | `Profile` | 新建/复制方案 |
| `profile_update` | `{id, patch}` | `Profile` | 局部更新（`patch` 字段同 Profile 的可选子集） |
| `profile_delete` | `{id}` | `{ok: true}` | 删除方案（不允许删最后一个） |
| `profile_activate` | `{id}` | `ActivationResult` | 设为当前方案并写入键盘 |
| `profile_export` | `{id}` | `{json}` | 导出方案 JSON 文本 |
| `profile_import` | `{json}` | `Profile` | 导入方案（自动分配新 id） |
| `settings_get` | – | `Settings` | 读取设置 |
| `settings_update` | `{patch}` | `Settings` | 局部更新设置 |
| `device_state` | – | `{device: DeviceRuntime}` | 当前设备与硬件状态 |
| `device_refresh` | – | `{device: DeviceRuntime}` | 从键盘重新读取 |
| `device_keys` | – | `{slots: [[u8;4];128], overridden: [...], key_table_hash}` | 读取完整按键表 |
| `device_set_led` | `{led: LedEffect}` | `{hardware: HardwareState}` | 直接写灯效（不改方案；会清除外部关闭状态） |
| `lighting_set_enabled` | `{enabled: bool}` | `{lighting_disabled, hardware?}` | 外部关闭/恢复灯效（`enabled=false` 关闭，`true` 恢复当前方案） |
| `lighting_state` | – | `{lighting_disabled, led, profile_led, hardware?}` | 硬件实际灯效 + 当前方案灯效 + 外部关闭状态 |
| `device_set_game_mode` | `{game_mode: GameMode}` | `{hardware: HardwareState}` | 直接写性能配置 |
| `device_factory_reset` | `{confirm: true}` | `{hardware: HardwareState}` | 恢复出厂（破坏性） |
| `daemon_shutdown` | – | `{ok: true, message}` | 请求守护进程退出 |
| `theme_effective` | – | `{theme}` | 守护进程侧主题提示（GUI 自行检测 portal） |

`patch` 可以包含：`name`、`description`、`color`、`keys`（整表替换）、`led`、
`performance`、`macros`。未提供的字段保持不变。

示例（使用 Python 标准库）：

```python
import json, socket, os

path = os.path.join(os.environ.get("XDG_RUNTIME_DIR", "/tmp"), "eweadn/daemon.sock")
with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sock:
    sock.connect(path)
    sock.sendall(json.dumps({"id": 1, "method": "status", "params": None}).encode() + b"\n")
    data = b""
    while True:
        chunk = sock.recv(65536)
        if not chunk:
            break
        data += chunk
        line, _, rest = data.partition(b"\n")
        if rest or data.endswith(b"\n"):
            reply = json.loads(line)
            print(reply["result"]["device"]["info"])
            break
```

## 2. HTTP API

### 2.1 启动与配置

- 默认随守护进程启动：`127.0.0.1:8765`（`settings.http`）；
- 守护进程参数覆盖：`--http-port 8790`，`--http-port 0` 使用临时端口，
  `--http-port off` 关闭；
- 只绑定回环地址，不支持对外监听；
- 鉴权：`settings.http.token` 非空时，除 `/v1/health` 外均需
  `Authorization: Bearer <token>`；
- 浏览器安全：带 `Origin` 请求头的跨源请求在无有效 token 时返回 `403`；
  `OPTIONS` 不返回 CORS 头，因此浏览器默认无法调用写接口。

### 2.2 端点

| 方法 | 路径 | 说明 |
| --- | --- | --- |
| GET | `/` | 端点索引 |
| GET | `/v1/health` | 存活检查（无需鉴权） |
| GET | `/v1/status` | 完整状态 |
| GET | `/v1/catalog` | 键位布局 + 动作目录 + 灯效表 |
| GET | `/v1/device` | 设备状态与硬件配置 |
| POST | `/v1/device/refresh` | 重新读取设备 |
| GET | `/v1/device/keys` | 完整 128 槽按键表 |
| POST | `/v1/device/factory-reset?confirm=true` | 恢复出厂设置 |
| GET | `/v1/led` | 当前灯效（`led` 实际硬件 + `profile_led` 方案 + `lighting_disabled`） |
| POST | `/v1/led` | 写灯效（body 为 `LedEffect`；清除外部关闭状态） |
| POST | `/v1/led/off` | 外部关闭灯效（不改方案，重连/自动应用仍保持关闭） |
| POST | `/v1/led/on` | 恢复当前方案的灯效 |
| GET | `/v1/performance` | 当前性能配置 |
| POST | `/v1/performance` | 写性能配置（body 为 `GameMode`） |
| GET | `/v1/profiles` | 方案列表 |
| POST | `/v1/profiles` | 新建方案（`CreateProfileInput`） |
| GET | `/v1/profiles/{id}` | 读取方案 |
| PATCH | `/v1/profiles/{id}` | 修改方案（patch） |
| DELETE | `/v1/profiles/{id}` | 删除方案 |
| POST | `/v1/profiles/{id}/activate` | 切换并下发方案 |
| GET | `/v1/profiles/{id}/export` | 导出方案 JSON |
| POST | `/v1/profiles/import` | 导入方案（`{"json": "..."}` 或直接 Profile 对象） |
| GET | `/v1/settings` | 读取设置 |
| PATCH | `/v1/settings` | 修改设置 |
| POST | `/v1/daemon/shutdown?confirm=true` | 停止守护进程 |

状态码：`200` 成功、`400` 参数/业务错误、`401` 未鉴权、`403` 跨源被拒、
`404` 未知路径、`415` Content-Type 非 JSON、`413`/`400` 请求体过大。

### 2.3 示例

```bash
BASE=http://127.0.0.1:8765

curl -s $BASE/v1/health
curl -s $BASE/v1/status | jq '{state: .device.state, profile: .active_profile_id,
                               info: .device.info}'
curl -s $BASE/v1/profiles | jq '.profiles[] | {id, name, active}'

# 新建方案
curl -s -X POST -H 'Content-Type: application/json' \
  -d '{"name":"演示方案","color":"#00FF88"}' $BASE/v1/profiles

# 切键（整表替换：把 A 键改成 Z；其余键保持出厂默认）
curl -s -X PATCH -H 'Content-Type: application/json' \
  -d '{"keys":{"49":{"type":"keyboard","usage":29}}}' \
  $BASE/v1/profiles/<id>

# 应用（写入键盘）
curl -s -X POST $BASE/v1/profiles/<id>/activate

# 直接写灯效
curl -s -X POST -H 'Content-Type: application/json' \
  -d '{"mode":7,"rgb":{"r":255,"g":80,"b":80},
       "secondary_rgb":{"r":0,"g":0,"b":0},"color_mode":0,
       "brightness":4,"speed":3,"backward":false,"effect_mode_type":0}' \
  $BASE/v1/led

# 写性能配置
curl -s -X POST -H 'Content-Type: application/json' \
  -d '{"win_lock":false,"fn_switch":false,"sleep_time_min":5,
       "debounce_level":2,"report_rate":3,"system_mode":0,
       "tft_display_time":0,"top_dead_zone":0,"bottom_dead_zone":0,
       "scan_rate":0,"stability_mode":0,"auto_calibration":0}' \
  $BASE/v1/performance
```

`/v1/health` 返回：

```json
{"status":"ok","version":"0.1.0","pid":4242,"uptime_s":128,"device_state":"ready"}
```

## 3. 数据模型

### 3.1 Snapshot（`status`）

```json
{
  "schema": 1,
  "daemon": {
    "running": true,
    "version": "0.1.0",
    "pid": 4242,
    "uptime_s": 128,
    "socket_path": "/run/user/1000/eweadn/daemon.sock",
    "config_path": "/home/user/.config/eweadn/config.json",
    "http": {"enabled": true, "addr": "127.0.0.1:8765", "configured_port": 8765},
    "mock": false
  },
  "device": { "...DeviceRuntime..." },
  "active_profile_id": "p_7f3a91c2",
  "profiles": [ {"...ProfileSummary..."} ],
  "settings": {"...Settings..."},
  "apply": {"...ApplyState..."}
}
```

### 3.2 DeviceRuntime

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `state` | `disconnected`/`connecting`/`ready`/`error` | 连接状态 |
| `detail` | string | 人类可读状态 |
| `node` | string? | 设备节点（如 `/dev/eweadn-hidraw`） |
| `transport` | string? | `wired` / `2.4G` / `mock` |
| `vendor_id`/`product_id` | number? | USB ID |
| `info` | DeviceInfo? | 固件信息 |
| `hardware` | HardwareState? | 当前灯效/性能/键表摘要 |
| `lighting_disabled` | bool | 是否被外部程序通过 `/v1/led/off` 关闭（重连后仍保持） |
| `last_error` | string? | 最近错误 |
| `last_seen_at_ms` | number | 最近一次成功通信时间 |

`DeviceInfo`：`model`、`firmware_version`、`work_mode`/`work_mode_name`、
`battery_level`（固件原始字节）、`battery_percent`（仅在无线模式下有值，USB
供电时固件不上报容量，故为 `null`）、`charge_status`/`charge_status_name`、
`frame_version`、`lighting_version`、`firmware_status` 等。有线固件常把
`battery_level` 报成 0，此时 `battery_percent` 为 `null`，不要把它显示成 0%
或 100%；请仅在 `battery_percent != null` 时展示电量。

`HardwareState`：`led`、`game_mode`、`keys_overridden`（与出厂表的差异键数）、
`key_table_hash`（FNV-1a 指纹）。

### 3.3 Profile / ProfileSummary

`ProfileSummary`：`id`、`name`、`description`、`color`、`created_at_ms`、
`updated_at_ms`、`overrides_count`、`active`。

`Profile` = Summary 字段 + `keys`（稀疏槽位表）、`led`、`performance`、`macros`。

### 3.4 Action（`keys` 的值）

```json
{"type":"keyboard","usage":42}
{"type":"consumer","value":233}
{"type":"mouse","param1":1,"param2":1}
{"type":"func","value":11}
{"type":"socd","mode":4}
```

| type | 字段 | 说明 |
| --- | --- | --- |
| `keyboard` | `usage` 1..255 | USB HID Keyboard usage（见 protocol.md §6） |
| `consumer` | `value` 0..65535 | 16-bit Consumer usage |
| `mouse` | `param1`（1=按键，3=滚轮）, `param2` | 鼠标按键/滚动 |
| `func` | `value` 0..0xFFFFFF | 厂商功能 ID |
| `socd` | `mode` 1..4 | 一优先/二优先/后击优先/中立 |

槽位（JSON 对象的 key）为 0..127 的十进制字符串；只允许 87 个物理键中可改键的
槽位（Fn 槽位 85 固定，非物理槽位不可写）。完整布局见 `/v1/catalog` 或
`crates/eweadn-proto/data/keymap.json`。

### 3.5 LedEffect

```json
{
  "mode": 7,
  "rgb": {"r": 255, "g": 80, "b": 80},
  "secondary_rgb": {"r": 0, "g": 0, "b": 0},
  "color_mode": 0,
  "brightness": 4,
  "speed": 3,
  "backward": false,
  "effect_mode_type": 0
}
```

### 2.4 外部程序开关灯效

外部程序（屏幕锁定、游戏、直播工具等）可以临时关闭或恢复键盘灯效：

```bash
# 关闭：立即写 mode=0，并记录“外部关闭”状态；不修改当前方案
curl -s -X POST $BASE/v1/led/off

# 查看：实际硬件灯效 + 当前方案灯效 + 外部关闭状态
curl -s $BASE/v1/led
# {"lighting_disabled":true,
#  "led":{"mode":0,...},
#  "profile_led":{"mode":7,...},
#  "hardware":{...}}

# 恢复：重新写入当前方案的灯效，并清除外部关闭状态
curl -s -X POST $BASE/v1/led/on
```

语义与冲突处理：

- **不修改方案**：`/off` 只关闭硬件灯效并设置运行时覆盖状态，方案 JSON 不变；
- **重连/自动应用仍保持关闭**：守护进程在断线重连、`apply_on_connect` 应用方案时，
  会写入灯效关闭而不是方案灯效，因此外部程序不会因键盘休眠/重插被“自动点亮”；
- **以下操作会清除关闭状态**（并恢复方案灯效）：`/v1/led/on`、直接 `POST /v1/led`
  写入任意灯效、手动切换/应用方案（`POST /v1/profiles/{id}/activate` 或 GUI
  「应用到键盘」）、恢复出厂设置；守护进程重启后状态也重置；
- **串行安全**：所有请求都进入守护进程单线程事件循环，与方案应用互斥；关闭/恢复
  会使方案应用缓存失效，下一次应用一定会重新写入灯效，不会出现“缓存以为灯亮着”；
- **GUI 一致性**：GUI 会显示「灯效已被外部程序关闭」横幅，并可点「恢复灯效」；
  概览页显示「灯效已关闭」；灯效编辑仍保存到方案，但不会自动点亮。

`mode` 取值见 `actions.json` 的 `lighting_modes`（0=关灯，1=常亮，7=动态呼吸，
0x80=自定义，0xFE=心动时刻…）。`brightness`/`speed` 为 1..5 硬件档位。

### 3.6 GameMode

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `win_lock` | bool | Win 键锁 |
| `fn_switch` | bool | Fn 开关字节 |
| `sleep_time_min` | 0..30 | 无线休眠分钟（0=永不） |
| `debounce_level` | 1..5 | 消抖档位 |
| `report_rate` | 0..3 | 125/250/500/1000 Hz |
| `system_mode` | 0/1 | Windows / macOS |
| `tft_display_time` | 0/1 | 24h / 12h（无屏型号忽略） |
| 其余字段 | u8 | 磁轴/保留字段，写回时保留设备原值 |

### 3.7 ApplyState

```json
{
  "state": "idle|applying|success|error",
  "profile_id": "p_xxx",
  "step": "keys|performance|led|macros|done",
  "progress": 0.6,
  "error": null,
  "last_applied_at_ms": 1795761200000,
  "last_duration_ms": 46
}
```

### 3.8 ActivationResult

```json
{"applied": true, "duration_ms": 46, "reason": null, "active_profile_id": "p_xxx"}
```

设备离线时：`{"applied": false, "duration_ms": 0,
"reason": "键盘未连接，将在连接后自动应用", ...}`，此时 active 方案已切换并保存。

### 3.9 Settings

```json
{
  "theme": "auto",
  "apply_on_connect": true,
  "http": {"enabled": true, "port": 8765, "token": ""}
}
```

`theme`：`auto` / `light` / `dark`。修改 HTTP 配置后需要重启守护进程才会更换
监听端口（`eweadn daemon restart` 或 `systemctl --user restart eweadnd`）。

### 3.10 Catalog（`/v1/catalog`）

```json
{
  "keymap": { "schema": 1, "device": {...}, "rows": [...] },   // 见 protocol.md §5
  "actions": {
    "keyboard": [{"usage": 4, "label": "A", "group": "letters", "desc": "字母 A"}, ...],
    "consumer": [{"value": 233, "label": "音量 +", ...}],
    "mouse": [...], "func": [...], "socd": [...],
    "lighting_modes": [{"mode": 7, "id": "breathing", "name": "动态呼吸",
                        "supports_color": true, "supports_speed": true,
                        "direction": "none", "preview": "breathing"}, ...],
    "polling_rates": [{"value": 0, "hz": 125}, ...],
    "sleep_time_range": {"min": 0, "max": 30, "unit": "min"},
    "debounce_range": {"min": 1, "max": 5}
  }
}
```

## 4. 事件

Unix socket 订阅后推送；GUI 后端据此刷新。事件信封：

```json
{"event": "<kind>", "data": { ... }}
```

| kind | data |
| --- | --- |
| `device` | `{"device": DeviceRuntime}` |
| `apply` | `{"apply": ApplyState}` |
| `config` | `{"active_profile_id": "...", "profiles": [ProfileSummary]}` |
| `settings` | `{"settings": Settings}` |
| `shutdown` | `{}` |

事件是「状态已变化」的通知，不保证不会重复；客户端应使用 `status` 做最终对账。

## 5. 多语言示例

### Shell（Unix socket，`socat`）

```bash
printf '{"id":1,"method":"status"}\n' |
  socat - UNIX-CONNECT:$XDG_RUNTIME_DIR/eweadn/daemon.sock
```

### Rust（HTTP，reqwest）

```rust
#[derive(serde::Deserialize)]
struct Health { status: String, device_state: String }

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let health: Health =
        reqwest::blocking::get("http://127.0.0.1:8765/v1/health")?.json()?;
    println!("{} / {}", health.status, health.device_state);
    Ok(())
}
```

### Node.js（HTTP，内置 fetch）

```js
const base = "http://127.0.0.1:8765";
console.log(await (await fetch(`${base}/v1/status`)).json());
```

## 6. 稳定性约定

- `schema: 1` 期间只新增字段/端点，不重命名、不删除已有字段；
- 未知 JSON 字段被忽略（向前兼容）；
- 错误字符串用于展示，不保证稳定；脚本应判断 HTTP 状态码 / `ok` 字段；
- 危险端点（`factory-reset`、`daemon/shutdown`）必须显式 `confirm=true`；
- 修改 HTTP 端口/token 等设置后，可能需要重启守护进程完全生效。
