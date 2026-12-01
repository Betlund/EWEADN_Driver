/**
 * 灯效 — 22 animated mode cards, colour controls and live sync
 * (profile autosave + device_set_led with a 250 ms debounce).
 */

import { api } from "../api.js";
import { refreshSnapshot, selectedProfile, setDirty, store } from "../state.js";
import { h, toast, isOverlayOpen } from "../dom.js";
import { icon } from "../icons.js";
import { levelPicker, segmented } from "../components.js";
import { lightingMode, lightingModes } from "../catalog.js";
import { debounce, errorText, hexToRgb, normalizeHex, rgbToHex } from "../format.js";

const PRESETS = ["#7C8CFF", "#38D6C9", "#FF5D73", "#F5A524", "#B07CFF", "#4ADE80", "#FFFFFF", "#FF8A3D"];
const HEARTBEAT_MODES = ["心形呼吸", "背景呼吸", "同时呼吸", "常亮"];

const DEFAULT_LED = () => ({
  mode: 1,
  rgb: { r: 255, g: 255, b: 255 },
  secondary_rgb: { r: 0, g: 0, b: 0 },
  color_mode: 0,
  brightness: 5,
  speed: 5,
  backward: false,
  effect_mode_type: 0,
});

const clone = (value) => JSON.parse(JSON.stringify(value));

