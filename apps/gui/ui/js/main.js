/**
 * App bootstrap: backend/mock detection, theme control, shell (sidebar +
 * top bar), routing between the six pages and coalesced snapshot rendering.
 */

import { ensureBackend, api, isMock } from "./api.js";
import {
  activeProfile,
  initStore,
  profileNeedsApply,
  receiveSnapshot,
  refreshSnapshot,
  selectProfile,
  selectedProfile,
  store,
  subscribe,
} from "./state.js";
import { listen } from "./api.js";
import { installAppContext } from "./app.js";
import {
  h,
  rafCoalesce,
  toast,
  isOverlayOpen,
  onClickOutside,
} from "./dom.js";
import { brandMark, icon, logoWordmark } from "./icons.js";
import { batteryInfo, errorText } from "./format.js";
import { createOverviewPage } from "./pages/overview.js";
import { createProfilesPage } from "./pages/profiles.js";
import { createKeymapPage } from "./pages/keymap.js";
import { createLightingPage } from "./pages/lighting.js";
import { createPerformancePage } from "./pages/performance.js";
import { createSettingsPage } from "./pages/settings.js";

const PAGE_DEFS = [
  { id: "overview", label: "概览", subtitle: "设备状态、当前方案与最近活动", icon: "overview", create: createOverviewPage },
  { id: "profiles", label: "配置方案", subtitle: "按键、灯效与性能的独立预设", icon: "profiles", create: createProfilesPage },
  { id: "keymap", label: "按键映射", subtitle: "为 87 个物理按键分配功能", icon: "keyboard", create: createKeymapPage },
  { id: "lighting", label: "灯效", subtitle: "22 种灯效与颜色、亮度调节", icon: "sparkles", create: createLightingPage },
  { id: "performance", label: "性能", subtitle: "回报率、防抖、休眠与系统模式", icon: "gauge", create: createPerformancePage },
  { id: "settings", label: "设置", subtitle: "外观、服务、接口与数据备份", icon: "sliders", create: createSettingsPage },
];

const appRoot = () => document.getElementById("app");
const mainEl = () => document.getElementById("main");
const sidebarEl = () => document.getElementById("sidebar");
const topbarEl = () => document.getElementById("topbar");

const refs = {
  page: null,
  pageId: null,
  title: null,
  subtitle: null,
  navButtons: new Map(),
  profileSwitch: null,
  profileMenu: null,
  profileMenuOff: null,
  profileButton: null,
  dirtyChip: null,
  applyBtn: null,
  connPill: null,
  devicePill: null,
  previewNote: null,
};
let applyInFlight = false;

const systemTheme = () =>
  window.matchMedia?.("(prefers-color-scheme: dark)").matches ? "dark" : "light";

function pageFromUrl() {
  const requested = new URLSearchParams(location.search).get("page");
  return PAGE_DEFS.some((def) => def.id === requested) ? requested : "overview";
}

function writePageToUrl(id) {
  try {
    const url = new URL(location.href);
    url.searchParams.set("page", id);
    history.replaceState(null, "", url.toString());
  } catch {
    /* file:// may disallow history updates */
  }
}

// ---------------------------------------------------------------------------
// theme
// ---------------------------------------------------------------------------

let themeTransitionTimer = 0;
function applyTheme(theme, animate = true) {
  const root = document.documentElement;
  if (!theme) return;
  if (root.dataset.theme === theme) return;
  if (animate) {
    root.classList.add("theme-switching");
    clearTimeout(themeTransitionTimer);
    themeTransitionTimer = setTimeout(() => root.classList.remove("theme-switching"), 220);
  }
  root.dataset.theme = theme;
}

function applyThemeFromSnapshot() {
  const preference = store.snapshot?.settings?.theme;
  const effective = preference && preference !== "auto" ? preference : systemTheme();
  applyTheme(effective, Boolean(store.ready));
}

// ---------------------------------------------------------------------------
// shell
// ---------------------------------------------------------------------------

