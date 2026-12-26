# EWEADN X87 Linux Driver · 前行者 X87 键盘 Linux 驱动

在 Linux 上完整使用前行者（EWEADN）经典 X87 键盘：改键、22 种灯效、回报率/消抖/
休眠设置，多套配置方案秒级切换，图形界面随系统浅色/深色主题自动切换。
厂商只提供 Windows 上位机，本项目把它的 HID 协议重写成了原生 Linux 实现。

[![license](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![rust](https://img.shields.io/badge/rust-1.82%2B-orange.svg)](Cargo.toml)
[![platform](https://img.shields.io/badge/platform-Linux-lightgrey.svg)](#系统要求)

![概览（深色）](docs/screenshots/overview-dark.png)

| 概览（浅色） | 按键映射 |
| --- | --- |
| ![概览浅色](docs/screenshots/overview-light.png) | ![按键映射](docs/screenshots/keymap-dark.png) |
| **灯效** | **配置方案** |
| ![灯效](docs/screenshots/lighting-dark.png) | ![方案](docs/screenshots/profiles-dark.png) |

> 截图使用内置固件模拟器（`--mock`）与演示数据，不代表真实设备读数。

## 功能

- **开机自启动的驱动守护进程**：`eweadnd` 独占厂商 HID 接口，systemd 用户服务
  （Type=notify）随登录/开机启动；`install.sh --system --linger` 可在登录前启动。
  键盘插拔、休眠唤醒后自动重连并重新下发当前配置。
- **对外读写接口**（参考 [himos_psu](https://github.com/Betlund/himos_psu) 的形态）：
  - Unix socket 新行分隔 JSON 协议，支持请求/响应、`subscribe` 事件推送、schema 版本化；
  - 可选的 `127.0.0.1` HTTP JSON API（`/v1/status`、`/v1/profiles`、`/v1/led`、
    `/v1/led/off`、`/v1/led/on`、`/v1/performance`、`/v1/device/keys` …），支持
    Bearer token 与浏览器跨源防护；外部程序可临时关闭/恢复灯效且不影响方案；
  - `eweadn` 命令行覆盖全部能力，所有命令支持 `--json` 便于脚本化。
- **多套按键方案**：键盘固件只能保存一份配置，驱动在本机保存任意多套「方案」
  （键位映射 + 灯效 + 性能设置）。在界面或 CLI 里**选中方案只切换当前编辑对象**，
  点「应用到键盘」才会真正写入固件；守护进程会做内容比对，重复应用同一方案时
  跳过写入，应用通常 50–300 ms；内置默认 / CS / 守望先锋 / 办公预置，其中
  守望先锋预置换 `=` ↔ 左 Alt、把 Win 映射为 ScrollLock（避免误触开始菜单）
  并禁用 Menu 键（Menu/任意禁用键由 Linux 输入层屏蔽，需守护进程用户属于
  `input` 组）。
- **图形界面**：Tauri 2 + 原生 ES module 前端（无打包步骤、无外部依赖），
  概览 / 配置方案 / 按键映射 / 灯效 / 性能 / 设置六个页面，87 键真实几何键盘、
  22 种灯效动画预览、未应用状态提示、服务状态与诊断入口。
- **自动浅色/深色**：优先读取 XDG Desktop Portal 的 `org.freedesktop.appearance
  color-scheme`（KDE Plasma / GNOME 均可用），回退到 GTK/KDE 配置；也可在设置中
  强制浅色或深色。前端使用 CSS 变量整体换肤，切换带 150 ms 过渡。
- **快速响应**：守护进程单线程串行化设备访问，GUI 一次 IPC 往返即完成状态查询；
  页面操作乐观更新 + 事件推送，不做轮询。
- **零第三方 HID 依赖**：直接操作 `/dev/hidrawN`（poll 超时、report id、flock 独占），
  不依赖 libusb/libudev/hidapi。
- **GitHub Releases 自动更新**：GUI 设置页「软件更新」与 `eweadn update check/install`
  从 GitHub 下载发布包，校验 SHA-256 后原子替换 `eweadn`/`eweadnd`/`eweadn-gui`；
  推送 `v*` 标签由 GitHub Actions 自动构建发布。
- **可测试性**：内置完整固件模拟器；148 个 Rust 单元测试、52 项端到端测试与 28 项 UI 自动化检查全部无需硬件。

## 支持设备

| 型号 | 连接 | VID:PID | 状态 |
| --- | --- | --- | --- |
| 经典 X87（华奋达 `huafenda87`） | 有线 USB | `0c45:8006` | ✅ 已支持 |
| 经典 X87 | 2.4G 接收器 | `0c45:fefe` | ✅ 已支持（同一协议） |
| X87 V2 / X87 Neon / X87S / X87 HE | — | 其他 ID | ❌ 不同方案，未支持 |

判定依据：厂商 HID 接口的 usage page 为 `0xff68`、usage 为 `0x61`
（`/sys/class/hidraw/hidraw*/device/report_descriptor`）。

## 系统要求

- Linux，x86_64 / aarch64（任何能跑 Rust 1.82+ 的发行版）
- 桌面会话：KDE Plasma / GNOME / 其他支持 XDG Desktop Portal 的桌面
  （浅色/深色自动切换依赖 portal；无 portal 时回退读取 GTK/KDE 配置）
- 构建依赖（Arch 为例）：
  `rust` `cargo` `base-devel` `webkit2gtk-4.1` `gtk3` `libsoup3`
  `desktop-file-utils`（可选）
- 运行时：`systemd`（用户实例）、`udev`；GUI 需要 WebKitGTK 4.1

## 快速开始

### 1. 构建

```bash
git clone https://github.com/Betlund/EWEADN_Driver.git EWEADN_Driver
cd EWEADN_Driver
CARGO_HOME=$PWD/.cargo-home cargo build --release
```

> 仓库自带 `.cargo-home` 约定仅用于本机沙箱；普通机器直接 `cargo build --release`。

### 2. 安装

```bash
./install.sh                # 安装到 ~/.local，注册桌面入口与开机自启动服务
sudo ./install.sh --system  # 安装 udev 规则、创建 eweadn 组并加入当前用户
```

希望「开机即生效、无需先登录桌面」时，系统部分加 `--linger`：

```bash
sudo ./install.sh --system --linger
```

完成后**重新登录一次**（让 `eweadn` 组权限生效），然后：

```bash
eweadn doctor      # 环境自检
eweadn status      # 驱动 / 设备 / 当前方案
eweadn-gui         # 打开图形界面
```

### 3. 无硬件体验

没有键盘在手边也可以完整体验（内置固件模拟器，不会碰真实设备）：

```bash
./scripts/demo.sh            # 起模拟守护进程 + 打开 GUI
./scripts/demo.sh --headless # 只起模拟守护进程，按提示用 CLI 操作
```

## 使用

### 图形界面

| 页面 | 能做什么 |
| --- | --- |
| **概览** | 设备状态/固件/电量、87 键键盘预览、方案选择（选中后点「应用到键盘」写入）、回报率/休眠/消抖/灯效指标、最近活动 |
| **配置方案** | 新建/复制/编辑/导出/导入/删除方案；点击卡片选中，点「应用」写入键盘；已写入的方案打勾 |
| **按键映射** | 点击任意物理键，在「默认 / 禁用 / 键盘 / 多媒体 / 鼠标 / 功能 / SOCD」中选择；「禁用」标签页可一键屏蔽任意按键（输入层拦截）；支持 A+D、W+S 等多组 SOCD 配对与第 1/2 键优先级；单键或全部恢复出厂；Fn 键由固件固定 |
| **灯效** | 22 种灯效动画预览、主/副色、幻彩模式、亮度/速度 1–5 档、方向、心动时刻子模式；修改只保存到方案，点「应用到键盘」后写入 |
| **性能** | 回报率 125/250/500/1000 Hz、消抖 1–5 档、无线休眠 0–30 分钟、Win 锁、Windows/macOS 模式；修改保存到方案，点「应用到键盘」写入；恢复出厂需输入 RESET 确认 |
| **设置** | 主题（跟随系统/浅色/深色）、开机自启动与服务控制、socket/HTTP/token 信息、全部方案导入导出、GitHub 软件更新、关于 |

### 命令行

```bash
# 状态与设备
eweadn status
eweadn device show
eweadn device keys --json

# 方案
eweadn profiles list
eweadn profiles create "CS模式" --from 默认方案 --color "#FF5C7A"
eweadn profiles use CS模式
eweadn profiles use 守望先锋模式
eweadn profiles export 守望先锋模式 --output overwatch.json
eweadn profiles import game.json

# 改键（自动保存到当前方案并下发）
eweadn keys set --key Caps --action keyboard:29      # Caps → LeftCtrl
eweadn keys set --key A --action socd:4              # A + D 组成 SOCD 配对
eweadn keys set --key D --action socd:4              # 两个键要选相同模式
eweadn keys set --key F1 --action consumer:233       # F1 → 音量+
eweadn keys set --key F2 --action func:11            # F2 → 厂商功能（灯光效果切换）
eweadn keys set --key Caps --action disabled          # 禁用任意键（输入层屏蔽）
eweadn keys set --key Win --action keyboard:71        # Win → ScrollLock（游戏等效禁用）
eweadn keys reset --key Caps
eweadn keys reset --all

# 灯效与性能（直接写设备，加 --save 同步到当前方案）
eweadn led set --mode breathing --rgb 255,80,80 --brightness 4 --speed 3
eweadn performance set --report-rate 1000 --debounce 2 --sleep 5 --win-lock off

# 诊断 / 调试
eweadn doctor --json
eweadn daemon clean       # 结束残留 daemon 实例（设备被占用时）
eweadn discover
eweadn subscribe            # 打印守护进程事件流
eweadn daemon log --lines 100
eweadn service status
```

`--mock` 可让 CLI 自动拉起一个模拟守护进程（独立 socket 与配置文件）：
`eweadn --mock status`。

### 更新

发布包由 GitHub Actions 在推送 `v*` 标签时自动构建，包含
`eweadn-<version>-x86_64-unknown-linux-gnu.tar.gz` 和 `SHA256SUMS`。

```bash
eweadn update check            # 只检查 GitHub 上的最新版本
eweadn update install --yes    # 下载、校验、替换二进制并重启守护进程
```

GUI：设置 → 软件更新 → 检查更新 → 下载并安装 → 重启界面。

![软件更新](docs/screenshots/settings-update-dark.png)

更新只替换三个可执行文件；udev/systemd/desktop 等打包文件有变化时仍需重新运行
`./install.sh`。自更新需要系统里有 `curl`、`tar`、`sha256sum`，并能访问 GitHub。

### HTTP API

```bash
curl -s http://127.0.0.1:8765/v1/status | jq '.device.info'
curl -s http://127.0.0.1:8765/v1/profiles | jq '.profiles[].name'
curl -s -X POST http://127.0.0.1:8765/v1/profiles/<id>/activate
curl -s -X POST -H 'Content-Type: application/json' \
     -d '{"mode":7,"rgb":{"r":255,"g":80,"b":80},"secondary_rgb":{"r":0,"g":0,"b":0},
          "color_mode":0,"brightness":4,"speed":3,"backward":false,"effect_mode_type":0}' \
     http://127.0.0.1:8765/v1/led
```

完整接口见 [docs/api.md](docs/api.md)。默认只绑定 `127.0.0.1`；可在设置/配置中启用
Bearer token，浏览器跨源请求默认拒绝。

## 架构

```text
             ┌──────────────┐   IPC(JSON lines)   ┌────────────────────────────┐
 eweadn CLI ─┤              ├────────────────────►│                            │
             │ Unix socket  │                     │  eweadnd  (单线程事件循环)  │
 GUI (Tauri) ┤   + HTTP     │◄──── 事件推送 ──────┤   ├─ 设备会话 Session        │
             └──────────────┘                     │   ├─ 方案存储 ConfigStore   │
                                                  │   └─ 应用状态机             │
                                                  └─────────────┬──────────────┘
                                                                │ hidraw 64B 帧
                                                  ┌─────────────▼──────────────┐
                                                  │  EWEADN X87 (0c45:8006)     │
                                                  │  厂商 HID 接口 ff68:61      │
                                                  └────────────────────────────┘
```

- 守护进程是唯一打开设备的一方（`flock` 独占），CLI/GUI 只能通过 API 操作；
- 设备访问与配置写入在同一事件循环内严格串行，避免「读到一半被改」的竞态；
- 连接后按 `apply_on_connect` 自动下发当前方案，保证固件状态与宿主机一致；
- 方案写入顺序：按键表（512 B / 10 帧）→ 性能配置（读-改-写保留保留位）→ 灯效；
- 事件总线：`device` / `apply` / `config` / `settings` / `shutdown`，GUI 据此增量刷新。

更多设计细节见 [docs/architecture.md](docs/architecture.md)。

## 文件与目录

| 内容 | 路径 |
| --- | --- |
| 配置方案与设置 | `$XDG_CONFIG_HOME/eweadn/config.json`（默认 `~/.config/eweadn/`，权限 600，原子写入 + `.bak`） |
| 守护进程 socket | `$XDG_RUNTIME_DIR/eweadn/daemon.sock`（权限 600） |
| 状态/日志目录 | `$XDG_STATE_HOME/eweadn/`（`~/.local/state/eweadn/`） |
| systemd 用户服务 | `~/.config/systemd/user/eweadnd.service` |
| udev 规则 | `/etc/udev/rules.d/99-eweadn.rules` |
| 稳定设备链接 | `/dev/eweadn-hidraw` |

环境变量覆盖：`EWEADN_SOCKET`、`EWEADN_CONFIG`、`EWEADN_RUNTIME_DIR`、
`EWEADN_LOG`（日志级别）、`EWEADN_MOCK=1`（模拟模式）；
`EWEADN_UPDATE_REPO`（默认 `Betlund/EWEADN_Driver`）、`EWEADN_UPDATE_API`
（GitHub API 根地址，镜像/测试用）、`EWEADN_UPDATE_TOKEN`/`GITHUB_TOKEN`
（私有仓库或更高 API 限额）。

## 主题跟随

守护进程与 GUI 都不锁定主题。GUI 后端每 2 秒读取一次 XDG Desktop Portal 的
`org.freedesktop.appearance color-scheme`，桌面切换深/浅色时通过 `app://theme`
事件立即换肤；读取失败时依次回退到 `GTK_THEME`、`gsettings`、KDE `kdeglobals`。
设置页的「跟随系统 / 浅色 / 深色」保存到守护进程设置并持久化；
`EWEADN_THEME=dark|light` 可用于强制指定（调试用）。

## 安全模型

- 设备节点由 udev `uaccess` ACL + `eweadn` 组授权，守护进程以当前用户身份运行，
  不需要 root，也不长期持有提权能力；
- 配置只在本机读写，无遥测、无网络请求；
- HTTP API 仅绑定回环地址，写接口默认拒绝带 `Origin` 头的浏览器跨源请求；
  可启用 Bearer token；Unix socket 权限 600；
- 「恢复出厂设置」等破坏性操作需要显式确认（CLI `--yes`、HTTP `confirm=true`、
  GUI 输入 RESET）。

## 已知限制

- 只支持经典 X87（`huafenda87`）。X87 V2 / Neon / X87S / X87 HE 是不同方案，
  不在当前支持范围。
- 经典 X87 固件不开放 Fn 层改键，驱动不会尝试写入 Fn 层。
- 宏与自定义单键 RGB 的协议编解码已实现（`eweadn-proto` / CLI / HTTP），GUI 尚未
  提供编辑器；GUI 暂不提供自定义灯色编辑。
- 2.4G 模式偶发丢包由重试与「不完整数据不写回」保护处理；切换方案时若设备离线，
  会在下次连接时自动补齐。
- 自动更新仅替换可执行文件，且依赖 GitHub Releases 与 `curl`/`tar`/`sha256sum`；
  没有 Release 或网络不可达时会在界面/CLI 明确报错，不影响已安装版本。

## 开发

```bash
# 单元测试（协议/传输/配置/守护进程/HTTP）
CARGO_HOME=$PWD/.cargo-home cargo test --workspace

# 端到端测试（模拟固件，无硬件；含 CLI、HTTP、持久化、方案切换延迟）
./scripts/e2e.sh

# 前端预览（浏览器，mock 后端）
cd apps/gui/ui && python3 -m http.server 8811 --bind 127.0.0.1
# http://127.0.0.1:8811/index.html?theme=dark&page=overview

# 前端截图与交互验收（需先启动 apps/gui/ui 的静态服务器）
node scripts/ui-verify.mjs
```

代码结构：

```text
crates/eweadn-proto   协议编解码 + 内嵌键位/动作目录（无 I/O）
crates/eweadn-hid     sysfs 发现 + hidraw 传输 + 固件模拟器
crates/eweadn-config  方案/设置模型 + 原子持久化
crates/eweadnd        守护进程（设备事件循环 + IPC + HTTP）
crates/eweadn-cli     eweadn 命令行
apps/gui/ui           原生 ES module 前端（无构建）
apps/gui/src-tauri    Tauri 后端（IPC 桥、主题跟随、systemd 控制）
packaging/            udev / systemd / desktop / 图标
docs/                 协议、架构、API、安装与截图
```

## 逆向来源

本项目基于对 `EWEADN E-HUB` v3.3.5（Electron + WebHID 前端
`https://new-hub.eweadn.cn` + `@hfd-sdk/keyboard-sdk@2.0.2`）的静态分析与协议逆向，
协议细节、帧格式、命令表和编码规则见 [docs/protocol.md](docs/protocol.md)。
逆向过程的原始证据与脚本位于相邻项目 `前行者键盘驱动逆向/`。

## 许可证

[MIT](LICENSE)。「前行者 / EWEADN」是其权利人的商标，本项目与厂商无关联。
