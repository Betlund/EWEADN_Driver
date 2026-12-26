#!/usr/bin/env bash
# EWEADN X87 Linux driver installer.
#
# Usage:
#   ./install.sh                # install binaries, desktop entry and user service
#   sudo ./install.sh --system  # install udev rule and create the eweadn group
#   ./install.sh --dry-run      # show what would be done
#
# Options:
#   --prefix DIR     install prefix (default: ~/.local)
#   --system         system part: udev rule + group + optional linger (root)
#   --linger         with --system: allow the user service to start at boot
#   --no-service     do not touch the systemd user service
#   --build          build release binaries with cargo when missing
#   --profile NAME   prefer release (default) or debug binaries
#   --dry-run        print commands instead of executing them
#   -h, --help       show this help
set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"
SYSTEM_MODE=0
LINGER=0
NO_SERVICE=0
BUILD=0
DRY_RUN=0
PROFILE="auto"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

die() { printf '错误: %s\n' "$*" >&2; exit 1; }
log() { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
run() {
    if [[ $DRY_RUN == 1 ]]; then
        printf '    [dry-run] %s\n' "$*"
    else
        "$@"
    fi
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --prefix) PREFIX="${2:?--prefix 需要参数}"; shift 2 ;;
        --prefix=*) PREFIX="${1#*=}"; shift ;;
        --system) SYSTEM_MODE=1; shift ;;
        --linger) LINGER=1; shift ;;
        --no-service) NO_SERVICE=1; shift ;;
        --build) BUILD=1; shift ;;
        --profile) PROFILE="${2:?--profile 需要参数}"; shift 2 ;;
        --profile=*) PROFILE="${1#*=}"; shift ;;
        --dry-run) DRY_RUN=1; shift ;;
        -h|--help) sed -n '2,20p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) die "未知参数: $1" ;;
    esac
done

CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
STATE_HOME="${XDG_STATE_HOME:-$HOME/.local/state}"
UNIT_DIR="$CONFIG_HOME/systemd/user"
UDEV_RULE="/etc/udev/rules.d/99-eweadn.rules"

# ---------------------------------------------------------------------------
# System part (root): udev permissions + group membership.
# ---------------------------------------------------------------------------
if [[ $SYSTEM_MODE == 1 ]]; then
    [[ $EUID -eq 0 ]] || die "--system 需要 root 权限，请使用 sudo ./install.sh --system"
    TARGET_USER="${SUDO_USER:-}"
    [[ -n $TARGET_USER && $TARGET_USER != root ]] || log "警告: 未检测到 SUDO_USER，将只安装 udev 规则"

    if ! getent group eweadn >/dev/null 2>&1; then
        log "创建 eweadn 用户组"
        run groupadd --system eweadn
    else
        log "用户组 eweadn 已存在"
    fi
    if [[ -n $TARGET_USER ]]; then
        if id -nG "$TARGET_USER" | tr ' ' '\n' | grep -qx eweadn; then
            log "$TARGET_USER 已在 eweadn 组中"
        else
            log "将 $TARGET_USER 加入 eweadn 组（重新登录后生效）"
            run usermod -aG eweadn "$TARGET_USER"
        fi
    fi

    log "安装 udev 规则到 $UDEV_RULE"
    run install -Dm644 "$ROOT/packaging/udev/99-eweadn.rules" "$UDEV_RULE"
    if command -v udevadm >/dev/null 2>&1; then
        run udevadm control --reload-rules
        run udevadm trigger --subsystem-match=hidraw --action=change
    fi

    if [[ $LINGER == 1 && -n $TARGET_USER ]]; then
        log "开启 linger，让用户服务在登录前启动 ($TARGET_USER)"
        run loginctl enable-linger "$TARGET_USER"
    fi

    log "系统部分完成"
    if [[ -n $TARGET_USER ]]; then
        printf '\n请重新登录（或重启）以便 %s 获得 eweadn 组权限。\n' "$TARGET_USER"
    fi
    exit 0
fi

# ---------------------------------------------------------------------------
# User part: binaries, desktop entry, systemd user service.
# ---------------------------------------------------------------------------
if [[ $EUID -eq 0 ]]; then
    die "用户部分请勿使用 sudo 运行（否则会安装到 /root）；安装系统 udev 规则请用: sudo ./install.sh --system"
