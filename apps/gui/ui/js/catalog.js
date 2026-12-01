/**
 * Catalog lookups: physical layout, action labels and lighting modes.
 * The catalog comes from the backend once (`catalog` command) and never changes.
 */

import { store } from "./state.js";

const TYPE_LABELS = {
  keyboard: "键盘",
  consumer: "多媒体",
  mouse: "鼠标",
  func: "功能",
  socd: "SOCD",
};

let index = null;

function ensureIndex() {
  if (index) return index;
  const actions = store.catalog?.actions;
  const keymap = store.catalog?.keymap;
  if (!actions || !keymap) return null;
  index = {
    keyboardByUsage: new Map(actions.keyboard.map((a) => [a.usage, a])),
    consumerByValue: new Map(actions.consumer.map((a) => [a.value, a])),
    funcByValue: new Map(actions.func.map((a) => [a.value, a])),
    socdByValue: new Map(actions.socd.map((a) => [a.value, a])),
    mouseByKey: new Map(actions.mouse.map((a) => [`${a.param1}:${a.param2}`, a])),
    modesById: new Map(actions.lighting_modes.map((m) => [m.mode, m])),
    keys: keymap.rows.flatMap((row) => row.keys),
    fixedSlots: new Set(keymap.fixed_slots || []),
  };
  return index;
}

export function catalogReady() {
  return Boolean(store.catalog?.keymap && store.catalog?.actions);
}

export function keymapData() {
  return store.catalog?.keymap || null;
}

export function actionsData() {
  return store.catalog?.actions || null;
}

export function allKeys() {
  return ensureIndex()?.keys || [];
}

export function keyBySlot(slot) {
  const idx = ensureIndex();
  if (!idx) return null;
  return idx.keys.find((k) => k.slot === Number(slot)) || null;
}

export function slotLabel(slot) {
  const key = keyBySlot(slot);
  return key?.label || `Slot ${slot}`;
}

export function fixedSlots() {
  return ensureIndex()?.fixedSlots || new Set();
}

export function isFixedSlot(slot) {
  return fixedSlots().has(Number(slot));
}

export function lightingModes() {
  return actionsData()?.lighting_modes || [];
}

export function lightingMode(mode) {
  const idx = ensureIndex();
  if (!idx) return null;
  return idx.modesById.get(mode) || idx.modesById.get(Number(mode)) || null;
}

export function pollingRates() {
  return actionsData()?.polling_rates || [];
}

export function systemModes() {
  return actionsData()?.system_modes || [];
}

export function keyboardGroups() {
  return actionsData()?.keyboard_groups || {};
}

export function funcGroups() {
  return actionsData()?.func_groups || {};
}

export function typeLabel(type) {
  return TYPE_LABELS[type] || type || "未知";
}

/** Stable key for comparing two actions. */
export function actionKey(action) {
  if (!action) return "default";
  switch (action.type) {
    case "keyboard":
      return `keyboard:${action.usage}`;
    case "consumer":
      return `consumer:${action.value}`;
    case "mouse":
      return `mouse:${action.param1}:${action.param2}`;
    case "func":
      return `func:${action.value}`;
    case "socd":
      return `socd:${action.mode}`;
    default:
      return "unknown";
  }
}

/** Human label + secondary description + compact code for one action. */
export function actionInfo(action, fallbackKey = null) {
  const idx = ensureIndex();
  if (!action) {
    return {
      label: fallbackKey?.label ? `出厂默认 · ${fallbackKey.label}` : "出厂默认",
      desc: "保持键盘原始功能",
      type: "default",
      typeLabel: "默认",
      code: "—",
    };
  }
  const type = action.type;
  let item = null;
  const socdMode = action.mode ?? action.value;
  if (type === "keyboard") item = idx?.keyboardByUsage.get(action.usage);
  else if (type === "consumer") item = idx?.consumerByValue.get(action.value);
  else if (type === "func") item = idx?.funcByValue.get(action.value);
  else if (type === "socd") item = idx?.socdByValue.get(socdMode);
  else if (type === "mouse") item = idx?.mouseByKey.get(`${action.param1}:${action.param2}`);

  let code = "";
  if (type === "keyboard") code = `HID 0x${Number(action.usage).toString(16).toUpperCase().padStart(2, "0")}`;
  else if (type === "consumer") code = `0x${Number(action.value).toString(16).toUpperCase().padStart(3, "0")}`;
  else if (type === "func") code = `FN ${action.value}`;
  else if (type === "socd") code = action.peer != null ? `SOCD ${socdMode} · ${slotLabel(action.peer)}` : `SOCD ${socdMode}`;
  else if (type === "mouse") code = `M ${action.param1}/${action.param2}`;

  return {
    label: item?.label || `${typeLabel(type)} ${code}`,
    desc: item?.desc || "自定义动作",
    type,
    typeLabel: typeLabel(type),
    code,
  };
}

export function actionLabel(action, fallbackKey = null) {
  return actionInfo(action, fallbackKey).label;
}

/** Does this action equal the factory default of its key? */
export function isFactoryDefault(key, action) {
  if (!action) return true;
  if (action.type !== "keyboard") return false;
  return Number(action.usage) === Number(key?.usage);
}

/** The action object the profile would store for a factory-default key. */
export function factoryActionFor(key) {
  return { type: "keyboard", usage: key.usage };
}

export function sortGroups(map) {
  return Object.entries(map || {});
}
