# 项目级说明（EWEADN_Driver）

面向 Linux 的开源前行者（EWEADN）X87 键盘驱动：Rust 守护进程 + CLI + Tauri 图形界面。
本文件只记录本仓库内成立的约定。

## 目录与职责

- `crates/eweadn-proto`：纯协议编解码与内嵌键位目录（`data/*.json`，由
  `tools/data/gen_catalog.py` 生成，勿手改生成物）。无 I/O，单元测试覆盖。
- `crates/eweadn-hid`：sysfs 发现、hidraw 传输、固件模拟器（`MockDevice`）。
- `crates/eweadn-config`：方案/设置模型与原子持久化。**所有写盘只发生在守护进程**。
- `crates/eweadnd`：单线程 actor 事件循环独占设备；Unix socket + HTTP API。
- `crates/eweadn-cli`：`eweadn` 命令，全部走守护进程 IPC，除 `discover`/`doctor`
  的只读探测外不直接碰设备。
- `apps/gui/ui`：无构建步骤的原生 ES module 前端；`apps/gui/src-tauri` 为 Tauri 后端。
- `packaging/`：udev、systemd 用户单元模板、desktop 入口与图标。
- `docs/`：协议、架构、API、安装文档与界面截图。

## 硬约束

1. **不要绕过守护进程写设备**：设备由 `eweadnd` flock 独占，CLI/GUI 通过 IPC 操作。
2. **不要手改生成数据**：`crates/eweadn-proto/data/*.json`、`apps/gui/ui/mock/*.json`、
   `packaging/icons/eweadn.png` 由脚本生成；改生成器后重跑：
   `python3 tools/data/gen_catalog.py ...`、`scripts/sync-ui-mock.sh`、`tools/gen_icons.py`。
3. **前端无外部依赖**：不得引入 CDN、npm 运行时依赖或构建步骤；保持 `window.__TAURI__`
   缺失时 mock 可预览。
4. **危险写操作必须显式确认**：恢复出厂设置、删除方案需要确认参数（CLI `--yes`，
   HTTP `confirm=true`，GUI 输入 RESET）。
5. **不要提交 `target/`、`.cargo-home/`、`.e2e-run/`、`.preview/` 与任何日志/core 文件。**
6. **不重复逆向内容**：协议细节以 `docs/protocol.md` 为准；逆向原始证据在相邻的
   `../前行者键盘驱动逆向/` 工程，本仓库只保留蒸馏后的实现所需数据。

## 常用命令

```bash
CARGO_HOME=$PWD/.cargo-home cargo test --workspace
CARGO_HOME=$PWD/.cargo-home cargo clippy --workspace --all-targets
CARGO_HOME=$PWD/.cargo-home cargo fmt --all
./scripts/e2e.sh          # 无硬件端到端（mock 固件）
./scripts/demo.sh         # 起模拟守护进程并打开 GUI
```

本机沙箱内没有 `/dev/hidraw*`，硬件相关验证需用户在真实桌面环境运行
`install.sh` / `eweadn doctor`；不要在沙箱里尝试 `mknod` 或请求更高权限。

## 发布与更新

- 版本号在根 `Cargo.toml` 的 `workspace.package.version` 与
  `apps/gui/src-tauri/tauri.conf.json` 同步；推送 `vX.Y.Z` tag 会触发
  `.github/workflows/release.yml` 构建并发布 GitHub Release。
- 本地打包：`./scripts/package-release.sh`（产出 `dist/`，已 gitignore，
  含 tarball 与 `SHA256SUMS`）。
- 自更新逻辑在 `crates/eweadn-update`：只访问 GitHub Releases，校验
  SHA-256 后原子替换三个可执行文件。测试/镜像可用 `EWEADN_UPDATE_API`、
  `EWEADN_UPDATE_REPO`、`EWEADN_UPDATE_TOKEN` 覆盖。
- 更新只替换二进制；udev/systemd/desktop 变更仍需 `install.sh`。

## 编码风格

- Rust：`cargo fmt` + clippy 零警告；协议错误用 `ProtoError`，I/O 用 `HidError`，
  配置用 `ConfigError`，API 边界统一转人类可读中文错误字符串。
- 前端：用户数据只用 `textContent`/`h()` 插入，不用 innerHTML 拼接；模块 <600 行。
- 注释/文档字符串英文，用户界面与 CLI 输出中文。