function buildSidebar() {
  const brand = h("div", { class: "brand" }, brandMark(), logoWordmark());

  const nav = h("nav", { class: "nav", "aria-label": "主导航" }, h("div", { class: "nav-label", text: "控制面板" }));
  for (const def of PAGE_DEFS) {
    const button = h(
      "button",
      {
        class: "nav-item",
        type: "button",
        title: def.label,
        "aria-current": "false",
        onClick: () => navigate(def.id),
      },
      icon(def.icon, { size: 18 }),
      h("span", { class: "nav-text", text: def.label })
    );
    refs.navButtons.set(def.id, button);
    nav.appendChild(button);
  }

  refs.devicePill = h("button", {
    class: "device-pill",
    type: "button",
    title: "设备状态",
    onClick: () => navigate("overview"),
  });
  refs.previewNote = h("div", { class: "sidebar-note", title: "浏览器预览模式" });

  const foot = h("div", { class: "sidebar-foot" }, refs.devicePill, refs.previewNote);
  sidebarEl().replaceChildren(brand, nav, foot);
  updateSidebar();
}

function transportLabel(device) {
  if (!device) return "USB";
  if (device.transport === "wired") return "USB";
  if (device.transport === "2.4G" || device.transport === "2.4g") return "无线";
  if (device.transport === "bluetooth") return "蓝牙";
  if (device.transport === "mock") {
    return device.info?.work_mode_name === "2.4G" ? "无线" : "USB";
  }
  return device.info?.work_mode_name || "USB";
}

function updateSidebar() {
  const snapshot = store.snapshot;
  const device = snapshot?.device;
  const daemonDown = snapshot && !snapshot.daemon?.running;
  const ready = device?.state === "ready";
  const name = ready && device.info ? device.info.model : "X87 未连接";
  const stateText = daemonDown
    ? "守护进程未运行"
    : ready
      ? `${transportLabel(device)} 已连接`
      : "未检测到设备";
  const tone = daemonDown ? "dot--danger" : ready ? "dot--success" : "dot--warning";
  const batteryState = ready && device.info ? batteryInfo(device.info) : null;
  const battery = batteryState ? batteryState.short : "—";

  if (refs.devicePill) {
    refs.devicePill.replaceChildren(
      h("span", { class: "device-pill-icon" }, icon(ready ? "keyboard" : "plug", { size: 17 })),
      h(
        "span",
        { class: "device-pill-text" },
        h("span", { class: "device-pill-name", text: name }),
        h("span", { class: "device-pill-state" }, h("span", { class: `dot ${tone}` }), h("span", { text: stateText }))
      ),
      h("span", { class: "device-pill-battery", text: battery })
    );
    refs.devicePill.setAttribute(
      "aria-label",
      `${name}，${stateText}，${batteryState ? `电量 ${batteryState.note}` : "电量未知"}`
    );
  }

  if (refs.previewNote) {
    const preview = Boolean(store.appInfo?.mock);
    refs.previewNote.classList.toggle("hidden", !preview);
    const label = isMock() ? "预览模式 · Mock 数据" : "模拟模式 · 演示数据";
    refs.previewNote.replaceChildren(icon("terminal", { size: 12 }), h("span", { text: label }));
    refs.previewNote.title = isMock()
      ? "当前为浏览器预览模式，数据来自本地 mock 后端"
      : "守护进程运行在固件模拟模式，不会访问真实键盘";
  }
}

function updateNav() {
  const active = refs.pageId || "overview";
  for (const [id, button] of refs.navButtons) {
    button.setAttribute("aria-current", id === active ? "page" : "false");
  }
}

// ---------------------------------------------------------------------------
// top bar
// ---------------------------------------------------------------------------

