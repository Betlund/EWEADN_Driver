# 安装、开机自启动与故障排查

## 1. 前置条件

- Linux（x86_64 / aarch64），Rust 1.82+（构建时需要）
- systemd + udev（用户服务用于开机自启动）
- WebKitGTK 4.1 / GTK3（仅 GUI 需要）
- 构建依赖示例：

  | 发行版 | 安装命令 |
  | --- | --- |
  | Arch / Manjaro | `sudo pacman -S --needed base-devel rust webkit2gtk-4.1 gtk3 libsoup3` |
  | Fedora | `sudo dnf install gcc gcc-c++ make rust cargo webkit2gtk4.1-devel gtk3-devel libsoup3-devel` |
  | Debian / Ubuntu | `sudo apt install build-essential rustc cargo libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev` |
  | openSUSE | `sudo zypper install gcc gcc-c++ make rust cargo webkit2gtk4.1-devel gtk3-devel libsoup-3.0-devel` |

  版本过旧的发行版若没有 `webkit2gtk-4.1`，可以只安装 CLI + 守护进程
  （`./install.sh` 会安装 GUI 二进制，但缺少 WebKitGTK 时无法启动 GUI）。

## 2. 构建

```bash
cd EWEADN_Driver
cargo build --release
```

产物：`target/release/eweadnd`（守护进程）、`eweadn`（CLI）、`eweadn-gui`（GUI）。

> 本仓库在开发机上使用 `CARGO_HOME=$PWD/.cargo-home` 只是沙箱内的缓存目录约定；
> 普通机器无需设置。

## 3. 安装

安装分两部分：

### 3.1 用户部分（不需要 root）

```bash
./install.sh
```

默认行为：

- 复制三个可执行文件到 `~/.local/bin/`
- 安装桌面入口到 `~/.local/share/applications/`
- 安装图标到 `~/.local/share/icons/hicolor/256x256/apps/eweadn.png`
- 生成并启用 systemd 用户服务 `~/.config/systemd/user/eweadnd.service`
  （`systemctl --user enable --now eweadnd`）

可选参数：

| 参数 | 说明 |
| --- | --- |
| `--prefix DIR` | 安装前缀（默认 `~/.local`） |
| `--profile debug` | 使用 `target/debug` 下的二进制（开发用） |
| `--no-service` | 只安装文件，不碰 systemd 服务 |
| `--build` | 缺少二进制时自动 `cargo build` |
| `--dry-run` | 只打印将执行的操作 |

### 3.2 系统部分（需要 root）

```bash
sudo ./install.sh --system
```

会：

1. 创建系统组 `eweadn`（已存在则跳过）；
2. 把运行 `sudo` 的用户（`SUDO_USER`）加入 `eweadn` 组；
3. 安装 `/etc/udev/rules.d/99-eweadn.rules` 并重新加载 udev 规则；
4. 可选：`--linger` 时执行 `loginctl enable-linger <用户>`，让用户服务在登录前启动。

完成后 **重新登录一次**（或重启），让新的组成员关系生效。

### 3.3 验证

```bash
eweadn doctor
eweadn status
eweadn-gui
```

`doctor` 会逐项检查：守护进程、版本、HTTP API、设备发现、`/dev` 节点、稳定链接、
udev 规则、用户组、配置文件权限、systemd 服务与开机自启动、linger。全部通过时
首次运行即可使用。

## 4. 权限模型

键盘有三个 HID 接口，只有厂商配置接口（usage page `0xff68`, usage `0x61`）能读写
配置协议。udev 规则对 VID:PID 为 `0c45:8006` / `0c45:fefe` 的 hidraw 节点：

```udev
ENV{HID_ID}=="0003:00000C45:00008006", MODE="0660", GROUP="eweadn", TAG+="uaccess"
ENV{HID_ID}=="0003:00000C45:0000FEFE", MODE="0660", GROUP="eweadn", TAG+="uaccess"
ENV{HID_ID}=="0003:00000C45:00008006", ENV{HID_PHYS}=="*/input2", SYMLINK+="eweadn-hidraw"
```

