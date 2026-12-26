# 前行者 X87（华奋达 `huafenda87`）HID 协议

本文是驱动实现所依据的协议参考。内容来自对 `EWEADN E-HUB v3.3.5` 的
Electron 外壳、远端 WebHID 前端（`https://new-hub.eweadn.cn`）与
`@hfd-sdk/keyboard-sdk@2.0.2` 的静态逆向，以及 Linux 侧 sysfs 实机描述符核对。
逆向原始证据见相邻工程 `前行者键盘驱动逆向/`。

> 本文中的「必须 / 应当」是对实现的约束，不代表厂商保证。

## 1. 设备与接口

| 项目 | 值 |
| --- | --- |
| 有线 PID | `0c45:8006`（USB 字符串 `SONIX / X87`） |
| 2.4G 接收器 PID | `0c45:fefe`（`2.4G Dongle`） |
| 厂商接口 | HID usage page `0xFF68`、usage `0x61` |
| 接口位置（实测有线） | USB 接口 #2（`usb-…-4/input2`） |
| Report | 无 report id；Input(0x62)/Output(0x63)/Feature(0x64) 均为 **64 字节** |
| 同一设备的其他接口 | #0 Boot 键盘（8B）、#1 复合键盘/Consumer（勿用于配置） |

Linux 下对应 `/dev/hidrawN`；设备同时存在多个 hidraw 节点，**只有厂商接口**能
读写配置协议。识别方法：读 `/sys/class/hidraw/hidrawN/device/report_descriptor`
严格匹配顶层 usage page `0xFF68` 与 usage `0x61`，并通过 `HID_NAME`（排除 `SMART875` / `X75` / `M98` 等同 PID 兄弟型号）及 `GET_DEVICE_INFO.product == 5`（2.4G 接收器）消歧。

## 2. 帧格式

### 2.1 主机 → 键盘（请求，64 字节，Report ID 0）

| 偏移 | 字段 | 说明 |
| --- | --- | --- |
| 0 | magic | 固定 `0xAA` |
| 1 | cmd | 命令码 |
| 2 | content len | 本帧有效载荷字节数（0..56）；`SET_FACTORY_RESET` 中复用为 resetType |
| 3..5 | addr | 数据区偏移，小端 u16 |
| 5 | header0 | 命令特定（默认 0） |
| 6 | is_last | 分片传输的最后一帧为 `1`，否则 `0` |
| 7 | header2 | 保留（默认 0） |
| 8..64 | payload | 最多 56 字节 |

Linux hidraw 写需要前置 report id 字节：实际写入为 `00` + 64 字节帧（共 65 字节）。

### 2.2 键盘 → 主机（应答 / 通知，64 字节）

| 偏移 | 字段 | 说明 |
| --- | --- | --- |
| 0 | magic | 固定 `0x55`（2.4G 唤醒等极少数帧为 `A6 FF 01`，驱动直接忽略） |
| 1 | cmd | 回显请求命令；异步通知为 `0xFA..0xFD` |
| 2 | len/type | 长度或子类型（如 `0xFC` 下 `0x04`=2.4G 断开，`0x05`=复位，`0x06`=休眠） |
| 3..5 | addr | 回显请求 addr |
| 5..8 | meta | 命令特定（2.4G 命令可能含电量等） |
| 8..64 | payload | 最多 56 字节 |

**没有全局 CRC/校验和**。仅两处特殊校验：

1. `SET_LED_EFFECT (0x23)` 的 16 字节载荷尾 `[14..16]` 固定写 `0xAA 0x55`；
2. 旧版 `setMusicDataV1 (0x35)` 在整帧第 31 字节写 sum。

### 2.3 分片

单帧最多 56 字节有效载荷。大于 56 字节的数据（如 512 字节按键表）按 addr 递增
分片：`addr = addr_start + 56 * index`，仅最后一帧 `is_last = 1`。
512 字节表 = 9×56 + 8 字节，共 10 帧。

SDK 的发送器对**每一帧**都等待对应 cmd 的应答（默认单帧超时 500 ms、重试 3 次；
驱动实现为 500 ms / 1 次重试）。个别写入（如工厂重置）不等待应答：发送后等待
100 ms；写入非空宏时指针表分片不置 `is_last`，由动作区最后一帧置位，清空全部宏时指针表最后一帧置 `is_last=1` 提交全零指针表；修改有线回报率会触发 USB 重新枚举，驱动将 `SET_GAME_MODE` 放在最后并在发出后容忍紧随而来的超时或断连再自动重连。

### 2.4 应答匹配

