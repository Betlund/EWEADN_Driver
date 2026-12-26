# 架构设计

## 1. 目标与约束

**目标**：在 Linux 上长期、稳定地维护一把只能保存单一配置的键盘——宿主机保存多套
方案，随时切换；同时提供脚本可用的读写接口和一个好看的桌面界面。

**硬约束**：

- 厂商 HID 接口同一时刻只能被一个进程可靠使用（多进程读会导致应答互相偷取），
  因此必须有单一所有者（守护进程）；
- 固件只保存一份按键表/灯效/性能配置，宿主机与固件状态可能漂移，需要「连接即校准」；
- GUI 必须快：不能轮询、不能在主线程做阻塞 I/O；
- 不能依赖 hidapi/libusb/libudev 等第三方库（本机沙箱与目标发行版都不保证）；
- 无硬件也必须能开发和验收 → 协议层与固件模拟器一等公民。

## 2. 组件与依赖

```text
eweadn-gui (Tauri) ──┐
                     ├── eweadn-proto   (帧/数据结构/内嵌目录，无 I/O)
eweadn-cli ──────────┤
                     ├── eweadn-hid     (sysfs 发现 / hidraw / MockDevice)
eweadnd ─────────────┤
                     └── eweadn-config  (方案模型 / 原子持久化)

依赖方向：proto ← hid ← daemon ← cli/gui；config 依赖 proto，daemon/cli/gui 依赖 config。
```

- `eweadn-proto`：纯函数式编解码，41 个单元测试；`data/*.json` 经 `include_str!`
  编译进二进制，并通过 `OnceLock` 惰性解析 + 启动期一致性校验。
- `eweadn-hid`：`HidBackend` trait 抽象真实设备与模拟器；`Session<T>` 在其上实现
  分片、重试、通知过滤；`HidrawDevice` 用 `poll(2)` + 非阻塞 `read/write` 直接操作设备。
- `eweadn-config`：`Profile` / `Settings` / `Config` 的 serde 模型，`ConfigStore`
  负责 XDG 路径、原子写入（tmp + fsync + rename，权限 600）、`.bak` 崩溃恢复与
  损坏配置修复。
- `eweadnd`：唯一会打开设备、唯一会写配置文件的进程。固件对 Menu 槽位的改键
  不生效，因此应用方案中所有「禁用」键时，守护进程在 Linux 输入层（evdev）把
  其出厂 usage scancode 与厂商 `0x6B` 哨兵临时映射为 `KEY_UNKNOWN`；切换方案、
  断连或退出时恢复。
- `eweadn-cli` / `eweadn-gui`：IPC 客户端；GUI 额外负责主题跟随与 systemd 用户服务控制。

## 3. 守护进程

### 3.1 线程模型

```text
main thread ── parse args / 初始化日志 / 绑定 socket+HTTP / 等待退出标志
   │
   ├── thread: device-event-loop   (单线程 actor；拥有 Session 与配置写锁)
   ├── thread: ipc-accept          (UnixListener，非阻塞 accept)
   │     └── thread per connection (读请求 → dispatch → 写响应 / 订阅事件)
   └── thread: http-accept         (TcpListener，非阻塞 accept)
         └── thread per connection (一次请求一条连接)
```

设备事件循环是**唯一**会修改设备状态和配置文件的线程：

```text
loop {
  if disconnected { try_connect(); 等待 Command 最多 1s }
  else {
    recv_timeout(Command, 100ms)
    poll_notifications()      // 读取 0xFA..0xFD，处理 2.4G 断开/休眠
    poll_device_info()        // 每 10s 读一次设备信息（电量/连接模式）
  }
}
```

命令通过 `mpsc::channel` 送入循环，每个命令携带一次性 reply channel；API 线程
`send + recv_timeout(20s)` 等待结果。这样设备访问、方案切换、配置写入天然串行，
不存在「应用方案时被另一个写请求打断」的问题。

### 3.2 连接状态机

