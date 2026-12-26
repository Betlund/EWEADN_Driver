/**
 * 按键映射 — interactive 87-key board + right-hand editor drawer with
 * category tabs, search and 350 ms autosave through profile_update.
 */

import { api } from "../api.js";
import { selectedProfile, setDirty, store } from "../state.js";
import { confirmDialog, h, isOverlayOpen, openDrawer, toast } from "../dom.js";
import { icon } from "../icons.js";
import { createKeyboardBoard } from "../board.js";
import { tabs } from "../components.js";
import {
  actionInfo,
  actionKey,
  actionsData,
  allKeys,
  isFactoryDefault,
  isFixedSlot,
  keyBySlot,
  slotLabel,
} from "../catalog.js";
import { debounce, errorText } from "../format.js";

const CATEGORIES = [
  { id: "default", label: "默认" },
  { id: "disabled", label: "禁用" },
  { id: "keyboard", label: "键盘" },
  { id: "consumer", label: "多媒体" },
  { id: "mouse", label: "鼠标" },
  { id: "func", label: "功能" },
  { id: "socd", label: "SOCD" },
];

const TYPE_TO_CATEGORY = { keyboard: "keyboard", consumer: "consumer", mouse: "mouse", func: "func", socd: "socd" };
const DISABLED_USAGE = 0x6b;