function buildTopbar() {
  refs.title = h("h1", { class: "topbar-title" });
  refs.subtitle = h("p", { class: "topbar-sub" });
  const heading = h("div", { class: "topbar-heading" }, refs.title, refs.subtitle);

  refs.profileButton = h("button", {
    class: "profile-switch-btn",
    type: "button",
    "aria-haspopup": "menu",
    "aria-expanded": "false",
    title: "选择配置方案（点击「应用到键盘」后写入）",
    onClick: (event) => {
      event.stopPropagation();
      toggleProfileMenu(!refs.profileMenu);
    },
  });
  refs.profileSwitch = h("div", { class: "profile-switch" }, refs.profileButton);

  refs.dirtyChip = h("button", {
    class: "dirty-chip hidden",
    type: "button",
    "aria-label": "所选方案尚未写入键盘，点击应用",
    title: "所选方案尚未写入键盘",
    onClick: () => applySelectedProfile(),
  }, h("span", { class: "dot" }), h("span", { text: "未应用" }));

  refs.applyBtn = h("button", {
    class: "btn btn-primary apply-btn",
    type: "button",
    title: "将所选方案写入键盘",
    onClick: () => applySelectedProfile(),
  }, icon("send", { size: 14 }), h("span", { class: "apply-label", text: "应用到键盘" }));

  refs.connPill = h("button", {
    class: "conn-pill",
    type: "button",
    title: "连接状态",
    onClick: () => navigate(store.snapshot?.daemon?.running ? "overview" : "settings"),
  });

  const actions = h(
    "div",
    { class: "topbar-actions" },
    refs.profileSwitch,
    refs.dirtyChip,
    refs.applyBtn,
    h("span", { class: "topbar-sep", "aria-hidden": "true" }),
    refs.connPill
  );

  topbarEl().replaceChildren(heading, actions);
  document.addEventListener(
    "keydown",
    (event) => {
      if (event.key === "Escape" && refs.profileMenu) {
        closeProfileMenu(true);
      }
    },
    true
  );
  updateTopbar();
}

function updateTopbar() {
  if (!refs.title) return;
  const snapshot = store.snapshot;
  const active = activeProfile();
  const selected = selectedProfile();
  const device = snapshot?.device;
  const needsApply = Boolean(selected && profileNeedsApply(selected.id));

  // profile switcher shows the profile currently being viewed/edited
  if (refs.profileButton) {
    refs.profileButton.replaceChildren(
      h("span", { class: "profile-dot", style: { background: selected?.color || "var(--accent)" } }),
      h("span", { class: "profile-switch-name", text: selected?.name || "无方案" }),
      icon("chevron-down", { size: 13 })
    );
    refs.profileButton.title =
      selected && active && selected.id !== active.id
        ? `正在查看「${selected.name}」；键盘当前为「${active.name}」`
        : "选择配置方案（点击「应用到键盘」后写入）";
  }

  // dirty chip = selection differs from what is on the keyboard / unsaved edits
  refs.dirtyChip?.classList.toggle("hidden", !needsApply);
  if (refs.dirtyChip && needsApply && selected) {
    refs.dirtyChip.title = `「${selected.name}」尚未写入键盘，点击应用`;
  }

  // apply button
  const applying = snapshot?.apply?.state === "applying";
  const ready = device?.state === "ready";
  const daemonUp = Boolean(snapshot?.daemon?.running);
  if (refs.applyBtn) {
    refs.applyBtn.disabled = applyInFlight || applying || !daemonUp || !ready || !selected;
    refs.applyBtn.title = !daemonUp
      ? "守护进程未运行"
      : !ready
        ? "键盘未连接，无法写入配置"
        : `将「${selected?.name || ""}」写入键盘`;
    const progress = Math.round((snapshot?.apply?.progress || 0) * 100);
    if (applying || applyInFlight) {
      refs.applyBtn.replaceChildren(h("span", { class: "spinner" }), h("span", { class: "apply-label", text: `正在应用 ${progress}%` }));
    } else {
      refs.applyBtn.replaceChildren(icon("send", { size: 14 }), h("span", { class: "apply-label", text: "应用到键盘" }));
    }
  }

  // connection pill
  if (refs.connPill) {
    let cls = "conn-pill";
    let pillIcon = "usb";
    let text = "未连接";
    let dot = "dot--warning";
    if (!daemonUp) {
      cls += " conn-pill--danger";
      pillIcon = "server";
      text = "守护进程未运行";
      dot = "dot--danger";
    } else if (applying) {
      cls += " conn-pill--applying";
      pillIcon = "send";
      text = `正在应用 ${Math.round((snapshot.apply?.progress || 0) * 100)}%`;
      dot = "dot--accent";
    } else if (device?.state === "connecting") {
      cls += " conn-pill--warn";
      text = "正在连接…";
    } else if (ready) {
      cls += " conn-pill--ready";
      pillIcon = device.transport === "bluetooth" ? "bluetooth" : "usb";
      text = `已连接 · ${transportLabel(device)}`;
      dot = "dot--success";
    } else if (device?.state === "error") {
      cls += " conn-pill--danger";
      text = "设备异常";
      dot = "dot--danger";
    } else {
      text = "未检测到键盘";
    }
    refs.connPill.className = cls;
    refs.connPill.replaceChildren(h("span", { class: `dot ${dot}` }), icon(pillIcon, { size: 13 }), h("span", { class: "conn-text", text }));
    refs.connPill.title = device?.node ? `${text} · ${device.node}` : text;
  }

  updateSidebar();
}

