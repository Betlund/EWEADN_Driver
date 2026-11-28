/**
 * DOM + interaction primitives: element factory, toasts, focus-trapped
 * dialogs/drawers, clipboard and download helpers. No framework.
 */

import { icon } from "./icons.js";

// ---------------------------------------------------------------------------
// element factory
// ---------------------------------------------------------------------------

/**
 * h("div", { class: "card", onClick: fn, dataset: { slot: 1 } }, child, ...)
 * Strings become text nodes — never HTML. `html` is reserved for trusted
 * constants and is not used with user data anywhere in this UI.
 */
export function h(tag, props = null, ...children) {
  const el = document.createElement(tag);
  if (props) {
    for (const [key, value] of Object.entries(props)) {
      if (value === null || value === undefined || value === false) continue;
      if (key === "class" || key === "className") el.className = value;
      else if (key === "text") el.textContent = value;
      else if (key === "html") el.innerHTML = value;
      else if (key === "dataset") Object.assign(el.dataset, value);
      else if (key === "style" && typeof value === "object") {
        // CSS custom properties must go through setProperty(); plain style
        // assignment silently ignores them.
        for (const [property, propertyValue] of Object.entries(value)) {
          if (propertyValue === null || propertyValue === undefined) continue;
          if (property.startsWith("--")) el.style.setProperty(property, String(propertyValue));
          else el.style[property] = propertyValue;
        }
      }
      else if (key.startsWith("on") && typeof value === "function") {
        el.addEventListener(key.slice(2).toLowerCase(), value);
      } else if (key in el && typeof value !== "string") {
        el[key] = value;
      } else {
        el.setAttribute(key, value === true ? "" : String(value));
      }
    }
  }
  appendChildren(el, children);
  return el;
}

function appendChildren(parent, children) {
  for (const child of children) {
    if (child === null || child === undefined || child === false) continue;
    if (Array.isArray(child)) appendChildren(parent, child);
    else if (child instanceof Node) parent.appendChild(child);
    else parent.appendChild(document.createTextNode(String(child)));
  }
}

export function clear(el) {
  while (el.firstChild) el.removeChild(el.firstChild);
  return el;
}

export function frag(...children) {
  const f = document.createDocumentFragment();
  appendChildren(f, children);
  return f;
}

export function qs(selector, scope = document) {
  return scope.querySelector(selector);
}

// ---------------------------------------------------------------------------
// coalescing
// ---------------------------------------------------------------------------

export function rafCoalesce(fn) {
  let handle = 0;
  let lastArgs = null;
  return (...args) => {
    lastArgs = args;
    if (handle) return;
    handle = requestAnimationFrame(() => {
      handle = 0;
      fn(...lastArgs);
    });
  };
}

// ---------------------------------------------------------------------------
// toasts
// ---------------------------------------------------------------------------

const TOAST_ICON = { success: "check", error: "alert-triangle", info: "info", warning: "alert-triangle" };
const TOAST_LIMIT = 4;

function toastRoot() {
  let root = document.getElementById("toast-root");
  if (!root) {
    root = h("div", { id: "toast-root", class: "toast-root", role: "status", "aria-live": "polite" });
    document.body.appendChild(root);
  }
  return root;
}

export function toast(level, message) {
  if (!message) return;
  const root = toastRoot();
  const tone = TOAST_ICON[level] ? level : "info";
  const el = h(
    "div",
    { class: `toast toast--${tone}` },
    h("span", { class: "toast-icon" }, icon(TOAST_ICON[tone], { size: 16 })),
    h("span", { class: "toast-text", text: message }),
    h(
      "button",
      { class: "toast-close", type: "button", "aria-label": "关闭提示", onClick: () => dismiss() },
      icon("close", { size: 13 })
    )
  );
  root.appendChild(el);
  while (root.children.length > TOAST_LIMIT) root.firstElementChild.remove();

  requestAnimationFrame(() => el.classList.add("is-in"));
  let timer = setTimeout(dismiss, 4200);
  el.addEventListener("mouseenter", () => clearTimeout(timer));
  el.addEventListener("mouseleave", () => {
    timer = setTimeout(dismiss, 1600);
  });
  function dismiss() {
    clearTimeout(timer);
    if (!el.isConnected) return;
    el.classList.remove("is-in");
    el.classList.add("is-out");
    setTimeout(() => el.remove(), 180);
  }
  return dismiss;
}