驱动默认同时校验 `cmd` 与回显 `addr` 字节，并按应答 `addr` 偏移重组分片载荷。等待应答期间应忽略：

- 异步通知帧（`0xFA..=0xFD`）；
- 非 `0x55` 开头的噪声帧；
- 其他命令的迟到应答（最多忽略 64 帧后报错）。

## 3. 命令码

| cmd | 名称 | 方向 | 载荷 | 说明 |
| --- | --- | --- | --- | --- |
| `0x0F` | `SET_FACTORY_RESET` | 写 | 0 | content len 字节作 resetType：`0xFF` 全部重置，`0x05` 清除校准；无应答 |
| `0x10` | `GET_DEVICE_INFO` | 读 | 56 | 设备/固件/电量/连接模式 |
| `0x11` / `0x21` | `GET/SET_GAME_MODE` | 读/写 | 56 | 性能与系统模式（读-改-写） |
| `0x12` / `0x22` | `GET/SET_KEY` | 读/写 | 512 | 基础层按键表（128 槽 × 4 B） |
| `0x13` / `0x23` | `GET/SET_LED_EFFECT` | 读/写 | 16 | 主灯效 |
| `0x14` / `0x24` | `GET/SET_CUSTOM_LED_DATA` | 读/写 | 512 | 自定义单键 RGB 表 |
| `0x15` / `0x25` | `GET/SET_MACRO` | 读/写 | 变长 | 宏：0..399 指针表 + 400+ 动作区 |
| `0x16` / `0x26` | `GET/SET_FN_KEY` | 读/写 | 512 | Fn 层按键表（**经典 X87 不支持**） |
| `0x1B` / `0x2B` | `GET/SET_LIGHT_BOX` | 读/写 | 24 | 灯箱灯效（本型号无） |
| `0x1D` / `0x2D` | `GET/SET_SIDE_LIGHT` | 读/写 | 24 | 侧灯（本型号无） |
| `0x33` / `0x37` / `0x3B` | `GET_ALL_LIGHTS_RGB*` | 读 | 512/变长 | 实时全键 RGB 回读 |
| `0x35` / `0x3C` | `SET_MUSIC_DATA*` | 写 | 变长 | 音乐律动帧 |
| `0x42` | `SET_LED_DATA` | 写 | 变长 | 动态灯效流 |
| `0xFA..=0xFD` | 通知 | 异步 | — | 设备状态 / 断连 / 休眠 / 复位 |

未列出的磁轴（RT/DKS/MT/TGL/校准）命令仅用于磁轴型号，经典 X87 不适用；
经典 X87 唯一开放的高级键是 **SOCD**。

## 4. 数据结构

### 4.1 设备信息 `GET_DEVICE_INFO (0x10)` — 56 B

| 载荷偏移 | 字段 |
| --- | --- |
| `[4..6]` | vid（u16 LE，实测 `0x0C45`） |
| `[6..8]` | pid（u16 LE，实测 `0x8006`） |
| `[8]`/`[9]` | 版本：`((b8 & 0x0F) + (b8>>4)*10 + b9*100)/100`（如 `1.08`） |
| `[12..14]` / `[14..16]` | manufacturer / product（u16 LE，用于区分复用接收器的型号） |
| `[16]` | workMode：0=USB，1=蓝牙，2=2.4G |
| `[17]` | 电量 0..100 |
| `[18]` | 充电状态：0=未充，1=充电中，2=充满 |
| `[20..22]` | axisInfo（磁轴） |
| `[30]` | frameVersion（固件框架版本） |
| `[31]` | lightingVersion |
| `[32]` | firmwareStatus：0=正常，1=损坏 |

### 4.2 性能配置 `GET_GAME_MODE (0x11)` / `SET_GAME_MODE (0x21)` — 56 B

| 载荷偏移 | 字段 | 取值 |
| --- | --- | --- |
| `[1]` | gameMode（Win 锁） | 0/1 |
| `[2]` | fnSwitch | 0/1 |
| `[3]` | sleepTime | 0..30 分钟（0=永不休眠） |
| `[4]` | keyDelay（消抖） | 1..5 |
| `[5]` | reportRate | 0=125，1=250，2=500，3=1000 Hz |
| `[6]` | systemMode | 0=Windows，1=macOS |
| `[7]` | tftDisplayTime | 0=24h，1=12h（无屏幕型号忽略） |
| `[8]`/`[9]` | top/bottom dead zone | ×100（磁轴） |
| `[10]` | scanRate | 原样保留 |
| `[11]`/`[14]` | stabilityMode / autoCalibration | 原样保留 |