function toggleProfileMenu(open) {
  if (open) openProfileMenu();
  else closeProfileMenu();
}

function closeProfileMenu(focusButton = false) {
  refs.profileMenuOff?.();
  refs.profileMenuOff = null;
  refs.profileMenu?.remove();
  refs.profileMenu = null;
  refs.profileButton?.setAttribute("aria-expanded", "false");
  if (focusButton) refs.profileButton?.focus();
}

function openProfileMenu() {
  closeProfileMenu();
  const snapshot = store.snapshot;
  const menu = h("div", { class: "profile-menu", role: "menu", "aria-label": "切换配置方案" });
  menu.appendChild(h("div", { class: "profile-menu-label", text: "选择方案（应用后写入键盘）" }));

  const selected = selectedProfile();
  const items = [];
  for (const profile of snapshot?.profiles || []) {
    const isSelected = selected?.id === profile.id;
    const item = h(
      "button",
      {
        class: "profile-menu-item",
        type: "button",
        role: "menuitemradio",
        "aria-checked": String(isSelected),
        onClick: async () => {
          closeProfileMenu(false);
          await refs.page?.flush?.();
          selectProfile(profile.id);
        },
      },
      h("span", { class: "profile-dot", style: { background: profile.color } }),
      h(
        "span",
        { class: "profile-menu-text" },
        h("span", { class: "profile-menu-name", text: profile.name }),
        h(
          "span",
          { class: "profile-menu-meta", text: `${profile.overrides_count} 处自定义${profile.active ? " · 已写入键盘" : ""}` }
        )
      ),
      isSelected ? icon("check", { size: 14, cls: "profile-menu-check" }) : null
    );
    items.push(item);
    menu.appendChild(item);
  }
  if (!items.length) {
    menu.appendChild(h("div", { class: "profile-menu-meta", style: { padding: "8px 10px" } }, "守护进程未运行，暂无方案"));
  }
  menu.appendChild(h("div", { class: "profile-menu-divider" }));
  const manage = h(
    "button",
    { class: "profile-menu-manage", type: "button", role: "menuitem", onClick: () => { closeProfileMenu(); navigate("profiles"); } },
    icon("sliders", { size: 14 }),
    "管理全部方案"
  );
  menu.appendChild(manage);

  refs.profileSwitch.appendChild(menu);
  refs.profileMenu = menu;
  refs.profileButton.setAttribute("aria-expanded", "true");
  refs.profileMenuOff = onClickOutside(refs.profileSwitch, () => closeProfileMenu());

  const focusable = [...menu.querySelectorAll("button")];
  const checked = menu.querySelector('[aria-checked="true"]') || focusable[0];
  checked?.focus({ preventScroll: true });
  menu.addEventListener("keydown", (event) => {
    if (!["ArrowDown", "ArrowUp"].includes(event.key)) return;
    event.preventDefault();
    const index = focusable.indexOf(document.activeElement);
    const dir = event.key === "ArrowDown" ? 1 : -1;
    focusable[(index + dir + focusable.length) % focusable.length]?.focus();
  });
}

/** Write the selected profile to the keyboard (only this changes `active`). */
async function applySelectedProfile() {
  const snapshot = store.snapshot;
  const selected = selectedProfile();
  if (!snapshot?.daemon?.running) {
    toast("warning", "守护进程未运行，无法写入键盘");
    return;
  }
  if (snapshot.device?.state !== "ready") {
    toast("warning", "键盘未连接，无法写入配置");
    return;
  }
  if (!selected || applyInFlight) return;
  applyInFlight = true;
  updateTopbar();
  try {
    await refs.page?.flush?.();
    const result = await api.profileActivate(selected.id);
    if (result?.reason) toast("info", result.reason);
    else toast("success", `已把「${selected.name}」写入键盘`);
  } catch (err) {
    toast("error", errorText(err));
  } finally {
    applyInFlight = false;
    await refreshSnapshot();
    updateTopbar();
  }
}

