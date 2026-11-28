#!/usr/bin/env bash
# EWEADN X87 Linux driver uninstaller.
#
# Usage:
#   ./uninstall.sh               # remove user binaries, desktop entry and service
#   sudo ./uninstall.sh --system # remove the udev rule
#   ./uninstall.sh --purge       # also delete the saved profiles/settings
#
# Options:
#   --prefix DIR  installation prefix (default: ~/.local)
#   --system      system part (root): remove udev rule
#   --purge       also remove ~/.config/eweadn
#   --dry-run     print commands instead of executing them
#   -h, --help    show this help
set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"
SYSTEM_MODE=0
PURGE=0
DRY_RUN=0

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
        --purge) PURGE=1; shift ;;
        --dry-run) DRY_RUN=1; shift ;;
        -h|--help) sed -n '2,18p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) die "未知参数: $1" ;;
    esac
done

CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
UNIT_PATH="$CONFIG_HOME/systemd/user/eweadnd.service"

if [[ $SYSTEM_MODE == 1 ]]; then
    [[ $EUID -eq 0 ]] || die "--system 需要 root 权限，请使用 sudo ./uninstall.sh --system"
    log "移除 udev 规则"
    run rm -f /etc/udev/rules.d/99-eweadn.rules
    if command -v udevadm >/dev/null 2>&1; then
        run udevadm control --reload-rules
    fi
    log "系统部分已移除（eweadn 用户组保留，可用 groupdel eweadn 删除）"
    exit 0
fi

log "停止并移除 systemd 用户服务"
if command -v systemctl >/dev/null 2>&1; then
    run systemctl --user disable --now eweadnd.service 2>/dev/null || true
fi
run rm -f "$UNIT_PATH"
if command -v systemctl >/dev/null 2>&1; then
    run systemctl --user daemon-reload 2>/dev/null || true
fi

log "移除可执行文件"
for binary in eweadnd eweadn eweadn-gui; do
    run rm -f "$PREFIX/bin/$binary"
done

log "移除桌面入口与图标"
run rm -f "$DATA_HOME/applications/eweadn-gui.desktop"
run rm -f "$DATA_HOME/icons/hicolor/256x256/apps/eweadn.png"

if [[ $PURGE == 1 ]]; then
    log "删除配置方案与设置（$CONFIG_HOME/eweadn）"
    run rm -rf "$CONFIG_HOME/eweadn"
fi

log "用户部分已卸载"
printf '\n如需移除 udev 规则: sudo ./uninstall.sh --system\n'
