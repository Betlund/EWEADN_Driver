#!/usr/bin/env bash
# End-to-end smoke test of the daemon + CLI + HTTP API using the firmware mock.
#
# Runs entirely without hardware and without root.  Everything is confined to
# ./.e2e-run which is removed on exit.
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

RUN_DIR="$ROOT/.e2e-run"
SOCKET="$RUN_DIR/daemon.sock"
CONFIG="$RUN_DIR/config.json"
HTTP_PORT="${E2E_HTTP_PORT:-18987}"
DAEMON="$ROOT/target/debug/eweadnd"
CLI="$ROOT/target/debug/eweadn"
LOG="$RUN_DIR/daemon.log"

PASS=0
FAIL=0
DAEMON_PID=""

green() { printf '\033[32m%s\033[0m\n' "$*"; }
red() { printf '\033[31m%s\033[0m\n' "$*"; }
step() { printf '\n\033[1;34m==> %s\033[0m\n' "$*"; }

ok() { PASS=$((PASS + 1)); green "  ✓ $*"; }
fail() { FAIL=$((FAIL + 1)); red "  ✗ $*"; }

expect_contains() {
    local haystack="$1" needle="$2" label="$3"
    if printf '%s' "$haystack" | grep -qF -- "$needle"; then ok "$label"; else fail "$label (缺少: $needle)"; fi
}

expect_status() {
    local method="$1" url="$2" expected="$3"
    local code
    code="$(curl -s -o /dev/null -w '%{http_code}' -X "$method" "$url")"
    if [[ "$code" == "$expected" ]]; then ok "HTTP $method $url -> $code"; else fail "HTTP $method $url -> $code (期望 $expected)"; fi
}

cli() { "$CLI" --socket "$SOCKET" "$@"; }

cleanup() {
    if [[ -n "$DAEMON_PID" ]] && kill -0 "$DAEMON_PID" 2>/dev/null; then
        kill -TERM "$DAEMON_PID" 2>/dev/null
        for _ in $(seq 1 30); do
            kill -0 "$DAEMON_PID" 2>/dev/null || break
            sleep 0.1
        done
        kill -KILL "$DAEMON_PID" 2>/dev/null || true
    fi
    rm -rf "$RUN_DIR"
}
trap cleanup EXIT

wait_for_socket() {
    for _ in $(seq 1 100); do
        [[ -S "$SOCKET" ]] && return 0
        sleep 0.05
    done
    return 1
}

start_daemon() {
    "$DAEMON" --mock --socket "$SOCKET" --config "$CONFIG" \
        --http-port "$HTTP_PORT" --log info >>"$LOG" 2>&1 &
    DAEMON_PID=$!
    wait_for_socket || { red "守护进程未能启动，日志:"; cat "$LOG"; exit 1; }
    for _ in $(seq 1 100); do
        if cli --json status 2>/dev/null | grep -q '"state": "ready"'; then return 0; fi
        sleep 0.05
    done
    red "设备未就绪，日志:"; cat "$LOG"; exit 1
}

stop_daemon() {
    if [[ -n "$DAEMON_PID" ]] && kill -0 "$DAEMON_PID" 2>/dev/null; then
        kill -TERM "$DAEMON_PID" 2>/dev/null
        for _ in $(seq 1 50); do
            kill -0 "$DAEMON_PID" 2>/dev/null || break
            sleep 0.1
        done
    fi
    DAEMON_PID=""
}

COREDUMPS_BEFORE="$(ls /var/lib/systemd/coredump 2>/dev/null | wc -l)"

if [[ ! -x "$DAEMON" || ! -x "$CLI" ]]; then
    step "构建 debug 可执行文件"
    CARGO_HOME="$ROOT/.cargo-home" cargo build -p eweadnd -p eweadn-cli || exit 1
fi

rm -rf "$RUN_DIR"
mkdir -p "$RUN_DIR"

