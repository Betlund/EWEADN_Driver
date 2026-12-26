# GUI ⇄ Tauri backend contract (v1)

This document is the frozen contract between the vanilla-JS frontend in
`apps/gui/ui/` and the Tauri/Rust backend in `apps/gui/src-tauri/`. Both sides
must implement exactly these command names, payload shapes and events. The
backend talks to the `eweadnd` daemon over its Unix socket; the frontend never
opens sockets itself.

The frontend must remain fully usable **without** the Tauri backend: when
`window.__TAURI__` is missing (plain browser preview) it loads
`ui/mock/tauri-mock.js`, which implements the same commands with in-memory state
and the JSON files in `ui/mock/`.

## Conventions

- All commands are invoked with `window.__TAURI__.core.invoke(name, args)`.
- All commands resolve to JSON objects; on failure they reject with a string
  error message (Chinese, user facing).
- Timestamps are **unix epoch milliseconds** (`number`).
- Colors are `{ "r": 0..255, "g": ..., "b": ... }` objects plus a `#RRGGBB`
  string where noted.
- JSON field names are `snake_case` (Rust serde default).
- One event channel: `app://snapshot` (payload = complete `Snapshot` object),
  plus `app://theme` and `app://toast`. Listen with
  `window.__TAURI__.event.listen(name, handler)`.

## State objects

### `Snapshot`

```json
{
  "schema": 1,
  "daemon": {
    "running": true,
    "version": "0.1.0",
    "pid": 4242,
    "uptime_s": 128,
    "socket_path": "/run/user/1000/eweadn/daemon.sock",
    "config_path": "/home/user/.config/eweadn/config.json",
    "http": { "enabled": true, "addr": "127.0.0.1:8765" },
    "mock": false
  },
  "device": {
    "state": "ready",
    "detail": "已连接",
    "node": "/dev/hidraw3",
    "transport": "wired",
    "vendor_id": 3141,
    "product_id": 32774,
    "info": {
      "vendor_id": 3141, "product_id": 32774, "model": "EWEADN X87",
      "firmware_version": "1.08", "manufacturer": 0, "product": 5,
      "work_mode": 0, "work_mode_name": "USB",
      "battery_level": 100, "charge_status": 0, "charge_status_name": "idle",
      "axis_info": 0, "tft_max_frames": 0, "gif_max_frames": 0,
      "led_max_frames": 0, "tft_direction": 0, "rt_precision": 0,
      "frame_version": 1, "lighting_version": 1, "firmware_status": 0
    },
    "hardware": {
      "led": { "mode": 1, "rgb": {"r":255,"g":255,"b":255},
               "secondary_rgb": {"r":0,"g":0,"b":0}, "color_mode": 0,
               "brightness": 5, "speed": 5, "backward": false,
               "effect_mode_type": 0 },
      "game_mode": { "win_lock": false, "fn_switch": false,
                     "sleep_time_min": 3, "debounce_level": 3,
                     "report_rate": 3, "system_mode": 0,
                     "tft_display_time": 0, "top_dead_zone": 0,
                     "bottom_dead_zone": 0, "scan_rate": 0,
                     "stability_mode": 0, "auto_calibration": 0 },
      "keys_overridden": 2,
      "key_table_hash": "9f3c1a20"
    },
    "last_error": null,
    "last_seen_at_ms": 1795761234000
  },
  "active_profile_id": "p_7f3a91c2",
  "profiles": [ /* ProfileSummary[] */ ],
  "settings": { /* Settings */ },
  "apply": {
    "state": "idle",            // idle | applying | success | error
    "profile_id": null,
    "step": null,               // keys | performance | led | custom_led | done
    "progress": 0.0,            // 0..1
    "error": null,
    "last_applied_at_ms": 1795761200000,
    "last_duration_ms": 46
  },
  "capabilities": {
    "remap": true, "fn_layer": false, "macros": false,
    "advanced_keys": ["socd"], "custom_led": false, "lighting_moods": true
  }
}
```

`device.state` is one of `disconnected`, `connecting`, `ready`, `error`.
`device.hardware` is `null` while the device is not ready.
`daemon.running` is `false` when the backend cannot reach the daemon; the
remaining daemon fields are then `null` and `profiles` is `[]` but `settings`
and `apply` are still present with sane defaults.

### `ProfileSummary`

```json
{
  "id": "p_7f3a91c2",
  "name": "游戏模式",
  "description": "松开触发更快，WASD 互换",
  "color": "#6C8CFF",
  "created_at_ms": 1795760000000,
  "updated_at_ms": 1795761000000,
  "overrides_count": 4,
  "active": true
}
```

### `Profile`

Same as `ProfileSummary` plus:

```json
{
  "keys": {
    "49": { "type": "keyboard", "usage": 42 },
    "80": { "type": "socd", "mode": 3 },
    "17": { "type": "consumer", "value": 233 },
    "18": { "type": "mouse", "param1": 1, "param2": 1 },
    "19": { "type": "func", "value": 11 }
  },
  "led": { /* same LedEffect shape as device.hardware.led */ },
  "performance": { /* same GameMode shape as device.hardware.game_mode */ },
  "macros": []
}
```

`keys` is a sparse map: slot index (decimal string, 0..127) → action. A slot
missing from the map means "factory default". `type` is one of `keyboard`,
`consumer`, `mouse`, `func`, `socd`.

### `Settings`

```json
{
  "theme": "auto",                 // auto | light | dark
  "apply_on_connect": true,
  "http": { "enabled": true, "port": 8765, "token": "" }
}
```

## Commands

| Command | Args | Returns | Notes |
|---|---|---|---|
| `app_info` | – | `{ version, daemon_version, socket_path, config_path, http_addr, mock, theme: {effective, source, override} }` | static app metadata |
| `snapshot` | – | `Snapshot` | full state, also emitted on `app://snapshot` |
| `catalog` | – | `{ keymap: <keymap.json>, actions: <actions.json> }` | raw embedded JSON |
| `profile_get` | `{ id }` | `Profile` | |
| `profile_create` | `{ name?, description?, color? , duplicate_of? }` | `Profile` | new profile starts from factory defaults |
| `profile_update` | `{ id, name?, description?, color?, keys?, led?, performance? }` | `Profile` | partial update; `keys` replaces the whole sparse map |
| `profile_delete` | `{ id }` | `{ ok: true }` | refuses to delete the last profile |
| `profile_activate` | `{ id }` | `{ ok, applied, duration_ms, reason? }` | sets active profile; writes to keyboard when connected |
| `profile_export` | `{ id }` | `{ json }` | pretty JSON string for clipboard/download |
| `profile_import` | `{ json }` | `Profile` | validates and assigns a fresh id |
| `settings_update` | `{ patch }` | `Settings` | partial patch of `Settings` |
| `device_read_state` | – | `{ led, game_mode, keys_overridden, key_table_hash }` | force read from hardware |
| `device_set_led` | `{ led }` | `{ ok: true }` | write LED effect to hardware without changing the profile |
| `device_set_game_mode` | `{ game_mode }` | `{ ok: true }` | write performance config to hardware |
| `device_factory_reset` | `{ confirm: true }` | `{ ok: true }` | dangerous; frontend must ask for confirmation |
| `service_status` | – | `{ daemon_active, daemon_enabled, autostart_enabled, linger_enabled, unit_path, udev_rule_installed }` | systemd user unit + udev status |
| `service_control` | `{ action }` | `{ ok, detail, status }` | `start` / `stop` / `restart` / `enable_autostart` / `disable_autostart` / `install_user` / `uninstall_user` / `clean`（结束所有残留 eweadnd 进程） |
| `daemon_start` | – | `{ ok, detail }` | spawns `eweadnd` when the socket is missing (skipped in mock mode) |
| `lighting_set_enabled` | `{ enabled }` | `{ lighting_disabled, hardware? }` | external lighting off/on override; `enabled:false` writes mode 0 without touching profiles, `true` restores the active profile LED |
| `update_check` | – | `Availability` | GitHub Releases lookup; fields: `state` (`up_to_date` / `available` / `no_releases`), `current_version`, `latest_version`, `tag`, `notes`, `url`, `assets` |
| `update_install` | – | `{ updated, version, previous_version, restart_required, detail }` | downloads the release tarball, verifies `SHA256SUMS`, replaces the binaries and restarts the daemon; no-op when `updated: false` |
| `restart_app` | – | – | relaunch the GUI process (used after installing an update) |
| `theme_set_override` | `{ mode }` | `{ ok, effective }` | `auto` / `light` / `dark`; persisted in settings |
| `open_url` | `{ url }` | `{ ok }` | only `https://` links from the about page |

Unknown commands must reject with `"未知命令"`.

## Events

- `app://snapshot` — full `Snapshot`; emitted whenever device/daemon/profile or
  apply state changes. The frontend re-renders the current page.
- `app://theme` — `{ "effective": "dark", "source": "portal" }`; emitted when
  the desktop switches light/dark while settings.theme == "auto".
- `app://toast` — `{ "level": "info"|"success"|"error", "message": "..." }`.

## Pages and required behaviour

The frontend has a left sidebar with six pages and a persistent header.

