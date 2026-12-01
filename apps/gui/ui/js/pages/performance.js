/**
 * 性能 — polling rate, debounce, wireless sleep, Win-lock, system mode,
 * apply-to-keyboard and a typed-confirmation factory reset.
 */

import { api } from "../api.js";
import { refreshSnapshot, selectedProfile, setDirty, store } from "../state.js";
import { confirmDialog, h, isOverlayOpen, toast } from "../dom.js";
import { icon } from "../icons.js";
import { levelPicker, segmented, toggleSwitch } from "../components.js";
import { pollingRates, systemModes } from "../catalog.js";
import { debounce, errorText, formatDuration, relativeTime } from "../format.js";

const DEFAULT_PERF = () => ({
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

export function createPerformancePage() {
  let root = null;
  let alive = false;
  let sig = null;
  let profile = null;
  let draft = DEFAULT_PERF();
  let saveTimer = null;
  let applying = false;
  let refs = {};

  const clone = (value) => JSON.parse(JSON.stringify(value));

  function pageSignature(snapshot) {
    return JSON.stringify([
      snapshot.daemon?.running,
      snapshot.active_profile_id,
      store.selectedProfileId,
      snapshot.device?.state,
      snapshot.device?.transport,
      snapshot.profiles.length,
    ]);
  }

  const connected = () => store.snapshot?.device?.state === "ready";
  const isWireless24G = () =>
    store.snapshot?.device?.transport === "2.4G" || store.snapshot?.device?.info?.work_mode === 2;
  const rateLabel = () => pollingRates().find((rate) => rate.value === draft.report_rate)?.hz;

  function setSaveStatus(text, tone = "") {
    if (!refs.saveStatus) return;
    refs.saveStatus.replaceChildren(icon(tone === "saving" ? "refresh" : tone === "error" ? "alert-triangle" : "check", { size: 13, cls: tone === "saving" ? "spin" : "" }), h("span", { text }));
    refs.saveStatus.className = `apply-bar-sub${tone === "saving" ? " is-saving" : ""}${tone === "error" ? " is-error" : ""}`;
  }

  async function saveNow() {
    if (!profile) return;
    setSaveStatus("正在保存到方案…", "saving");
    try {
      await api.profileUpdate({ id: profile.id, performance: clone(draft) });
      setDirty(true, profile.id);
      setSaveStatus("修改已自动保存到方案");
    } catch (err) {
      setSaveStatus("保存失败：" + errorText(err), "error");
    }
  }

  function scheduleSave() {
    setSaveStatus("有未保存的修改");
    if (!saveTimer) saveTimer = debounce(saveNow, 350);
    saveTimer();
  }

  function sleepControl() {
    const range = h("input", {
      class: "range",
      type: "range",
      min: "0",
      max: "30",
      step: "1",
      value: String(draft.sleep_time_min ?? 0),
      "aria-label": "无线休眠时间（分钟）",
      onInput: () => {
        draft.sleep_time_min = Number(range.value);
        paintSleep();
        scheduleSave();
      },
    });
    const value = h("span", { class: "range-value" });
    const wrap = h("div", { class: "range-wrap" }, range, value);
    function paintSleep() {
      const percent = (Number(draft.sleep_time_min) / 30) * 100;
      range.style.setProperty("--pct", `${percent}%`);
      value.textContent = Number(draft.sleep_time_min) === 0 ? "关闭" : `${draft.sleep_time_min} 分钟`;
    }
    paintSleep();
    return { el: wrap, paint: paintSleep };
  }

  function build() {
    refs = {};
    const rows = [];

    const rateOptions = pollingRates().map((rate) => ({ value: rate.value, label: `${rate.hz} Hz` }));
    const rateControl = segmented({
      options: rateOptions,
      value: draft.report_rate,
      ariaLabel: "回报率",
      onChange: (value) => {
        draft.report_rate = value;
        scheduleSave();
      },
    });
    const wirelessLocked = connected() && isWireless24G();
    rateControl.setDisabled(wirelessLocked);
    rows.push(
      settingRow(
        "回报率",
        wirelessLocked
          ? "当前为 2.4G 无线模式，经典 X87 固定回报率（仅 USB 有线模式可切换；切换时键盘会短暂重连）。"
          : "每秒向电脑上报按键状态的次数。1000 Hz 延迟最低，125 Hz 更省电；有线切换时会短暂重连。",
        rateControl.el,
        refs
      )
    );

    const debounceControl = levelPicker({
      value: draft.debounce_level,
      min: 1,
      max: 5,
      label: "防抖等级",
      onChange: (value) => {
        draft.debounce_level = value;
        scheduleSave();
      },
    });
    rows.push(settingRow("防抖等级", "过滤按键触点抖动。1 档响应最快，5 档最稳定，适合轴体老化的情况。", debounceControl.el));

    const sleep = sleepControl();
    rows.push(settingRow("无线休眠", "无操作一段时间后进入低功耗模式以延长续航；0 表示保持常联。有线模式下不生效。", sleep.el));

    const winLock = toggleSwitch({
      checked: draft.win_lock,
      label: "Win 键锁定",
      onChange: (value) => {
        draft.win_lock = value;
        scheduleSave();
      },
    });
    rows.push(settingRow("Win 键锁定", "锁定 Windows 键，避免游戏中误触返回桌面。", winLock.el));

    const systemControl = segmented({
      options: systemModes().map((mode) => ({ value: mode.value, label: mode.label })),
      value: draft.system_mode,
      ariaLabel: "系统模式",
      onChange: (value) => {
        draft.system_mode = value;
        scheduleSave();
      },
    });
    rows.push(settingRow("系统模式", "切换修饰键布局：Windows 使用 Ctrl/Win/Alt，macOS 使用 Command/Option。", systemControl.el));

    const readBtn = h(
      "button",
      {
        class: "btn btn-ghost",
        type: "button",
        disabled: !connected(),
        onClick: async () => {
          try {
            readBtn.disabled = true;
            const state = await api.deviceReadState();
            draft = { ...DEFAULT_PERF(), ...(state.game_mode || {}) };
            rebuildControls();
            scheduleSave();
            toast("success", "已从键盘读取当前性能配置");
          } catch (err) {
            toast("error", errorText(err));
          } finally {
            readBtn.disabled = !connected();
          }
        },
      },
      icon("download", { size: 14 }),
      "从键盘读取"
    );

    const applyBtn = h(
      "button",
      { class: "btn btn-primary", type: "button", disabled: !connected() },
      icon("send", { size: 14 }),
      "应用到键盘"
    );
    applyBtn.addEventListener("click", async () => {
      if (applying || !connected()) return;
      applying = true;
      applyBtn.disabled = true;
      applyBtn.replaceChildren(h("span", { class: "spinner" }), h("span", { text: "正在写入…" }));
      try {
        saveTimer?.cancel();
        // Persist the draft, then apply the whole selected profile so that
        // keymap / lighting / performance on the keyboard stay consistent.
        await api.profileUpdate({ id: profile.id, performance: clone(draft) });
        const result = await api.profileActivate(profile.id);
        if (result?.reason) toast("info", result.reason);
        else toast("success", `已把「${profile.name}」写入键盘`);
        await refreshSnapshot();
      } catch (err) {
        toast("error", errorText(err));
      } finally {
        applying = false;
        applyBtn.disabled = !connected();
        applyBtn.replaceChildren(icon("send", { size: 14 }), h("span", { text: "应用到键盘" }));
      }
    });

    refs.saveStatus = h("span", { class: "apply-bar-sub", text: "修改会自动保存到方案" });

    const settingsCard = h(
      "section",
      { class: "card performance-card" },
      h(
        "div",
        { class: "card-head" },
        h(
          "div",
          {},
          h("div", { class: "card-title", text: "性能与连接" }),
          h("div", { class: "card-sub", text: `正在编辑「${profile.name}」· ${rateLabel() || "—"} Hz` })
        ),
        h("span", { class: "chip chip--outline", text: "GAME MODE" })
      ),
      h("div", { class: "card-body" }, rows, h("div", { class: "apply-bar" }, h("div", { class: "apply-bar-info" }, h("span", { class: "apply-bar-title", text: "写入键盘" }), refs.saveStatus), h("div", { class: "row" }, readBtn, applyBtn)))
    );

    const summaryRows = [
      ["键盘", connected() ? `${store.snapshot.device.info?.model || "EWEADN X87"} · 已连接` : "未连接", "keyboard"],
      ["编辑方案", profile.name, "profiles"],
      ["回报率", rateLabel() ? `${rateLabel()} Hz` : "—", "wave"],
      ["上次应用", store.snapshot.apply?.last_applied_at_ms ? `${relativeTime(store.snapshot.apply.last_applied_at_ms)} · ${formatDuration(store.snapshot.apply.last_duration_ms || 0)}` : "尚未应用", "clock"],
    ];

    const sideCard = h(
      "section",
      { class: "card card--pad" },
      h("div", { class: "card-title", text: "同步状态" }),
      h("div", { class: "card-sub", text: "性能配置会随方案一起保存" }),
      h(
        "div",
        { class: "device-summary", style: { marginTop: "14px" } },
        summaryRows.map(([label, value, iconName]) =>
          h(
            "div",
            { class: "device-summary-row" },
            h("span", { class: "device-summary-icon" }, icon(iconName, { size: 15 })),
            h("span", { class: "device-summary-text" }, h("span", { class: "device-summary-label", text: label }), h("span", { class: "device-summary-value", text: value }))
          )
        )
      )
    );

    const resetBtn = h("button", { class: "btn btn-outline-danger btn-block", type: "button" }, icon("alert-triangle", { size: 14 }), "恢复出厂设置");
    resetBtn.addEventListener("click", async () => {
      const ok = await confirmDialog({
        title: "恢复键盘出厂设置",
        message:
          "此操作会清除键盘上的全部自定义按键、灯效与性能配置，并将当前方案恢复为出厂默认。键盘会在重置过程中短暂断开，请勿拔插。",
        confirmText: "恢复出厂设置",
        danger: true,
        requireText: "RESET",
        requireHint: "RESET",
      });
      if (!ok) return;
      try {
        await api.deviceFactoryReset();
        await refreshSnapshot();
        await reload();
      } catch (err) {
        toast("error", errorText(err));
      }
    });

    const dangerCard = h(
      "section",
      { class: "card danger-card card--pad" },
      h("div", { class: "card-title" }, icon("alert-triangle", { size: 15 }), "危险区域"),
      h("p", { class: "danger-text", text: "恢复出厂设置会写入键盘固件并重置当前方案，操作不可撤销。请仅在设备异常或转让设备时使用。" }),
      resetBtn
    );

    root.replaceChildren(
      h("div", { class: "page" }, h("div", { class: "performance-layout" }, settingsCard, h("div", { class: "performance-side" }, sideCard, dangerCard)))
    );
    rebuildControls = () => {
      rateControl.set(draft.report_rate);
      debounceControl.set(draft.debounce_level);
      sleep.paint();
      winLock.set(draft.win_lock);
      systemControl.set(draft.system_mode);
    };
  }

  // Reassigned in build(); used by "从键盘读取".
  let rebuildControls = () => {};

  function settingRow(title, desc, control, refsOut) {
    return h(
      "div",
      { class: "setting-row" },
      h("div", { class: "setting-row-text" }, h("div", { class: "setting-row-title", text: title }), h("div", { class: "setting-row-desc", text: desc })),
      h("div", { class: "setting-row-control" }, control)
    );
  }

  async function reload() {
    const active = selectedProfile();
    if (!active) {
      renderDaemonDown();
      return;
    }
    try {
      const loaded = await api.profileGet(active.id);
      if (!alive) return;
      profile = loaded;
      draft = { ...DEFAULT_PERF(), ...(loaded.performance || {}) };
      build();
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
              h("div", { class: "empty-title", text: "无法读取性能配置" }),
              h("p", { class: "empty-text", text: errorText(err) }),
              h("button", { class: "btn btn-secondary btn-sm", type: "button", onClick: () => reload() }, "重试")
            )
          )
        )
      );
    }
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
            h("p", { class: "empty-text", text: "性能配置保存在守护进程中。启动服务后即可编辑并写入键盘。" })
          )
        )
      )
    );
  }

  return {
    mount(container) {
      root = container;
      alive = true;
      sig = pageSignature(store.snapshot);
      root.replaceChildren(h("div", { class: "page" }, h("div", { class: "skeleton skeleton-card" })));
      reload();
    },
    update(snapshot) {
      if (!alive || !root) return;
      const next = pageSignature(snapshot);
      if (next === sig) return;
      sig = next;
      if (isOverlayOpen()) return;
      saveTimer?.cancel?.();
      profile = null;
      reload();
    },
    destroy() {
      alive = false;
      if (saveTimer) {
        saveTimer.flush();
        saveTimer = null;
      }
    },
    flush() {
      return saveTimer ? saveTimer.flush() : Promise.resolve();
    },
  };
}
