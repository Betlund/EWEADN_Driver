/**
 * Reusable UI controls built with plain DOM. Every control returns
 * `{ el, set(value) }` so pages can patch state without rebuilding.
 */

import { h } from "./dom.js";
import { icon } from "./icons.js";
import { clamp } from "./format.js";

function keydownArrows(container, selector, onStep) {
  container.addEventListener("keydown", (event) => {
    if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) return;
    const items = [...container.querySelectorAll(selector)];
    if (!items.length) return;
    const current = items.indexOf(document.activeElement);
    event.preventDefault();
    if (event.key === "Home") onStep(items[0]);
    else if (event.key === "End") onStep(items[items.length - 1]);
    else {
      const dir = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : -1;
      const next = items[clamp((current < 0 ? 0 : current) + dir, 0, items.length - 1)];
      if (next) onStep(next);
    }
  });
}

/**
 * Segmented control. options: [{ value, label, icon? }].
 */
export function segmented({ options, value, onChange, ariaLabel = "选项", wide = false, disabled = false }) {
  let current = value;
  const buttons = options.map((option) =>
    h(
      "button",
      {
        type: "button",
        role: "radio",
        "aria-checked": String(option.value === current),
        disabled: Boolean(disabled || option.disabled),
        onClick: () => select(option.value),
      },
      option.icon ? icon(option.icon, { size: 14 }) : null,
      option.label
    )
  );
  const el = h(
    "div",
    { class: `segmented${wide ? " segmented--wide" : ""}`, role: "radiogroup", "aria-label": ariaLabel },
    buttons
  );
  function select(next) {
    if (next === current) return;
    current = next;
    buttons.forEach((btn, i) => btn.setAttribute("aria-checked", String(options[i].value === current)));
    onChange?.(current);
  }
  keydownArrows(el, "button:not([disabled])", (btn) => btn.click());
  return {
    el,
    get value() {
      return current;
    },
    set(next) {
      current = next;
      buttons.forEach((btn, i) => btn.setAttribute("aria-checked", String(options[i].value === current)));
    },
    setDisabled(next) {
      buttons.forEach((btn, i) => {
        btn.disabled = Boolean(next || options[i].disabled);
      });
    },
  };
}

/** 5-segment level picker (brightness / speed / debounce). */
export function levelPicker({ value, min = 1, max = 5, onChange, label = "等级", disabled = false }) {
  let current = clamp(Number(value) || min, min, max);
  const buttons = [];
  for (let i = min; i <= max; i += 1) {
    buttons.push(
      h(
        "button",
        {
          type: "button",
          role: "radio",
          "aria-checked": String(i === current),
          "aria-label": `${label} ${i} 档`,
          title: `${i} 档`,
          disabled,
          onClick: () => select(i),
        },
        h("i"),
        h("i"),
        h("i"),
        h("i"),
        h("i")
      )
    );
  }
  const el = h(
    "div",
    { class: "levels", role: "radiogroup", "aria-label": label, dataset: { value: String(current) } },
    buttons
  );
  function select(next) {
    if (next === current) return;
    current = next;
    el.dataset.value = String(current);
    buttons.forEach((btn, i) => btn.setAttribute("aria-checked", String(min + i === current)));
    onChange?.(current);
  }
  keydownArrows(el, "button:not([disabled])", (btn) => btn.click());
  return {
    el,
    get value() {
      return current;
    },
    set(next) {
      current = clamp(Number(next) || min, min, max);
      el.dataset.value = String(current);
      buttons.forEach((btn, i) => btn.setAttribute("aria-checked", String(min + i === current)));
    },
    setDisabled(next) {
      buttons.forEach((btn) => {
        btn.disabled = Boolean(next);
      });
    },
  };
}

/** Accessible switch button. */
export function toggleSwitch({ checked, onChange, label = "开关", disabled = false }) {
  let current = Boolean(checked);
  const el = h("button", {
    type: "button",
    class: "switch",
    role: "switch",
    "aria-checked": String(current),
    "aria-label": label,
    disabled,
    onClick: () => {
      current = !current;
      el.setAttribute("aria-checked", String(current));
      onChange?.(current);
    },
  });
  return {
    el,
    get value() {
      return current;
    },
    set(next) {
      current = Boolean(next);
      el.setAttribute("aria-checked", String(current));
    },
    setDisabled(next) {
      el.disabled = Boolean(next);
    },
  };
}

/**
 * Tabs. items: [{ id, label, count? }]
 */
export function tabs({ items, active, onChange, ariaLabel = "分类" }) {
  let current = active;
  const buttons = items.map((item) =>
    h(
      "button",
      {
        type: "button",
        class: "tab",
        role: "tab",
        id: `tab-${item.id}`,
        "aria-selected": String(item.id === current),
        tabIndex: item.id === current ? 0 : -1,
        onClick: () => select(item.id),
      },
      item.label,
      item.count !== undefined ? h("span", { class: "tab-count", text: String(item.count) }) : null
    )
  );
  const el = h("div", { class: "tabs", role: "tablist", "aria-label": ariaLabel }, buttons);
  function select(id) {
    if (id === current) return;
    current = id;
    update();
    onChange?.(current);
  }
  function update() {
    buttons.forEach((btn, i) => {
      const isActive = items[i].id === current;
      btn.setAttribute("aria-selected", String(isActive));
      btn.tabIndex = isActive ? 0 : -1;
    });
  }
  el.addEventListener("keydown", (event) => {
    if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    const idx = items.findIndex((item) => item.id === current);
    let next = idx;
    if (event.key === "Home") next = 0;
    else if (event.key === "End") next = items.length - 1;
    else next = clamp(idx + (event.key === "ArrowRight" ? 1 : -1), 0, items.length - 1);
    select(items[next].id);
    buttons[next].focus();
  });
  return {
    el,
    get value() {
      return current;
    },
    set(id) {
      current = id;
      update();
    },
  };
}