1. **概览 (overview)** — device hero (model, transport, firmware, battery),
   stylised 87-key board preview, profile selection chips (clicking only selects
   the profile for viewing/editing — it must NOT write the keyboard), an explicit
   "应用到键盘" action that calls `profile_activate` for the selected profile,
   four status tiles (polling rate, sleep, debounce, lighting mode), recent
   activity list (derived from snapshot changes), shortcuts to the other pages.
   Must handle disconnected state with a clear call to action.
2. **配置方案 (profiles)** — cards for every profile, an "已写入键盘" badge for the
   applied profile and a selection state for the card being viewed/edited,
   actions (apply / edit / duplicate / export / delete), "新建方案" and "导入"
   buttons. Clicking a card only selects it; the apply button is the only action
   that writes the keyboard and shows optimistic progress plus a toast with the
   measured duration.
3. **按键映射 (keymap)** — interactive 87-key board using `catalog.keymap`;
   click a key to open an editor panel with the current action and category tabs
   `默认 / 禁用 / 键盘 / 多媒体 / 鼠标 / 功能 / SOCD`; searchable lists; the
   `禁用` tab offers a one-click "禁用此键" action; set action,
   restore single key, restore all. Changes autosave through `profile_update`
   (debounce ~350 ms) and mark the profile as dirty (chip "未应用"); the header
   "应用到键盘" button calls `profile_activate`. Fixed slots (Fn) are marked and
   not editable. Keys with a non-default action get a visible accent marker.
4. **灯效 (lighting)** — 22 mode cards with animated CSS previews, primary and
   secondary color controls (native color input + preset swatches + hex field),
   color mode switch, brightness/speed level pickers (1..5), direction toggle
   for modes that support it, effect sub-mode for heartbeat. Changes autosave to
   the profile only (no hardware writes); the header "应用到键盘" action performs
   the actual write. Show a discreet "已保存到方案 · 点上方「应用到键盘」写入"
   indicator. Disabled controls must look disabled.
5. **性能 (performance)** — polling rate segmented control (125/250/500/1000),
   debounce level 1..5, wireless sleep 0..30 min, Win-lock toggle, system mode
   (Windows/macOS) segmented control; changes are saved to the profile and the
   "应用到键盘" button applies the whole selected profile; plus a factory-reset
   danger zone with a typed confirmation dialog.
6. **设置 (settings)** — theme override (跟随系统 / 浅色 / 深色), start-on-boot
   status with buttons, API/daemon information (socket path, HTTP address,
   token), data paths, export/import all profiles, about card (version, license,
   protocol source), and a "预览模式" badge when running without a daemon.

Global requirements:

- Both light and dark themes are first-class; everything is driven by CSS
  custom properties on `:root[data-theme="dark"|"light"]` and switches live when
  the theme change event arrives, with a 150 ms color transition.
- Responsive from 960 px wide (sidebar collapses to icons below 1100 px).
- No external network requests, no CDN fonts/scripts, no emoji-only icons:
  inline SVG icon set.
- Fast: no layout thrash, no polling; rely on snapshot events. Interactions must
  feel instant (optimistic UI + toast on result).
- Handle a missing daemon gracefully: every page renders from `Snapshot` even
  when `daemon.running == false` and device is disconnected.
- Keyboard navigation: tab focus visible, Esc closes dialogs/drawers.
- Chinese UI copy, technical terms may stay English (HID, SOCD, RGB, USB).

## Mock mode

`ui/mock/tauri-mock.js` defines `window.__TAURI__` when missing. It must:

- implement every command above with in-memory profiles (3 demo profiles:
  默认方案, CS模式, 守望先锋模式, 办公方案) and a fake connected device;
- load `ui/mock/keymap.json` and `ui/mock/actions.json` for `catalog`;
- simulate `profile_activate` (60 ms delay, updates active profile + hardware
  state + emits `app://snapshot` and a success toast);
- emit a snapshot on every mutation;
- support `?theme=light|dark` URL parameter and `?disconnected=1` for previews;
- support `?page=overview|profiles|keymap|lighting|performance|settings` to open
  a page directly (used for screenshots).

## Backend integration notes

- The backend keeps one long-lived IPC connection to the daemon, subscribes to
  its event stream, caches the latest snapshot and re-emits `app://snapshot`
  after every change (coalesced to at most 20 Hz).
- Blocking daemon calls run on worker threads (`#[tauri::command(async)]` or
  `tauri::async_runtime::spawn_blocking`); no blocking work on the UI thread.
- Theme detection: `org.freedesktop.portal.Settings.ReadOne
  ("org.freedesktop.appearance", "color-scheme")` + `SettingChanged` signal;
  fallback to `gsettings`/KDE config detection; manual override always wins.
- If the daemon socket does not exist at startup, try to spawn the sibling
  `eweadnd` binary once, then keep retrying in the background.