```text
Disconnected ──open──► Connecting ──读设备信息/硬件状态──► Ready
      ▲                    │ 失败                            │
      │                    ▼                                 │ 读/写失败且 ENODEV
      └────────────── Error ◄────────────────────────────────┘
```

- `Disconnected`：每 1 s 尝试发现+打开；期间仍可处理配置类命令（新建/删除方案、
  激活方案——只更新 active id，等连接后自动应用）。
- 打开流程：sysfs 发现厂商接口 → `HidrawDevice::open`（flock 独占）→ 读
  `GET_DEVICE_INFO` → 读灯效/性能/按键表 → 缓存 `HardwareState` → Ready。
- Ready 后若 `settings.apply_on_connect` 为真，立即应用当前方案（保证开机/重插后
  固件内容与宿主机一致）。
- 任何 I/O 报 `ENODEV`/`EIO` → 丢弃会话、回到 Disconnected，并广播 `device` 事件。

### 3.3 方案应用管线

```text
ActivateProfile(id):
  1. 读取方案 → 构建目标 KeyTable（出厂默认表 + 显式改键）
  2. 若与上次成功应用的内容完全一致 → 跳过写设备（duration≈0）
  3. SET_KEY           512B / 10 帧        progress 0.05 → 0.60
  4. GET_GAME_MODE + 合并字段 + SET_GAME_MODE   → 0.78
  5. SET_LED_EFFECT     16B                → 0.88
  6. SET_MACRO（方案含宏时）                 → 1.00
  7. 更新 HardwareState 缓存、config.applied、广播 apply/config 事件
```

失败时进入 `apply.state = error` 并保留本机方案；若错误是断线，则回退到
Disconnected 并在下次连接时重试。整个管线有 12 s 预算，防止 2.4G 干扰下卡死。

### 3.4 事件总线

订阅者（IPC 连接发送 `{"method":"subscribe"}`）通过容量 512 的
`SyncSender<String>` 接收预序列化 JSON 行；满则丢弃该订阅者，保护驱动主循环。
事件类型：

| event | data | 触发 |
| --- | --- | --- |
| `device` | `{device: DeviceRuntime}` | 连接/断开/硬件状态变化 |
| `apply` | `{apply: ApplyState}` | 应用进度与结果 |
| `config` | `{active_profile_id, profiles: [ProfileSummary]}` | 方案增删改/切换 |
| `settings` | `{settings}` | 设置变更 |
| `shutdown` | `{}` | 守护进程退出 |

## 4. 配置存储

`~/.config/eweadn/config.json`（schema 3；旧 schema 自动升级）：

```json
{
  "schema": 3,
  "active_profile_id": "p_7f3a91c2",
  "profiles": [
    {
      "id": "p_7f3a91c2",
      "name": "CS模式",
      "description": "A / D 冲突消除（中立），红色呼吸灯",
      "color": "#FF5C7A",
      "created_at_ms": 1795760000000,
      "updated_at_ms": 1795761000000,
      "keys": { "49": { "type": "socd", "mode": 4 } },
      "led": { "mode": 7, "rgb": {"r":255,"g":60,"b":90},
               "secondary_rgb": {"r":0,"g":0,"b":0}, "color_mode": 0,
               "brightness": 4, "speed": 4, "backward": false,
               "effect_mode_type": 0 },
      "performance": { "win_lock": false, "fn_switch": false,
                       "sleep_time_min": 3, "debounce_level": 3,
                       "report_rate": 3, "system_mode": 0,
                       "tft_display_time": 0, "top_dead_zone": 0,
                       "bottom_dead_zone": 0, "scan_rate": 0,
                       "stability_mode": 0, "auto_calibration": 0 },
      "macros": []
    }
  ],
  "settings": {
    "theme": "auto",
    "apply_on_connect": true,
    "http": { "enabled": true, "port": 8765, "token": "" }
  },
  "applied": { "profile_id": "p_7f3a91c2", "applied_at_ms": 1795761200000, "duration_ms": 46 }
}
```

设计取舍：

- `keys` 是**稀疏覆盖表**：缺失槽位 = 出厂默认；比保存 128 槽更小、更可读，也
  避免固件某版本读回异常时把脏数据固化进配置。构建目标表时再叠加到出厂默认表上。
