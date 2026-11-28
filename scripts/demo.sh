#!/usr/bin/env bash
# Start the driver in demo mode (firmware emulator, no hardware) and open the GUI.
#
# Usage:
#   ./scripts/demo.sh                 # mock daemon + GUI
#   ./scripts/demo.sh --headless      # mock daemon only (prints CLI hints)
#   ./scripts/demo.sh --release       # use release binaries
#
# The mock daemon uses its own config file (mock-config.json) so your real
# profiles are not touched.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

PROFILE="debug"
HEADLESS=0
for arg in "$@"; do
    case "$arg" in
        --headless) HEADLESS=1 ;;
        --release) PROFILE="release" ;;
        *) printf '未知参数: %s\n' "$arg" >&2; exit 2 ;;
    esac
done

CARGO_HOME="$ROOT/.cargo-home" cargo build -p eweadnd -p eweadn-cli -p eweadn-gui >/dev/null 2>&1 || {
    CARGO_HOME="$ROOT/.cargo-home" cargo build -p eweadnd -p eweadn-cli -p eweadn-gui
}
if [[ "$PROFILE" == "release" ]]; then
    CARGO_HOME="$ROOT/.cargo-home" cargo build --release -p eweadnd -p eweadn-cli -p eweadn-gui
fi
BIN="$ROOT/target/$PROFILE"

RUNTIME="${XDG_RUNTIME_DIR:-/tmp}/eweadn-demo"
CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
SOCKET="$RUNTIME/mock.sock"
CONFIG="$CONFIG_HOME/eweadn/mock-config.json"
mkdir -p "$RUNTIME" "$(dirname "$CONFIG")"
rm -f "$SOCKET"

"$BIN/eweadnd" --mock --socket "$SOCKET" --config "$CONFIG" --http-port 0 --log info \
    > "$RUNTIME/daemon.log" 2>&1 &
DAEMON_PID=$!

cleanup() {
    if kill -0 "$DAEMON_PID" 2>/dev/null; then
        kill -TERM "$DAEMON_PID" 2>/dev/null || true
        wait "$DAEMON_PID" 2>/dev/null || true
    fi
}
trap cleanup EXIT

for _ in $(seq 1 100); do
    [[ -S "$SOCKET" ]] && break
    sleep 0.05
done

printf '\033[1;34m==>\033[0m 模拟键盘已启动 (socket: %s)\n' "$SOCKET"
printf '    CLI 示例: %s/eweadn --socket %s status\n' "$BIN" "$SOCKET"

if [[ $HEADLESS == 1 ]]; then
    printf '    按 Ctrl-C 退出\n'
    wait "$DAEMON_PID"
    exit 0
fi

EWEADN_MOCK=1 EWEADN_SOCKET="$SOCKET" EWEADN_CONFIG="$CONFIG" "$BIN/eweadn-gui"
