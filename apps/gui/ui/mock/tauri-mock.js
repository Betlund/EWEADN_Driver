/**
 * EWEADN X87 control panel — browser fallback backend.
 *
 * This module is dynamically imported by js/main.js *only* when
 * `window.__TAURI__` is missing (plain static preview in a browser). When the
 * real Tauri shell is present it is never loaded.
 *
 * It mirrors docs/ui-contract.md: every command, the three event channels and
 * the `?theme=`, `?page=`, `?disconnected=1` preview parameters.
 */

const now = () => Date.now();
const clone = (v) => JSON.parse(JSON.stringify(v));
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const rand = (n) => Math.random().toString(16).slice(2, 2 + n);

const params = new URLSearchParams(location.search);
const previewTheme = params.get("theme");
const previewDisconnected = params.get("disconnected") === "1";
const previewDaemonOff = params.get("daemon") === "off";
const previewUpdate = params.get("update") === "available";
const previewLightingOff = params.get("lighting") === "off";
const APP_VERSION = "0.2.5";

// ---------------------------------------------------------------------------
// seed state
// ---------------------------------------------------------------------------

const LED_DEFAULT = () => ({
  mode: 1,
  rgb: { r: 255, g: 255, b: 255 },
  secondary_rgb: { r: 0, g: 0, b: 0 },
  color_mode: 0,
  brightness: 5,
  speed: 5,
  backward: false,
  effect_mode_type: 0,
});

const PERF_DEFAULT = () => ({
  win_lock: false,
  fn_switch: false,
  sleep_time_min: 3,
  debounce_level: 3,
  report_rate: 3,
  system_mode: 0,
  tft_display_time: 0,
  top_dead_zone: 0,
  bottom_dead_zone: 0,
  scan_rate: 0,
  stability_mode: 0,
  auto_calibration: 0,
});

const T = now();
const minute = 60_000;
const hour = 3_600_000;

function led(patch) {
  return Object.assign(LED_DEFAULT(), patch);
}
function perf(patch) {
  return Object.assign(PERF_DEFAULT(), patch);
}

const profiles = [
  {
    id: "p_7f3a91c2",
    name: "默认方案",
    description: "日常使用布局 · Caps 改为 Ctrl，Menu 键切换播放",
    color: "#7C8CFF",
    created_at_ms: T - 26 * hour,
    updated_at_ms: T - 42 * minute,
    keys: {
      48: { type: "keyboard", usage: 224 },
      86: { type: "consumer", value: 205 },
      103: { type: "consumer", value: 404 },
    },
    led: led({
      mode: 11,
      rgb: { r: 124, g: 140, b: 255 },
      secondary_rgb: { r: 56, g: 214, b: 201 },
      color_mode: 1,
      brightness: 4,
      speed: 3,
    }),
    performance: perf({ report_rate: 3, debounce_level: 3, sleep_time_min: 3 }),
    macros: [],
  },
  {
    id: "p_2b8e4d10",
    name: "CS模式",
    description: "1000 Hz 回报率，A/D 启用 SOCD 后击优先",
    color: "#FF5D73",
    created_at_ms: T - 18 * hour,
    updated_at_ms: T - 3 * hour,
    keys: {
      49: { type: "socd", mode: 3, peer: 51, first: 49 },
      51: { type: "socd", mode: 3, peer: 49, first: 49 },
      99: { type: "func", value: 94 },
      100: { type: "func", value: 22 },
    },
    led: led({
      mode: 13,
      rgb: { r: 255, g: 93, b: 115 },
      secondary_rgb: { r: 255, g: 196, b: 92 },
      brightness: 5,
      speed: 4,
    }),
    performance: perf({
      report_rate: 3,
      debounce_level: 1,
      win_lock: true,
      sleep_time_min: 0,
    }),
    macros: [],
  },
  {
    id: "p_9d4f0c21",
    name: "守望先锋模式",
    description: "标准布局；= 与左 Alt 互换、Win 键等效禁用、Menu 已禁用，适合守望先锋",
    color: "#FF9F43",
    created_at_ms: T - 14 * hour,
    updated_at_ms: T - 2 * hour,
    keys: {
      28: { type: "keyboard", usage: 226 },
      82: { type: "keyboard", usage: 46 },
      81: { type: "keyboard", usage: 71 },
      86: { type: "keyboard", usage: 107 },
    },
    led: led({ mode: 1, rgb: { r: 255, g: 255, b: 255 }, brightness: 5, speed: 5 }),
    performance: perf({ report_rate: 3, debounce_level: 3, sleep_time_min: 3 }),
    macros: [],
  },
  {
    id: "p_5c1a77e9",
    name: "办公方案",
    description: "安静白光，250 Hz 低功耗，10 分钟无操作休眠",
    color: "#2DD4BF",
    created_at_ms: T - 9 * hour,
    updated_at_ms: T - 30 * hour,
    keys: {
      48: { type: "keyboard", usage: 224 },
      86: { type: "consumer", value: 226 },
      103: { type: "consumer", value: 404 },
    },
    led: led({
      mode: 1,
      rgb: { r: 231, g: 236, b: 255 },
      brightness: 3,
      speed: 3,
    }),
    performance: perf({
      report_rate: 1,
      debounce_level: 3,
      sleep_time_min: 10,
    }),
    macros: [],
  },
];