写入采用**读-改-写**：先 `GET_GAME_MODE`，只修改驱动负责的字段，其余字节原样回写，
避免清掉固件保留位。注意：官方 SDK 的 `setGameMode` 只回写部分字段（且用 0 填充），
本驱动不采用该做法。

### 4.3 主灯效 `GET/SET_LED_EFFECT (0x13/0x23)` — 16 B

| 载荷偏移 | 字段 | 取值 |
| --- | --- | --- |
| `[0]` | mode | 见灯效表；`0x00` 关灯，`0x80` 自定义，`0xFE` 心动时刻 |
| `[1..4]` | red/green/blue | 主色 |
| `[4]` | driverSetting | 写入固定 `0xFF` |
| `[5..8]` | secondary R/G/B | 副色 |
| `[8]` | colorMode | 0=单色，1=幻彩 |
| `[9]` | brightness | 硬件档位 1..5 |
| `[10]` | speed | 硬件档位 1..5 |
| `[11]` | direction | 见下 |
| `[12]` | effectModeType | 仅 `mode=0xFE` 使用：0=心形呼吸，1=背景呼吸，2=同时呼吸，3=常亮 |
| `[14..16]` | checkCode | 固定 `0xAA 0x55` |

方向编码随模式不同：

- `mode == 0x0A`（多彩纵横）：`3`=Forward，`2`=Backward；
- `mode ∈ {0x0B, 0x0C, 0x10, 0x12}`：`0`=Forward，`1`=Backward；
- 其他模式忽略方向字段（写 0）。

灯效模式：

| mode | 名称 | mode | 名称 |
| --- | --- | --- | --- |
| `0x00` | 关闭 | `0x0B` | 随波逐流 |
| `0x01` | 常亮 | `0x0C` | 峰回路转 |
| `0x02` | 单点亮 | `0x0D` | 一触即发 |
| `0x03` | 单熄灭 | `0x0E` | 一石二鸟 |
| `0x04` | 繁星点点 | `0x0F` | 涟漪扩散 |
| `0x05` | 漫天飞雪 | `0x10` | 川流不息 |
| `0x06` | 百花争艳 | `0x11` | 重峦叠嶂 |
| `0x07` | 动态呼吸 | `0x12` | 雨打芭蕉 |
| `0x08` | 光谱循环 | `0x13` | 斑斓穿梭 |
| `0x09` | 彩泉涌动 | `0x80` | 自定义 |
| `0x0A` | 多彩纵横 | `0xFE` | 心动时刻 |

### 4.4 按键表 `GET/SET_KEY (0x12/0x22)` — 512 B

128 个槽位 × 4 字节，槽位下标即固件 keyIndex（物理键与槽位号的映射见第 5 节）。
每槽 4 字节：

| 字节 | 含义 |
| --- | --- |
| `[0]` | pageType |
| `[1]` | param1 |
| `[2]` | param2 |
| `[3]` | param3 |

pageType 编码（经典 X87 支持的部分）：

| pageType | 动作 | param1 | param2 | param3 |
| --- | --- | --- | --- | --- |
| 0 | 默认/未设置 | 0 | 0 | 0 |
| 1 | 鼠标 | 1=按键 / 3=滚轮 | 按键位或滚动量 | 0 |
| 2 | 键盘 | 0 | HID usage（见第 6 节） | 0 |
| 3 | 多媒体 Consumer | value 低字节 | value 高字节 | 0 |
| 6 | 宏 | macroId | repeat mode | 重复次数 |
| 11 | SOCD | 1=第 1 键优先 2=第 2 键优先 3=后击优先 4=中立 | 配对按键 1 的 HID usage | 配对按键 2 的 HID usage |
| 13 | 厂商功能 | value 的 24-bit 大端三字节 | | |

pageType 8..10/12/14/15 属于磁轴/高级键，经典 X87 不开放；读取时驱动保留原始
4 字节，不擅自改写。经典 X87 固件需 **v1.23 及以上** 才开放硬件 SOCD。

**SOCD 是成对写入的**：固件要求参与冲突消除的两个按键（例如 A 和 D）在各自槽位
里保存完全相同的签名 `[11, mode, key1_usage, key2_usage]`，且支持在同一个方案内同时配置多组独立配对（如 A+D 与 W+S）。只写 mode、缺掉
param2/param3 会被固件当作无效配置，表现为这两个键完全按不动。驱动在构建按键表
时会按显式 `peer`/`first` 配对（并兼容旧版双键隐式配对）合并成签名写入两个槽位；不完整或模式不一致
的 SOCD 组合会被忽略（相关按键保持出厂功能），不会把键盘写坏。