// ---------------------------------------------------------------------------
// overlays: scrim + dialog / drawer, focus trap, Esc
// ---------------------------------------------------------------------------

const overlayStack = [];
let scrollLocked = false;

function overlayRoot() {
  let root = document.getElementById("overlay-root");
  if (!root) {
    root = h("div", { id: "overlay-root" });
    document.body.appendChild(root);
  }
  return root;
}

export function overlayDepth() {
  return overlayStack.length;
}

export function isOverlayOpen() {
  return overlayStack.length > 0;
}

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

function focusables(root) {
  return [...root.querySelectorAll(FOCUSABLE)].filter(
    (el) => el.offsetParent !== null || el === document.activeElement
  );
}

function lockScroll() {
  if (scrollLocked) return;
  scrollLocked = true;
  document.documentElement.classList.add("overlay-open");
}

function unlockScroll() {
  if (!scrollLocked) return;
  scrollLocked = false;
  document.documentElement.classList.remove("overlay-open");
}

document.addEventListener(
  "keydown",
  (event) => {
    const top = overlayStack[overlayStack.length - 1];
    if (!top) return;
    if (event.key === "Escape" && top.dismissible) {
      event.preventDefault();
      event.stopPropagation();
      top.close();
      return;
    }
    if (event.key !== "Tab") return;
    const items = focusables(top.el);
    if (!items.length) {
      event.preventDefault();
      top.panel.focus();
      return;
    }
    const first = items[0];
    const last = items[items.length - 1];
    if (event.shiftKey && (document.activeElement === first || document.activeElement === top.panel)) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first.focus();
    }
  },
  true
);

function createOverlay({ variant, panelClass = "", dismissible = true, onClose, label }) {
  const root = overlayRoot();
  const previousFocus = document.activeElement;
  const scrim = h("div", { class: "overlay-scrim" });
  const panel = h("div", {
    class: `overlay-panel ${variant === "drawer" ? "drawer" : "dialog"} ${panelClass}`.trim(),
    role: "dialog",
    "aria-modal": "true",
    "aria-label": label || null,
    tabIndex: -1,
  });
  const el = h("div", { class: `overlay overlay--${variant}` }, scrim, panel);
  root.appendChild(el);
  lockScroll();
  requestAnimationFrame(() => el.classList.add("is-open"));

  let closed = false;
  const entry = {
    el,
    panel,
    dismissible,
    close() {
      if (closed) return;
      closed = true;
      const idx = overlayStack.indexOf(entry);
      if (idx >= 0) overlayStack.splice(idx, 1);
      el.classList.add("is-closing");
      el.classList.remove("is-open");
      setTimeout(() => {
        el.remove();
        if (!overlayStack.length) unlockScroll();
      }, 140);
      if (previousFocus && typeof previousFocus.focus === "function") {
        try {
          previousFocus.focus({ preventScroll: true });
        } catch {
          /* focus target may be gone */
        }
      }
      onClose?.();
    },
    setDismissible(value) {
      entry.dismissible = value;
    },
  };

  scrim.addEventListener("click", () => {
    if (entry.dismissible) entry.close();
  });
  // Keep tab focus inside the panel from the first paint.
  requestAnimationFrame(() => {
    const items = focusables(panel);
    const preferred = panel.querySelector("[data-autofocus]") || items[0] || panel;
    preferred.focus({ preventScroll: true });
  });

  overlayStack.push(entry);
  return entry;
}