const state = {
  updateInstalled: false,
  lightingDisabled: previewLightingOff,
  daemonOn: !previewDaemonOff,
  deviceConnected: !previewDisconnected,
  profiles,
  activeId: "p_7f3a91c2",
  settings: {
    theme: previewTheme === "light" || previewTheme === "dark" ? previewTheme : "auto",
    apply_on_connect: true,
    http: { enabled: true, port: 8765, token: "ewd_9c3f7a21b8e04d5f" },
  },
  service: {
    daemon_enabled: true,
    autostart_enabled: true,
    linger_enabled: true,
    udev_rule_installed: true,
  },
  apply: {
    state: "idle",
    profile_id: null,
    step: null,
    progress: 0,
    error: null,
    last_applied_at_ms: T - 2 * minute,
    last_duration_ms: 46,
  },
};

const activeProfile = () =>
  state.profiles.find((p) => p.id === state.activeId) || null;

const hardware = {
  led: clone((activeProfile() || profiles[0]).led),
  game_mode: clone((activeProfile() || profiles[0]).performance),
  keys_overridden: Object.keys(profiles[0].keys).length,
  key_table_hash: "9f3c1a20",
};

const effectiveTheme = () =>
  state.settings.theme === "auto"
    ? matchMedia("(prefers-color-scheme: dark)").matches
      ? "dark"
      : "light"
    : state.settings.theme;

// ---------------------------------------------------------------------------
// events
// ---------------------------------------------------------------------------

const listeners = new Map();

function emit(name, payload) {
  const set = listeners.get(name);
  if (!set) return;
  for (const cb of [...set]) {
    try {
      cb({ event: name, id: 1, payload: clone(payload) });
    } catch (err) {
      console.error("[mock] listener error", err);
    }
  }
}

const event = {
  async listen(name, handler) {
    if (!listeners.has(name)) listeners.set(name, new Set());
    listeners.get(name).add(handler);
    return () => listeners.get(name)?.delete(handler);
  },
  async once(name, handler) {
    const off = await event.listen(name, (ev) => {
      off();
      handler(ev);
    });
    return off;
  },
};

const emitSnapshot = () => emit("app://snapshot", buildSnapshot());
const emitToast = (level, message) => emit("app://toast", { level, message });
const emitTheme = () =>
  emit("app://theme", {
    effective: effectiveTheme(),
    source: state.settings.theme === "auto" ? "portal" : "settings",
  });

matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
  if (state.settings.theme !== "auto") return;
  emitTheme();
  emitSnapshot();
});

// ---------------------------------------------------------------------------
// snapshot assembly
// ---------------------------------------------------------------------------

function summary(p) {
  return {
    id: p.id,
    name: p.name,
    description: p.description,
    color: p.color,
    created_at_ms: p.created_at_ms,
    updated_at_ms: p.updated_at_ms,
    overrides_count: Object.keys(p.keys || {}).length,
    active: p.id === state.activeId,
  };
}

const SOCKET_PATH = "/run/user/1000/eweadn/daemon.sock";
const CONFIG_PATH = "/home/user/.config/eweadn/config.json";

function daemonObj() {
  if (!state.daemonOn) {
    return {
      running: false,
      version: null,
      pid: null,
      uptime_s: null,
      socket_path: null,
      config_path: null,
      http: null,
      mock: true,
    };
  }
  return {
    running: true,
    version: APP_VERSION,
    pid: 4242,
    uptime_s: 128 + Math.floor((now() - T) / 1000),
    socket_path: SOCKET_PATH,
    config_path: CONFIG_PATH,
    http: {
      enabled: state.settings.http.enabled,
      addr: `127.0.0.1:${state.settings.http.port}`,
    },
    mock: true,
  };
}