export function field(label, control, hint = null) {
  return h(
    "label",
    { class: "field" },
    h("span", { class: "field-label", text: label }),
    control,
    hint ? h("span", { class: "field-hint", text: hint }) : null
  );
}

export function batteryBar(level, tone = "ok") {
  const percent = clamp(Number(level) || 0, 0, 100);
  const fill = h("div", {
    class: `battery-fill${tone === "low" ? " is-low" : tone === "critical" ? " is-critical" : ""}`,
    style: { width: `${percent}%` },
  });
  return h(
    "div",
    { class: "battery", role: "img", "aria-label": `电量 ${percent}%` },
    h("div", { class: "battery-track" }, fill),
    h("span", { class: "hero-battery-value", text: `${Math.round(percent)}%` })
  );
}

export function metricTile({ iconName, label, value, unit, sub, onClick }) {
  const tag = onClick ? "button" : "div";
  return h(
    tag,
    { class: "metric", type: onClick ? "button" : null, onClick: onClick || null },
    h(
      "div",
      { class: "metric-top" },
      h("span", { class: "metric-label", text: label }),
      h("span", { class: "metric-icon" }, icon(iconName, { size: 15 }))
    ),
    h(
      "div",
      { class: "metric-value" },
      value,
      unit ? h("span", { class: "metric-unit", text: unit }) : null
    ),
    sub ? h("div", { class: "metric-sub", text: sub }) : null
  );
}

export function emptyState({ iconName = "info", title, text, actions = [] }) {
  return h(
    "div",
    { class: "empty-state" },
    h("span", { class: "empty-icon" }, icon(iconName, { size: 22 })),
    h("div", { class: "empty-title", text: title }),
    text ? h("p", { class: "empty-text", text }) : null,
    actions.length
      ? h(
          "div",
          { class: "empty-actions" },
          actions.map((action) =>
            h(
              "button",
              {
                type: "button",
                class: `btn ${action.variant === "primary" ? "btn-primary" : "btn-secondary"}`,
                onClick: action.onClick,
              },
              action.icon ? icon(action.icon, { size: 14 }) : null,
              action.label
            )
          )
        )
      : null
  );
}

export function profileAvatar(name, color, className = "") {
  const initial = (name || "?").trim().charAt(0).toUpperCase() || "?";
  return h("span", {
    class: `profile-avatar ${className}`.trim(),
    style: { "--avatar-color": color || "#7C8CFF" },
    text: initial,
    "aria-hidden": "true",
  });
}

export function profileDot(color) {
  return h("span", {
    class: "profile-dot",
    style: { background: color || "#7C8CFF" },
    "aria-hidden": "true",
  });
}

/** Animated mode preview: seven tiny keycaps driven by CSS classes. */
export function modePreview(previewId, colorA, colorB) {
  const stage = h("div", {
    class: `mode-stage pv-${previewId || "solid"}`,
    style: {
      "--pv-color": colorA || "#7c8cff",
      "--pv-color-2": colorB || "#3ddacc",
    },
    "aria-hidden": "true",
  });
  for (let i = 0; i < 7; i += 1) {
    const key = h("span", { class: "pv-key" });
    if (previewId === "spectrum") key.style.setProperty("--i", String(i));
    stage.appendChild(key);
  }
  return stage;
}

export function keyChip(label) {
  return h("span", { class: "override-key", text: label });
}

export function statusBadge(on, onText = "已启用", offText = "未启用") {
  return h("span", {
    class: `badge-dot ${on ? "badge-dot--on" : "badge-dot--off"}`,
    text: on ? onText : offText,
  });
}

export function infoRow(label, value, iconName = null) {
  return h(
    "div",
    { class: "info-row" },
    h(
      "span",
      { class: "info-label" },
      iconName ? icon(iconName, { size: 14 }) : null,
      label
    ),
    value instanceof Node ? h("span", { class: "info-value" }, value) : h("span", { class: "info-value", text: value })
  );
}

export function sectionHeading(title, sub = null, action = null) {
  return h(
    "div",
    { class: "section-head" },
    h("div", {}, h("div", { class: "section-title", text: title }), sub ? h("div", { class: "card-sub", text: sub }) : null),
    action
  );
}

export function toastButton(button, successMessage, fn) {
  button.addEventListener("click", async () => {
    try {
      await fn();
      if (successMessage) import("./dom.js").then(({ toast }) => toast("success", successMessage));
    } catch (err) {
      import("./dom.js").then(({ toast }) => toast("error", typeof err === "string" ? err : err.message));
    }
  });
  return button;
}