export function openDialog({
  title,
  subtitle = null,
  body = null,
  footer = null,
  actions = null,
  width = 480,
  dismissible = true,
  className = "",
  onClose = null,
}) {
  const overlay = createOverlay({ variant: "dialog", panelClass: className, dismissible, onClose, label: title });
  const titleId = `dlg-${Math.random().toString(36).slice(2, 8)}`;
  overlay.panel.setAttribute("aria-labelledby", titleId);

  const header = h(
    "header",
    { class: "dialog-head" },
    h(
      "div",
      { class: "dialog-heading" },
      h("h2", { class: "dialog-title", id: titleId, text: title }),
      subtitle ? h("p", { class: "dialog-subtitle", text: subtitle }) : null
    ),
    h(
      "button",
      { class: "icon-btn", type: "button", "aria-label": "关闭对话框", onClick: () => overlay.close() },
      icon("close", { size: 16 })
    )
  );

  let footerEl = null;
  if (footer || actions) {
    footerEl = h("footer", { class: "dialog-foot" });
    if (footer) footerEl.appendChild(footer);
    if (actions) {
      for (const action of actions) {
        const btn = h(
          "button",
          {
            type: "button",
            class: `btn ${action.variant === "primary" ? "btn-primary" : action.variant === "danger" ? "btn-danger" : "btn-ghost"}`,
            disabled: Boolean(action.disabled),
            onClick: async (event) => {
              if (action.onClick) await action.onClick({ close: overlay.close, button: event.currentTarget });
            },
          },
          action.label
        );
        footerEl.appendChild(btn);
      }
    }
  }

  const bodyEl = h("div", { class: "dialog-body" });
  if (body instanceof Node) bodyEl.appendChild(body);
  else if (typeof body === "string") bodyEl.appendChild(document.createTextNode(body));

  overlay.panel.style.setProperty("--dialog-width", `${width}px`);
  overlay.panel.append(header, bodyEl, footerEl || "");
  return {
    el: overlay.el,
    panel: overlay.panel,
    body: bodyEl,
    footer: footerEl,
    close: overlay.close,
    setDismissible: overlay.setDismissible,
  };
}

export function openDrawer({
  title,
  subtitle = null,
  body,
  footer = null,
  onClose = null,
  dismissible = true,
  bodyClass = "",
}) {
  const overlay = createOverlay({
    variant: "drawer",
    dismissible,
    onClose,
    label: title,
  });
  const titleId = `drawer-${Math.random().toString(36).slice(2, 8)}`;
  overlay.panel.setAttribute("aria-labelledby", titleId);

  const header = h(
    "header",
    { class: "drawer-head" },
    h(
      "div",
      { class: "drawer-heading" },
      subtitle ? h("span", { class: "drawer-eyebrow", text: subtitle }) : null,
      h("h2", { class: "drawer-title", id: titleId, text: title })
    ),
    h(
      "button",
      { class: "icon-btn", type: "button", "aria-label": "关闭编辑面板", onClick: () => overlay.close() },
      icon("close", { size: 16 })
    )
  );
  const bodyEl = h("div", { class: `drawer-body ${bodyClass}`.trim() });
  if (body instanceof Node) bodyEl.appendChild(body);
  overlay.panel.append(header, bodyEl, footer || "");
  return { el: overlay.el, panel: overlay.panel, body: bodyEl, footer, close: overlay.close };
}