fi
BINARIES=(eweadnd eweadn eweadn-gui)
if [[ "$PROFILE" == "auto" ]]; then
    if [[ -x "$ROOT/target/release/eweadnd" ]]; then
        PROFILE="release"
    else
        PROFILE="debug"
    fi
fi
[[ "$PROFILE" == "release" || "$PROFILE" == "debug" ]] || die "--profile 只支持 release 或 debug"
BIN_DIR_SRC="$ROOT/target/$PROFILE"
missing=0
for binary in "${BINARIES[@]}"; do
    [[ -x "$BIN_DIR_SRC/$binary" ]] || missing=1
done
if [[ $missing == 1 ]]; then
    if [[ $BUILD == 1 ]]; then
        command -v cargo >/dev/null 2>&1 || die "找不到 cargo，无法构建项目"
        log "使用 cargo 构建 $PROFILE 版本"
        if [[ "$PROFILE" == "release" ]]; then
            (cd "$ROOT" && run cargo build --release)
        else
            (cd "$ROOT" && run cargo build)
        fi
        BIN_DIR_SRC="$ROOT/target/$PROFILE"
    else
        die "未找到 $BIN_DIR_SRC 下的可执行文件。先运行 'cargo build --release' 或加 --build 参数"
    fi
fi
log "使用 $PROFILE 版本二进制: $BIN_DIR_SRC"

BIN_DIR="$PREFIX/bin"
APP_DIR="$DATA_HOME/applications"
ICON_DIR="$DATA_HOME/icons/hicolor/256x256/apps"

log "安装可执行文件到 $BIN_DIR"
for binary in "${BINARIES[@]}"; do
    run install -Dm755 "$BIN_DIR_SRC/$binary" "$BIN_DIR/$binary"
done

log "安装桌面入口与图标"
run install -Dm644 "$ROOT/packaging/desktop/eweadn-gui.desktop" "$APP_DIR/eweadn-gui.desktop"
run install -Dm644 "$ROOT/packaging/icons/eweadn.png" "$ICON_DIR/eweadn.png"
if command -v update-desktop-database >/dev/null 2>&1; then
    run update-desktop-database "$APP_DIR" || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    run gtk-update-icon-cache -q "$DATA_HOME/icons/hicolor" || true
fi

if [[ $NO_SERVICE == 0 ]]; then
    log "安装 systemd 用户服务（开机自启动）"
    # Pre-create writable dirs so ReadWritePaths under ProtectHome=read-only works on first start.
    run install -dm700 "$CONFIG_HOME/eweadn" "$STATE_HOME/eweadn"
    run mkdir -p "$UNIT_DIR"
    unit_tmp="$(mktemp)"
    sed -e "s|@EXECSTART@|$BIN_DIR/eweadnd|g" \
        -e "s|@CONFIG_DIR@|$CONFIG_HOME/eweadn|g" \
        -e "s|@STATE_DIR@|$STATE_HOME/eweadn|g" \
        "$ROOT/packaging/systemd/eweadnd.service.in" > "$unit_tmp"
    run install -Dm644 "$unit_tmp" "$UNIT_DIR/eweadnd.service"
    rm -f "$unit_tmp"
    if command -v systemctl >/dev/null 2>&1; then
        if run systemctl --user daemon-reload 2>/dev/null && \
           run systemctl --user enable eweadnd.service 2>/dev/null && \
           run systemctl --user restart eweadnd.service 2>/dev/null; then
            log "服务已启用并重启：eweadnd.service"
        else
            printf '\033[1;33m警告:\033[0m 无法连接 systemd 用户实例。\n'
            printf '      请登录桌面会话后手动执行: systemctl --user enable --now eweadnd.service\n'
        fi
    fi
fi

cat <<EOF

用户部分安装完成。

下一步（需要 root 权限，安装 udev 规则与用户组）:
    sudo "$ROOT/install.sh" --system

如果希望用户服务在登录前就启动（开机即生效，无需先登录桌面）:
    sudo "$ROOT/install.sh" --system --linger
完成系统部分后请重新登录一次，然后运行:
    eweadn doctor
    eweadn-gui
EOF