// ---------------------------------------------------------------------------
// routing
// ---------------------------------------------------------------------------

function navigate(pageId, { initial = false } = {}) {
  const def = PAGE_DEFS.find((entry) => entry.id === pageId) || PAGE_DEFS[0];
  if (!initial && refs.pageId === def.id) {
    mainEl().scrollTo({ top: 0, behavior: "smooth" });
    return;
  }
  try {
    refs.page?.destroy?.();
  } catch (err) {
    console.error("[app] page destroy failed", err);
  }
  refs.page = null;
  refs.pageId = def.id;
  const container = mainEl();
  container.replaceChildren();
  const page = def.create();
  refs.page = page;
  refs.title.textContent = def.label;
  refs.subtitle.textContent = def.subtitle;
  updateNav();
  document.title = `${def.label} · EWEADN X87`;
  writePageToUrl(def.id);
  page.mount(container);
  container.scrollTop = 0;
}

// ---------------------------------------------------------------------------
// boot
// ---------------------------------------------------------------------------

function renderBootSkeleton() {
  const skeletonTiles = h("div", { style: { display: "grid", gridTemplateColumns: "repeat(4, minmax(0,1fr))", gap: "16px" } });
  for (let i = 0; i < 4; i += 1) skeletonTiles.appendChild(h("div", { class: "skeleton", style: { height: "92px" } }));
  mainEl().replaceChildren(
    h(
      "div",
      { class: "boot-skeleton" },
      h("div", { class: "skeleton", style: { height: "320px", borderRadius: "14px" } }),
      skeletonTiles,
      h("div", { class: "skeleton", style: { height: "200px", borderRadius: "14px" } })
    )
  );
}

function renderBootError(error) {
  mainEl().replaceChildren(
    h(
      "div",
      { class: "page" },
      h(
        "div",
        { class: "card", style: { maxWidth: "620px", margin: "40px auto" } },
        h(
          "div",
          { class: "empty-state" },
          h("span", { class: "empty-icon" }, icon("alert-triangle", { size: 22 })),
          h("div", { class: "empty-title", text: "无法加载控制面板" }),
          h("p", { class: "empty-text", text: errorText(error) }),
          h(
            "button",
            { class: "btn btn-primary", type: "button", onClick: () => location.reload() },
            icon("refresh", { size: 14 }),
            "重新加载"
          )
        )
      )
    )
  );
}

const scheduleRender = rafCoalesce(() => {
  applyThemeFromSnapshot();
  updateTopbar();
  try {
    refs.page?.update?.(store.snapshot);
  } catch (err) {
    console.error("[app] page update failed", err);
  }
});

async function boot() {
  applyThemeFromSnapshot();
  renderBootSkeleton();
  try {
    await ensureBackend();
    await initStore();
  } catch (err) {
    console.error("[app] boot failed", err);
    renderBootError(err);
    return;
  }

  installAppContext({
    navigate,
    refreshSnapshot,
    isMock: isMock(),
  });

  buildSidebar();
  buildTopbar();

  subscribe((event) => {
    if (event.type === "snapshot" || event.type === "selection") scheduleRender();
    else if (event.type === "dirty") updateTopbar();
  });

  listen("app://snapshot", (event) => {
    if (event?.payload) receiveSnapshot(event.payload);
  });
  listen("app://theme", (event) => {
    const effective = event?.payload?.effective;
    if (effective === "light" || effective === "dark") applyTheme(effective, true);
  });
  listen("app://toast", (event) => {
    if (event?.payload?.message) toast(event.payload.level || "info", event.payload.message);
  });

  window.matchMedia?.("(prefers-color-scheme: dark)").addEventListener?.("change", () => {
    if ((store.snapshot?.settings?.theme || "auto") === "auto") applyTheme(systemTheme(), true);
  });

  window.addEventListener("unhandledrejection", (event) => {
    console.error("[app] unhandled rejection", event.reason);
    const text = errorText(event.reason);
    if (text && text !== "未定义") toast("error", text);
  });

  applyThemeFromSnapshot();
  navigate(pageFromUrl(), { initial: true });
  updateTopbar();
}

boot();