step "启动模拟守护进程 (HTTP :$HTTP_PORT)"
start_daemon
ok "守护进程已启动 (pid $DAEMON_PID)"

step "状态与设备信息"
STATUS="$(cli status)"
expect_contains "$STATUS" "已连接" "status 显示设备已连接"
expect_contains "$STATUS" "默认方案" "status 显示当前方案"
expect_contains "$(cli device show)" "EWEADN X87" "device show 显示型号"
expect_contains "$(cli discover)" "hidraw" "discover 能列出真实 sysfs 设备"

step "配置方案管理"
LIST="$(cli profiles list)"
expect_contains "$LIST" "CS模式" "存在预置方案"
CREATED="$(cli --json profiles create 'E2E 测试' --color '#00FF88')"
PROFILE_ID="$(printf '%s' "$CREATED" | sed -n 's/.*"id": "\(p_[0-9a-f]*\)".*/\1/p' | head -1)"
if [[ -n "$PROFILE_ID" ]]; then ok "创建方案 $PROFILE_ID"; else fail "创建方案失败: $CREATED"; fi
expect_contains "$(cli profiles show "$PROFILE_ID")" "E2E 测试" "读取新方案"
expect_contains "$(cli profiles use 守望先锋模式)" "守望先锋模式" "切换到守望先锋预设"
expect_contains "$(cli --json device keys)" '"usage": 107' "守望先锋预设禁用 Menu 键"
expect_contains "$(cli --json device keys)" '"usage": 71' "守望先锋预设将 Win 映射为 ScrollLock"
expect_contains "$(cli profiles use 默认方案)" "默认方案" "切回默认方案"

step "按键与灯效写入"
expect_contains "$(cli keys set --key A --action keyboard:29)" "已写入键盘" "按键改键并下发"
expect_contains "$(cli --json device keys)" '"label": "A"' "固件键表包含改键"
expect_contains "$(cli keys set --key Menu --action disabled)" "禁用按键" "CLI 禁用按键动作"
expect_contains "$(cli --json device keys)" '"usage": 107' "禁用动作写入键表"
expect_contains "$(cli keys set --key Caps --action disabled)" "禁用按键" "任意键禁用动作"
expect_contains "$(cli --json device keys)" '"label": "Caps"' "任意键禁用写入键表"
expect_contains "$(cli led set --mode breathing --rgb 10,20,30 --brightness 4)" "灯效已更新" "灯效写入"
expect_contains "$(cli --json led get)" '"mode": 7' "灯效读取"
expect_contains "$(cli led off)" "灯效已关闭" "CLI 关闭灯效"
expect_contains "$(cli --json led get)" '"mode": 0' "关闭后硬件灯效为 0"
expect_contains "$(cli led on)" "灯效已恢复" "CLI 恢复灯效"
expect_contains "$(cli --json led get)" '"mode": 1' "恢复后回到方案灯效"
expect_contains "$(cli performance set --report-rate 500 --debounce 2)" "性能设置已更新" "性能写入"
expect_contains "$(cli --json performance get)" '"report_rate": 2' "性能读取"

step "HTTP JSON API"
expect_status GET "http://127.0.0.1:$HTTP_PORT/v1/health" 200
expect_status GET "http://127.0.0.1:$HTTP_PORT/v1/status" 200
expect_status GET "http://127.0.0.1:$HTTP_PORT/v1/profiles" 200
expect_status GET "http://127.0.0.1:$HTTP_PORT/v1/led" 200
expect_status GET "http://127.0.0.1:$HTTP_PORT/v1/nope" 404
expect_contains "$(curl -s "http://127.0.0.1:$HTTP_PORT/v1/status")" '"state":"ready"' "HTTP status 报告 ready"
expect_contains "$(curl -s "http://127.0.0.1:$HTTP_PORT/v1/catalog")" '"lighting_modes"' "HTTP catalog 可用"
expect_status POST "http://127.0.0.1:$HTTP_PORT/v1/led/off" 200
expect_contains "$(curl -s "http://127.0.0.1:$HTTP_PORT/v1/led")" '"lighting_disabled":true' "HTTP 外部关闭灯效"
expect_status POST "http://127.0.0.1:$HTTP_PORT/v1/led/on" 200
expect_contains "$(curl -s "http://127.0.0.1:$HTTP_PORT/v1/led")" '"lighting_disabled":false' "HTTP 恢复灯效"

