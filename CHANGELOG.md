## [0.2.6] - 2026-12-26

- 按键编辑抽屉新增独立的「禁用」标签页：一键把任意物理键设为「禁用此键」，
  不再需要翻找键盘动作列表里的 `0x6B` 项（键盘标签页里重复的禁用项已移除）。
- 通用化输入层屏蔽：方案中所有标记为禁用的键，守护进程都会在 X87 evdev 节点上
  同时拦截其**出厂 usage scancode** 与厂商 `0x6B` 哨兵：
  - 固件硬连的 Menu 键也能被真正屏蔽；
  - 普通键即使固件只把 `0x6B` 当成 F16，也不会向系统输出任何按键；
  - 切换方案、断连、编辑当前方案或退出守护进程时恢复原键码；Mock 不触碰真实设备。
- 禁用仍需要守护进程用户可读写 `/dev/input/event*`（通常为 `input` 组）；若权限
  不足，日志会提示，固件层的 `0x6B` 写入仍保留作降级。
- 端到端与 UI 自动化补充任意键禁用、Win 预设与「禁用」标签页验证。

## [0.2.5] - 2026-12-26

- 真机探测确认：用户所说的「Menu 键」实际是左 Win 键（HID `0xE3` /
  `KEY_LEFTMETA`，`MSC_SCAN=0x700e3`），按下会弹出桌面开始菜单；此前一直改的是
  键盘右侧真正的 Menu/APP 键（HID `0x65`），所以无效。
- 「守望先锋模式」新增 Win 键处理：把槽位 81 映射为 ScrollLock（`0x47`，
  Overwatch 未绑定该键），真机验证不再弹出开始菜单；同时保留 Menu 的输入层屏蔽。
- `config.json` schema 升到 3：旧配置自动为守望先锋预设补上 Win 映射（已有自定义
  Win 改键时保留），并刷新旧预置描述；升级后用户自行恢复 Win 不会被再次覆盖。
- 修复 `install.sh` 用 `enable --now` 无法重启已运行服务的问题：改为
  `enable` + `restart`，升级后守护进程真正切换到新版本。
- 新增 `scripts/menu-probe.py` 只读诊断脚本（查询 scancode 映射并打印 X87 evdev
  实际按键事件），用于定位键码/节点问题。

## [0.2.4] - 2026-12-26

- 真机验证发现：固件 1.23 虽然接受 Menu 槽位（86）写入并能回读，但物理 Menu
  键仍输出默认菜单键码；厂商映射表里的 `0x6B`「禁用按键」和 ScrollLock 重映射
  都不会影响它（键表中 `=` / 左 Alt 互换正常，说明 SET_KEY 生效）。
- 「守望先锋模式」的 Menu 禁用改为在 Linux 输入层实现：守护进程在当前应用方案
  把 Menu 标记为禁用时，对该键盘的 evdev 节点把 Menu scancode 映射为
  `KEY_UNKNOWN`；切换方案、断开重连或守护进程退出时恢复原键码。Mock 守护进程
  不会触碰宿主真实输入设备。
- 该功能要求守护进程用户能读写 `/dev/input/event*`（通常加入 `input` 组；
  本机用户已在 `input` 组）。失败时守护进程日志会给出提示，不影响其他改键。
- 修正 0.2.3 中「禁用按键」仅对 Menu 生效的说明；`Action::disabled()` 仍作为
  方案标记和键盘目录显示使用。

## [0.2.3] - 2026-12-24

- 新增「禁用按键」动作：沿用厂商固件的 `pageType=2 / usage=0x6B` 哨兵（官方
  映射表中的 `⊠ 禁用按键`），按键不输出任何信号；目录中 `0x6B` 由 `F16` 改名为
  「禁用按键」，CLI 支持 `--action disabled`（`none` / `off` 同义）。
- 内置「守望先锋模式」预置默认禁用 Menu 键（槽位 86）；`config.json` schema
  从 1 升到 2，旧配置首次加载时一次性为守望先锋方案补上禁用的 Menu（已有自定义
  Menu 映射时不覆盖；升级后用户自行恢复 Menu 也不会被再次禁用）。
- 文档与端到端测试同步补充 Menu 禁用验证。

## [0.2.2] - 2026-12-01

本轮针对逆向真值与真机部署审查出的 12 项问题修复如下。

### 硬件安全与协议

- 同 VID:PID 兄弟机型消歧：有线按 `HID_NAME` 排除 SMART875 / X75 / M98 等，
  2.4G 建连后校验 `work_mode=2` 时 `product=5`，并拒绝固件状态异常的设备；
  移除了不安全的 `/input2` 兜底，`doctor` 会单独诊断无 `0xFF68:0x61` 的旧固件。
- 回报率切换触发 USB 重枚举：`SET_GAME_MODE` 改为方案下发最后一步，写后容忍
  重枚举断连并自动重连；2.4G 模式禁止改回报率（GUI 同步禁用）。
- SOCD 支持多组独立配对（A+D 与 W+S），新增 `peer`/`first` 字段（旧配置兼容），
  修正「第 1 键优先 / 第 2 键优先」文案与配对键序，并对固件 <1.23 提示。
- 分片按应答 `addr` 校验并偏移重组；hidraw 写入使用描述符解析出的 report id。
- 灯效元数据修正（单点亮/单熄灭/一触即发可调速、百花争艳固定配色、自定义灯效
  不暴露颜色/速度），GUI 的 `color_mode=1` 改为「幻彩」，心动时刻提供真实 4 档
  子模式与心形/背景双色；空宏方案会清空固件残留宏表。

### 安装、诊断与更新

- systemd `ProtectHome=read-only` 首装 EROFS：安装/服务启动前预创建 0700
  配置与状态目录，unit 的 `ReadWritePaths` 支持自定义 XDG 路径。
- `doctor` 修正系统安装提示，区分 eweadn 组「当前会话已生效」与「需注销重登」；
  `install.sh` 拒绝用 root 执行用户态安装。
- 自更新按 CPU 架构选择资产，跨架构直接拒绝；下载强制 HTTPS、不向 CDN
  重定向泄露 API token，临时目录改为 0700 随机排他创建。

### GUI / CLI / API

- 编辑页离开或应用前使用 debounce `.flush()`，避免 250–350 ms 内漏写草稿；
  修复编辑当前激活方案后「未应用」徽标被下一次快照抹掉。
- HTTP API 无条件拒绝浏览器 Origin 写请求，并校验 Host 仅允许回环地址，
  防 DNS rebinding；设置页修改 HTTP 端口后提示需重启守护进程。
- CLI `led set` 新增 `--forward`（反向可切回正向）；修正「前行者」文案。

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