function deviceObj() {
  if (!state.daemonOn || !state.deviceConnected) {
    return {
      state: "disconnected",
      detail: state.daemonOn ? "未检测到设备" : "守护进程未运行",
      node: null,
      transport: null,
      vendor_id: null,
      product_id: null,
      info: null,
      hardware: null,
      lighting_disabled: state.lightingDisabled,
      last_error: null,
      last_seen_at_ms: state.deviceConnected ? now() - 6 * minute : null,
    };
  }
  return {
    state: "ready",
    detail: "已连接",
    lighting_disabled: state.lightingDisabled,
    node: "/dev/hidraw3",
    transport: "wired",
    vendor_id: 3141,
    product_id: 32774,
    info: {
      vendor_id: 3141,
      product_id: 32774,
      model: "EWEADN X87",
      firmware_version: "1.23",
      manufacturer: 0,
      product: 5,
      work_mode: 0,
      work_mode_name: "USB",
      // Mirrors the real wired X87 1.23 firmware: USB does not expose battery
      // capacity, so the level stays unknown instead of pretending to be 100%.
      battery_level: 0,
      battery_percent: null,
      charge_status: 2,
      charge_status_name: "full",
      axis_info: 0,
      tft_max_frames: 0,
      gif_max_frames: 0,
      led_max_frames: 0,
      tft_direction: 0,
      rt_precision: 0,
      frame_version: 1,
      lighting_version: 1,
      firmware_status: 0,
    },
    hardware: clone(hardware),
    last_error: null,
    last_seen_at_ms: now(),
  };
}

function buildSnapshot() {
  const on = state.daemonOn;
  return {
    schema: 1,
    daemon: daemonObj(),
    device: deviceObj(),
    active_profile_id: on ? state.activeId : null,
    profiles: on ? state.profiles.map(summary) : [],
    settings: clone(state.settings),
    apply: clone(state.apply),
    capabilities: {
      remap: true,
      fn_layer: false,
      macros: false,
      advanced_keys: ["socd"],
      custom_led: false,
      lighting_moods: true,
    },
  };
}

// ---------------------------------------------------------------------------
// catalog
// ---------------------------------------------------------------------------

let catalogPromise = null;
function loadCatalog() {
  if (!catalogPromise) {
    const base = new URL(".", import.meta.url);
    catalogPromise = Promise.all([
      fetch(new URL("keymap.json", base)).then((r) => {
        if (!r.ok) throw new Error(`HTTP ${r.status}`);
        return r.json();
      }),
      fetch(new URL("actions.json", base)).then((r) => {
        if (!r.ok) throw new Error(`HTTP ${r.status}`);
        return r.json();
      }),
    ])
      .then(([keymap, actions]) => ({ keymap, actions }))
      .catch((err) => {
        catalogPromise = null;
        throw new Error("无法加载按键目录：" + err.message);
      });
  }
  return catalogPromise;
}

// ---------------------------------------------------------------------------
// commands
// ---------------------------------------------------------------------------

const findProfile = (id) => {
  const p = state.profiles.find((x) => x.id === id);
  if (!p) throw new Error("方案不存在");
  return p;
};

const requireDaemon = () => {
  if (!state.daemonOn) throw new Error("守护进程未运行");
};

const requireDevice = () => {
  if (!state.deviceConnected) throw new Error("键盘未连接");
};

async function activateProfile(id) {
  requireDaemon();
  const profile = findProfile(id);
  state.activeId = id;
  state.apply = {
    state: "applying",
    profile_id: id,
    step: "keys",
    progress: 0,
    error: null,
    last_applied_at_ms: state.apply.last_applied_at_ms,
    last_duration_ms: state.apply.last_duration_ms,
  };
  emitSnapshot();
  await delay(60);
  const duration = state.deviceConnected ? 46 + Math.floor(Math.random() * 24) : 0;
  if (state.deviceConnected) {
    hardware.led = clone(profile.led);
    hardware.game_mode = clone(profile.performance);
    hardware.keys_overridden = Object.keys(profile.keys || {}).length;
    hardware.key_table_hash = rand(8);
  }
  state.apply = {
    state: "success",
    profile_id: id,
    step: "done",
    progress: 1,
    error: null,
    last_applied_at_ms: now(),
    last_duration_ms: duration,
  };
  emitSnapshot();
  if (state.deviceConnected) {
    emitToast("success", `已应用方案「${profile.name}」· ${duration} ms`);
    return { ok: true, applied: true, duration_ms: duration };
  }
  emitToast("info", `已切换方案「${profile.name}」，键盘未连接，改动将在连接后写入`);
  return { ok: true, applied: false, duration_ms: 0, reason: "键盘未连接" };
}