- `TAG+="uaccess"`：systemd-logind 给当前活动会话用户加 ACL，桌面登录后即可用；
- `GROUP="eweadn"`：给「登录前启动」（linger）或没有 uaccess 的场景兜底；
- `SYMLINK`：给有线型号的厂商接口（HID 接口 #2，`HID_PHYS` 以 `/input2` 结尾）
  创建稳定链接 `/dev/eweadn-hidraw`。2.4G 接收器的接口布局可能不同，不保证该链接；
  驱动始终用 sysfs 的 usage page `0xff68:0x61` 校验并回退到 `/dev/hidrawN`，
  **不依赖链接存在**，缺少链接只是少一个调试便利，不影响功能。

驱动以普通用户身份运行，不需要 root；守护进程内部用 `flock(LOCK_EX)` 独占设备。

## 5. 开机自启动细节

### 5.1 服务内容

安装后的用户单元（模板见 `packaging/systemd/eweadnd.service.in`）：

```ini
[Unit]
Description=EWEADN X87 keyboard driver daemon

[Service]
Type=notify
ExecStart=/home/<user>/.local/bin/eweadnd
Restart=on-failure
RestartSec=2
Environment=EWEADN_LOG=info
NoNewPrivileges=yes
PrivateTmp=yes
ProtectSystem=strict
ProtectHome=read-only
RuntimeDirectory=eweadn
RuntimeDirectoryMode=0700
ReadWritePaths=-%h/.config/eweadn -%h/.local/state/eweadn %t/eweadn
RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6
LockPersonality=yes
MemoryDenyWriteExecute=yes
```

- `Type=notify`：守护进程初始化完成后发 `READY=1`，systemd 才认为启动完成；
- 只开放配置/状态/runtime 目录可写，其余文件系统只读；
- 崩溃自动重启（`Restart=on-failure`）。

### 5.2 「登录后启动」与「开机即启动」

| 场景 | 需要 |
| --- | --- |
| 打开桌面后自动可用 | `systemctl --user enable eweadnd`（`install.sh` 默认已做） |
| 未登录（开机即生效） | `loginctl enable-linger $USER`（`install.sh --system --linger`） |

启用 linger 时用户服务随系统启动，此时没有 `uaccess` ACL，依赖 `eweadn` 组权限；
因此 **必须** 完成系统部分并重新登录/重启一次。

### 5.3 常用命令

```bash
eweadn service status
eweadn service enable      # 开机自启动
eweadn service disable
eweadn daemon start|stop|restart|log
systemctl --user status eweadnd
journalctl --user -u eweadnd -f
```

## 6. 卸载

```bash
./uninstall.sh                 # 停止服务、删除程序/桌面入口/服务单元
sudo ./uninstall.sh --system   # 删除 udev 规则（组保留，可手动 groupdel）
./uninstall.sh --purge         # 连同 ~/.config/eweadn（方案与设置）一起删除
```

## 7. 故障排查

先跑 `eweadn doctor`（可加 `--json`）。常见问题：