export function createKeymapPage() {
  let root = null;
  let alive = false;
  let sig = null;
  let board = null;
  let profile = null;
  let keys = {};
  let saveState = "saved";
  let pendingRebuild = false;
  let drawer = null;
  let drawerSlot = null;
  let saveStatusEl = null;
  let boardStatusEl = null;
  let overridesEl = null;
  let statsChip = null;
  let saveTimer = null;

  const saveNow = async () => {
    if (!profile) return;
    saveState = "saving";
    renderSaveStatus();
    try {
      await api.profileUpdate({ id: profile.id, keys });
      setDirty(true, profile.id);
      saveState = "saved";
    } catch (err) {
      saveState = "error";
      toast("error", errorText(err));
    }
    renderSaveStatus();
  };

  function scheduleSave() {
    saveState = "dirty";
    renderSaveStatus();
    if (!saveTimer) saveTimer = debounce(saveNow, 350);
    saveTimer();
  }

  function renderSaveStatus() {
    const stateText = {
      saved: "已自动保存",
      dirty: "有未保存的修改",
      saving: "正在自动保存…",
      error: "保存失败",
    }[saveState];
    for (const el of [saveStatusEl, boardStatusEl]) {
      if (!el) continue;
      el.classList.remove("is-dirty", "is-error");
      if (saveState === "dirty" || saveState === "saving") el.classList.add("is-dirty");
      if (saveState === "error") el.classList.add("is-error");
      const dot = el.querySelector(".dot");
      if (dot) dot.className = "dot";
      const label = el.querySelector("[data-save-label]");
      if (label) label.textContent = stateText;
    }
  }

  function countOverrides() {
    return Object.keys(keys).filter((slot) => {
      const key = keyBySlot(Number(slot));
      return key && !isFactoryDefault(key, keys[slot]);
    }).length;
  }

  function onKey(slot) {
    if (!profile) {
      toast("warning", "守护进程未运行，暂时无法编辑按键");
      return;
    }
    if (isFixedSlot(slot)) {
      toast("info", "Fn 键为固定功能键，无法重新映射");
      return;
    }
    openEditor(slot);
  }

  function buildPage() {
    if (!alive) return;
    if (!store.snapshot?.daemon?.running) {
      renderDaemonDown();
      return;
    }
    if (!profile) {
      renderLoading();
      return;
    }
    board = createKeyboardBoard({ interactive: true, onKey });
    board.setKeys(keys);

    saveStatusEl = h("span", { class: "save-status" }, h("span", { class: "dot" }), h("span", { "data-save-label": "" }));
    boardStatusEl = h("span", { class: "save-status" }, h("span", { class: "dot" }), h("span", { "data-save-label": "" }));
    statsChip = h("span", { class: "chip chip--outline" });
    overridesEl = h("div", { class: "override-list" });
    renderSaveStatus();

    const toolbar = h(
      "div",
      { class: "profiles-toolbar" },
      h(
        "div",
        { class: "page-toolbar-text" },
        h("div", { class: "page-toolbar-title" }, `正在编辑 · ${profile.name}`),
        h("div", {
          class: "page-toolbar-sub",
          text: "点击按键打开编辑器，修改只保存到方案；确认后点右上角「应用到键盘」写入设备。",
        })
      ),
      h(
        "div",
        { class: "page-toolbar-actions" },
        statsChip,
        h(
          "button",
          { class: "btn btn-ghost", type: "button", onClick: resetAllKeys },
          icon("restore", { size: 15 }),
          "全部恢复默认"
        )
      )
    );

    const boardCard = h(
      "section",
      { class: "card keymap-board-card" },
      h(
        "div",
        { class: "card-head" },
        h(
          "div",
          {},
          h("div", { class: "card-title", text: "物理布局" }),
          h("div", { class: "card-sub", text: "TKL 87 键 · 18.25u 标准配列，点击任意按键开始编辑" })
        ),
        boardStatusEl
      ),
      h(
        "div",
        { class: "keymap-legend-row" },
        h(
          "div",
          { class: "board-legend" },
          h("span", { class: "board-legend-item" }, h("span", { class: "legend-key" }), "默认按键"),
          h("span", { class: "board-legend-item" }, h("span", { class: "legend-key is-custom" }), "已自定义"),
          h("span", { class: "board-legend-item" }, h("span", { class: "legend-key is-fixed" }), "固定按键")
        )
      ),
      h("div", { class: "keymap-board-wrap" }, h("div", { class: "board-stage" }, board.el))
    );

    const overridesCard = h(
      "section",
      { class: "card card--pad" },
      h(
        "div",
        { class: "active-profile-head" },
        h(
          "div",
          {},
          h("div", { class: "card-title", text: "自定义按键" }),
          h("div", { class: "card-sub", text: "点击任意条目继续编辑" })
        ),
        h("span", { class: "chip chip--outline", id: "override-count" })
      ),
      overridesEl
    );

    const tipsCard = h(
      "section",
      { class: "card card--pad" },
      h("div", { class: "card-title", text: "编辑说明" }),
      h(
        "div",
        { class: "tips-list" },
        tip("keyboard", "点击按键即可把任意键位改为其他按键、多媒体、鼠标动作或 SOCD 模式。"),
        tip("save", "修改会以 350 ms 防抖自动保存到当前方案，无需手动提交。"),
        tip("lock", "Fn 键由固件固定处理，无法重新映射，会在布局中标记为锁定。"),
        tip("send", "自动保存只写入方案；要让键盘生效，请点击右上角「应用到键盘」。")
      )
    );

    root.replaceChildren(
      h("div", { class: "page" }, toolbar, boardCard, h("div", { class: "keymap-lower" }, overridesCard, tipsCard))
    );
    updateChrome();
  }

  function tip(iconName, text) {
    return h(
      "div",
      { class: "tip" },
      h("span", { class: "tip-icon" }, icon(iconName, { size: 13 })),
      h("span", { text })
    );
  }

  function updateChrome() {
    if (!alive) return;
    const count = countOverrides();
    if (statsChip) statsChip.textContent = `${count} / 87 键自定义`;
    if (board) board.setKeys(keys, drawerSlot);
    const countChip = root?.querySelector("#override-count");
    if (countChip) countChip.textContent = `${count} 处`;
    renderOverrides();
  }

  function renderOverrides() {
    if (!overridesEl) return;
    const entries = Object.entries(keys)
      .map(([slot, action]) => ({ slot: Number(slot), action, key: keyBySlot(Number(slot)) }))
      .filter((entry) => entry.key && !isFactoryDefault(entry.key, entry.action))
      .sort((a, b) => a.slot - b.slot);

    overridesEl.replaceChildren();
    if (!entries.length) {
      overridesEl.appendChild(
        h(
          "div",
          { class: "empty-state", style: { padding: "20px 0 12px" } },
          h("span", { class: "empty-icon" }, icon("keyboard", { size: 20 })),
          h("div", { class: "empty-title", text: "全部按键为出厂默认" }),
          h("p", { class: "empty-text", text: "点击上方键盘布局中的任意按键，开始自定义映射。" })
        )
      );
      return;
    }
    for (const entry of entries) {
      const info = actionInfo(entry.action, entry.key);
      overridesEl.appendChild(
        h(
          "button",
          {
            class: "override-item",
            type: "button",
            onClick: () => {
              removeDrawer();
              setTimeout(() => onKey(entry.slot), 160);
            },
          },
          h("span", { class: "override-key", text: entry.key.label || "Space" }),
          h("span", { class: "override-arrow" }, icon("arrow-right", { size: 13 })),
          h(
            "span",
            { class: "override-action" },
            h("span", { class: "override-action-label", text: info.label }),
            h("span", { class: "override-action-type", text: `${info.typeLabel} · ${info.code}` })
          ),
          icon("chevron-right", { size: 13 })
        )
      );
    }
  }

  async function resetAllKeys() {
    const ok = await confirmDialog({
      title: "恢复全部默认按键",
      message: "将清除当前方案中所有自定义按键映射，恢复为出厂默认布局。此操作会自动保存到方案。",
      confirmText: "恢复全部默认",
      danger: true,
    });
    if (!ok) return;
    keys = {};
    saveTimer?.cancel();
    updateChrome();
    await saveNow();
    toast("success", "已恢复全部默认按键");
  }

  function infoFallbackDesc(action) {
    try {
      return actionInfo(action).desc;
    } catch {
      return "";
    }
  }

  function actionTabFor(action) {
    if (!action) return "default";
    if (action.type === "keyboard" && Number(action.usage) === DISABLED_USAGE) return "disabled";
    return TYPE_TO_CATEGORY[action.type] || "keyboard";
  }

  function openEditor(slot) {
    const key = keyBySlot(slot);
    if (!key) return;
    drawerSlot = slot;
    const current = h("div", { class: "key-editor-current" });
    const tabHost = h("div");
    const searchHost = h("div", { class: "action-search" });
    const listHost = h("div", { class: "key-editor-list" });
    const restoreBtn = h("button", { class: "btn btn-secondary btn-sm", type: "button" }, icon("restore", { size: 13 }), "恢复本键");
    const resetAllBtn = h("button", { class: "btn btn-ghost btn-sm", type: "button" }, "全部恢复默认");
    const closeBtn = h("button", { class: "btn btn-primary btn-sm", type: "button" }, "完成");

    const searchInput = h("input", {
      class: "input",
      type: "search",
      placeholder: "搜索动作名称或描述",
      "aria-label": "搜索动作",
    });
    searchHost.append(icon("search", { size: 15 }), searchInput);

    let activeTab = actionTabFor(keys[slot]);
    let query = "";

    const tabControl = tabs({
      items: CATEGORIES.map((category) => ({ id: category.id, label: category.label })),
      active: activeTab,
      onChange: (id) => {
        activeTab = id;
        query = "";
        searchInput.value = "";
        listHost.scrollTop = 0;
        renderTab();
      },
      ariaLabel: "动作分类",
    });
    tabHost.appendChild(tabControl.el);

    const body = h(
      "div",
      { class: "key-editor" },
      current,
      h(
        "div",
        { class: "key-editor-slot" },
        h("span", { text: `Slot ${slot}` }),
        h("span", { class: "dot-sep", text: "·" }),
        h("span", { text: key.usage ? `HID 0x${Number(key.usage).toString(16).toUpperCase().padStart(2, "0")}` : key.label }),
        h("span", { class: "dot-sep", text: "·" }),
        h("span", { text: `出厂：${key.label || "空格"}` })
      ),
      tabHost,
      searchHost,
      listHost
    );

    const footer = h(
      "footer",
      { class: "drawer-foot" },
      resetAllBtn,
      h("div", { class: "drawer-foot-actions" }, restoreBtn, closeBtn)
    );

    drawer = openDrawer({
      title: key.label || "空格键",
      subtitle: `编辑按键 · ${slot}`,
      body,
      footer,
      bodyClass: "drawer-body--editor",
      onClose: () => {
        drawer = null;
        drawerSlot = null;
        saveTimer?.flush();
        updateChrome();
        if (pendingRebuild) {
          pendingRebuild = false;
          profile = null;
          load();
        }
      },
    });

    function currentAction() {
      return keys[slot] || null;
    }

    function renderCurrent() {
      const action = currentAction();
      const info = actionInfo(action, key);
      current.replaceChildren(
        h("span", { class: "key-editor-icon" }, icon(action ? "keyboard" : "restore", { size: 17 })),
        h(
          "div",
          { class: "key-editor-current-text" },
          h("span", { class: "key-editor-current-label", text: info.label }),
          h("span", { class: "key-editor-current-desc", text: info.desc })
        ),
        h("span", { class: "chip chip--outline", text: info.typeLabel })
      );
      restoreBtn.disabled = !action || isFactoryDefault(key, action);
    }

    function effectivePeerOf(targetSlot) {
      const target = Number(targetSlot);
      const entry = keys[target];
      if (entry?.type !== "socd") return null;
      if (entry.peer != null) {
        const p = Number(entry.peer);
        if (p !== target && keys[p]?.type === "socd" && (keys[p].peer == null || Number(keys[p].peer) === target)) {
          return p;
        }
        return null;
      }
      const unpairedSameMode = Object.entries(keys)
        .filter(([, a]) => a?.type === "socd" && a.peer == null && a.mode === entry.mode)
        .map(([s]) => Number(s));
      if (unpairedSameMode.length === 2) {
        return unpairedSameMode.find((s) => s !== target) ?? null;
      }
      return null;
    }

    function cleanupPeer(targetSlot) {
      const peer = effectivePeerOf(targetSlot);
      if (peer != null && keys[peer]?.type === "socd") {
        keys[peer] = { type: "socd", mode: keys[peer].mode };
      }
    }

    function linkSocdPair(slotA, slotB, modeVal, firstSlot = slotA) {
      const a = Number(slotA);
      const b = Number(slotB);
      const first = Number(firstSlot) === b ? b : a;
      if (effectivePeerOf(a) !== b) cleanupPeer(a);
      if (effectivePeerOf(b) !== a) cleanupPeer(b);
      keys[a] = { type: "socd", mode: modeVal, peer: b, first };
      keys[b] = { type: "socd", mode: modeVal, peer: a, first };
    }

    function setAction(action) {
      if (action?.type === "socd") {
        const currentPeer = effectivePeerOf(slot);
        if (currentPeer != null) {
          const first = keys[slot]?.first ?? slot;
          linkSocdPair(slot, currentPeer, action.mode, first);
        } else {
          const waiting = Object.keys(keys)
            .map(Number)
            .find((s) => s !== Number(slot) && keys[s]?.type === "socd" && effectivePeerOf(s) == null);
          if (waiting != null) {
            linkSocdPair(waiting, slot, action.mode, waiting);
          } else {
            keys[slot] = { type: "socd", mode: action.mode };
          }
        }
      } else {
        cleanupPeer(slot);
        if (!action) delete keys[slot];
        else keys[slot] = action;
      }
      renderCurrent();
      updateChrome();
      scheduleSave();
      renderTab();
    }

    function row(action, item, selected) {
      const info = actionInfo(action, key);
      return h(
        "button",
        {
          class: `action-row${selected ? " is-current" : ""}`,
          type: "button",
          "aria-selected": String(Boolean(selected)),
          onClick: () => setAction(action),
        },
        h(
          "span",
          { class: "action-row-main" },
          h("span", { class: "action-row-label", text: item.label }),
          h("span", { class: "action-row-desc", text: item.desc || info.desc })
        ),
        selected ? icon("check", { size: 14, cls: "action-row-check" }) : h("span", { class: "action-row-code", text: info.code })
      );
    }

    function groupedList(items, groupMap, makeAction, codeOf) {
      const groups = Object.entries(groupMap || {});
      const term = query.trim().toLowerCase();
      const filtered = items.filter((item) =>
        !term ? true : `${item.label} ${item.desc || ""}`.toLowerCase().includes(term)
      );
      if (!filtered.length) {
        listHost.append(h("div", { class: "action-empty", text: "没有匹配的动作" }));
        return;
      }
      const currentActionKey = keys[slot] ? actionKey(keys[slot]) : null;
      for (const [groupId, groupLabel] of groups) {
        const groupItems = filtered.filter((item) => item.group === groupId);
        if (!groupItems.length) continue;
        listHost.append(h("div", { class: "action-group-label", text: groupLabel }));
        for (const item of groupItems) {
          const action = makeAction(item);
          const itemKey = actionKey(action);
          listHost.append(row(action, { label: item.label, desc: item.desc || infoFallbackDesc(action) }, currentActionKey === itemKey));
        }
      }
      // Items without a known group (defensive).
      const ungrouped = filtered.filter((item) => !groupMap || !(item.group in groupMap));
      if (ungrouped.length) {
        for (const item of ungrouped) {
          listHost.append(row(makeAction(item), { label: item.label, desc: item.desc }, currentActionKey === actionKey(makeAction(item))));
        }
      }
    }

    function renderTab() {
      listHost.replaceChildren();
      const actions = actionsData();
      const isDefault = activeTab === "default";
      searchHost.classList.toggle("hidden", isDefault || activeTab === "disabled");
      if (isDefault) {
        const factoryLabel = `出厂默认 · ${key.label || "空格"}`;
        listHost.append(
          h("div", { class: "action-group-label", text: "恢复原始功能" }),
          h(
            "button",
            {
              class: `action-row${!keys[slot] ? " is-current" : ""}`,
              type: "button",
              "aria-selected": String(!keys[slot]),
              onClick: () => setAction(null),
            },
            h(
              "span",
              { class: "action-row-main" },
              h("span", { class: "action-row-label", text: factoryLabel }),
              h("span", { class: "action-row-desc", text: "删除自定义映射，恢复键盘原始功能" })
            ),
            !keys[slot] ? icon("check", { size: 14, cls: "action-row-check" }) : null
          )
        );
        return;
      }
      if (activeTab === "disabled") {
        const disabledAction = { type: "keyboard", usage: DISABLED_USAGE };
        const selected =
          keys[slot]?.type === "keyboard" && Number(keys[slot].usage) === DISABLED_USAGE;
        listHost.append(
          h("div", { class: "action-group-label", text: "禁用按键" }),
          row(
            disabledAction,
            {
              label: "禁用此键",
              desc: "屏蔽该按键：按下不输出任何按键（由 Linux 输入层拦截；需 input 组权限）",
            },
            selected
          )
        );
        return;
      }
      if (!actions) return;
      if (activeTab === "keyboard") {
        groupedList(
          actions.keyboard.filter((item) => Number(item.usage) !== DISABLED_USAGE),
          actions.keyboard_groups,
          (item) => ({ type: "keyboard", usage: item.usage }),
          (item) => `HID 0x${item.usage.toString(16).toUpperCase().padStart(2, "0")}`
        );
      } else if (activeTab === "consumer") {
        groupedList(actions.consumer, null, (item) => ({ type: "consumer", value: item.value }), (item) =>
          `0x${item.value.toString(16).toUpperCase().padStart(3, "0")}`
        );
      } else if (activeTab === "mouse") {
        groupedList(actions.mouse, null, (item) => ({ type: "mouse", param1: item.param1, param2: item.param2 }), (item) =>
          `M ${item.param1}/${item.param2}`
        );
      } else if (activeTab === "func") {
        groupedList(
          actions.func,
          actions.func_groups,
          (item) => ({ type: "func", value: item.value }),
          (item) => `FN ${item.value}`
        );
      } else if (activeTab === "socd") {
        const peer = effectivePeerOf(slot);
        const firstSlot = Number(keys[slot]?.first ?? (peer != null ? Math.min(Number(slot), peer) : slot));
        const secondSlot = peer != null ? (firstSlot === Number(slot) ? peer : Number(slot)) : null;
        const pairState =
          peer != null
            ? `已与「${slotLabel(peer)}」配对（第 1 键：${slotLabel(firstSlot)} · 第 2 键：${slotLabel(secondSlot)}），支持多组独立配对`
            : "尚未配对：请再到相反方向的另一个按键上设置 SOCD（例如 A 和 D），或在下方直接指定配对键";

        const dev = store.snapshot?.device;
        const fw = dev?.state === "ready" ? dev?.info?.firmware_version : null;
        if (fw) {
          const [maj, min] = String(fw).split(".").map(Number);
          if (Number.isFinite(maj) && Number.isFinite(min) && maj * 100 + min < 123) {
            listHost.append(
              h("div", { class: "panel-note", style: { marginBottom: "8px" } }, icon("alert-triangle", { size: 12 }), `经典 X87 需固件 v1.23 及以上才支持硬件 SOCD（当前固件 v${fw}）`)
            );
          }
        }

        const peerSelect = h(
          "select",
          {
            class: "input",
            "aria-label": "SOCD 配对按键",
            style: { flex: "1", minWidth: "0" },
            onChange: () => {
              const nextPeer = peerSelect.value === "" ? null : Number(peerSelect.value);
              const modeVal = keys[slot]?.type === "socd" ? keys[slot].mode : 3;
              if (nextPeer == null) {
                cleanupPeer(slot);
                if (keys[slot]?.type === "socd") keys[slot] = { type: "socd", mode: modeVal };
              } else {
                linkSocdPair(slot, nextPeer, modeVal, slot);
              }
              renderCurrent();
              updateChrome();
              scheduleSave();
              renderTab();
            },
          },
          h("option", { value: "", text: "配对键：等待选择另一键…" }),
          ...allKeys()
            .filter((k) => Number(k.slot) !== Number(slot) && !isFixedSlot(k.slot))
            .map((k) => h("option", { value: String(k.slot), selected: Number(k.slot) === peer, text: `配对：${k.label || "Space"} (Slot ${k.slot})` }))
        );
        const swapBtn =
          peer != null
            ? h(
                "button",
                {
                  class: "btn btn-secondary btn-sm",
                  type: "button",
                  onClick: () => {
                    const nextFirst = firstSlot === Number(slot) ? peer : Number(slot);
                    linkSocdPair(slot, peer, keys[slot].mode, nextFirst);
                    renderCurrent();
                    updateChrome();
                    scheduleSave();
                    renderTab();
                  },
                },
                "互换 1/2 键"
              )
            : null;

        listHost.append(
          h(
            "div",
            { class: "action-group-label" },
            h("span", { text: "SOCD（同键冲突消除）" }),
            h("span", { class: "action-row-desc", text: pairState })
          ),
          h("div", { class: "row", style: { gap: "8px", marginBottom: "8px", alignItems: "center" } }, peerSelect, swapBtn)
        );
        groupedList(
          actions.socd,
          null,
          (item) => ({ type: "socd", mode: item.value }),
          (item) => `SOCD ${item.value}`
        );
      }
    }

    searchInput.addEventListener("input", () => {
      query = searchInput.value;
      listHost.scrollTop = 0;
      renderTab();
    });
    searchHost.classList.toggle("hidden", activeTab === "default");

    restoreBtn.addEventListener("click", () => setAction(null));
    resetAllBtn.addEventListener("click", async () => {
      drawer?.close();
      await resetAllKeys();
    });
    closeBtn.addEventListener("click", () => drawer?.close());

    renderCurrent();
    renderTab();
    // Reset tab badges (counts in parentheses are intentionally omitted).
  }

  function removeDrawer() {
    if (!drawer) return;
    const close = drawer.close;
    drawer = null;
    close();
  }

  function renderLoading() {
    const skeleton = h(
      "div",
      { class: "page" },
      h("div", { class: "skeleton", style: { height: "24px", width: "260px" } }),
      h("div", { class: "card card--pad" }, h("div", { class: "skeleton", style: { height: "320px" } }))
    );
    root.replaceChildren(skeleton);
  }

  function renderDaemonDown() {
    root.replaceChildren(
      h(
        "div",
        { class: "page" },
        h(
          "div",
          { class: "card" },
          h(
            "div",
            { class: "empty-state" },
            h("span", { class: "empty-icon" }, icon("server", { size: 22 })),
            h("div", { class: "empty-title", text: "守护进程未运行" }),
            h("p", { class: "empty-text", text: "按键映射保存在守护进程的配置中。启动服务后即可编辑并同步到键盘。" })
          )
        )
      )
    );
  }

  async function load() {
    const active = selectedProfile();
    if (!active) {
      renderDaemonDown();
      return;
    }
    try {
      const loaded = await api.profileGet(active.id);
      if (!alive) return;
      profile = loaded;
      keys = JSON.parse(JSON.stringify(loaded.keys || {}));
      buildPage();
    } catch (err) {
      if (!alive) return;
      root.replaceChildren(
        h(
          "div",
          { class: "page" },
          h(
            "div",
            { class: "card" },
            h(
              "div",
              { class: "empty-state" },
              h("span", { class: "empty-icon" }, icon("alert-triangle", { size: 22 })),
              h("div", { class: "empty-title", text: "无法读取方案" }),
              h("p", { class: "empty-text", text: errorText(err) }),
              h(
                "button",
                { class: "btn btn-secondary btn-sm", type: "button", onClick: () => load() },
                icon("refresh", { size: 14 }),
                "重试"
              )
            )
          )
        )
      );
    }
  }

  function pageSignature(snapshot) {
    return JSON.stringify([
      snapshot.daemon?.running,
      snapshot.active_profile_id,
      store.selectedProfileId,
      snapshot.device?.state,
    ]);
  }

  return {
    mount(container) {
      root = container;
      alive = true;
      sig = pageSignature(store.snapshot);
      renderLoading();
      load();
    },
    update(snapshot) {
      if (!alive || !root) return;
      const next = pageSignature(snapshot);
      if (next === sig) return;
      sig = next;
      if (isOverlayOpen()) {
        pendingRebuild = true;
        return;
      }
      pendingRebuild = false;
      removeDrawer();
      profile = null;
      load();
    },
    destroy() {
      alive = false;
      removeDrawer();
      if (saveTimer) {
        saveTimer.flush();
        saveTimer = null;
      }
    },
    flush() {
      return saveTimer ? saveTimer.flush() : Promise.resolve();
    },
    get pendingRebuild() {
      return pendingRebuild;
    },
  };
}