const commands = {
  async app_info() {
    return {
      version: APP_VERSION,
      daemon_version: state.daemonOn ? "0.2.0" : null,
      socket_path: state.daemonOn ? SOCKET_PATH : null,
      config_path: CONFIG_PATH,
      http_addr: state.settings.http.enabled
        ? `127.0.0.1:${state.settings.http.port}`
        : null,
      mock: true,
      theme: {
        effective: effectiveTheme(),
        source: state.settings.theme === "auto" ? "system" : "settings",
        override: state.settings.theme,
      },
    };
  },

  async snapshot() {
    return buildSnapshot();
  },

  async catalog() {
    return clone(await loadCatalog());
  },

  async profile_get({ id }) {
    requireDaemon();
    return clone(findProfile(id));
  },

  async profile_create({ name, description, color, duplicate_of } = {}) {
    requireDaemon();
    const base = duplicate_of ? findProfile(duplicate_of) : null;
    const profile = {
      id: `p_${rand(8)}`,
      name: name || `未命名方案 ${state.profiles.length + 1}`,
      description: description ?? (base ? base.description : ""),
      color: color || ["#7C8CFF", "#FF5D73", "#2DD4BF", "#F5A524", "#B07CFF"][state.profiles.length % 5],
      created_at_ms: now(),
      updated_at_ms: now(),
      keys: clone(base ? base.keys : {}),
      led: clone(base ? base.led : led({ mode: 1 })),
      performance: clone(base ? base.performance : perf({})),
      macros: [],
    };
    state.profiles.push(profile);
    emitSnapshot();
    emitToast("success", `已创建方案「${profile.name}」`);
    return clone(profile);
  },

  async profile_update({ id, patch, name, description, color, keys, led: ledPatch, performance } = {}) {
    requireDaemon();
    const profile = findProfile(id);
    // Accept both the contract shape `{id, patch: {...}}` and the flat shape
    // `{id, led: ...}` so browser preview and Tauri builds behave identically.
    const merged = { ...(patch && typeof patch === "object" ? patch : {}) };
    const flat = { name, description, color, keys, led: ledPatch, performance };
    for (const [field, value] of Object.entries(flat)) {
      if (value !== undefined) merged[field] = value;
    }
    if (merged.name !== undefined) profile.name = merged.name;
    if (merged.description !== undefined) profile.description = merged.description;
    if (merged.color !== undefined) profile.color = merged.color;
    if (merged.keys !== undefined) profile.keys = clone(merged.keys);
    if (merged.led !== undefined) profile.led = clone(merged.led);
    if (merged.performance !== undefined) profile.performance = clone(merged.performance);
    const hardwareChanged =
      merged.keys !== undefined || merged.led !== undefined || merged.performance !== undefined || merged.macros !== undefined;
    if (hardwareChanged && state.apply.profile_id === id && state.apply.state === "success") {
      state.apply = { ...state.apply, state: "idle", step: null, progress: 0 };
    }
    profile.updated_at_ms = now();
    emitSnapshot();
    return clone(profile);
  },

  async profile_delete({ id }) {
    requireDaemon();
    if (state.profiles.length <= 1) throw new Error("至少需要保留一个方案");
    const idx = state.profiles.findIndex((p) => p.id === id);
    if (idx < 0) throw new Error("方案不存在");
    const [removed] = state.profiles.splice(idx, 1);
    if (state.activeId === id) state.activeId = state.profiles[0].id;
    emitSnapshot();
    emitToast("info", `已删除方案「${removed.name}」`);
    return { ok: true };
  },

  async profile_activate({ id }) {
    return activateProfile(id);
  },

  async profile_export({ id }) {
    requireDaemon();
    const p = findProfile(id);
    const payload = {
      name: p.name,
      description: p.description,
      color: p.color,
      keys: p.keys,
      led: p.led,
      performance: p.performance,
      macros: p.macros || [],
    };
    return { json: JSON.stringify(payload, null, 2) };
  },

  async profile_import({ json }) {
    requireDaemon();
    let data;
    try {
      data = JSON.parse(json);
    } catch {
      throw new Error("导入失败：JSON 格式错误");
    }
    if (!data || typeof data !== "object" || typeof data.keys !== "object") {
      throw new Error("导入失败：缺少 keys 字段");
    }
    const profile = {
      id: `p_${rand(8)}`,
      name: String(data.name || "导入方案").slice(0, 40),
      description: String(data.description || "").slice(0, 120),
      color: /^#[0-9a-fA-F]{6}$/.test(data.color) ? data.color : "#7C8CFF",
      created_at_ms: now(),
      updated_at_ms: now(),
      keys: clone(data.keys || {}),
      led: Object.assign(led({ mode: 1 }), data.led || {}),
      performance: Object.assign(perf({}), data.performance || {}),
      macros: [],
    };
    state.profiles.push(profile);
    emitSnapshot();
    emitToast("success", `已导入方案「${profile.name}」`);
    return clone(profile);
  },

  async settings_update({ patch } = {}) {
    if (!patch || typeof patch !== "object") return clone(state.settings);
    if (patch.theme === "auto" || patch.theme === "light" || patch.theme === "dark") {
      state.settings.theme = patch.theme;
    }
    if (typeof patch.apply_on_connect === "boolean") {
      state.settings.apply_on_connect = patch.apply_on_connect;
    }
    if (patch.http && typeof patch.http === "object") {
      if (typeof patch.http.enabled === "boolean") state.settings.http.enabled = patch.http.enabled;
      const port = Number(patch.http.port);
      if (Number.isInteger(port) && port > 0 && port < 65536) state.settings.http.port = port;
    }
    emitSnapshot();
    emitTheme();
    return clone(state.settings);
  },

  async device_read_state() {
    requireDevice();
    await delay(40);
    return clone({
      led: hardware.led,
      game_mode: hardware.game_mode,
      keys_overridden: hardware.keys_overridden,
      key_table_hash: hardware.key_table_hash,
    });
  },

  async device_set_led({ led: patch } = {}) {
    requireDevice();
    hardware.led = Object.assign(clone(hardware.led), clone(patch || {}));
    await delay(16);
    emitSnapshot();
    return { ok: true };
  },

  async device_set_game_mode({ game_mode } = {}) {
    requireDevice();
    hardware.game_mode = Object.assign(clone(hardware.game_mode), clone(game_mode || {}));
    await delay(16);
    emitSnapshot();
    return { ok: true };
  },

  async device_factory_reset({ confirm } = {}) {
    if (confirm !== true) throw new Error("需要确认后才能恢复出厂设置");
    requireDevice();
    await delay(320);
    hardware.led = clone(led({ mode: 1 }));
    hardware.game_mode = clone(perf({}));
    hardware.keys_overridden = 0;
    hardware.key_table_hash = rand(8);
    const p = activeProfile();
    if (p) {
      p.keys = {};
      p.led = clone(led({ mode: 1 }));
      p.performance = clone(perf({}));
      p.updated_at_ms = now();
    }
    emitSnapshot();
    emitToast("success", "键盘与当前方案已恢复出厂设置");
    return { ok: true };
  },

  async service_status() {
    return {
      daemon_active: state.daemonOn,
      daemon_enabled: state.service.daemon_enabled,
      autostart_enabled: state.service.autostart_enabled,
      linger_enabled: state.service.linger_enabled,
      unit_path: "~/.config/systemd/user/eweadnd.service",
      udev_rule_installed: state.service.udev_rule_installed,
    };
  },

  async service_control({ action } = {}) {
    await delay(260);
    switch (action) {
      case "start":
      case "restart":
        state.daemonOn = true;
        emitSnapshot();
        emitToast("success", action === "start" ? "守护进程已启动" : "守护进程已重启");
        return { ok: true, detail: action === "start" ? "守护进程已启动" : "守护进程已重启" };
      case "stop":
        state.daemonOn = false;
        state.apply = { ...state.apply, state: "idle", progress: 0 };
        emitSnapshot();
        emitToast("info", "守护进程已停止");
        return { ok: true, detail: "守护进程已停止" };
      case "enable_autostart":
      case "disable_autostart": {
        const on = action === "enable_autostart";
        state.service.autostart_enabled = on;
        emitSnapshot();
        emitToast("success", on ? "已开启开机自启" : "已关闭开机自启");
        return { ok: true, detail: on ? "已开启开机自启" : "已关闭开机自启" };
      }
      case "install_user":
        state.service.daemon_enabled = true;
        emitSnapshot();
        emitToast("success", "已写入 systemd 用户单元");
        return { ok: true, detail: "systemd 用户单元已安装" };
      default:
        throw new Error("未知操作");
    }
  },

  async daemon_start() {
    if (state.daemonOn) return { ok: true, detail: "守护进程已在运行" };
    await delay(420);
    state.daemonOn = true;
    emitSnapshot();
    emitToast("success", "守护进程已启动");
    return { ok: true, detail: "守护进程已启动" };
  },

  async theme_set_override({ mode } = {}) {
    if (!["auto", "light", "dark"].includes(mode)) throw new Error("未知主题模式");
    state.settings.theme = mode;
    emitSnapshot();
    emitTheme();
    return { ok: true, effective: effectiveTheme() };
  },

  async lighting_set_enabled({ enabled } = {}) {
    await delay(180);
    state.lightingDisabled = !enabled;
    emitSnapshot();
    return {
      lighting_disabled: state.lightingDisabled,
      hardware: state.deviceConnected ? deviceObj().hardware : null,
    };
  },

  async update_check() {
    await delay(600);
    if (previewUpdate && !state.updateInstalled) {
      return {
        state: "available",
        current_version: APP_VERSION,
        latest_version: "0.3.0",
        tag: "v0.3.0",
        name: "EWEADN 0.3.0",
        notes: "示例更新：新增灯效预设分享与更快的方案切换。",
        url: "https://github.com/Betlund/EWEADN_Driver/releases/tag/v0.3.0",
        published_at: new Date(now() - 36 * 3600_000).toISOString(),
        assets: [
          {
            name: "eweadn-0.3.0-x86_64-unknown-linux-gnu.tar.gz",
            browser_download_url: "https://example.invalid/eweadn-0.3.0.tar.gz",
            size: 18_500_000,
          },
          { name: "SHA256SUMS", browser_download_url: "https://example.invalid/SHA256SUMS", size: 128 },
        ],
      };
    }
    return {
      state: "up_to_date",
      current_version: APP_VERSION,
      latest_version: state.updateInstalled ? "0.3.0" : APP_VERSION,
      tag: state.updateInstalled ? "v0.3.0" : `v${APP_VERSION}`,
      name: "EWEADN X87",
      notes: null,
      url: "https://github.com/Betlund/EWEADN_Driver/releases",
      published_at: null,
      assets: [],
    };
  },

  async update_install() {
    await delay(900);
    if (!previewUpdate) {
      return { updated: false, state: "up_to_date", current_version: APP_VERSION };
    }
    state.updateInstalled = true;
    emitToast("success", "更新已安装，重启控制面板后生效");
    return {
      updated: true,
      version: "0.3.0",
      previous_version: APP_VERSION,
      tag: "v0.3.0",
      target_dir: "/home/user/.local/bin",
      installed: ["eweadn", "eweadnd", "eweadn-gui"],
      daemon_restarted: true,
      restart_required: true,
      detail: "已更新到 0.3.0，重启控制面板后生效",
    };
  },

  async restart_app() {
    emitToast("info", "预览模式不会真正重启；真实应用会重新启动");
    return { ok: true };
  },

  async open_url({ url } = {}) {
    if (typeof url !== "string" || !/^https:\/\//.test(url)) {
      throw new Error("仅支持 https 链接");
    }
    console.info("[mock] open_url", url);
    return { ok: true };
  },
};

async function invoke(cmd, args) {
  const handler = commands[cmd];
  if (!handler) throw "未知命令"; // contract: reject with a Chinese string
  try {
    return clone(await handler(args || {}));
  } catch (err) {
    throw typeof err === "string" ? err : err?.message || "命令执行失败";
  }
}

// ---------------------------------------------------------------------------
// install
// ---------------------------------------------------------------------------

if (!globalThis.__TAURI__) {
  globalThis.__TAURI__ = { core: { invoke }, event, __mock: true };
}

export const MOCK_LOADED = true;
