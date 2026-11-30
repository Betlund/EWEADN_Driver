/**
 * Backend boundary. The only two APIs used are the ones frozen in
 * docs/ui-contract.md:
 *
 *   window.__TAURI__.core.invoke(name, args)
 *   window.__TAURI__.event.listen(name, handler)
 *
 * When `window.__TAURI__` is absent (static browser preview) this module loads
 * mock/tauri-mock.js first; in the real Tauri shell the mock never loads.
 */

let mockMode = false;
let backendReady = false;

export async function ensureBackend() {
  if (backendReady) return mockMode;
  if (globalThis.__TAURI__?.core?.invoke) {
    backendReady = true;
    return false;
  }
  await import("../mock/tauri-mock.js");
  if (!globalThis.__TAURI__?.core?.invoke) {
    throw new Error("后端不可用：缺少 Tauri 运行时");
  }
  mockMode = true;
  backendReady = true;
  return true;
}

export function isMock() {
  return mockMode;
}

export async function invoke(command, args = {}) {
  const call = globalThis.__TAURI__?.core?.invoke;
  if (typeof call !== "function") throw new Error("后端不可用");
  return call(command, args);
}

export function listen(name, handler) {
  const listenFn = globalThis.__TAURI__?.event?.listen;
  if (typeof listenFn !== "function") return Promise.resolve(() => {});
  return listenFn(name, handler);
}

export const api = {
  appInfo: () => invoke("app_info"),
  snapshot: () => invoke("snapshot"),
  catalog: () => invoke("catalog"),
  profileGet: (id) => invoke("profile_get", { id }),
  profileCreate: (args = {}) => invoke("profile_create", args),
  profileUpdate: ({ id, ...patch }) => invoke("profile_update", { id, patch }),
  profileDelete: (id) => invoke("profile_delete", { id }),
  profileActivate: (id) => invoke("profile_activate", { id }),
  profileExport: (id) => invoke("profile_export", { id }),
  profileImport: (json) => invoke("profile_import", { json }),
  settingsUpdate: (patch) => invoke("settings_update", { patch }),
  deviceReadState: () => invoke("device_read_state"),
  deviceSetLed: (led) => invoke("device_set_led", { led }),
  lightingSetEnabled: (enabled) => invoke("lighting_set_enabled", { enabled }),
  deviceSetGameMode: (game_mode) => invoke("device_set_game_mode", { game_mode }),
  deviceFactoryReset: () => invoke("device_factory_reset", { confirm: true }),
  serviceStatus: () => invoke("service_status"),
  serviceControl: (action) => invoke("service_control", { action }),
  daemonStart: () => invoke("daemon_start"),
  updateCheck: () => invoke("update_check"),
  updateInstall: () => invoke("update_install"),
  restartApp: () => invoke("restart_app"),
  themeSetOverride: (mode) => invoke("theme_set_override", { mode }),
  openUrl: (url) => invoke("open_url", { url }),
};