export function createLightingPage() {
  let root = null;
  let alive = false;
  let sig = null;
  let profile = null;
  let led = DEFAULT_LED();
  let mode = null;
  let syncState = "synced";
  let syncTimer = null;
  let modeButtons = [];
  let refs = {};

  function pageSignature(snapshot) {
    return JSON.stringify([
      snapshot.daemon?.running,
      snapshot.active_profile_id,
      store.selectedProfileId,
      snapshot.device?.state,
      snapshot.device?.lighting_disabled,
    ]);
  }

  function connected() {
    return store.snapshot?.device?.state === "ready";
  }

  function currentMode() {
    return lightingMode(led.mode) || lightingModes()[1] || { id: "solid", name: "常亮", supports_color: true, supports_speed: false, direction: "none", mode: 1 };
  }

  function modeColorA() {
    return rgbToHex(led.rgb || { r: 124, g: 140, b: 255 });
  }
  function modeColorB() {
    return rgbToHex(led.secondary_rgb || { r: 56, g: 214, b: 201 });
  }

  // ------------------------------------------------------------------ sync --
  function renderSync() {
    if (!refs.sync) return;
    const iconName = syncState === "syncing" ? "refresh" : syncState === "synced" ? "check" : "info";
    const config = {
      synced: { cls: "", text: connected() ? "已保存到方案 · 点上方「应用到键盘」写入" : "已保存到方案 · 键盘未连接" },
      syncing: { cls: "", text: "正在保存到方案…" },
      offline: { cls: "is-offline", text: "已保存到方案 · 键盘未连接" },
      error: { cls: "is-offline", text: "保存失败，请重试" },
    }[syncState] || { cls: "", text: "" };
    refs.sync.className = `sync-status ${config.cls}`;
    refs.sync.replaceChildren(
      icon(iconName, { size: 13, cls: syncState === "syncing" ? "spin" : "" }),
      h("span", { text: config.text })
    );
  }

  async function doSync() {
    if (!profile) return;
    syncState = "syncing";
    renderSync();
    try {
      await api.profileUpdate({ id: profile.id, led: clone(led) });
      setDirty(true, profile.id);
      syncState = connected() ? "synced" : "offline";
    } catch (err) {
      syncState = "error";
      toast("error", errorText(err));
    }
    renderSync();
  }

  function scheduleSync() {
    syncState = "syncing";
    renderSync();
    if (!syncTimer) syncTimer = debounce(doSync, 250);
    syncTimer();
  }

  // ------------------------------------------------------------------- UI --
  function colorPreviewStrip() {
    const strip = h("div", { class: "color-preview", "aria-hidden": "true" });
    for (let i = 0; i < 8; i += 1) strip.appendChild(h("span", { class: "pv-key" }));
    return strip;
  }

  function setStripColors(strip) {
    strip.style.setProperty("--preview-a", modeColorA());
    strip.style.setProperty("--preview-b", modeColorB());
    strip.classList.toggle("is-off", led.mode === 0);
    strip.classList.toggle("is-gradient", led.color_mode === 1 && Boolean(currentMode().supports_color) && led.mode !== 0);
  }

  function buildColorControl() {
    const swatch = h("input", {
      type: "color",
      value: modeColorA(),
      "aria-label": "主色",
      onInput: (event) => {
        const hex = event.target.value.toUpperCase();
        led.rgb = hexToRgb(hex);
        refreshUI({ skipHex: true });
        scheduleSync();
      },
    });
    const hexInput = h("input", {
      class: "input color-hex",
      type: "text",
      value: modeColorA(),
      maxlength: "7",
      spellcheck: "false",
      "aria-label": "主色十六进制值",
      onInput: () => {
        const normalized = normalizeHex(hexInput.value);
        if (normalized) {
          led.rgb = hexToRgb(normalized);
          hexInput.classList.remove("is-invalid");
          refreshUI({ skipHex: true });
          scheduleSync();
        } else {
          hexInput.classList.add("is-invalid");
        }
      },
      onBlur: () => {
        hexInput.classList.remove("is-invalid");
        hexInput.value = modeColorA();
      },
    });
    const presets = h("div", { class: "presets", role: "group", "aria-label": "预设颜色" });
    for (const color of PRESETS) {
      const btn = h("button", {
        type: "button",
        class: "preset-swatch",
        style: { "--swatch": color },
        "aria-label": `预设颜色 ${color}`,
        "aria-pressed": String(rgbToHex(led.rgb) === color),
        onClick: () => {
          led.rgb = hexToRgb(color);
          refreshUI();
          scheduleSync();
        },
      });
      presets.appendChild(btn);
    }

    const secondarySwatch = h("input", {
      type: "color",
      value: modeColorB(),
      "aria-label": "背景辅助色",
      onInput: (event) => {
        led.secondary_rgb = hexToRgb(event.target.value.toUpperCase());
        refreshUI({ skipSecondary: true });
        scheduleSync();
      },
    });
    const secondaryHex = h("input", {
      class: "input color-hex",
      type: "text",
      value: modeColorB(),
      maxlength: "7",
      "aria-label": "背景辅助色十六进制值",
      onInput: () => {
        const normalized = normalizeHex(secondaryHex.value);
        if (normalized) {
          led.secondary_rgb = hexToRgb(normalized);
          refreshUI({ skipSecondary: true });
          scheduleSync();
        }
      },
      onBlur: () => {
        secondaryHex.value = modeColorB();
      },
    });

    const current = h("div", { class: "current-mode" });
    const colorMode = segmented({
      options: [
        { value: 0, label: "单色" },
        { value: 1, label: "幻彩" },
      ],
      value: led.color_mode,
      ariaLabel: "色彩模式",
      onChange: (value) => {
        led.color_mode = value;
        refreshUI();
        scheduleSync();
      },
    });

    const primaryRow = h(
      "div",
      { class: "color-row" },
      h("span", { class: "color-swatch" }, swatch),
      hexInput,
      presets
    );
    const secondaryRow = h(
      "div",
      { class: "color-row" },
      h("span", { class: "color-swatch" }, secondarySwatch),
      secondaryHex,
      h("span", { class: "field-hint", text: "背景辅助色（心动时刻）" })
    );

    const colorNoteText = h("span", {
      text: "颜色会保存到方案；点「应用到键盘」后生效。幻彩模式下键盘自动循环彩色灯效。",
    });
    const colorBlock = h(
      "div",
      { class: "panel-block color-block" },
      h(
        "div",
        { class: "panel-block-head" },
        h("span", { class: "panel-block-label" }, icon("palette", { size: 12 }), "颜色"),
        colorMode.el
      ),
      h("div", { class: "color-control" }, primaryRow, secondaryRow),
      h("div", { class: "panel-note" }, icon("info", { size: 12 }), colorNoteText)
    );
    refs.colorNoteText = colorNoteText;

    refs.swatch = swatch;
    refs.hexInput = hexInput;
    refs.secondarySwatch = secondarySwatch;
    refs.secondaryHex = secondaryHex;
    refs.presets = presets;
    refs.colorMode = colorMode;
    refs.secondaryRow = secondaryRow;
    refs.colorBlock = colorBlock;
    refs.current = current;
    return { colorBlock, current };
  }

  function buildLevels() {
    const brightness = levelPicker({
      value: led.brightness,
      min: 1,
      max: 5,
      label: "亮度",
      onChange: (value) => {
        led.brightness = value;
        refreshUI();
        scheduleSync();
      },
    });
    const speed = levelPicker({
      value: led.speed,
      min: 1,
      max: 5,
      label: "速度",
      onChange: (value) => {
        led.speed = value;
        refreshUI();
        scheduleSync();
      },
    });

    const brightnessRow = h(
      "div",
      { class: "level-line" },
      h("span", { class: "panel-block-label" }, icon("sun", { size: 12 }), "亮度"),
      brightness.el
    );
    const speedRow = h(
      "div",
      { class: "level-line" },
      h("span", { class: "panel-block-label" }, icon("activity", { size: 12 }), "速度"),
      speed.el
    );

    const direction = segmented({
      options: [
        { value: false, label: "正向" },
        { value: true, label: "反向" },
      ],
      value: led.backward,
      ariaLabel: "灯效方向",
      onChange: (value) => {
        led.backward = value;
        refreshUI();
        scheduleSync();
      },
    });
    const directionRow = h(
      "div",
      { class: "direction-row" },
      h("span", { class: "panel-block-label" }, icon("refresh", { size: 12 }), "方向"),
      direction.el
    );

    const heartbeat = segmented({
      options: HEARTBEAT_MODES.map((label, index) => ({ value: index, label })),
      value: led.effect_mode_type || 0,
      ariaLabel: "心动子模式",
      onChange: (value) => {
        led.effect_mode_type = value;
        refreshUI();
        scheduleSync();
      },
    });
    const heartbeatRow = h(
      "div",
      { class: "submode-row" },
      h("span", { class: "panel-block-label" }, icon("zap", { size: 12 }), "心动子模式"),
      heartbeat.el
    );

    refs.brightness = brightness;
    refs.speed = speed;
    refs.direction = direction;
    refs.heartbeat = heartbeat;
    refs.directionRow = directionRow;
    refs.heartbeatRow = heartbeatRow;
    refs.brightnessRow = brightnessRow;
    refs.speedRow = speedRow;
    return { brightnessRow, speedRow, directionRow, heartbeatRow };
  }

  function buildPage() {
    mode = currentMode();
    refs = {};
    const modes = lightingModes();

    const grid = h("div", { class: "mode-grid", role: "group", "aria-label": "灯效模式" });
    modeButtons = modes.map((item) => {
      const check = h("span", { class: "mode-check" }, icon("check", { size: 10 }));
      const card = h(
        "button",
        {
          type: "button",
          class: "mode-card",
          "aria-pressed": String(item.mode === led.mode),
          "aria-label": `灯效 ${item.name}`,
          onClick: () => {
            led.mode = item.mode;
            refreshUI();
            scheduleSync();
          },
        },
        h("div", { class: `mode-stage pv-${item.preview || item.id}` }, ...Array.from({ length: 7 }, (_, i) => {
          const key = h("span", { class: "pv-key" });
          if (item.preview === "spectrum") key.style.setProperty("--i", String(i));
          return key;
        })),
        h("div", { class: "mode-meta" }, h("span", { class: "mode-name", text: item.name }), h("span", { class: "mode-id", text: `M${item.mode}` })),
        item.supports_color ? null : h("span", { class: "mode-check", style: { display: "none" } }),
        check
      );
      grid.appendChild(card);
      return { card, item };
    });

    const colorControls = buildColorControl();
    const levels = buildLevels();
    const strip = colorPreviewStrip();
    refs.strip = strip;

    const sync = h("div", { class: "sync-status" });
    refs.sync = sync;

    const controlsCard = h(
      "section",
      { class: "card lighting-controls" },
      h(
        "div",
        { class: "lighting-controls-head" },
        h("div", {}, h("div", { class: "card-title", text: "颜色与亮度" }), h("div", { class: "card-sub", text: "修改会保存到方案，应用后写入键盘" })),
        h("span", { class: "chip chip--outline", text: "自动保存" })
      ),
      h(
        "div",
        { class: "card-body" },
        colorControls.current,
        strip,
        colorControls.colorBlock,
        h(
          "div",
          { class: "panel-block" },
          h(
            "div",
            { class: "panel-block-head" },
            h("span", { class: "panel-block-label" }, icon("sliders", { size: 12 }), "亮度与速度")
          ),
          levels.brightnessRow,
          levels.speedRow
        ),
        levels.directionRow,
        levels.heartbeatRow,
        h("div", { class: "lighting-sync" }, sync)
      )
    );

    const modesCard = h(
      "section",
      { class: "card lighting-modes-card" },
      h(
        "div",
        { class: "card-head" },
        h(
          "div",
          {},
          h("div", { class: "card-title", text: "灯效模式" }),
          h("div", { class: "card-sub", text: `${modes.length} 种灯效 · 点击卡片切换，颜色与速度可单独调节` })
        ),
        h("span", { class: "chip chip--outline", text: "MODE 0–254" })
      ),
      h("div", { class: "lighting-modes-body" }, grid)
    );

    const overrideBanner = store.snapshot?.device?.lighting_disabled
      ? h(
          "div",
          { class: "card card--pad lighting-override" },
          h("span", { class: "badge-dot badge-dot--off" }),
          h(
            "div",
            { class: "lighting-override-text" },
            h("div", { class: "settings-row-title", text: "灯效已被外部程序关闭" }),
            h("div", {
              class: "settings-row-desc",
              text: "通过 /v1/led/off 或 eweadn led off 关闭；重连后仍保持关闭。点「恢复灯效」或应用方案即可恢复。",
            })
          ),
          h(
            "button",
            { class: "btn btn-primary btn-sm", type: "button", onClick: restoreLighting },
            icon("sun", { size: 14 }),
            "恢复灯效"
          )
        )
      : null;
    root.replaceChildren(
      h(
        "div",
        { class: "page" },
        overrideBanner,
        h("div", { class: "lighting-layout" }, modesCard, controlsCard)
      )
    );
    refs.grid = grid;
    refreshUI();
    renderSync();
  }

  async function restoreLighting() {
    try {
      await api.lightingSetEnabled(true);
      await refreshSnapshot();
      toast("success", "灯效已恢复为当前方案");
    } catch (err) {
      toast("error", errorText(err));
    }
  }

  function refreshUI(options = {}) {
    if (!alive) return;
    mode = currentMode();
    const supportsColor = Boolean(mode.supports_color) && led.mode !== 0;
    const supportsSpeed = Boolean(mode.supports_speed) && led.mode !== 0;
    const supportsDirection = mode.direction && mode.direction !== "none" && led.mode !== 0;
    const supportsBrightness = led.mode !== 0;

    if (refs.grid) {
      refs.grid.style.setProperty("--pv-color", modeColorA());
      refs.grid.style.setProperty("--pv-color-2", modeColorB());
    }
    modeButtons.forEach(({ card, item }) => {
      card.setAttribute("aria-pressed", String(item.mode === led.mode));
      card.style.setProperty("--pv-color", modeColorA());
      card.style.setProperty("--pv-color-2", modeColorB());
    });

    if (refs.current) {
      const isHeartbeat = mode.id === "heartbeat";
      const colorDesc = supportsColor
        ? isHeartbeat
          ? "心形与背景双色"
          : led.color_mode === 1
            ? "幻彩循环"
            : "单色常亮"
        : "内置配色";
      refs.current.replaceChildren(
        h("span", { class: "current-mode-swatch", style: { "--preview-a": modeColorA() } }),
        h(
          "div",
          { class: "current-mode-text" },
          h("span", { class: "current-mode-name", text: mode.name || "—" }),
          h("span", {
            class: "current-mode-sub",
            text: `${mode.id || ""} · ${colorDesc}${supportsSpeed ? ` · 速度 ${led.speed}/5` : ""}`,
          })
        ),
        h("span", { class: "chip chip--outline", text: `亮度 ${led.brightness}/5` })
      );
    }

    const isHeartbeat = mode.id === "heartbeat";
    const singleColorDisabled = !supportsColor || (led.color_mode === 1 && !isHeartbeat);
    if (refs.colorBlock) refs.colorBlock.classList.toggle("is-disabled", !supportsColor);
    if (refs.swatch) refs.swatch.disabled = singleColorDisabled;
    if (refs.hexInput) refs.hexInput.disabled = singleColorDisabled;
    if (refs.secondarySwatch) refs.secondarySwatch.disabled = !(supportsColor && isHeartbeat);
    if (refs.secondaryHex) refs.secondaryHex.disabled = !(supportsColor && isHeartbeat);
    if (refs.presets) [...refs.presets.children].forEach((btn) => (btn.disabled = singleColorDisabled));
    if (refs.colorMode) {
      refs.colorMode.set(led.color_mode);
      refs.colorMode.setDisabled(!supportsColor || isHeartbeat);
      refs.colorMode.el.classList.toggle("hidden", isHeartbeat || !supportsColor);
    }
    if (refs.secondaryRow) refs.secondaryRow.classList.toggle("hidden", !(supportsColor && isHeartbeat));
    if (refs.swatch && !options.skipHex) refs.swatch.value = modeColorA();
    if (refs.hexInput && !options.skipHex && document.activeElement !== refs.hexInput) refs.hexInput.value = modeColorA();
    if (refs.secondarySwatch && !options.skipSecondary) refs.secondarySwatch.value = modeColorB();
    if (refs.secondaryHex && !options.skipSecondary && document.activeElement !== refs.secondaryHex) refs.secondaryHex.value = modeColorB();
    if (refs.presets) {
      [...refs.presets.children].forEach((btn) => {
        btn.setAttribute(
          "aria-pressed",
          String(btn.style.getPropertyValue("--swatch").toUpperCase() === modeColorA().toUpperCase())
        );
      });
    }
    if (refs.brightness) {
      refs.brightness.set(led.brightness);
      refs.brightness.setDisabled(!supportsBrightness);
    }
    if (refs.speed) {
      refs.speed.set(led.speed);
      refs.speed.setDisabled(!supportsSpeed);
    }
    if (refs.directionRow) refs.directionRow.classList.toggle("hidden", !supportsDirection);
    if (refs.direction) {
      refs.direction.set(Boolean(led.backward));
      refs.direction.setDisabled(!supportsDirection);
    }
    if (refs.heartbeatRow) refs.heartbeatRow.classList.toggle("hidden", !isHeartbeat);
    if (refs.heartbeat) refs.heartbeat.set(led.effect_mode_type || 0);
    if (refs.colorNoteText) {
      refs.colorNoteText.textContent = !supportsColor
        ? "该灯效使用内置自动配色，无需选择颜色。"
        : isHeartbeat
          ? "心动时刻可分别设置心形主色与背景辅助色；点「应用到键盘」后生效。"
          : "颜色会保存到方案；点「应用到键盘」后生效。幻彩模式下键盘自动循环彩色灯效。";
    }
    if (refs.strip) setStripColors(refs.strip);
  }

  // ---------------------------------------------------------------- load ----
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
      led = { ...DEFAULT_LED(), ...(loaded.led || {}) };
      led.rgb = { ...DEFAULT_LED().rgb, ...(led.rgb || {}) };
      led.secondary_rgb = { ...DEFAULT_LED().secondary_rgb, ...(led.secondary_rgb || {}) };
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
              h("div", { class: "empty-title", text: "无法读取灯效配置" }),
              h("p", { class: "empty-text", text: errorText(err) }),
              h("button", { class: "btn btn-secondary btn-sm", type: "button", onClick: () => load() }, "重试")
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
            h("p", { class: "empty-text", text: "灯效配置保存在守护进程中。启动服务后即可编辑，应用后写入键盘。" })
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
      load();
    },
    update(snapshot) {
      if (!alive || !root) return;
      const next = pageSignature(snapshot);
      if (next === sig) return;
      sig = next;
      if (isOverlayOpen()) return;
      syncTimer?.cancel?.();
      profile = null;
      load();
    },
    destroy() {
      alive = false;
      if (syncTimer) {
        syncTimer.flush();
        syncTimer = null;
      }
    },
    flush() {
      return syncTimer ? syncTimer.flush() : Promise.resolve();
    },
  };
}
