/**
 * 概览 — device hero with the 87-key board, active profile and activity feed.
 */

import { api } from "../api.js";
import { app } from "../app.js";
import {
  activeProfile,
  refreshSnapshot,
  selectProfile,
  selectedProfile,
  store,
} from "../state.js";
import { h, toast, isOverlayOpen } from "../dom.js";
import { icon } from "../icons.js";
import { createKeyboardBoard } from "../board.js";
import { lightingMode, pollingRates } from "../catalog.js";
import { batteryInfo, errorText, relativeTime } from "../format.js";
import { batteryBar, emptyState, metricTile, profileAvatar, profileDot } from "../components.js";

const TRANSPORT = { wired: "USB 有线", bluetooth: "蓝牙", "2.4g": "2.4 GHz 无线" };

function signature(snap) {
  return JSON.stringify([
    snap.daemon?.running,
    snap.device?.state,
    snap.active_profile_id,
    store.selectedProfileId,
    snap.profiles.map((p) => [p.id, p.name, p.color, p.overrides_count, p.updated_at_ms]),
    snap.apply?.state,
    snap.apply?.last_applied_at_ms,
    snap.settings?.theme,
    store.activities.length,
  ]);
}

export function createOverviewPage() {
  let root = null;
  let sig = null;
  let board = null;
  let keysToken = 0;
  let pageKeys = {};
  let legendCount = null;
  let alive = false;

  function fetchKeys() {
    const active = selectedProfile();
    const token = ++keysToken;
    if (!active || !store.snapshot?.daemon?.running) {
      pageKeys = {};
      board?.setKeys({});
      return;
    }
    api
      .profileGet(active.id)
      .then((profile) => {
        if (!alive || token !== keysToken) return;
        pageKeys = profile.keys || {};
        board?.setKeys(pageKeys);
        if (legendCount) legendCount.textContent = `已自定义 ${Object.keys(pageKeys).length}`;
      })
      .catch(() => {
        if (!alive) return;
        pageKeys = {};
        board?.setKeys({});
      });
  }

  function build() {
    const snap = store.snapshot;
    const active = activeProfile();
    const selected = selectedProfile();
    const device = snap.device || {};
    const info = device.info;
    const ready = device.state === "ready" && snap.daemon?.running;
    const daemonDown = !snap.daemon?.running;
    const hw = device.hardware;

    keysToken += 1;
    board = null;

    const batteryState = ready && info ? batteryInfo(info) : null;
    const statusChips = h(
      "div",
      { class: "hero-status" },
      ready
        ? h("span", { class: "chip chip--success" }, h("span", { class: "dot dot--success" }), "已连接")
        : h(
            "span",
            { class: `chip ${daemonDown ? "chip--danger" : "chip--warning"}` },
            h("span", { class: `dot ${daemonDown ? "dot--danger" : "dot--warning"}` }),
            daemonDown ? "守护进程未运行" : "未检测到键盘"
          ),
      ready && info ? h("span", { class: "chip" }, icon("usb", { size: 12 }), TRANSPORT[device.transport] || info.work_mode_name || "USB") : null,
      ready && info && batteryState.percent != null
        ? h("span", { class: "chip" }, icon("battery", { size: 12 }), batteryState.short)
        : null,
      ready && device.lighting_disabled
        ? h("span", { class: "chip chip--warning" }, icon("sun", { size: 12 }), "灯效已关闭")
        : null,
      info?.firmware_version ? h("span", { class: "chip chip--outline" }, `固件 ${info.firmware_version}`) : null
    );

    const deviceBlock = h(
      "div",
      { class: "hero-device" },
      h("span", { class: "hero-device-icon" }, icon(daemonDown ? "server" : ready ? "keyboard" : "plug", { size: 22 })),
      h(
        "div",
        { style: { minWidth: "0" } },
        h("h2", { class: "hero-model", text: ready ? info?.model || "EWEADN X87" : "EWEADN X87" }),
        h("div", {
          class: "hero-serial",
          text: ready
            ? `${device.node || "/dev/hidraw0"} · ${info?.work_mode_name || "USB"} · 87 键`
            : daemonDown
              ? "守护进程未运行，等待连接"
              : "未检测到已连接的键盘",
        })
      )
    );

    const metaItems = [
      ["固件版本", info?.firmware_version || "—"],
      ["物理布局", "TKL 87 键"],
      ["设备节点", ready ? device.node || "—" : "—"],
      ["VID : PID", ready ? `${device.vendor_id?.toString(16).padStart(4, "0").toUpperCase()}:${device.product_id?.toString(16).padStart(4, "0").toUpperCase()}` : "—"],
    ];
    const metaGrid = h(
      "div",
      { class: "hero-meta" },
      metaItems.map(([label, value]) =>
        h(
          "div",
          { class: "hero-meta-item" },
          h("span", { class: "hero-meta-label", text: label }),
          h("span", { class: "hero-meta-value", text: value })
        )
      )
    );

    const batteryBlock = h(
      "div",
      { class: "hero-battery" },
      h(
        "div",
        { class: "hero-battery-top" },
        h("span", { class: "hero-battery-label", text: "电量" }),
        h(
          "span",
          { style: { display: "flex", alignItems: "baseline", gap: "8px" } },
          h("span", {
            class: "hero-battery-note",
            text: batteryState ? batteryState.note : "未读取",
          })
        )
      ),
      ready && info && batteryState.percent != null
        ? batteryBar(
            batteryState.percent,
            batteryState.tone === "critical" ? "critical" : batteryState.tone === "low" ? "low" : "ok"
          )
        : h(
            "div",
            { class: "battery", role: "img", "aria-label": batteryState ? batteryState.note : "电量未读取" },
            h(
              "div",
              { class: "battery-track" },
              h("div", {
                class: "battery-fill",
                style: { width: batteryState?.percent != null ? `${batteryState.percent}%` : "0%" },
              })
            ),
            h("span", { class: "hero-battery-value", text: batteryState ? batteryState.short : "—" })
          )
    );

    const heroActions = daemonDown
      ? h(
          "div",
          { class: "hero-actions" },
          h(
            "button",
            {
              class: "btn btn-primary btn-sm",
              type: "button",
              onClick: async (event) => {
                const btn = event.currentTarget;
                btn.disabled = true;
                try {
                  const result = await api.daemonStart();
                  toast("success", result?.detail || "守护进程已启动");
                  await refresh();
                } catch (err) {
                  toast("error", errorText(err));
                } finally {
                  btn.disabled = false;
                }
              },
            },
            icon("power", { size: 14 }),
            "启动守护进程"
          ),
          h("button", { class: "btn btn-ghost btn-sm", type: "button", onClick: () => app.navigate("settings") }, "打开设置")
        )
      : !ready
        ? h(
            "div",
            { class: "hero-actions" },
            h(
              "button",
              {
                class: "btn btn-primary btn-sm",
                type: "button",
                onClick: async () => {
                  try {
                    await api.deviceReadState();
                    await refresh();
                    toast("success", "已重新检测设备");
                  } catch (err) {
                    toast("warning", errorText(err));
                    await refresh();
                  }
                },
              },
              icon("refresh", { size: 14 }),
              "重新检测"
            ),
            h("button", { class: "btn btn-ghost btn-sm", type: "button", onClick: () => app.navigate("settings") }, "检查服务与权限")
          )
        : h(
            "div",
            { class: "hero-actions" },
            h(
              "button",
              { class: "btn btn-secondary btn-sm", type: "button", onClick: () => app.navigate("keymap") },
              icon("keyboard", { size: 14 }),
              "按键映射"
            ),
            h(
              "button",
              { class: "btn btn-ghost btn-sm", type: "button", onClick: () => app.navigate("profiles") },
              "全部方案",
              icon("chevron-right", { size: 13 })
            )
          );

    const heroInfo = h(
      "div",
      { class: "hero-info" },
      statusChips,
      deviceBlock,
      ready ? metaGrid : null,
      batteryBlock,
      ready ? null : h("div", { class: "panel-note" }, icon("info", { size: 13 }), daemonDown ? "启动守护进程后可读取设备状态、应用配置方案。" : "请检查 USB 连接与 udev 权限，然后重新检测设备。"),
      heroActions
    );

    let boardBlock;
    if (ready || (!daemonDown && active)) {
      board = createKeyboardBoard({ interactive: false });
      if (board) {
        board.el.classList.toggle("board--disabled", !ready);
        board.setKeys(pageKeys);
        boardBlock = h(
          "div",
          { class: "hero-board" },
          h("div", { class: "board-stage" }, board.el),
          h(
            "div",
            { class: "hero-board-foot" },
            h(
              "div",
              { class: "board-legend" },
              h("span", { class: "board-legend-item" }, h("span", { class: "legend-key" }), "默认按键"),
              (legendCount = h("span", { class: "board-legend-item" }, h("span", { class: "legend-key is-custom" }), `已自定义 ${Object.keys(pageKeys).length}`)),
              h("span", { class: "board-legend-item" }, h("span", { class: "legend-key is-fixed" }), "Fn 固定")
            ),
            h(
              "button",
              { class: "section-link", type: "button", onClick: () => app.navigate("keymap") },
              "编辑布局",
              icon("arrow-right", { size: 13 })
            )
          )
        );
        fetchKeys();
      } else {
        boardBlock = h("div", { class: "hero-board" }, emptyState({ iconName: "keyboard", title: "布局加载中", text: "正在读取按键目录…" }));
      }
    } else {
      boardBlock = h(
        "div",
        { class: "hero-board" },
        h(
          "div",
          { class: "hero-empty" },
          h("div", { class: "hero-empty-title" }, icon(daemonDown ? "server" : "plug", { size: 18 }), daemonDown ? "守护进程未运行" : "键盘未连接"),
          h("p", {
            class: "hero-empty-text",
            text: daemonDown
              ? "启动 eweadn 守护进程后，这里会显示设备状态、按键布局与当前方案。也可以先在「配置方案」页面准备预设。"
              : "未检测到 EWEADN X87。请确认键盘已通过 USB 连接，并检查当前用户是否有 hidraw 访问权限。",
          }),
          ready
            ? null
            : h(
                "button",
                { class: "btn btn-secondary btn-sm", type: "button", style: { alignSelf: "flex-start" }, onClick: () => app.navigate("settings") },
                icon("shield", { size: 14 }),
                "查看服务与权限说明"
              )
        )
      );
    }

    const hero = h(
      "section",
      { class: "hero card" },
      h("div", { class: "hero-content" }, heroInfo, boardBlock)
    );

    // metrics ------------------------------------------------------------
    const rate = hw ? pollingRates().find((r) => r.value === hw.game_mode?.report_rate) : null;
    const mode = hw ? lightingMode(hw.led?.mode) : null;
    const metrics = h(
      "div",
      { class: "overview-metrics" },
      metricTile({
        iconName: "wave",
        label: "回报率",
        value: rate ? String(rate.hz) : "—",
        unit: rate ? "Hz" : "",
        sub: rate ? (rate.hz >= 1000 ? "电竞级轮询" : rate.hz >= 500 ? "高刷新率" : "平衡功耗") : "键盘未连接",
        onClick: () => app.navigate("performance"),
      }),
      metricTile({
        iconName: "clock",
        label: "无线休眠",
        value: hw ? hw.game_mode?.sleep_time_min === 0 ? "关闭" : String(hw.game_mode?.sleep_time_min ?? "—") : "—",
        unit: hw && hw.game_mode?.sleep_time_min ? "分钟" : "",
        sub: hw ? (hw.game_mode?.sleep_time_min ? "无操作后进入休眠" : "保持常联") : "键盘未连接",
        onClick: () => app.navigate("performance"),
      }),
      metricTile({
        iconName: "zap",
        label: "防抖等级",
        value: hw ? String(hw.game_mode?.debounce_level ?? "—") : "—",
        unit: hw ? "档" : "",
        sub: hw ? "1 档最灵敏 · 5 档最稳定" : "键盘未连接",
        onClick: () => app.navigate("performance"),
      }),
      metricTile({
        iconName: "sparkles",
        label: "当前灯效",
        value: mode?.name || "—",
        sub: hw?.led ? `亮度 ${hw.led.brightness}/5 · 速度 ${hw.led.speed}/5` : "键盘未连接",
        onClick: () => app.navigate("lighting"),
      })
    );

    // active profile card --------------------------------------------------
    const profileChips = h(
      "div",
      { class: "profile-chips", role: "group", "aria-label": "选择配置方案" },
      snap.profiles.map((profile) =>
        h(
          "button",
          {
            class: "profile-chip",
            type: "button",
            "aria-pressed": String(selected?.id === profile.id),
            title: profile.active
              ? `选择方案「${profile.name}」（已写入键盘）`
              : `选择方案「${profile.name}」，然后点击「应用到键盘」`,
            onClick: () => selectProfile(profile.id),
          },
          profileDot(profile.color),
          profile.name,
          profile.active ? icon("check", { size: 11, cls: "profile-chip-check" }) : null
        )
      )
    );

    const activeCard = h(
      "section",
      { class: "card card--pad" },
      h(
        "div",
        { class: "active-profile-head" },
        h(
          "div",
          {},
          h("div", { class: "card-title", text: "方案选择" }),
          h("div", { class: "card-sub", text: "点击方案名选中，再点「应用到键盘」写入；改动只保存到方案" })
        ),
        h(
          "button",
          { class: "section-link", type: "button", onClick: () => app.navigate("profiles") },
          "管理方案",
          icon("chevron-right", { size: 12 })
        )
      ),
      selected
        ? h(
            "div",
            { class: "active-profile" },
            profileAvatar(selected.name, selected.color),
            h(
              "div",
              { class: "active-profile-text" },
              h(
                "div",
                { class: "active-profile-name-row" },
                h("div", { class: "active-profile-name", text: selected.name }),
                h(
                  "span",
                  {
                    class: `chip ${active && active.id === selected.id ? "chip--success" : "chip--warning"}`,
                    text: active && active.id === selected.id ? "已写入键盘" : "未应用",
                  }
                )
              ),
              h("div", { class: "active-profile-desc", text: selected.description || "未填写描述" }),
              active && active.id !== selected.id
                ? h("div", { class: "active-profile-note", text: `键盘当前仍是「${active.name}」` })
                : null
            )
          )
        : emptyState({ iconName: "profiles", title: "暂无配置方案", text: "创建第一个方案来保存按键、灯效和性能设置。" }),
      selected
        ? h(
            "div",
            { class: "active-profile-stats" },
            icon("edit", { size: 12 }),
            `${selected.overrides_count} 处按键自定义`,
            h("span", { class: "dot-sep", text: "·" }),
            `更新于 ${relativeTime(selected.updated_at_ms)}`
          )
        : null,
      profileChips,
      h(
        "div",
        { class: "active-profile-foot" },
        h(
          "span",
          { class: "last-applied" },
          icon("check", { size: 13 }),
          snap.apply?.last_applied_at_ms
            ? `上次应用 ${relativeTime(snap.apply.last_applied_at_ms)}${
                snap.apply.last_duration_ms ? ` · ${snap.apply.last_duration_ms} ms` : ""
              }`
            : "尚未写入键盘"
        ),
        selected
          ? h(
              "button",
              {
                class: "btn btn-soft btn-sm",
                type: "button",
                disabled: daemonDown || !ready,
                title: daemonDown ? "守护进程未运行" : !ready ? "键盘未连接" : `把「${selected.name}」写入键盘`,
                onClick: async (event) => {
                  const btn = event.currentTarget;
                  btn.disabled = true;
                  try {
                    const result = await api.profileActivate(selected.id);
                    if (result?.reason) toast("info", result.reason);
                    else toast("success", `已把「${selected.name}」写入键盘`);
                    await refresh();
                  } catch (err) {
                    toast("error", errorText(err));
                  } finally {
                    btn.disabled = false;
                  }
                },
              },
              icon("send", { size: 13 }),
              "应用到键盘"
            )
          : null
      )
    );

    // activity ------------------------------------------------------------
    const activities = store.activities.slice(0, 6);
    const activityCard = h(
      "section",
      { class: "card card--pad" },
      h(
        "div",
        { class: "active-profile-head" },
        h("div", {}, h("div", { class: "card-title", text: "最近活动" }), h("div", { class: "card-sub", text: "来自后端状态更新" })),
        h("span", { class: "chip chip--outline", text: `${store.activities.length} 条` })
      ),
      activities.length
        ? h(
            "div",
            { class: "activity-list" },
            activities.map((item) =>
              h(
                "div",
                { class: "activity-item" },
                h("span", { class: `activity-icon activity-icon--${item.tone || "neutral"}` }, icon(item.icon || "activity", { size: 13 })),
                h("div", { class: "activity-text", text: item.text }),
                h("span", { class: "activity-time", text: relativeTime(item.at) })
              )
            )
          )
        : emptyState({ iconName: "activity", title: "暂无活动", text: "设备状态变化、应用到键盘等操作会记录在这里。" })
    );

    const shortcuts = h(
      "div",
      { class: "overview-shortcuts" },
      [
        ["keymap", "keyboard", "按键映射", `${active?.overrides_count ?? 0} 处自定义`],
        ["lighting", "sparkles", "灯效", mode?.name || "选择灯效模式"],
        ["performance", "gauge", "性能", rate ? `${rate.hz} Hz 回报率` : "回报率与防抖"],
        ["settings", "sliders", "设置", daemonDown ? "守护进程未运行" : "主题、服务与备份"],
      ].map(([pageId, iconName, title, sub]) =>
        h(
          "button",
          { class: "shortcut", type: "button", onClick: () => app.navigate(pageId) },
          h("span", { class: "shortcut-icon" }, icon(iconName, { size: 16 })),
          h("span", { class: "shortcut-text" }, h("span", { class: "shortcut-title", text: title }), h("span", { class: "shortcut-sub", text: sub })),
          icon("chevron-right", { size: 14 })
        )
      )
    );

    root.replaceChildren(
      h("div", { class: "page" }, hero, metrics, h("div", { class: "overview-lower" }, activeCard, activityCard), shortcuts)
    );
  }

  const refresh = () => refreshSnapshot();

  return {
    mount(container) {
      root = container;
      alive = true;
      sig = signature(store.snapshot);
      build();
    },
    update(snapshot) {
      if (!alive || !root) return;
      const next = signature(snapshot);
      if (next === sig) return;
      if (isOverlayOpen()) return;
      sig = next;
      build();
    },
    destroy() {
      alive = false;
      keysToken += 1;
      board = null;
    },
  };
}