**写入策略**：固件按整表接收。驱动以出厂默认表为底（87 个物理槽位写
pageType=2 + 默认 HID usage，Fn 键特殊写 `[2,0,0xAF,0]`），叠加方案中显式改写的
槽位，其余槽位写 0；从未改键时也整表写入，避免把「脏底座」写回固件。读取到
全零/不完整表时驱动拒绝基于该表做增量写入。

### 4.5 自定义单键 RGB `GET/SET_CUSTOM_LED_DATA (0x14/0x24)` — 512 B

128 项 × 4 字节：`[ledId, r, g, b]`。`mode=0x80`（自定义）时固件使用该表。

### 4.6 宏 `GET/SET_MACRO (0x15/0x25)` — 变长

- 地址 `0..400`：100 × u32 LE 指针表，0 表示空槽；指针是宏体在数据区中的偏移；
- 地址 `400+`：每个宏体 = 4 字节头部 + n 条 4 字节动作：
  - 头部前 2 字节 = 动作数的 16-bit 字长（`action_count * 2`），后 2 字节保留；
  - 动作：`[delay_ms u16 LE][keycode u8][flags u8]`；
  - flags：键盘按下 `0xB0`、键盘松开 `0x30`、鼠标/系统按下 `0x90`、松开 `0x10`。

指针表写入时所有分片 `is_last=0` 并由宏体区最后一帧 `is_last=1` 提交；清空宏（0 个宏）时指针表最后一帧置 `is_last=1`。

## 5. 物理键位与槽位映射（87 键 TKL）

经典 X87 为 87 键 TKL 配列，物理键与固件槽位（keyIndex）对应关系如下
（每行 3 元组：物理键名 / 槽位 / 默认 HID usage；`Fn` 的默认 param2 为 `0xAF`）：

```text
行0: Esc/0/41  F1/1/58  F2/2/59  F3/3/60  F4/4/61  F5/5/62  F6/6/63
     F7/7/64  F8/8/65  F9/9/66  F10/10/67  F11/11/68  F12/12/69
     PrtSc/99/70  ScrLk/100/71  Pause/102/72
行1: ` /16/53  1/17/30  2/18/31  3/19/32  4/20/33  5/21/34  6/22/35
     7/23/36  8/24/37  9/25/38  0/26/39  -/27/45  =/28/46  Bksp/92/42
     Ins/103/73  Home/104/74  PgUp/105/75
行2: Tab/32/43  Q/33/20  W/34/26  E/35/8  R/36/21  T/37/23  Y/38/28
     U/39/24  I/40/12  O/41/18  P/42/19  [/43/47  ]/44/48  \\/60/49
     Del/106/76  End/107/77  PgDn/108/78
行3: Caps/48/57  A/49/4  S/50/22  D/51/7  F/52/9  G/53/10  H/54/11
     J/55/13  K/56/14  L/57/15  ;/58/51  '/59/52  Enter/76/40
行4: LShift/64/225  Z/65/29  X/66/27  C/67/6  V/68/25  B/69/5  N/70/17
     M/71/16  ,/72/54  ./73/55  //74/56  RShift/75/229  Up/90/82
行5: LCtrl/80/224  LWin/81/227  LAlt/82/226  Space/83/44  RAlt/84/230
     Fn/85/0xAF  Menu/86/101  RCtrl/87/228  Left/88/80  Down/89/81  Right/91/79
```

键盘物理宽度 18.25u（1u = 一个标准键帽），几何数据见
`crates/eweadn-proto/data/keymap.json`（由 `tools/data/gen_catalog.py` 生成并校验）。

**不可改键**：Fn 键（槽位 85）由固件固定；驱动与 GUI 均拒绝改 Fn。
非物理槽位（87 个之外）不接受改键。

## 6. 键盘 HID usage 参考

`pageType=2` 的 param2 使用 USB HID Keyboard/Keypad (0x07) usage：

- 字母 `a..z`：`0x04..0x1D`
- 数字 `1..0`：`0x1E..0x27`
- Enter `0x28`、Esc `0x29`、Backspace `0x2A`、Tab `0x2B`、Space `0x2C`
- 符号：`- 0x2D`、`= 0x2E`、`[ 0x2F`、`] 0x30`、`\ 0x31`、`; 0x33`、
  `' 0x34`、`` ` 0x35 ``、`, 0x36`、`. 0x37`、`/ 0x38`
