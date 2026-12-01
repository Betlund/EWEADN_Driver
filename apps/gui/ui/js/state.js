/**
 * Central store: one snapshot + catalog, subscription fan-out, local "dirty"
 * (edited but not yet written to the keyboard) flag and the activity feed
 * derived from snapshot diffs.
 */

import { api } from "./api.js";
import { errorText, formatDuration, formatUptime, relativeTime } from "./format.js";

const MAX_ACTIVITY = 14;
const subscribers = new Set();
let activitySeq = 0;

export const store = {
  snapshot: null,
  catalog: null,
  appInfo: null,
  error: null,
  ready: false,
  // Selection is a purely local "which profile am I looking at" concept.
  // active_profile_id still means "what is written to the keyboard"; only the
  // explicit apply action changes it.
  selectedProfileId: null,
  dirty: false,
  dirtyProfileId: null,
  dirtyProfiles: new Set(),
  activities: [],
};

export function subscribe(handler) {
  subscribers.add(handler);
  return () => subscribers.delete(handler);
}

function emit(event) {
  for (const handler of [...subscribers]) {
    try {
      handler(event);
    } catch (err) {
      console.error("[store] subscriber failed", err);
    }
  }
}

export function activeProfile(snapshot = store.snapshot) {
  if (!snapshot) return null;
  return snapshot.profiles.find((p) => p.active) || snapshot.profiles.find((p) => p.id === snapshot.active_profile_id) || null;
}

/** Profile currently open in the editor pages (falls back to the applied one). */
export function selectedProfile(snapshot = store.snapshot) {
  if (!snapshot) return null;
  const id = store.selectedProfileId;
  if (id) {
    const hit = snapshot.profiles.find((profile) => profile.id === id);
    if (hit) return hit;
  }
  return activeProfile(snapshot);
}

/** Select a profile for viewing/editing without touching the keyboard. */
export function selectProfile(id) {
  const snapshot = store.snapshot;
  if (!snapshot || !snapshot.profiles.some((profile) => profile.id === id)) return;
  if (store.selectedProfileId === id) return;
  store.selectedProfileId = id;
  refreshDirtyView();
  emit({ type: "selection", id, profile: selectedProfile() });
  emit({ type: "dirty", dirty: store.dirty, profileId: store.dirtyProfileId });
}

/** Whether the selected profile still has to be written to the keyboard. */
export function profileNeedsApply(id = store.selectedProfileId) {
  const snapshot = store.snapshot;
  if (!snapshot) return false;
  const target = id || snapshot.active_profile_id;
  if (!target) return false;
  return store.dirtyProfiles.has(target) || target !== snapshot.active_profile_id;
}

function refreshDirtyView() {
  const snapshot = store.snapshot;
  if (!snapshot) {
    store.dirty = false;
    store.dirtyProfileId = null;
    return;
  }
  const selected = selectedProfile(snapshot);
  const id = selected?.id || null;
  if (id) store.selectedProfileId = id;
  store.dirty = id ? store.dirtyProfiles.has(id) : false;
  store.dirtyProfileId = store.dirty ? id : null;
}

export function profileById(id, snapshot = store.snapshot) {
  if (!snapshot || !id) return null;
  return snapshot.profiles.find((p) => p.id === id) || null;
}

function pushActivity(entry) {
  store.activities.unshift({ id: ++activitySeq, ...entry });
  if (store.activities.length > MAX_ACTIVITY) store.activities.length = MAX_ACTIVITY;
}

function seedActivities(snapshot, appInfo) {
  const items = [];
  const device = snapshot.device;
  const active = activeProfile(snapshot);
  if (device?.info && device.state === "ready") {
    items.push({
      icon: "plug",
      tone: "success",
      text: `已连接 ${device.info.model} · 固件 ${device.info.firmware_version}`,
      at: device.last_seen_at_ms || Date.now(),
    });
  }
  const apply = snapshot.apply;
  if (apply?.last_applied_at_ms && active) {
    items.push({
      icon: "check",
      tone: "accent",
      text: `方案「${active.name}」已写入键盘${apply.last_duration_ms ? ` · ${apply.last_duration_ms} ms` : ""}`,
      at: apply.last_applied_at_ms,
    });
  }
  const daemon = snapshot.daemon;
  if (daemon?.running) {
    items.push({
      icon: "server",
      tone: "neutral",
      text: `守护进程 v${daemon.version || "—"} 运行中 · 已运行 ${formatUptime(daemon.uptime_s)}`,
      at: Date.now() - (daemon.uptime_s || 0) * 1000,
    });
  }
  if (snapshot.profiles.length) {
    const newest = [...snapshot.profiles].sort((a, b) => (b.updated_at_ms || 0) - (a.updated_at_ms || 0))[0];
    items.push({
      icon: "profiles",
      tone: "neutral",
      text: `已载入 ${snapshot.profiles.length} 个方案 · 最近更新「${newest.name}」`,
      at: newest.updated_at_ms || Date.now(),
    });
  }
  if (appInfo?.mock) {
    items.push({
      icon: "terminal",
      tone: "neutral",
      text: "浏览器预览模式 · 数据来自本地 mock 后端",
      at: Date.now(),
    });
  }
  items.sort((a, b) => (b.at || 0) - (a.at || 0));
  for (const item of items.slice(0, MAX_ACTIVITY)) pushActivity(item);
}