/** Promise-based confirm. Optional typed confirmation gate. */
export function confirmDialog({
  title,
  message,
  confirmText = "确认",
  cancelText = "取消",
  danger = false,
  requireText = null,
  requireHint = null,
}) {
  return new Promise((resolve) => {
    let settled = false;
    const input = requireText
      ? h("input", {
          class: "input confirm-input",
          type: "text",
          autocomplete: "off",
          spellcheck: "false",
          placeholder: requireHint || requireText,
          "aria-label": `输入 ${requireText} 以确认`,
        })
      : null;
    const body = h(
      "div",
      { class: "confirm-body" },
      h("p", { class: "confirm-message", text: message }),
      requireText
        ? h(
            "label",
            { class: "confirm-gate" },
            h("span", {
              class: "confirm-gate-label",
              text: `请输入 ${requireText} 以继续`,
            }),
            input
          )
        : null
    );
    const confirmBtn = h(
      "button",
      {
        type: "button",
        class: `btn ${danger ? "btn-danger" : "btn-primary"}`,
        disabled: Boolean(requireText),
        "data-autofocus": requireText ? null : "",
      },
      confirmText
    );
    const cancelBtn = h(
      "button",
      { type: "button", class: "btn btn-ghost", "data-autofocus": requireText ? "" : null },
      cancelText
    );
    const dialog = openDialog({
      title,
      body,
      width: 440,
      footer: h("div", { class: "confirm-actions" }, cancelBtn, confirmBtn),
      onClose: () => {
        if (!settled) {
          settled = true;
          resolve(false);
        }
      },
    });
    const finish = (value) => {
      if (settled) return;
      settled = true;
      dialog.close();
      resolve(value);
    };
    cancelBtn.addEventListener("click", () => finish(false));
    confirmBtn.addEventListener("click", () => finish(true));
    if (input) {
      input.addEventListener("input", () => {
        confirmBtn.disabled = input.value.trim() !== requireText;
      });
      input.addEventListener("keydown", (event) => {
        if (event.key === "Enter" && input.value.trim() === requireText) {
          event.preventDefault();
          finish(true);
        }
      });
    }
  });
}

// ---------------------------------------------------------------------------
// clipboard / download
// ---------------------------------------------------------------------------

export async function copyText(text) {
  const value = String(text ?? "");
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(value);
      return true;
    }
  } catch {
    /* fall through to legacy path */
  }
  try {
    const area = h("textarea", { style: { position: "fixed", opacity: "0", top: "0" } });
    area.value = value;
    document.body.appendChild(area);
    area.select();
    const ok = document.execCommand("copy");
    area.remove();
    return ok;
  } catch {
    return false;
  }
}

export function downloadText(filename, text, mime = "application/json") {
  const blob = new Blob([text], { type: mime });
  const url = URL.createObjectURL(blob);
  const link = h("a", { href: url, download: filename, style: { display: "none" } });
  document.body.appendChild(link);
  link.click();
  setTimeout(() => {
    link.remove();
    URL.revokeObjectURL(url);
  }, 400);
  return true;
}

export function pickFile({ accept = ".json,application/json" } = {}) {
  return new Promise((resolve) => {
    const input = h("input", { type: "file", accept, style: { display: "none" } });
    document.body.appendChild(input);
    input.addEventListener("change", () => {
      const file = input.files?.[0];
      if (!file) {
        input.remove();
        resolve(null);
        return;
      }
      const reader = new FileReader();
      reader.onload = () => {
        input.remove();
        resolve({ name: file.name, text: String(reader.result ?? "") });
      };
      reader.onerror = () => {
        input.remove();
        resolve(null);
      };
      reader.readAsText(file);
    });
    input.click();
  });
}

/** Run an async action while showing a busy state on a button. */
export async function withBusy(button, busyLabel, action) {
  if (!button || button.dataset.busy === "1") return;
  const previous = button.innerHTML;
  button.dataset.busy = "1";
  button.disabled = true;
  button.innerHTML = "";
  button.append(h("span", { class: "spinner", "aria-hidden": "true" }), h("span", { text: busyLabel || previous }));
  try {
    return await action();
  } finally {
    button.disabled = false;
    button.dataset.busy = "";
    button.innerHTML = previous;
  }
}

/** Close an open popover/menu when clicking outside of it. */
export function onClickOutside(el, handler) {
  const listener = (event) => {
    if (!el.contains(event.target)) handler(event);
  };
  document.addEventListener("pointerdown", listener, true);
  return () => document.removeEventListener("pointerdown", listener, true);
}