- 时间戳用 epoch 毫秒（避免引 chrono 依赖），GUI 侧格式化。
- 原子写入：同目录 `.tmp` → `fsync` → `rename` → 目录 `fsync`；旧文件保留为
  `.bak`。加载时主文件损坏则从 `.bak` 恢复，并做「active 指向不存在方案」「重复
  id」「无效改键/颜色/性能值」等修复，修复项通过日志与 `doctor` 暴露。
- 写配置仅发生在守护进程事件循环内，CLI/GUI 不会并发写同一文件。

## 5. 对外接口

### 5.1 Unix socket（主接口）

- 路径 `$XDG_RUNTIME_DIR/eweadn/daemon.sock`，权限 600，父目录 700；
- 新行分隔 JSON：`{"id":1,"method":"status","params":null}` →
  `{"id":1,"ok":true,"result":{...}}`；
- 订阅：`{"id":2,"method":"subscribe"}` 后同一连接推送
  `{"event":"device","data":{...}}`；
- 单连接最大 1 MB 行、最多 64 个并发连接；
- 方法表与数据模型见 [api.md](api.md)。

### 5.2 HTTP API（可选）

- 仅绑定 `127.0.0.1`，默认端口 8765（`settings.http` 可改；守护进程启动参数
  `--http-port off|0|PORT` 可覆盖）；
- 手写 HTTP/1.1（每连接一次请求、`Connection: close`），无第三方 HTTP 框架；
- 请求头/体上限 64 KB / 4 MB；JSON Content-Type 校验；
- 鉴权：`settings.http.token` 非空时要求 `Authorization: Bearer <token>`；
- 跨源防护：带 `Origin` 的请求在没有有效 token 时直接 403（防止恶意网页通过
  浏览器读写本机 API），OPTIONS 不返回 CORS 头；
- 读写端点与 Unix socket 复用同一个 `Daemon::dispatch`，语义一致。

## 6. GUI

### 6.1 后端（Tauri）

- **Bridge**：常驻线程拥有一条 IPC 连接，自动重连；Tauri 命令通过 channel 提交
  请求，桥线程串行写请求并读取匹配 id 的响应，期间把事件转发给事件循环；
- **事件循环**：把守护进程事件合并成最多 25 Hz 的 `app://snapshot` 全量快照推给
  前端（快照 ~10 KB，本地 WebView 开销可忽略），前端无需轮询；
- **主题跟随**：独立线程每 2 s 读 XDG Portal `color-scheme`，变化时推
  `app://theme`；回退顺序 portal → `GTK_THEME` → `gsettings` → KDE globals；
- **服务管理**：调用 `systemctl --user` 启停/启用/安装用户单元；无 systemd 时
  直接 spawn `eweadnd`（日志写入 `~/.local/state/eweadn/daemon.log`）；
- 所有命令均为 `async`（Tauri 线程池执行），避免阻塞 UI 主线程。

### 6.2 前端

- 原生 ES module + CSS 变量主题，无构建步骤、无 npm 依赖、无 CDN；
- `state.js` 单一快照存储 + 订阅 + diff 活动流；`main.js` 用 `requestAnimationFrame`
  合并渲染；
- 六个页面模块按需渲染；键盘组件使用 `keymap.json` 的 18.25u 几何绝对定位；
- `window.__TAURI__` 缺失时加载 `mock/tauri-mock.js`（实现全部 20 个命令与 3 个
  事件），使页面能在普通浏览器中预览和自动截图测试。

## 7. 系统集成

- **udev**：对 `0c45:8006` / `0c45:fefe` 的 hidraw 节点设置 `uaccess` ACL、
  `eweadn` 组与 `/dev/eweadn-hidraw` 稳定链接；驱动发现时优先使用稳定链接，但
  始终以 sysfs 的 usage page 校验为准，不依赖符号链接存在。