function diffActivities(prev, next) {
  if (!prev) return;
  const now = Date.now();
  const active = activeProfile(next);
  const prevActive = activeProfile(prev);
  const applyChanged =
    next.apply?.last_applied_at_ms !== prev.apply?.last_applied_at_ms &&
    next.apply?.state === "success";
  const activeChanged = next.active_profile_id !== prev.active_profile_id;

  const events = [];

  if (next.daemon?.running !== prev.daemon?.running) {
    events.push({
      icon: "server",
      tone: next.daemon?.running ? "success" : "danger",
      text: next.daemon?.running ? "守护进程已启动" : "守护进程已停止",
      at: now,
    });
  }

  if (next.device?.state !== prev.device?.state) {
    const state = next.device?.state;
    if (state === "ready") {
      events.push({
        icon: "plug",
        tone: "success",
        text: `键盘已连接${next.device.info ? ` · ${next.device.info.model} ${next.device.info.firmware_version}` : ""}`,
        at: now,
      });
    } else if (state === "error") {
      events.push({
        icon: "alert-triangle",
        tone: "danger",
        text: `键盘连接异常${next.device?.detail ? ` · ${next.device.detail}` : ""}`,
        at: now,
      });
    } else if (prev.device?.state === "ready") {
      events.push({ icon: "plug", tone: "warning", text: "键盘已断开", at: now });
    }
  }

  if (applyChanged && active) {
    events.push({
      icon: "check",
      tone: "success",
      text: `方案「${active.name}」已写入键盘${next.apply.last_duration_ms ? ` · ${formatDuration(next.apply.last_duration_ms)}` : ""}`,
      at: next.apply.last_applied_at_ms || now,
    });
  } else if (activeChanged && active) {
    events.push({
      icon: "profiles",
      tone: "accent",
      text: `键盘方案已切换为「${active.name}」${prevActive ? `（原「${prevActive.name}」）` : ""}`,
      at: now,
    });
  }

  if (next.profiles.length !== prev.profiles.length) {
    const delta = next.profiles.length - prev.profiles.length;
    events.push({
      icon: "profiles",
      tone: "neutral",
      text: delta > 0 ? `新增 ${delta} 个配置方案` : `移除了 ${Math.abs(delta)} 个配置方案`,
      at: now,
    });
  }

  if (next.settings?.theme !== prev.settings?.theme) {
    const label = { auto: "跟随系统", light: "浅色", dark: "深色" }[next.settings.theme] || next.settings.theme;
    events.push({ icon: "sun", tone: "neutral", text: `主题偏好切换为「${label}」`, at: now });
  }

  if (next.settings?.http?.enabled !== prev.settings?.http?.enabled) {
    events.push({
      icon: "link",
      tone: "neutral",
      text: next.settings.http.enabled ? "本地 HTTP API 已启用" : "本地 HTTP API 已停用",
      at: now,
    });
  }

  if (next.apply?.state === "applying" && prev.apply?.state !== "applying") {
    events.push({ icon: "send", tone: "info", text: "正在写入键盘配置…", at: now });
  }

  if (events.length) {
    for (const event of events) pushActivity(event);
    emit({ type: "activity" });
  }
}

export function setDirty(dirty, profileId = null) {
  const target =
    profileId || store.selectedProfileId || store.snapshot?.active_profile_id || null;
  if (!target) return;
  if (dirty) store.dirtyProfiles.add(target);
  else store.dirtyProfiles.delete(target);
  refreshDirtyView();
  emit({
    type: "dirty",
    dirty: store.dirty,
    profileId: target,
    needsApply: profileNeedsApply(store.selectedProfileId),
  });
}

function applySnapshot(snapshot) {
  const prev = store.snapshot;
  store.snapshot = snapshot;
  if (prev) diffActivities(prev, snapshot);
  // Only clear dirty state when an apply actually completed on this snapshot.
  const appliedNow =
    snapshot.apply?.state === "success" &&
    snapshot.apply.profile_id === snapshot.active_profile_id &&
    prev != null &&
    (snapshot.apply.last_applied_at_ms !== prev.apply?.last_applied_at_ms ||
      prev.apply?.state === "applying");
  if (appliedNow) {
    store.dirtyProfiles.delete(snapshot.apply.profile_id);
  }
  if (
    !store.selectedProfileId ||
    !snapshot.profiles.some((profile) => profile.id === store.selectedProfileId)
  ) {
    store.selectedProfileId =
      snapshot.active_profile_id || snapshot.profiles[0]?.id || null;
  }
  refreshDirtyView();
  emit({ type: "snapshot", snapshot, prev });
}

export async function initStore() {
  store.error = null;
  try {
    const [snapshot, catalog, appInfo] = await Promise.all([api.snapshot(), api.catalog(), api.appInfo()]);
    store.catalog = catalog;
    store.appInfo = appInfo;
    seedActivities(snapshot, appInfo);
    store.snapshot = snapshot;
    store.selectedProfileId =
      snapshot.active_profile_id || snapshot.profiles[0]?.id || null;
    refreshDirtyView();
    store.ready = true;
    emit({ type: "ready", snapshot, catalog, appInfo });
    emit({ type: "snapshot", snapshot, prev: null });
  } catch (err) {
    store.error = errorText(err);
    emit({ type: "error", error: store.error });
    throw err;
  }
}

/** Re-read the full snapshot (after local mutations or manual refresh). */
export async function refreshSnapshot() {
  try {
    const snapshot = await api.snapshot();
    applySnapshot(snapshot);
    return snapshot;
  } catch (err) {
    console.warn("[store] snapshot refresh failed", err);
    return store.snapshot;
  }
}

/** Backend pushed app://snapshot. */
export function receiveSnapshot(snapshot) {
  applySnapshot(snapshot);
}

export function relativeActivityTime(at) {
  return relativeTime(at);
}
