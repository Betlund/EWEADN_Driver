## [0.2.1] - 2026-11-30

### 新增

- **外部程序开关灯效**：HTTP `POST /v1/led/off` / `POST /v1/led/on`，CLI
  `eweadn led off/on`，GUI 灯效页「恢复灯效」横幅。关闭只影响硬件并设置运行时
  覆盖状态，**不修改方案**；断线重连和 `apply_on_connect` 会继续保持关闭，直到
  `/v1/led/on`、直接写入灯效、手动应用方案、恢复出厂或守护进程重启。
- `GET /v1/led` 现在同时返回实际硬件灯效 `led`、当前方案灯效 `profile_led` 和
  `lighting_disabled`；`DeviceRuntime` 增加 `lighting_disabled` 字段。
- IPC 方法 `lighting_set_enabled` / `lighting_state`，供 CLI/GUI 与外部程序使用。

### 修复

- 外部关闭灯效与驱动逻辑的冲突：关闭/恢复会清空方案应用缓存，下一次应用一定
  重新写入灯效；手动「应用到键盘」会清除外部关闭状态并恢复方案灯效；GUI 显示
  外部关闭横幅，避免“界面显示灯亮、键盘实际关闭”的误解。
- 关闭灯效写入 `mode=0` 时仍满足固件 brightness/speed 1..5 校验，避免无效帧。

## [0.2.0] - 2026-11-29

### 新增

- **GitHub Releases 自动更新**：`eweadn update check/install` 与 GUI 设置页
  「软件更新」。更新会下载 `eweadn-<version>-x86_64-unknown-linux-gnu.tar.gz`，
  校验同 Release 中的 `SHA256SUMS`，然后原子替换 `eweadn`/`eweadnd`/`eweadn-gui`
  并重启守护进程；安装后提示重启控制面板。
- **发布流水线**：`scripts/package-release.sh` 生成发布包与校验文件；
  `.github/workflows/release.yml` 在推送 `v*` 标签时由 GitHub Actions 构建并发布
  Release 资产（版本号与 tag 不一致会失败）。
- 方案切换改为「先选择、后应用」：点击顶栏下拉、概览方案卡片或配置方案卡片
  只切换当前查看/编辑的方案，不再立即写键盘；必须点「应用到键盘」才会下发。
  已写入的方案显示「已写入键盘」，选中但未应用的方案显示「未应用」，各页面
  编辑只保存到方案。灯效页也不再实时写设备，统一走应用按钮。
- 内置方案调整：原「游戏方案」更名为「CS模式」（内容不变：A/D SOCD 配对 + 红色
  呼吸灯）；新增「守望先锋模式」，在标准布局基础上把 `=`/`+` 键与左 Alt 互换。
  老配置启动时会自动迁移（原地重命名并补上新模式），不会覆盖用户自己的改键。
- `eweadn daemon clean`：结束所有残留 `eweadnd` 进程、清理失效 socket，并报告
  仍占用 hidraw 的其它进程；GUI 设置页同步新增「清理残留」按钮。
- 守护进程单实例锁（`<socket>.lock` flock）：第二个实例在打开键盘前即失败并
  报告持有者 PID；设备被 flock 占用时会扫描 `/proc` 列出占用进程。
- `eweadn doctor` 新增「驱动实例」「hidraw 占用」检查项；「设备连接」现在会直接
  显示守护进程是否已成功读到键盘（型号 / 固件 / 节点），不再只看 `/sys` 是否存在。

### 修复

- 游戏方案中 A / D 完全无法按下：SOCD 槽位只写了模式，缺少 param2/param3 的配对键
  usage，固件把无效签名当成「禁用」。现在驱动把两个 SOCD 槽位合并为
  `[pageType=11, mode, key1, key2]` 并同时写入两个槽位；不完整或模式不一致的组合
  会被安全忽略（按键保持出厂功能）。GUI 增加配对状态提示并强制同一对按键使用
  相同模式。
- 修复 udev 规则匹配：`ATTRS{bInterfaceNumber}` 写在厂商属性之后永远无法匹配，导致
  `/dev/eweadn-hidraw` 稳定链接不生成；改用 `ENV{HID_ID}` / `ENV{HID_PHYS}` 匹配
  （已在真机 HID 描述符上用 `udevadm test` 验证）。
- 有线连接时电量显示 0%：X87 固件 1.23 在有线模式下把 `battery_level` 字节报成 0，
  且 USB 供电本身不提供电池容量。驱动新增 `battery_percent`：只在无线模式下
  有值，USB 下为 `null`。GUI 有线时显示「USB 供电 · 电量不可读」（不再出现 0%
  或假的 100%），无线时显示真实电量；CLI 同步。
- 键盘已插好却显示「未检测到设备/设备异常」：此前设备被另一个 eweadnd 实例
  flock 独占时只显示笼统错误；现在会明确列出占用者 PID，并可用
  `eweadn daemon clean` 一键恢复。
- GUI 在 systemd 用户单元已安装时不再于启动超时后额外 spawn 一个普通进程，
  避免出现两个守护进程争抢设备。
- GUI 在灯效 / 性能 / 按键映射页自动保存方案时报
  `invalid args 'patch' for command 'profile_update'`：前端与 mock 后端把
  方案字段平铺传入，而 Tauri 命令按 `docs/ui-contract.md` 约定需要
  `{ id, patch }`。现在 `api.profileUpdate` 统一转换为嵌套 `patch`，
  mock 后端同时兼容两种形态；已在真实 Tauri 窗口中回归验证
  （切换游戏方案灯效、改回报率、保存后写入键盘）。
- 前端截图/交互验收脚本移入 `scripts/ui-verify.mjs`（此前位于被忽略的
  `.preview/` 目录），便于在仓库内复现验证。

### 变更

- 版本号提升到 `0.2.0`；仓库地址与更新源统一为
  `https://github.com/Betlund/EWEADN_Driver`。
- 更新检查仅在你显式点击/执行时访问 GitHub，不发送设备或配置数据。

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