- **自动更新**：`crates/eweadn-update` 查询 GitHub Releases，下载
  `eweadn-<version>-x86_64-unknown-linux-gnu.tar.gz`，用同 Release 的
  `SHA256SUMS` 校验后原子替换 `eweadn`/`eweadnd`/`eweadn-gui`；CLI 与 GUI
  共用该库，重启守护进程/界面由各自负责。
- **单实例锁**：守护进程启动时对 `<socket>.lock` 加 `flock`，第二个实例会在
  打开设备前失败并在错误/日志中给出持有者 PID，避免两个 daemon 争抢设备；
  设备 flock 冲突时还会扫描 `/proc` 列出占用 hidraw 的进程，供 `eweadn daemon clean` 处理。
- **systemd 用户服务**：`Type=notify`（守护进程启动完成发 `READY=1`），
  `Restart=on-failure`，`ProtectSystem=strict` / `ProtectHome=read-only` +
  `ReadWritePaths` 只放开配置、状态与 runtime 目录；`RuntimeDirectory=eweadn`
  由 systemd 创建 700 的 socket 目录。
- **登录前启动**：`loginctl enable-linger $USER` 后用户服务在开机时即启动；
  此时没有 `uaccess` ACL，依赖 `eweadn` 组权限读取设备。
- **桌面入口**：`eweadn-gui.desktop` + hicolor 图标。

## 8. 安全与威胁模型

| 风险 | 缓解 |
| --- | --- |
| 本机其他用户读取按键配置 | socket 600 / 配置 600 / 设备节点 660+组 |
| 恶意网页通过 localhost HTTP 改键盘 | 拒绝带 Origin 的跨源请求、JSON Content-Type、可选 token |
| 多进程同时打开设备导致协议错乱 | flock 独占；第二次打开报「已被独占」 |
| 配置损坏导致无法启动 | 原子写 + `.bak` + 加载时修复；损坏时回退初始方案 |
| 误触出厂重置 | API 需要 `confirm`，CLI 需要 `--yes`，GUI 输入 RESET |
| 固件返回脏数据被写回 | 读取长度/全零/一致性校验；不完整不写回 |
| 守护进程崩溃 | systemd 自动重启；配置原子写不会半写；状态可从设备重新读取 |

## 9. 测试与验证

| 层级 | 方式 | 规模 |
| --- | --- | --- |
| 协议编解码 | `eweadn-proto` 单元测试（黄金帧、分片、方向、宏、目录校验） | 41 |
| 传输/模拟器 | `eweadn-hid` 单元测试（发现解析、report id、重试、通知、断线） | 24 |
| 配置 | `eweadn-config` 单元测试（原子写、备份恢复、修复、校验） | 16 |
| 守护进程/API | `eweadnd` 单元测试（HTTP 路由、鉴权、CLI 无关注入、mock 设备 CRUD） | 18 |
| CLI | 参数解析/键名/颜色/动作解析单测 | 6 |
| GUI 后端 | 主题模式解析与系统主题探测单测 | 2 |
| 端到端 | `scripts/e2e.sh`：mock 设备 + CLI + HTTP + 持久化 + 切换延迟 + core dump 检查 | 36 断言 |
| GUI | Headless Chrome：13 张页面截图 + 7 组交互断言 + 0 JS 错误 | 21 项 |
| 系统集成 | `systemd-analyze verify`、`udevadm verify`、`desktop-file-validate` | 静态校验 |

无硬件环境下无法验证真实固件行为的部分（例如 `SET_KEY` 每帧应答时序）以厂商
SDK 的发送器实现为依据，并在驱动中加入超时/重试与「不完整不写回」保护。

## 10. 扩展

支持其他华奋达型号（X87 V2 / X75GC / M98 等）主要需要：

1. 在 `keymap.json` 中补充对应物理布局与槽位表（生成器已做一致性校验）；
2. 在 `catalog` 中补充该型号的灯效/Fn/高级键能力；
3. 若协议命令集不同，在 `eweadn-proto` 增加对应 ops，并在守护进程应用管线中
   按能力开关编排；
4. `eweadn-hid::discovery` 的 PID 白名单与 usage page 过滤扩展。
