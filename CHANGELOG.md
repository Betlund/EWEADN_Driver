# Changelog

本项目遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/) 与语义化版本。

## [0.1.0] - 2026-11-28

首个公开版本。基于对前行者（EWEADN）X87 经典版（华奋达 `huafenda87` 方案，
`0c45:8006` 有线 / `0c45:fefe` 2.4G 接收器）WebHID 上位机的逆向结果实现。

### 新增

- **协议层** `eweadn-proto`：64 字节 `0xAA/0x55` 分片帧、设备信息、性能配置、
  22 种灯效、128 槽按键表、自定义灯色表、宏表、SOCD 等编解码，附带键位/动作目录
  （120 键盘动作 / 17 媒体动作 / 7 鼠标动作 / 153 功能动作 / 4 种 SOCD）。
- **传输层** `eweadn-hid`：纯 sysfs 发现厂商 HID 接口（usage page `0xff68`）、
  直接读写 `/dev/hidrawN`（poll 超时、report id 处理、flock 独占、断线检测）、
  完整固件模拟器（无硬件即可测试整套链路）。
- **守护进程** `eweadnd`：独占设备、热插拔重连、连接后自动下发当前方案、
  方案应用状态机与进度事件、Unix socket JSON 行协议、可选 HTTP JSON 读写 API、
  systemd `Type=notify` 集成、原子配置持久化（含 `.bak` 恢复）。
- **命令行** `eweadn`：状态/设备/方案/改键/灯效/性能/守护进程/systemd 服务/
  环境诊断/HTTP 接口说明/事件订阅，全部支持 `--json` 与 `--mock`。
- **图形界面** `eweadn-gui`（Tauri 2 + 原生 ES module 前端）：概览、配置方案、
  按键映射、灯效、性能、设置六个页面；浅色/深色主题随桌面自动切换；87 键真实
  几何键盘；22 种灯效动画预览；方案一键切换与未应用提示；systemd 服务控制。
- **安装与系统集成**：`install.sh` / `uninstall.sh`、udev 规则（`uaccess` ACL、
  `eweadn` 组、`/dev/eweadn-hidraw` 稳定链接）、systemd 用户服务模板、
  桌面入口与图标；`install.sh --system --linger` 支持登录前启动。
- **文档与验证**：`docs/protocol.md`、`docs/architecture.md`、`docs/api.md`、
  `docs/install.md`；107 个 Rust 单元测试、36 项端到端测试（`scripts/e2e.sh`）、
  Headless Chrome UI 验收脚本（13 页截图 + 交互断言）。

### 已知限制

- 仅支持经典 X87（`huafenda87`）；X87 V2 / Neon / X87S / X87 HE 等不同方案不在
  当前支持范围。
- 经典 X87 固件不开放 Fn 层改键（`SET_FN_KEY`），GUI 中也标记为不支持。
- 宏（`SET_MACRO`）已有完整编解码与 CLI/文档支持，但 GUI 尚未提供宏编辑器；
  自定义单键灯色表（`SET_CUSTOM_LED_DATA`）同理。
- 2.4G 模式下个别固件响应可能受干扰；驱动内置重试与「不完整数据不写回」保护。
