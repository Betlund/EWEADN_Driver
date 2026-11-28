/**
 * The 87-key board rendered from catalog keymap geometry (18.25u wide, 6 rows).
 * Interactive mode supports click + roving-tabindex arrow navigation.
 */

import { h } from "./dom.js";
import { icon } from "./icons.js";
import { actionInfo, isFactoryDefault, keymapData } from "./catalog.js";

const ROW_GAP = 0.1; // key units between rows
const INSET = 0.03; // key units around each keycap

export function createKeyboardBoard({ interactive = false, onKey = null } = {}) {
  const keymap = keymapData();
  if (!keymap) return null;

  const totalWidth = keymap.total_width;
  const totalHeight = keymap.rows.length + (keymap.rows.length - 1) * ROW_GAP;

  const board = h("div", {
    class: `keyboard-board${interactive ? " board--interactive" : ""}`,
    role: interactive ? "group" : "img",
    "aria-label": interactive
      ? "EWEADN X87 按键布局，使用方向键浏览，回车编辑按键"
      : "EWEADN X87 87 键布局预览",
  });

  /** @type {{el: HTMLElement, slot: number, row: number, x: number, w: number, key: object}[]} */
  const metas = [];
  let currentKeys = {};
  let selectedSlot = null;

  for (const row of keymap.rows) {
    for (const key of row.keys) {
      const fixed = (keymap.fixed_slots || []).includes(key.slot);
      const el = h(
        interactive ? "button" : "div",
        {
          class: `key${fixed ? " is-fixed" : ""}`,
          type: interactive ? "button" : null,
          dataset: { slot: String(key.slot) },
          style: {
            left: `${((key.x + INSET) / totalWidth) * 100}%`,
            width: `${((key.w - INSET * 2) / totalWidth) * 100}%`,
            top: `${((key.row * (1 + ROW_GAP) + INSET) / totalHeight) * 100}%`,
            height: `${((1 - INSET * 2) / totalHeight) * 100}%`,
          },
          tabIndex: interactive ? -1 : null,
          "aria-hidden": interactive ? null : "true",
          title: key.label || "空格",
        },
        h("span", { class: "key-label", text: key.label || "" }),
        key.sub ? h("span", { class: "key-sub", text: key.sub }) : null,
        fixed ? h("span", { class: "key-lock", "aria-hidden": "true" }, icon("lock", { size: 9 })) : null
      );

      if (interactive) {
        el.addEventListener("click", () => onKey?.(key.slot));
        el.addEventListener("keydown", (event) => {
          if (event.key === "Enter" || event.key === " ") {
            // Buttons already fire click for these keys.
            return;
          }
          const move = {
            ArrowLeft: [-1, 0],
            ArrowRight: [1, 0],
            ArrowUp: [0, -1],
            ArrowDown: [0, 1],
            Home: [-1, 0, true],
            End: [1, 0, true],
          }[event.key];
          if (!move) return;
          event.preventDefault();
          focusNeighbour(el, move[0], move[1], Boolean(move[2]));
        });
      }
      board.appendChild(el);
      metas.push({ el, slot: key.slot, row: key.row, x: key.x, w: key.w, key });
    }
  }

  if (interactive && metas.length) {
    metas[0].el.tabIndex = 0;
  }

  const rows = keymap.rows.map((row) => row.keys);

  function focusNeighbour(fromEl, dx, dy, edge) {
    const index = metas.findIndex((meta) => meta.el === fromEl);
    if (index < 0) return;
    const meta = metas[index];
    let target = null;
    if (dx !== 0) {
      const rowKeys = rows[meta.row];
      const rowMetas = rowKeys.map((key) => metas.find((m) => m.slot === key.slot)).filter(Boolean);
      const pos = rowMetas.findIndex((m) => m.slot === meta.slot);
      const next = edge ? (dx > 0 ? rowMetas[rowMetas.length - 1] : rowMetas[0]) : rowMetas[pos + dx];
      target = next || null;
    } else {
      const targetRow = rows[meta.row + dy];
      if (targetRow) {
        const center = meta.x + meta.w / 2;
        const candidates = targetRow
          .map((key) => metas.find((m) => m.slot === key.slot))
          .filter(Boolean)
          .map((m) => ({ m, center: m.x + m.w / 2 }));
        candidates.sort((a, b) => Math.abs(a.center - center) - Math.abs(b.center - center));
        target = candidates[0]?.m || null;
      }
    }
    if (!target) return;
    metas.forEach((m) => {
      m.el.tabIndex = m === target ? 0 : -1;
    });
    target.el.focus();
  }

  function applyState() {
    let tabbableAssigned = false;
    for (const meta of metas) {
      const action = currentKeys[meta.slot];
      const custom = Boolean(action) && !isFactoryDefault(meta.key, action);
      meta.el.classList.toggle("is-custom", custom);
      meta.el.classList.toggle("is-selected", selectedSlot === meta.slot);
      if (interactive) {
        const info = custom ? actionInfo(action, meta.key) : null;
        meta.el.setAttribute(
          "aria-label",
          `${meta.key.label || "空格"}${custom ? `，已映射为 ${info.label}` : "，出厂默认"}${
            (keymap.fixed_slots || []).includes(meta.slot) ? "，固定按键" : ""
          }`
        );
        meta.el.title = custom ? `${meta.key.label} → ${info.label}` : meta.key.label || "空格";
        const shouldTabbable = selectedSlot != null ? selectedSlot === meta.slot : !tabbableAssigned;
        meta.el.tabIndex = shouldTabbable ? 0 : -1;
        if (shouldTabbable) tabbableAssigned = true;
      }
    }
    board.setAttribute(
      "aria-label",
      interactive
        ? "EWEADN X87 按键布局，使用方向键浏览，回车编辑按键"
        : `EWEADN X87 87 键布局，${Object.keys(currentKeys).length} 个按键已自定义`
    );
  }

  /** Keys are a sparse map: slot (number|string) → action. */
  function setKeys(keys, selected = null) {
    currentKeys = keys || {};
    selectedSlot = selected;
    applyState();
  }

  function focusSlot(slot) {
    const meta = metas.find((m) => m.slot === Number(slot));
    if (!meta) return;
    metas.forEach((m) => {
      m.el.tabIndex = m === meta ? 0 : -1;
    });
    meta.el.focus({ preventScroll: true });
  }

  function setDisabled(disabled) {
    board.classList.toggle("board--disabled", Boolean(disabled));
    if (interactive) {
      board.querySelectorAll(".key").forEach((el) => {
        el.disabled = Boolean(disabled);
      });
    }
  }

  return { el: board, setKeys, focusSlot, setDisabled };
}