step "方案切换速度"
START_MS="$(date +%s%N)"
cli profiles use CS模式 >/dev/null
END_MS="$(date +%s%N)"
DURATION_MS=$(( (END_MS - START_MS) / 1000000 ))
if [[ $DURATION_MS -lt 3000 ]]; then ok "切换到CS模式耗时 ${DURATION_MS}ms (<3000ms)"; else fail "方案切换过慢: ${DURATION_MS}ms"; fi
expect_contains "$(cli status)" "CS模式" "切换后当前方案为CS模式"
expect_contains "$(cli --json device keys)" '"mode": 4' "CS模式的 SOCD 已写入"

step "配置持久化"
stop_daemon
start_daemon
expect_contains "$(cli status)" "CS模式" "重启后仍为CS模式"
expect_contains "$(cli profiles list)" "E2E 测试" "重启后方案列表保留"
ok "守护进程重启后配置持久化"

step "删除方案"
expect_contains "$(cli profiles delete "$PROFILE_ID" --yes)" "已删除" "删除方案"

step "HTTP 鉴权"
curl -s -X PATCH -H 'Content-Type: application/json' \
    -d '{"http":{"token":"e2e-token"}}' "http://127.0.0.1:$HTTP_PORT/v1/settings" >/dev/null
expect_status GET "http://127.0.0.1:$HTTP_PORT/v1/status" 401
CODE="$(curl -s -o /dev/null -w '%{http_code}' -H 'Authorization: Bearer e2e-token' "http://127.0.0.1:$HTTP_PORT/v1/status")"
if [[ "$CODE" == "200" ]]; then ok "携带 token 访问成功"; else fail "携带 token 访问失败: $CODE"; fi
CODE="$(curl -s -o /dev/null -w '%{http_code}' -H 'Origin: http://evil.example' "http://127.0.0.1:$HTTP_PORT/v1/health")"
if [[ "$CODE" == "200" ]]; then ok "health 不要求鉴权"; else fail "health 返回 $CODE"; fi
curl -s -X PATCH -H 'Content-Type: application/json' -H 'Authorization: Bearer e2e-token' \
    -d '{"http":{"token":""}}' "http://127.0.0.1:$HTTP_PORT/v1/settings" >/dev/null

step "设备刷新与出厂重置"
expect_contains "$(cli device refresh)" "设备信息" "device refresh 正常"
expect_contains "$(cli device reset --yes)" "恢复出厂设置" "恢复出厂设置"

step "守护进程退出"
stop_daemon
if [[ -S "$SOCKET" ]]; then fail "socket 文件未被清理"; else ok "socket 文件已清理"; fi
if pgrep -f "$DAEMON .*--mock" >/dev/null 2>&1; then fail "仍有 eweadnd 进程残留"; else ok "无残留进程"; fi

COREDUMPS_AFTER="$(ls /var/lib/systemd/coredump 2>/dev/null | wc -l)"
if [[ "$COREDUMPS_AFTER" -le "$COREDUMPS_BEFORE" ]]; then
    ok "未产生新的 core dump ($COREDUMPS_BEFORE -> $COREDUMPS_AFTER)"
else
    fail "出现新的 core dump ($COREDUMPS_BEFORE -> $COREDUMPS_AFTER)"
fi

step "结果"
printf '  通过: %d  失败: %d\n' "$PASS" "$FAIL"
if [[ $FAIL -gt 0 ]]; then
    red "端到端测试失败"
    exit 1
fi
green "端到端测试全部通过"
