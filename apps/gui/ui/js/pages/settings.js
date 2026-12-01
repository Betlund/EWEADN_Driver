/**
 * 设置 — theme override, daemon/systemd status, local API, profile backup
 * and the about card. Privileged operations are explained, never faked.
 */

import { api } from "../api.js";
import { app } from "../app.js";
import { refreshSnapshot, store } from "../state.js";
import {
  copyText,
  downloadText,
  h,
  isOverlayOpen,
  pickFile,
  toast,
} from "../dom.js";
import { brandMark, icon } from "../icons.js";
import { segmented } from "../components.js";
import { errorText } from "../format.js";

export function createSettingsPage() {
  let root = null;
  let alive = false;
  let sig = null;
  let service = null;
  let serviceError = null;
  let updateInfo = null;
  let updateError = null;
  let updateBusy = false;
  let updateResult = null;

  const snap = () => store.snapshot;
  const appInfo = () => store.appInfo || {};
  const settings = () => snap()?.settings || { theme: "auto", http: { enabled: true, port: 8765, token: "" } };

  function pageSignature(snapshot) {
    return JSON.stringify([
      snapshot.daemon?.running,
      snapshot.settings?.theme,
      snapshot.settings?.http?.enabled,
      snapshot.settings?.http?.port,
      snapshot.settings?.http?.token,
      snapshot.profiles.length,
      snapshot.active_profile_id,
      appInfo().mock,
    ]);
  }

  const copyBtn = (value, label = "复制") =>
    h(
      "button",
      {
        class: "icon-btn icon-btn--sm",
        type: "button",
        "aria-label": label,
        title: label,
        disabled: !value,
        onClick: async () => {
          const ok = await copyText(value);
          toast(ok ? "success" : "error", ok ? "已复制到剪贴板" : "复制失败");
        },
      },
      icon("copy", { size: 14 })
    );

  function effectiveThemeLabel() {
    if (settings().theme !== "auto") return settings().theme === "dark" ? "深色" : "浅色";
    return document.documentElement.dataset.theme === "dark" ? "深色（跟随系统）" : "浅色（跟随系统）";
  }

  function build() {
    const a = appInfo();
    const s = snap();
    const st = settings();
    const daemon = s.daemon || {};

    // ---------------------------------------------------------- appearance --
    const themeControl = segmented({
      options: [
        { value: "auto", label: "跟随系统", icon: "monitor" },
        { value: "light", label: "浅色", icon: "sun" },
        { value: "dark", label: "深色", icon: "moon" },
      ],
      value: st.theme,
      ariaLabel: "主题偏好",
      onChange: async (mode) => {
        const previous = settings().theme;
        try {
          document.documentElement.classList.add("theme-switching");
          const result = await api.themeSetOverride(mode);
          if (result?.effective) document.documentElement.dataset.theme = result.effective;
          await refreshSnapshot();
          rebuild();
          setTimeout(() => document.documentElement.classList.remove("theme-switching"), 220);
        } catch (err) {
          toast("error", errorText(err));
          themeControl.set(previous);
        }
      },
    });

    const appearanceCard = h(
      "section",
      { class: "card settings-card" },
      h(
        "div",
        { class: "card-head" },
        h("div", { class: "settings-card-title" }, h("span", { class: "settings-card-icon" }, icon("palette", { size: 15 })), "外观")
      ),
      h(
        "div",
        { class: "card-body" },
        h(
          "div",
          { class: "settings-row" },
          h(
            "div",
            { class: "settings-row-text" },
            h("span", { class: "settings-row-title", text: "主题" }),
            h("span", { class: "settings-row-desc", text: "默认跟随桌面环境的深浅色设置，也可以固定为浅色或深色。" })
          ),
          h("div", { class: "settings-row-control" }, themeControl.el)
        ),
        h(
          "div",
          { class: "theme-options" },
          h("span", { class: "theme-preview", "aria-hidden": "true" }, h("span"), h("span"), h("span")),
          h("span", { class: "field-hint", text: `当前生效：${effectiveThemeLabel()}` })
        ),
        h("div", { class: "settings-row-desc", text: "主题会立即应用于整个控制面板，并记录到配置文件中。" })
      )
    );

    // -------------------------------------------------------------- service --
    const serviceRows = [];
    if (serviceError) {
      serviceRows.push(h("div", { class: "modal-error" }, icon("alert-triangle", { size: 14 }), `无法读取服务状态：${serviceError}`));
    } else if (!service) {
      serviceRows.push(h("div", { class: "settings-row-desc", text: "正在读取 systemd 状态…" }));
    } else {
      const daemonActive = service.daemon_running ?? service.daemon_active;
      serviceRows.push(
        serviceRow(
          "守护进程",
          daemonActive ? `运行中 · PID ${daemon.pid ?? "—"} · 已运行 ${daemon.uptime_s ?? 0} 秒` : "已停止",
          h(
            "span",
            { class: `badge-dot ${daemonActive ? "badge-dot--on" : "badge-dot--off"}` },
            daemonActive ? "运行中" : "已停止"
          ),
          h(
            "div",
            { class: "settings-row-control" },
            serviceButton("启动", "start", !daemonActive),
            serviceButton("重启", "restart", daemonActive),
            serviceButton("停止", "stop", daemonActive),
            serviceButton("清理残留", "clean", true, "结束所有残留的 eweadnd 进程")
          )
        ),
        serviceRow(
          "开机自启",
          "登录桌面后自动启动守护进程（systemd 用户单元）。",
          badge(service.autostart_enabled, "已启用", "未启用"),
          serviceButton(service.autostart_enabled ? "停用" : "启用", service.autostart_enabled ? "disable_autostart" : "enable_autostart", true)
        ),
        serviceRow(
          "Systemd 用户单元",
          service.unit_path ? "参考路径：" : "尚未读取到单元文件路径。",
          h("span", { class: "code-inline", text: service.unit_path || "—" }),
          h(
            "div",
            { class: "settings-row-control" },
            copyBtn(service.unit_path, "复制单元路径"),
            serviceButton("安装 / 更新", "install_user", true, "安装用户单元")
          )
        ),
        serviceRow(
          "udev 规则",
          service.udev_rule_installed
            ? "hidraw 访问规则已安装，当前用户可直接访问键盘设备。"
            : "未安装 hidraw 访问规则。该步骤需要 root 权限，前端不会静默提权，请在终端执行发行版提供的安装脚本。",
          badge(service.udev_rule_installed, "已安装", "未安装")
        ),
        service.udev_rule_installed
          ? null
          : h(
              "div",
              { class: "panel-note" },
              icon("shield", { size: 12 }),
              h(
                "span",
                null,
                "运行 ",
                h("code", { class: "code-inline", text: "eweadn doctor" }),
                " 查看权限诊断；或使用发行版打包的 udev 规则文件手动安装（需要 root）。"
              )
            ),
        h(
          "div",
          { class: "settings-row-desc" },
          "未启用 linger 时，systemd 用户服务会在注销后停止。"
        )
      );
    }

    const serviceCard = h(
      "section",
      { class: "card settings-card" },
      h(
        "div",
        { class: "card-head" },
        h(
          "div",
          { class: "settings-card-title" },
          h("span", { class: "settings-card-icon" }, icon("server", { size: 15 })),
          "守护进程与服务"
        ),
        serviceButton("刷新", null, true, null, () => reloadService())
      ),
      h("div", { class: "card-body" }, serviceRows)
    );

    // --------------------------------------------------------------- API ----
    const httpEnabled = Boolean(st.http?.enabled);
    const httpToggle = h("button", {
      class: "switch",
      type: "button",
      role: "switch",
      "aria-checked": String(httpEnabled),
      "aria-label": "启用本地 HTTP API",
      onClick: async () => {
        const next = !httpEnabled;
        try {
          await api.settingsUpdate({ http: { enabled: next } });
          await refreshSnapshot();
          rebuild();
          if (snap()?.daemon?.running && !app.isMock) {
            toast("info", "HTTP API 配置已保存，重启守护进程后生效");
          }
        } catch (err) {
          toast("error", errorText(err));
        }
      },
    });
    const portInput = h("input", {
      class: "input",
      type: "number",
      min: "1024",
      max: "65535",
      value: String(st.http?.port ?? 8765),
      "aria-label": "HTTP API 端口",
      style: { width: "104px" },
      onChange: async () => {
        const port = Number(portInput.value);
        if (!Number.isInteger(port) || port < 1024 || port > 65535) {
          toast("error", "端口需为 1024–65535 之间的整数");
          portInput.value = String(settings().http?.port ?? 8765);
          return;
        }
        try {
          await api.settingsUpdate({ http: { port } });
          await refreshSnapshot();
          rebuild();
          if (snap()?.daemon?.running && !app.isMock) {
            toast("info", `HTTP API 端口已改为 ${port}，重启守护进程后生效`);
          } else {
            toast("success", `HTTP API 端口已改为 ${port}`);
          }
        } catch (err) {
          toast("error", errorText(err));
        }
      },
    });
    let tokenRevealed = false;
    const token = st.http?.token || "";
    const tokenText = h("span", { class: "token-text code-inline", text: token ? "••••••••••••••••" : "未设置" });
    const revealBtn = h(
      "button",
      {
        class: "icon-btn icon-btn--sm",
        type: "button",
        "aria-label": "显示或隐藏 token",
        title: "显示 / 隐藏 token",
        disabled: !token,
        onClick: () => {
          tokenRevealed = !tokenRevealed;
          tokenText.textContent = tokenRevealed ? token : "••••••••••••••••";
        },
      },
      icon("eye", { size: 14 })
    );

    const socketPath = daemon.socket_path || "";
    const apiCard = h(
      "section",
      { class: "card settings-card" },
      h(
        "div",
        { class: "card-head" },
        h(
          "div",
          { class: "settings-card-title" },
          h("span", { class: "settings-card-icon" }, icon("terminal", { size: 15 })),
          "接口与网络"
        ),
        h("span", { class: "chip chip--outline", text: "localhost only" })
      ),
      h(
        "div",
        { class: "card-body" },
        serviceRow(
          "Unix Socket",
          daemon.running ? "守护进程 IPC 通道" : "守护进程未运行",
          h("span", { class: "code-inline", text: socketPath || "—" }),
          copyBtn(socketPath, "复制 socket 路径")
        ),
        serviceRow(
          "HTTP API",
          (() => {
            const listening = daemon.running && daemon.http?.enabled && daemon.http?.addr;
            const pendingRestart =
              daemon.running &&
              !app.isMock &&
              (Boolean(daemon.http?.enabled) !== httpEnabled ||
                (httpEnabled && daemon.http?.addr && !daemon.http.addr.endsWith(`:${st.http?.port}`)));
            const base = listening ? `监听 ${daemon.http.addr}` : "当前未对外提供 HTTP 接口";
            return pendingRestart ? `${base}（已修改，重启守护进程后生效）` : base;
          })(),
          h("div", { class: "settings-row-control" }, httpToggle, portInput)
        ),
        serviceRow(
          "访问 Token",
          "供本机 CLI / 脚本调用 HTTP API 时鉴权使用。",
          h("div", { class: "settings-row-control" }, tokenText, revealBtn, copyBtn(token, "复制 token"))
        ),
        h(
          "div",
          { class: "panel-note" },
          icon("info", { size: 12 }),
          "所有接口仅监听本机回环地址，不向局域网暴露。前端不会自行打开 socket，全部通过守护进程后端代理。"
        )
      )
    );

    // ---------------------------------------------------------------- data --
    const configPath = a.config_path || "";
    const dataCard = h(
      "section",
      { class: "card settings-card" },
      h(
        "div",
        { class: "card-head" },
        h(
          "div",
          { class: "settings-card-title" },
          h("span", { class: "settings-card-icon" }, icon("folder", { size: 15 })),
          "数据与备份"
        ),
        h("span", { class: "chip chip--outline", text: `${s.profiles.length} 个方案` })
      ),
      h(
        "div",
        { class: "card-body" },
        serviceRow(
          "配置文件",
          "所有方案与设置以 JSON 保存。",
          h("span", { class: "code-inline", text: configPath || "—" }),
          copyBtn(configPath, "复制配置路径")
        ),
        h(
          "div",
          { class: "settings-row" },
          h(
            "div",
            { class: "settings-row-text" },
            h("span", { class: "settings-row-title", text: "导出全部方案" }),
            h("span", { class: "settings-row-desc", text: "打包为单个 JSON 文件，可用于备份或迁移到另一台机器。" })
          ),
          h(
            "button",
            { class: "btn btn-secondary btn-sm", type: "button", disabled: !s.profiles.length, onClick: exportAll },
            icon("download", { size: 14 }),
            "导出"
          )
        ),
        h(
          "div",
          { class: "settings-row" },
          h(
            "div",
            { class: "settings-row-text" },
            h("span", { class: "settings-row-title", text: "导入方案" }),
            h("span", { class: "settings-row-desc", text: "支持导出的方案包或单个方案 JSON，导入后生成新方案。" })
          ),
          h(
            "button",
            { class: "btn btn-secondary btn-sm", type: "button", disabled: !s.daemon?.running, onClick: importAll },
            icon("upload", { size: 14 }),
            "导入"
          )
        ),
        h("div", { class: "settings-row-desc", text: "配置文件由守护进程独占写入，建议通过本页面导入 / 导出，避免手工编辑造成格式错误。" })
      )
    );

    // -------------------------------------------------------------- update --
    const releasesUrl =
      updateInfo?.url || "https://github.com/Betlund/EWEADN_Driver/releases";
    const updateChip = updateBusy
      ? h("span", { class: "chip chip--outline", text: "检查中…" })
      : updateResult?.updated
        ? h("span", { class: "chip chip--success", text: "已更新" })
        : updateInfo?.state === "available"
          ? h("span", { class: "chip chip--accent", text: "有新版本" })
          : updateInfo
            ? h("span", {
                class: "chip chip--outline",
                text: updateInfo.state === "up_to_date" ? "已是最新" : "暂无 Release",
              })
            : h("span", { class: "chip chip--outline", text: "未检查" });

    const updateRows = [
      serviceRow(
        "当前版本",
        "通过 GitHub Releases 更新 eweadn / eweadnd / eweadn-gui，下载后校验 SHA-256。",
        h("span", { class: "code-inline", text: `v${a.version || "0.2.2"}` }),
        h(
          "button",
          {
            class: "btn btn-secondary btn-sm",
            type: "button",
            disabled: updateBusy,
            onClick: checkForUpdates,
          },
          icon("refresh", { size: 14 }),
          updateBusy ? "检查中…" : "检查更新"
        )
      ),
    ];
    if (updateError) {
      updateRows.push(
        h("div", { class: "panel-note" }, icon("alert-triangle", { size: 12 }), updateError)
      );
    }
    if (updateInfo?.state === "available" && !updateResult?.updated) {
      updateRows.push(
        serviceRow(
          `发现新版本 ${updateInfo.latest_version || "?"}`,
          [updateInfo.name, updateInfo.published_at ? `发布于 ${updateInfo.published_at.slice(0, 10)}` : null]
            .filter(Boolean)
            .join(" · ") || "GitHub Release",
          h(
            "button",
            {
              class: "btn btn-primary btn-sm",
              type: "button",
              disabled: updateBusy,
              onClick: installUpdate,
            },
            icon("download", { size: 14 }),
            updateBusy ? "正在下载…" : "下载并安装"
          ),
          h(
            "button",
            {
              class: "btn btn-ghost btn-sm",
              type: "button",
              onClick: () => openReleasePage(releasesUrl),
            },
            "发布说明",
            icon("external-link", { size: 12 })
          )
        )
      );
      if (updateInfo.notes) {
        updateRows.push(
          h(
            "div",
            { class: "panel-note" },
            icon("info", { size: 12 }),
            `${String(updateInfo.notes).replace(/\s+/g, " ").slice(0, 220)}`
          )
        );
      }
      updateRows.push(
        h(
          "div",
          { class: "settings-row-desc" },
          "安装后守护进程会自动重启；控制面板需要重启一次才能使用新版本。"
        )
      );
    } else if (updateInfo?.state === "up_to_date" && !updateResult?.updated) {
      updateRows.push(
        h(
          "div",
          { class: "panel-note" },
          icon("check", { size: 12 }),
          `已是最新版本 v${updateInfo.latest_version || updateInfo.current_version}`
        )
      );
    } else if (updateInfo?.state === "no_releases") {
      updateRows.push(
        h(
          "div",
          { class: "panel-note" },
          icon("info", { size: 12 }),
          "GitHub 仓库还没有发布 Release；发布后即可在这里一键更新。"
        )
      );
    }
    if (updateResult?.updated) {
      updateRows.push(
        serviceRow(
          "更新已安装",
          `${updateResult.previous_version} → ${updateResult.version} · 重启控制面板后生效`,
          h(
            "button",
            {
              class: "btn btn-primary btn-sm",
              type: "button",
              onClick: relaunchApp,
            },
            icon("refresh", { size: 14 }),
            "重启界面"
          )
        )
      );
    }
    updateRows.push(
      h(
        "div",
        { class: "settings-row-desc" },
        "仅在你点击「检查更新」时访问 GitHub；不发送设备或配置数据。"
      )
    );

    const updateCard = h(
      "section",
      { class: "card settings-card" },
      h(
        "div",
        { class: "card-head" },
        h(
          "div",
          { class: "settings-card-title" },
          h("span", { class: "settings-card-icon" }, icon("download", { size: 15 })),
          "软件更新"
        ),
        updateChip
      ),
      h("div", { class: "card-body" }, updateRows)
    );

    // --------------------------------------------------------------- about --
    const aboutCard = h(
      "section",
      { class: "card settings-card about-card" },
      h(
        "div",
        { class: "card-head" },
        h("div", { class: "settings-card-title" }, h("span", { class: "settings-card-icon" }, icon("info", { size: 15 })), "关于")
      ),
      h(
        "div",
        { class: "card-body" },
        h(
          "div",
          { class: "about-head" },
          h("span", { class: "about-logo", "aria-hidden": "true", html: brandMark().innerHTML }),
          h(
            "div",
            { class: "about-name-block" },
            h("div", { class: "about-name", text: "EWEADN X87 控制中心" }),
            h("div", { class: "about-version", text: `v${a.version || "0.2.2"} · 守护进程 ${a.daemon_version || "—"} · MIT License` })
          ),
          h("span", { class: `chip ${a.mock ? "chip--warning" : "chip--success"}`, style: { marginLeft: "auto" } }, a.mock ? "预览模式 · Mock 后端" : "真实后端已连接")
        ),
        h("div", {
          class: "dialog-note",
          text: "面向 Linux 的开源 EWEADN X87（Huafenda 87）键盘驱动，包含守护进程、CLI 与桌面控制面板。前端通过 Tauri 命令与守护进程通信，不直接访问 hidraw。",
        }),
        h(
          "div",
          { class: "about-links" },
          externalLink("https://github.com/Betlund/EWEADN_Driver", "项目仓库", "external-link"),
          externalLink("https://github.com/Betlund/EWEADN_Driver/blob/main/docs/protocol.md", "协议说明", "link")
        ),
        h(
          "div",
          { class: "about-foot" },
          icon("shield", { size: 12 }),
          h("span", { text: "本地运行 · 无遥测 · 仅在检查更新时访问 GitHub" }),
          h("span", { class: "dot-sep", text: "·" }),
          h("span", { text: "微控制器协议由社区逆向整理，仅供兼容用途。" })
        )
      )
    );

    root.replaceChildren(
      h(
        "div",
        { class: "page" },
        h(
          "div",
          { class: "settings-layout" },
          appearanceCard,
          serviceCard,
          h("div", { style: { gridColumn: "1 / -1" } }, updateCard),
          apiCard,
          dataCard,
          h("div", { style: { gridColumn: "1 / -1" } }, aboutCard)
        )
      )
    );
  }

  function badge(on, onText, offText) {
    return h("span", { class: `badge-dot ${on ? "badge-dot--on" : "badge-dot--off"}`, text: on ? onText : offText });
  }

  function serviceRow(title, desc, ...controls) {
    return h(
      "div",
      { class: "settings-row" },
      h(
        "div",
        { class: "settings-row-text" },
        h("span", { class: "settings-row-title", text: title }),
        h("span", { class: "settings-row-desc", text: desc })
      ),
      h("div", { class: "settings-row-control", style: { flexWrap: "wrap", justifyContent: "flex-end" } }, controls)
    );
  }

  function serviceButton(label, action, enabled, ariaLabel = null, customOnClick = null) {
    const btn = h(
      "button",
      {
        class: `btn btn-sm ${action === "stop" ? "btn-outline-danger" : "btn-secondary"}`,
        type: "button",
        disabled: !enabled,
        "aria-label": ariaLabel || label,
      },
      label
    );
    btn.addEventListener("click", async () => {
      if (customOnClick) {
        btn.disabled = true;
        try {
          await customOnClick();
        } finally {
          btn.disabled = false;
        }
        return;
      }
      btn.disabled = true;
      try {
        const result = await api.serviceControl(action);
        toast("success", result?.detail || "操作已完成");
        await refreshSnapshot();
        await reloadService();
        rebuild();
      } catch (err) {
        toast("error", errorText(err));
        btn.disabled = false;
      }
    });
    return btn;
  }

  function externalLink(url, label, iconName) {
    return h(
      "button",
      {
        class: "btn btn-ghost btn-sm",
        type: "button",
        onClick: async () => {
          try {
            await api.openUrl(url);
          } catch (err) {
            toast("error", errorText(err));
          }
        },
      },
      icon(iconName, { size: 14 }),
      label,
      icon("external-link", { size: 12 })
    );
  }

  async function exportAll() {
    const snapshot = snap();
    try {
      const bundle = { schema: 1, app: "EWEADN X87", exported_at: new Date().toISOString(), profiles: [] };
      for (const profile of snapshot.profiles) {
        const result = await api.profileExport(profile.id);
        bundle.profiles.push(JSON.parse(result.json));
      }
      const date = new Date().toISOString().slice(0, 10);
      downloadText(`eweadn-profiles-${date}.json`, JSON.stringify(bundle, null, 2));
      toast("success", `已导出 ${bundle.profiles.length} 个方案`);
    } catch (err) {
      toast("error", errorText(err));
    }
  }

  async function importAll() {
    const file = await pickFile();
    if (!file) return;
    try {
      const parsed = JSON.parse(file.text);
      const list = Array.isArray(parsed.profiles) ? parsed.profiles : [parsed];
      for (const item of list) {
        await api.profileImport(JSON.stringify(item));
      }
      await refreshSnapshot();
      rebuild();
      toast("success", `已导入 ${list.length} 个方案`);
    } catch (err) {
      toast("error", err instanceof SyntaxError ? "JSON 格式错误，导入失败" : errorText(err));
    }
  }

  async function checkForUpdates() {
    if (updateBusy) return;
    updateBusy = true;
    updateError = null;
    rebuild();
    try {
      updateInfo = await api.updateCheck();
    } catch (err) {
      updateInfo = null;
      updateError = `检查更新失败：${errorText(err)}`;
    } finally {
      updateBusy = false;
      if (alive) rebuild();
    }
  }

  async function installUpdate() {
    if (updateBusy) return;
    updateBusy = true;
    updateError = null;
    rebuild();
    try {
      const result = await api.updateInstall();
      if (result?.updated) {
        updateResult = result;
        updateInfo = null;
        toast("success", result.detail || "更新已安装");
      } else {
        toast("info", "当前已经是最新版本");
      }
    } catch (err) {
      updateError = `安装更新失败：${errorText(err)}`;
      toast("error", updateError);
    } finally {
      updateBusy = false;
      if (alive) rebuild();
    }
  }

  async function relaunchApp() {
    try {
      await api.restartApp();
    } catch (err) {
      toast("error", errorText(err));
    }
  }

  async function openReleasePage(url) {
    try {
      await api.openUrl(url);
    } catch (err) {
      toast("error", errorText(err));
    }
  }

  async function reloadService() {
    try {
      service = await api.serviceStatus();
      serviceError = null;
    } catch (err) {
      serviceError = errorText(err);
    }
    if (alive) rebuild();
  }

  async function load() {
    root.replaceChildren(
      h(
        "div",
        { class: "page" },
        h("div", { class: "skeleton", style: { height: "24px", width: "220px" } }),
        h("div", { class: "settings-layout" }, h("div", { class: "skeleton skeleton-card" }), h("div", { class: "skeleton skeleton-card" }))
      )
    );
    await reloadService();
  }

  function rebuild() {
    if (!alive || !root) return;
    sig = pageSignature(store.snapshot);
    build();
  }

  return {
    mount(container) {
      root = container;
      alive = true;
      sig = pageSignature(store.snapshot);
      load();
    },
    update(snapshot) {
      if (!alive || !root) return;
      const next = pageSignature(snapshot);
      if (next === sig) return;
      if (isOverlayOpen()) return;
      sig = next;
      build();
    },
    destroy() {
      alive = false;
    },
  };
}