- CapsLock `0x39`、F1..F12 `0x3A..0x45`
- PrtSc `0x46`、ScrLk `0x47`、Pause `0x48`
- Ins `0x49`、Home `0x4A`、PgUp `0x4B`、Del `0x4C`、End `0x4D`、PgDn `0x4E`
- 方向：Right `0x4F`、Left `0x50`、Down `0x51`、Up `0x52`
- NumLock `0x53`、小键盘 `0x54..0x63`
- 修饰键：LCtrl `0xE0`、LShift `0xE1`、LAlt `0xE2`、LWin `0xE3`、
  RCtrl `0xE4`、RShift `0xE5`、RAlt `0xE6`、RWin `0xE7`
- **禁用按键**：厂商把 `0x6B` 标为「禁用按键」（通用 HID 中为 F16，但 X87
  没有 F16 键）。真机固件 1.23 实测：Menu 槽位 86 写入后能回读，但物理 Menu
  仍输出默认键码（`=` / 左 Alt 互换正常，说明 `SET_KEY` 生效）；`0x6B` 与
  ScrollLock 重映射都不能禁用 Menu。因此驱动/GUI 把 `0x6B` 作为「禁用按键」
  方案标记；`eweadnd` 在 Linux 输入层（evdev）同时拦截每个被禁用键的**出厂
  usage scancode** 和 `0x6B` 哨兵（映射为 `KEY_UNKNOWN`），从而覆盖 Menu 这类
  硬连键和普通键，见 `docs/architecture.md`。该机制需要 `input` 组读写权限。

Consumer（pageType=3）使用 16-bit Consumer usage，例如音量+ `0x00E9`、
音量- `0x00EA`、静音 `0x00E2`、播放/暂停 `0x00CD`；完整列表见
`crates/eweadn-proto/data/actions.json`。

厂商功能（pageType=13）的 24-bit value 来自 SDK 功能表（如 `11`=灯光效果切换、
`13`=灯光亮度+、`22`=锁定 Win、`1`=恢复出厂设置）；完整 153 条见 actions.json。

## 7. 时序、错误与安全

- 单帧应答超时建议 500 ms、最多重试 1–3 次；整次应用总预算 ≤ 12 s；
- 同一时刻只允许一个进程打开厂商接口（`flock` 独占）。驱动在打开失败时给出
  「已被其他进程独占」错误；
- 2.4G 接收器在休眠/唤醒时可能出现截断或错乱数据：读取完整表并校验长度/非全零后
  才允许写回；应用失败不影响已保存的本机方案；
- `SET_FACTORY_RESET` 没有应答，发送后至少等待 100 ms 再继续；
- 恢复出厂会清除键盘上的自定义键位/灯效，属于破坏性操作，API/CLI/GUI 均要求
  显式确认；
- 驱动不会写入 Fn 层、磁轴、TFT、灯箱、侧灯等本型号不支持的参数。

## 8. 实现对照

| 协议能力 | `eweadn-proto` | 暴露到 CLI/GUI |
| --- | --- | --- |
| 帧构造/解析/分片/重组 | `frame.rs`、`ops.rs` | — |
| 设备信息 | `device.rs` | `eweadn device show`、概览页 |
| 性能配置（读-改-写） | `device.rs` | `eweadn performance`、性能页 |
| 22 种灯效 | `device.rs`、`consts.rs` | `eweadn led`、灯效页 |
| 128 槽按键表 | `keys.rs`、`catalog.rs` | `eweadn keys`、按键映射页 |
| 键位/动作目录 | `data/keymap.json`、`data/actions.json` | 按键映射页选项 |
| 自定义单键 RGB | `device.rs` | 仅协议/CLI（GUI 暂未开放） |
| 宏 | `macros.rs` | 仅协议/CLI（GUI 暂未开放） |
| 异步通知 | `device.rs` | 守护进程断连/休眠处理 |
| 出厂重置 | `ops.rs` | `device reset`、性能页危险区 |

## 9. 证据与不确定性

- 帧格式、命令表、按键 4 字节编码、灯效字段、性能字段来自 SDK 源码与 Web 前端
  Source Map 的直接阅读；
- 87 键物理布局与槽位来自 SDK 的 `KEYCODE_MAP_HFD` / `KEYCODE_MAP_HFD_LAYOUT`
  表，并经生成脚本做槽位集合一致性校验；
- 本机沙箱没有 `/dev/hidraw*`，真实硬件写入未能在此环境复测；驱动通过
  「读-改-写 + 长度/一致性校验 + 重试」降低风险，并提供 `eweadn doctor` 与
  `eweadn device keys` 做人工核对；
- 若你的键盘固件版本与逆向样本不同，个别字段/灯效模式可能不生效——协议层对未知
  值保持原样读回，不会静默清零。