| 现象 | 原因 / 处理 |
| --- | --- |
| `未找到 EWEADN X87 键盘` | 键盘未插好；2.4G 接收器未配对；`sysfs` 被其它驱动占用。用 `eweadn discover` 看是否枚举出厂商接口（usage=`ff68:61`）。 |
| `doctor` 提示「稳定链接 /dev/eweadn-hidraw 不存在」 | 仅影响调试便利，驱动仍可工作；重新执行系统部分安装并触发 udev 即可：`./install.sh --system`（root），或 `udevadm trigger --subsystem-match=hidraw`。 |
| 设备发现成功但 `/dev/hidrawN` 不存在 | hidraw 内核模块缺失或 udev 未创建设备节点。`sudo modprobe hidraw`、`udevadm trigger`，再检查 `ls /dev/hidraw*`。 |
| `权限不足` | 未安装 udev 规则或未重新登录；`sudo ./install.sh --system` 后重新登录；确保 `id -nG` 含 `eweadn`。 |
| `设备已被其他进程独占` / 键盘已插好但显示「未检测到设备」或「设备异常」 | 另一个进程（最常见是残留的旧 `eweadnd` 实例）持有 `/dev/hidrawN` 的 flock。驱动会扫描 `/proc` 并在设备详情里列出占用者 PID；运行 `eweadn daemon clean` 结束所有残留实例，再 `eweadn daemon start`（或 `systemctl --user restart eweadnd`）。守护进程另有 `<socket>.lock` 单实例锁，正常情况下不会出现两个实例。 |
| 守护进程反复重启 | `eweadn daemon log` / `journalctl --user -u eweadnd` 查看；常见为 HTTP 端口被占用（会在日志中提示并继续运行）或配置文件损坏（自动从 `.bak` 恢复）。 |
| 方案切换很慢 | 2.4G 干扰或鼠标回报率极高时可能重试；驱动默认 500 ms/帧超时、1 次重试，并会跳过内容相同的写入。可换有线连接验证。 |
| GUI 打不开 | 缺少 WebKitGTK 4.1 运行库；`cargo build --release` 失败时检查 `webkit2gtk-4.1.pc` 是否存在。 |
| 主题不跟随系统 | 桌面没有 XDG Portal（少见）时回退到 GTK/KDE 配置；可在设置页手动选浅色/深色，或用 `EWEADN_THEME=dark eweadn-gui` 强制。 |
| HTTP API 返回 403 | 请求带了 `Origin`（浏览器跨源）。用 `curl`/脚本访问，或在设置中配置 token 并携带 `Authorization`。 |
| HTTP API 端口冲突 | 修改设置中的端口后重启守护进程，或启动参数 `--http-port 8790` / `off`。 |
| 恢复出厂后改键消失 | 恢复出厂会清除键盘内自定义配置；驱动若开启「连接后应用」会重新下发当前方案，属预期行为。 |

### 手动检查清单

```bash
lsusb | grep -i 0c45                          # 设备是否在 USB 总线上
ls /sys/class/hidraw/                          # 是否枚举出 hidraw
cat /sys/class/hidraw/hidraw3/device/uevent   # HID_ID / HID_NAME
ls -l /dev/eweadn-hidraw                       # 稳定链接
id -nG                                          # 是否已加入 eweadn 组
eweadn doctor --json | jq '.[] | select(.state != "ok")'
```

## 8. 升级

推荐使用内置的 GitHub Release 更新（会校验 SHA-256 后原子替换二进制）：

```bash
eweadn update check            # 查看当前/最新版本
eweadn update install --yes    # 下载并安装，自动重启守护进程
eweadn doctor
```

GUI 也可以：设置 → 软件更新 → 检查更新 → 下载并安装 → 重启界面。更新只替换
`eweadn`、`eweadnd`、`eweadn-gui`；安装脚本、udev/systemd 单元或桌面入口有变化时，
仍需重新执行 `./install.sh`（系统部分用 `./install.sh --system`）。

从源码手动升级（开发者/无 Release 时）：

```bash
git pull
cargo build --release
./install.sh                  # 覆盖安装二进制、重启用户服务
eweadn doctor
```

配置格式向后兼容（当前 `schema: 3`，只增字段）；升级不会清空方案，旧 `schema`
会在首次加载时自动升级：为内置「守望先锋模式」补上禁用的 Menu 键，并把
Win 键映射为 ScrollLock（避免游戏中误触开始菜单）。

「禁用按键」（包括守望先锋预置的 Menu）由守护进程在 Linux 输入层屏蔽实现；
固件对 Menu 槽位的改键不生效，普通键也统一走输入层拦截。守护进程用户需要能
读写 `/dev/input/event*`，通常即加入 `input` 组后重新登录；权限不足时日志会
提示，并保留固件 `0x6B` 写入作降级。屏蔽只在应用该方案时生效，切走方案、断开
键盘或退出守护进程都会恢复；Mock 守护进程不会触碰真实输入设备。

升级时 `install.sh` 会重启 systemd 用户服务。如果此时桌面上还有之前由 GUI
自动拉起的旧 `eweadnd` 进程，新服务会因单实例锁/设备 flock 无法启动，并在日志里
写出占用者 PID；执行一次 `eweadn daemon clean` 后再启动服务即可。
