/**
 * 配置方案 — profile cards with apply / edit / duplicate / export / delete,
 * plus create and import dialogs.
 */

import { api } from "../api.js";
import { app } from "../app.js";
import { refreshSnapshot, selectProfile, selectedProfile, store } from "../state.js";
import {
  confirmDialog,
  downloadText,
  h,
  isOverlayOpen,
  openDialog,
  pickFile,
  toast,
} from "../dom.js";
import { icon } from "../icons.js";
import { errorText, relativeTime } from "../format.js";
import { emptyState, profileAvatar } from "../components.js";

const PROFILE_COLORS = ["#7C8CFF", "#FF5D73", "#2DD4BF", "#F5A524", "#B07CFF", "#4ADE80", "#FF8A3D", "#38BDF8"];

function signature(snap) {
  return JSON.stringify([
    snap.daemon?.running,
    snap.active_profile_id,
    store.selectedProfileId,
    snap.profiles.map((p) => [p.id, p.name, p.description, p.color, p.overrides_count, p.updated_at_ms]),
  ]);
}

export function createProfilesPage() {
  let root = null;
  let alive = false;
  let sig = null;
  let pending = false;

  const activeProfileId = () => store.snapshot?.active_profile_id || null;
  const selectedProfileId = () => selectedProfile()?.id || null;

  function build() {
    const snap = store.snapshot;
    const daemonDown = !snap.daemon?.running;

    const toolbar = h(
      "div",
      { class: "profiles-toolbar" },
      h(
        "div",
        { class: "profiles-count" },
        h("span", { class: "profiles-count-value", text: String(snap.profiles.length) }),
        h("span", { class: "profiles-count-label", text: "个配置方案 · 点击卡片选中，点「应用」写入键盘" })
      ),
      h(
        "div",
        { class: "page-toolbar-actions" },
        h(
          "button",
          {
            class: "btn btn-secondary",
            type: "button",
            disabled: daemonDown,
            onClick: () => openImportDialog(),
          },
          icon("upload", { size: 15 }),
          "导入"
        ),
        h(
          "button",
          {
            class: "btn btn-primary",
            type: "button",
            disabled: daemonDown,
            onClick: () => openEditorDialog(null),
          },
          icon("plus", { size: 15 }),
          "新建方案"
        )
      )
    );

    let grid;
    if (daemonDown) {
      grid = h(
        "div",
        { class: "card" },
        emptyState({
          iconName: "server",
          title: "守护进程未运行",
          text: "配置方案保存在 eweadnd 守护进程的配置文件中。启动守护进程后即可创建、切换和导入方案。",
          actions: [
            {
              label: "启动守护进程",
              variant: "primary",
              icon: "power",
              onClick: async () => {
                try {
                  const result = await api.daemonStart();
                  toast("success", result?.detail || "守护进程已启动");
                  await afterMutation();
                } catch (err) {
                  toast("error", errorText(err));
                }
              },
            },
            { label: "查看设置", icon: "sliders", onClick: () => app.navigate("settings") },
          ],
        })
      );
    } else {
      grid = h(
        "div",
        { class: "profiles-grid" },
        snap.profiles.map((profile) => profileCard(profile, { daemonDown }))
      );
    }

    root.replaceChildren(h("div", { class: "page" }, toolbar, grid));
  }

  function profileCard(profile, { daemonDown }) {
    const isActive = profile.active || profile.id === activeProfileId();
    const isSelected = profile.id === selectedProfileId();
    const applyBtn = h(
      "button",
      {
        class: `btn btn-sm ${isActive ? "btn-ghost" : "btn-primary"} profile-apply${isActive ? " is-current" : ""}`,
        type: "button",
        disabled: daemonDown || isActive,
        onClick: async (event) => {
          const btn = event.currentTarget;
          btn.disabled = true;
          try {
            selectProfile(profile.id);
            const result = await api.profileActivate(profile.id);
            if (result?.reason) toast("info", result.reason);
            else toast("success", `已把「${profile.name}」写入键盘`);
            await afterMutation();
          } catch (err) {
            toast("error", errorText(err));
            btn.disabled = false;
          }
        },
      },
      icon(isActive ? "check" : "send", { size: 13 }),
      isActive ? "使用中" : "应用"
    );

    return h(
      "article",
      {
        class: `profile-card card${isActive ? " is-active" : ""}${isSelected ? " is-selected" : ""}`,
        onClick: () => selectProfile(profile.id),
      },
      h(
        "div",
        { class: "profile-card-head" },
        h(
          "div",
          { class: "profile-card-id" },
          profileAvatar(profile.name, profile.color, "profile-avatar--lg"),
          h(
            "div",
            { class: "profile-card-title" },
            h("div", { class: "profile-card-name", text: profile.name }),
            h("div", { class: "profile-card-sub", text: profile.id })
          )
        ),
        isActive
          ? h("span", { class: "chip chip--success" }, h("span", { class: "dot dot--success" }), "已写入键盘")
          : isSelected
            ? h("span", { class: "chip chip--accent" }, h("span", { class: "dot dot--accent" }), "已选中")
            : null
      ),
      h("p", { class: "profile-card-desc", text: profile.description || "未填写描述" }),
      h(
        "div",
        { class: "profile-card-meta" },
        h("span", null, `${profile.overrides_count} 处按键自定义`),
        h("span", { class: "dot" }),
        h("span", null, `更新于 ${relativeTime(profile.updated_at_ms)}`)
      ),
      h(
        "div",
        { class: "profile-card-foot" },
        applyBtn,
        h(
          "div",
          { class: "profile-card-actions" },
          iconAction("edit", "编辑方案", "edit", () => openEditorDialog(profile)),
          iconAction("copy", "复制方案", "copy", async () => {
            try {
              await api.profileCreate({ duplicate_of: profile.id });
              await afterMutation();
            } catch (err) {
              toast("error", errorText(err));
            }
          }),
          iconAction("download", "导出方案", "download", async () => {
            try {
              const result = await api.profileExport(profile.id);
              downloadText(`${safeFilename(profile.name)}.json`, result.json);
              toast("success", `已导出方案「${profile.name}」`);
            } catch (err) {
              toast("error", errorText(err));
            }
          }),
          iconAction(
            "trash",
            "删除方案",
            "danger",
            async () => {
              const ok = await confirmDialog({
                title: "删除配置方案",
                message: `确定要删除方案「${profile.name}」吗？该方案中的按键、灯效与性能设置将一并删除，且无法恢复。`,
                confirmText: "删除方案",
                danger: true,
              });
              if (!ok) return;
              try {
                await api.profileDelete(profile.id);
                await afterMutation();
              } catch (err) {
                toast("error", errorText(err));
              }
            },
            store.snapshot.profiles.length <= 1
          )
        )
      )
    );
  }

  function iconAction(iconName, label, kind, onClick, disabled = false) {
    return h(
      "button",
      {
        class: `icon-btn${kind === "danger" ? " icon-btn--danger" : ""}`,
        type: "button",
        "aria-label": label,
        title: label,
        disabled: Boolean(disabled || !store.snapshot?.daemon?.running),
        onClick,
      },
      icon(iconName, { size: 15 })
    );
  }

  function colorOptions(selected) {
    let current = selected || PROFILE_COLORS[0];
    const buttons = PROFILE_COLORS.map((color) =>
      h("button", {
        type: "button",
        class: "color-option",
        role: "radio",
        "aria-checked": String(color === current),
        "aria-label": `方案颜色 ${color}`,
        style: { "--swatch": color },
        onClick: () => {
          current = color;
          buttons.forEach((btn, i) => btn.setAttribute("aria-checked", String(PROFILE_COLORS[i] === current)));
        },
      })
    );
    return {
      el: h("div", { class: "color-options", role: "radiogroup", "aria-label": "方案颜色" }, buttons),
      get value() {
        return current;
      },
    };
  }

  function openEditorDialog(profile) {
    const editing = Boolean(profile);
    const nameInput = h("input", {
      class: "input",
      type: "text",
      maxlength: "24",
      placeholder: "例如：CS模式",
      "data-autofocus": "",
    });
    nameInput.value = profile?.name || `方案 ${store.snapshot.profiles.length + 1}`;
    const descInput = h("textarea", {
      class: "input",
      rows: "3",
      maxlength: "120",
      placeholder: "这个方案适合什么场景？",
      style: { height: "auto", padding: "9px 11px", resize: "vertical", fontFamily: "inherit" },
    });
    descInput.value = profile?.description || "";
    const colors = colorOptions(profile?.color);
    const errorBox = h("div", { class: "modal-error hidden" });
    const body = h(
      "form",
      {
        class: "form-grid",
        onSubmit: (event) => {
          event.preventDefault();
          submit();
        },
      },
      h("label", { class: "field" }, h("span", { class: "field-label", text: "方案名称" }), nameInput),
      h("label", { class: "field" }, h("span", { class: "field-label", text: "描述" }), descInput),
      h("div", { class: "field" }, h("span", { class: "field-label", text: "标识色" }), colors.el),
      errorBox
    );
    const submitBtn = h("button", { class: "btn btn-primary", type: "button" }, editing ? "保存修改" : "创建方案");
    const dialog = openDialog({
      title: editing ? "编辑方案" : "新建方案",
      subtitle: editing ? "修改名称、描述与标识色，不影响键盘配置。" : "新方案从出厂默认按键开始，可随时编辑。",
      body,
      width: 470,
      footer: h(
        "div",
        { class: "form-actions" },
        h("button", { class: "btn btn-ghost", type: "button", onClick: () => dialog.close() }, "取消"),
        submitBtn
      ),
      onClose: () => {
        if (pending) rebuild();
      },
    });
    submitBtn.addEventListener("click", submit);
    setTimeout(() => nameInput.focus(), 40);

    async function submit() {
      const name = nameInput.value.trim();
      if (!name) {
        showError("请填写方案名称");
        nameInput.focus();
        return;
      }
      if (submitBtn.dataset.busy) return;
      submitBtn.dataset.busy = "1";
      submitBtn.disabled = true;
      try {
        if (editing) {
          await api.profileUpdate({
            id: profile.id,
            name,
            description: descInput.value.trim(),
            color: colors.value,
          });
        } else {
          await api.profileCreate({ name, description: descInput.value.trim(), color: colors.value });
        }
        dialog.close();
        await afterMutation();
      } catch (err) {
        showError(errorText(err));
      } finally {
        submitBtn.disabled = false;
        submitBtn.dataset.busy = "";
      }
    }

    function showError(message) {
      errorBox.textContent = "";
      errorBox.append(icon("alert-triangle", { size: 14 }), document.createTextNode(message));
      errorBox.classList.remove("hidden");
    }
  }

  function openImportDialog() {
    const textarea = h("textarea", {
      class: "textarea import-textarea",
      placeholder: '粘贴方案 JSON，例如 {"name":"我的方案","keys":{...}}',
      spellcheck: "false",
    });
    const errorBox = h("div", { class: "modal-error hidden" });
    const fileBtn = h(
      "button",
      { class: "import-drop", type: "button" },
      icon("folder", { size: 18 }),
      h("span", { text: "从本地 JSON 文件选择" }),
      h("span", { class: "field-hint", text: "支持单个方案，也支持导出的方案包" })
    );
    fileBtn.addEventListener("click", async () => {
      const file = await pickFile();
      if (!file) return;
      textarea.value = file.text;
    });
    const body = h("div", { class: "form-grid" }, fileBtn, textarea, errorBox);
    const importBtn = h("button", { class: "btn btn-primary", type: "button" }, icon("upload", { size: 14 }), "导入方案");
    const dialog = openDialog({
      title: "导入配置方案",
      subtitle: "导入后会生成新方案，不会覆盖现有配置。",
      body,
      width: 520,
      footer: h(
        "div",
        { class: "form-actions" },
        h("button", { class: "btn btn-ghost", type: "button", onClick: () => dialog.close() }, "取消"),
        importBtn
      ),
      onClose: () => {
        if (pending) rebuild();
      },
    });
    importBtn.addEventListener("click", async () => {
      const text = textarea.value.trim();
      if (!text) {
        showError("请粘贴 JSON 或选择文件");
        return;
      }
      importBtn.disabled = true;
      try {
        const parsed = JSON.parse(text);
        if (Array.isArray(parsed.profiles)) {
          for (const profile of parsed.profiles) {
            await api.profileImport(JSON.stringify(profile));
          }
        } else {
          await api.profileImport(text);
        }
        dialog.close();
        await afterMutation();
      } catch (err) {
        showError(err instanceof SyntaxError ? "JSON 格式错误，请检查后重试" : errorText(err));
      } finally {
        importBtn.disabled = false;
      }
    });

    function showError(message) {
      errorBox.textContent = "";
      errorBox.append(icon("alert-triangle", { size: 14 }), document.createTextNode(message));
      errorBox.classList.remove("hidden");
    }
  }

  function safeFilename(name) {
    return `eweadn-${String(name).replace(/[\\/:*?"<>|\s]+/g, "-").slice(0, 40)}`;
  }

  async function afterMutation() {
    await refreshSnapshot();
    rebuild();
  }

  function rebuild() {
    if (!alive || !root) return;
    pending = false;
    sig = signature(store.snapshot);
    build();
  }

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
      if (isOverlayOpen()) {
        pending = true;
        return;
      }
      sig = next;
      build();
    },
    destroy() {
      alive = false;
    },
  };
}
