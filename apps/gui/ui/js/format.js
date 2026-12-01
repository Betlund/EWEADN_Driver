/**
 * Small, dependency-free formatting + DOM helpers shared by the pages.
 */

export function clamp(value, min, max) {
  return Math.min(max, Math.max(min, value));
}

export function pad2(n) {
  return String(n).padStart(2, "0");
}

/** Relative Chinese time, e.g. 刚刚 / 3 分钟前 / 2 小时前 / 3 天前. */
export function relativeTime(ms, reference = Date.now()) {
  if (!Number.isFinite(ms)) return "—";
  const delta = Math.max(0, reference - ms);
  if (delta < 45_000) return "刚刚";
  if (delta < 3_600_000) return `${Math.round(delta / 60_000)} 分钟前`;
  if (delta < 86_400_000) return `${Math.round(delta / 3_600_000)} 小时前`;
  if (delta < 7 * 86_400_000) return `${Math.round(delta / 86_400_000)} 天前`;
  const d = new Date(ms);
  return `${d.getMonth() + 1} 月 ${d.getDate()} 日`;
}

export function formatClock(ms) {
  if (!Number.isFinite(ms)) return "—";
  const d = new Date(ms);
  return `${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}

export function formatDuration(ms) {
  if (!Number.isFinite(ms)) return "—";
  if (ms < 1000) return `${Math.round(ms)} ms`;
  return `${(ms / 1000).toFixed(ms < 10_000 ? 1 : 0)} s`;
}

export function formatUptime(seconds) {
  if (!Number.isFinite(seconds)) return "—";
  if (seconds < 60) return `${Math.round(seconds)} 秒`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)} 分钟`;
  if (seconds < 86_400) return `${Math.floor(seconds / 3600)} 小时 ${Math.floor((seconds % 3600) / 60)} 分`;
  return `${Math.floor(seconds / 86_400)} 天 ${Math.floor((seconds % 86_400) / 3600)} 小时`;
}

export function hexToRgb(hex) {
  const m = /^#?([0-9a-f]{6})$/i.exec(String(hex || "").trim());
  if (!m) return { r: 0, g: 0, b: 0 };
  const n = parseInt(m[1], 16);
  return { r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255 };
}

export function rgbToHex(rgb) {
  const r = clamp(Math.round(rgb?.r ?? 0), 0, 255);
  const g = clamp(Math.round(rgb?.g ?? 0), 0, 255);
  const b = clamp(Math.round(rgb?.b ?? 0), 0, 255);
  return `#${[r, g, b].map((v) => v.toString(16).padStart(2, "0")).join("")}`;
}

export function isHexColor(value) {
  return /^#[0-9a-fA-F]{6}$/.test(String(value || "").trim());
}

export function normalizeHex(value) {
  const v = String(value || "").trim();
  if (isHexColor(v)) return v.toUpperCase();
  if (isHexColor(`#${v}`)) return `#${v}`.toUpperCase();
  return null;
}

export function debounce(fn, wait) {
  let timer = null;
  let lastArgs = [];
  let inFlight = null;
  const run = (args) => {
    const p = Promise.resolve(fn(...args)).finally(() => {
      if (inFlight === p) inFlight = null;
    });
    inFlight = p;
    return p;
  };
  const debounced = (...args) => {
    lastArgs = args;
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      run(lastArgs);
    }, wait);
  };
  debounced.cancel = () => {
    if (timer) clearTimeout(timer);
    timer = null;
  };
  debounced.flush = (...args) => {
    if (timer) {
      clearTimeout(timer);
      timer = null;
      return run(args.length ? args : lastArgs);
    }
    return inFlight || Promise.resolve();
  };
  return debounced;
}

/** Error from a Tauri command can be a string (contract) or an Error. */
export function errorText(err) {
  if (!err) return "未知错误";
  if (typeof err === "string") return err;
  return err.message || String(err);
}

/**
 * Normalize the firmware battery fields for display.
 *
 * Wired USB does not expose battery capacity at all: X87 firmware 1.23 reports
 * `battery_level = 0` and may even report `charge_status = full`.  We therefore
 * never turn that into a percentage — wired connections show "USB 供电（电量不可读）".
 * Wireless transports report a real level which is shown directly.
 */
export function batteryInfo(info) {
  const wired = info?.work_mode === 0;
  const full = info?.charge_status === 2;
  const charging = info?.charge_status === 1;
  let percent = null;
  if (!wired) {
    if (Number.isFinite(info?.battery_percent)) percent = info.battery_percent;
    else if (Number.isFinite(info?.battery_level) && info.battery_level > 0) percent = info.battery_level;
  }
  if (percent != null) percent = Math.max(0, Math.min(100, Math.round(percent)));

  let note;
  let label;
  if (wired) {
    note = charging ? "USB 供电 · 充电中" : "USB 供电 · 电量不可读";
    label = "USB";
  } else if (percent != null) {
    note = full ? `已充满 · ${percent}%` : charging ? `正在充电 · ${percent}%` : "电池状态";
    label = full ? "已充满" : `${percent}%`;
  } else {
    note = full ? "已充满" : charging ? "正在充电" : "未读取";
    label = full ? "已充满" : charging ? "充电中" : "未读取";
  }

  const tone = wired
    ? "unknown"
    : charging
      ? "charging"
      : percent == null
        ? "unknown"
        : percent <= 15
          ? "critical"
          : percent <= 35
            ? "low"
            : "ok";
  return {
    percent,
    label,
    short: wired ? "USB" : percent != null ? `${percent}%` : label,
    note,
    wired,
    full,
    charging,
    tone,
  };
}

export function batteryLabel(level) {
  if (!Number.isFinite(level)) return "—";
  return `${Math.round(level)}%`;
}

export function batteryTone(level, charging) {
  if (charging) return "charging";
  if (!Number.isFinite(level)) return "unknown";
  if (level <= 15) return "critical";
  if (level <= 35) return "low";
  return "ok";
}
