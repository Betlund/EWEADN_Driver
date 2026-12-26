#!/usr/bin/env node
/**
 * Headless UI verification for the EWEADN X87 control panel.
 *
 * Starts its own Headless Chrome on port 19661 (never touches the user's
 * desktop or existing browser), walks all six pages in both themes, exercises
 * the main interactions, checks for JavaScript errors and writes screenshots to
 * apps/gui/ui/.preview/shots/.
 *
 * Requires the static preview server to be running:
 *   cd apps/gui/ui && python3 -m http.server 8811 --bind 127.0.0.1
 * Then:
 *   node scripts/ui-verify.mjs
 */

import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync, rmSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { dirname, resolve } from "node:path";

const CHROME = process.env.CHROME_BIN || "/usr/bin/google-chrome-stable";
const PORT = Number(process.env.UI_VERIFY_PORT || 19661);
const BASE = process.env.UI_VERIFY_URL || "http://127.0.0.1:8811/index.html";
const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const OUT = resolve(ROOT, "apps/gui/ui/.preview/shots") + "/";
const PROFILE = "/tmp/eweadn-ui-chrome-profile";

mkdirSync(OUT, { recursive: true });
rmSync(PROFILE, { recursive: true, force: true });

const args = [
  "--headless=new",
  "--disable-gpu",
  "--disable-extensions",
  "--no-sandbox",
  "--no-first-run",
  "--no-default-browser-check",
  "--disable-dev-shm-usage",
  "--hide-scrollbars",
  "--force-device-scale-factor=1",
  "--window-size=1440,900",
  `--remote-debugging-port=${PORT}`,
  `--user-data-dir=${PROFILE}`,
  "about:blank",
];

const env = { ...process.env };
delete env.DISPLAY;
delete env.WAYLAND_DISPLAY;
env.HOME = "/tmp";

const chrome = spawn(CHROME, args, { stdio: ["ignore", "ignore", "pipe"], env });
let chromeLog = "";
chrome.stderr.on("data", (chunk) => {
  chromeLog += chunk.toString();
});

async function waitForDevtools() {
  for (let i = 0; i < 80; i += 1) {
    try {
      const res = await fetch(`http://127.0.0.1:${PORT}/json/version`);
      if (res.ok) return res.json();
    } catch {
      /* not ready yet */
    }
    await sleep(150);
  }
  throw new Error("Chrome DevTools did not start in time");
}

async function openTarget() {
  const res = await fetch(`http://127.0.0.1:${PORT}/json/list`);
  if (!res.ok) throw new Error(`cannot list targets: ${res.status}`);
  const targets = await res.json();
  const page = targets.find((target) => target.type === "page");
  if (page) return page;
  const created = await fetch(`http://127.0.0.1:${PORT}/json/new`, { method: "PUT" });
  if (!created.ok) throw new Error(`cannot create target: ${created.status}`);
  return created.json();
}

class CDP {
  constructor(wsUrl) {
    this.ws = new WebSocket(wsUrl);
    this.id = 0;
    this.pending = new Map();
    this.events = [];
    this.errors = [];
    this.failedRequests = [];
    this.requestUrls = new Map();
    this.ready = new Promise((resolve, reject) => {
      this.ws.addEventListener("open", resolve);
      this.ws.addEventListener("error", reject);
    });
    this.ws.addEventListener("message", (event) => {
      const msg = JSON.parse(event.data);
      if (msg.id != null && this.pending.has(msg.id)) {
        const { resolve, reject } = this.pending.get(msg.id);
        this.pending.delete(msg.id);
        if (msg.error) reject(new Error(`${msg.error.message} (${msg.error.code})`));
        else resolve(msg.result);
        return;
      }
      this.events.push(msg);
      if (msg.method === "Runtime.exceptionThrown") {
        const details = msg.params.exceptionDetails;
        this.errors.push(details.exception?.description || details.text || "exception");
      } else if (msg.method === "Runtime.consoleAPICalled" && msg.params.type === "error") {
        this.errors.push(msg.params.args.map((arg) => arg.value ?? arg.description ?? "").join(" "));
      } else if (msg.method === "Log.entryAdded" && msg.params.entry.level === "error") {
        // Browser-level network noise (404s from Chrome's own components) is not
        // an application error; keep JavaScript errors only.
        if (msg.params.entry.source !== "network") {
          this.errors.push(`${msg.params.entry.source}: ${msg.params.entry.text}`);
        }
      } else if (msg.method === "Network.requestWillBeSent") {
        this.requestUrls.set(msg.params.requestId, msg.params.request.url);
      } else if (msg.method === "Network.loadingFailed") {
        const url = this.requestUrls.get(msg.params.requestId) || msg.params.requestId;
        if (!msg.params.errorText.includes("ERR_ABORTED")) this.failedRequests.push(`${msg.params.errorText} ${url}`);
      }
    });
  }

  async send(method, params = {}) {
    await this.ready;
    const id = ++this.id;
    const promise = new Promise((resolve, reject) => this.pending.set(id, { resolve, reject }));
    this.ws.send(JSON.stringify({ id, method, params }));
    return promise;
  }

  async evaluate(expression) {
    const result = await this.send("Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
    if (result.exceptionDetails) {
      throw new Error(result.exceptionDetails.exception?.description || result.exceptionDetails.text);
    }
    return result.result?.value;
  }

  async navigate(url) {
    const loaded = new Promise((resolve) => {
      const timer = setTimeout(resolve, 12000);
      const check = () => {
        const event = this.events.find((msg) => msg.method === "Page.loadEventFired");
        if (event) {
          clearTimeout(timer);
          resolve();
        } else {
          setTimeout(check, 60);
        }
      };
      check();
    });
    await this.send("Page.navigate", { url });
    await loaded;
    await sleep(900);
  }

  async viewport(width, height) {
    await this.send("Emulation.setDeviceMetricsOverride", {
      width,
      height,
      deviceScaleFactor: 1,
      mobile: false,
    });
    await sleep(350);
  }

  async screenshot(name) {
    const { data } = await this.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
    writeFileSync(`${OUT}${name}.png`, Buffer.from(data, "base64"));
    return `${OUT}${name}.png`;
  }

  async click(selector) {
    return this.evaluate(`(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) throw new Error("missing selector: " + ${JSON.stringify(selector)});
      el.click();
      return true;
    })()`);
  }

  async waitFor(expression, timeout = 6000) {
    const start = Date.now();
    while (Date.now() - start < timeout) {
      const ok = await this.evaluate(expression);
      if (ok) return true;
      await sleep(120);
    }
    return false;
  }

  takeErrors() {
    const errors = this.errors.splice(0);
    const failed = this.failedRequests.splice(0).filter((item) => !/chrome:|devtools:/.test(item));
    return { errors, failed };
  }
}

const results = [];
function record(name, info = {}) {
  results.push({ name, ...info });
  console.log(JSON.stringify({ name, ...info }));
}

async function screenshotPage(cdp, page, theme, width = 1440, height = 900) {
  await cdp.viewport(width, height);
  await cdp.navigate(`${BASE}?theme=${theme}&page=${page}`);
  const title = await cdp.evaluate("document.querySelector('.topbar-title')?.textContent || ''");
  const navActive = await cdp.evaluate("document.querySelector('.nav-item[aria-current=\"page\"] .nav-text')?.textContent || ''");
  const bodyText = await cdp.evaluate("document.body.innerText.length");
  const path = await cdp.screenshot(`${page}-${theme}${width === 1024 ? "-1024" : ""}`);
  const { errors, failed } = cdp.takeErrors();
  record(`page:${page}:${theme}:${width}`, { title, navActive, textLength: bodyText, path, errors, failed });
}

async function main() {
  await waitForDevtools();
  const target = await openTarget();
  const cdp = new CDP(target.webSocketDebuggerUrl);
  await cdp.send("Page.enable");
  await cdp.send("Runtime.enable");
  await cdp.send("Log.enable");
  await cdp.send("Network.enable");

  const pages = ["overview", "profiles", "keymap", "lighting", "performance", "settings"];
  for (const theme of ["dark", "light"]) {
    for (const page of pages) {
      await screenshotPage(cdp, page, theme);
    }
  }
  await screenshotPage(cdp, "overview", "dark", 1024, 900);

  // --- keymap drawer ------------------------------------------------------
  await cdp.viewport(1440, 900);
  await cdp.navigate(`${BASE}?theme=dark&page=keymap`);
  await cdp.click('.key[data-slot="48"]');
  await sleep(650);
  const drawerVisible = await cdp.evaluate("Boolean(document.querySelector('.drawer'))");
  const drawerTitle = await cdp.evaluate("document.querySelector('.drawer-title')?.textContent || ''");
  await cdp.screenshot("keymap-drawer-dark");
  // pick the first real action in the keyboard tab (tab already keyboard if remapped)
  await cdp.click('#tab-keyboard').catch(() => {});
  await sleep(300);
  const rows = await cdp.evaluate("document.querySelectorAll('.key-editor-list .action-row').length");
  await cdp.evaluate(`(() => {
    const rows = [...document.querySelectorAll('.key-editor-list .action-row')];
    const target = rows.find((row) => !row.getAttribute('aria-selected') || row.getAttribute('aria-selected') === 'false');
    target?.click();
    return true;
  })()`);
  await sleep(900);
  const saveStatus = await cdp.evaluate("document.querySelector('.save-status [data-save-label]')?.textContent || ''");
  const dirtyChip = await cdp.evaluate("!document.querySelector('.dirty-chip')?.classList.contains('hidden')");
  await cdp.screenshot("keymap-drawer-action-dark");
  await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await sleep(400);
  const drawerClosed = await cdp.evaluate("!document.querySelector('.drawer')");
  const { errors: keymapErrors, failed: keymapFailed } = cdp.takeErrors();
  record("interaction:keymap", { drawerVisible, drawerTitle, rows, saveStatus, dirtyChip, drawerClosed, errors: keymapErrors, failed: keymapFailed });

  // --- SOCD pairing hint (A + D) -----------------------------------------
  await cdp.navigate(`${BASE}?theme=dark&page=keymap`);
  await sleep(800);
  await cdp.click('.key[data-slot="49"]');
  await sleep(500);
  await cdp.click("#tab-socd");
  await sleep(400);
  const socdRows = await cdp.evaluate(
    "document.querySelectorAll('.key-editor-list button.action-row').length"
  );
  await cdp.evaluate(`(() => {
    const rows = [...document.querySelectorAll('.key-editor-list button.action-row')];
    rows[2]?.click();
    return true;
  })()`);
  await sleep(500);
  const socdSingleHint = await cdp.evaluate(
    "document.querySelector('.key-editor-list .action-group-label')?.textContent || ''"
  );
  await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await sleep(700);
  await cdp.click('.key[data-slot="51"]');
  await sleep(500);
  await cdp.click("#tab-socd");
  await sleep(400);
  await cdp.evaluate(`(() => {
    const rows = [...document.querySelectorAll('.key-editor-list button.action-row')];
    rows[2]?.click();
    return true;
  })()`);
  await sleep(700);
  const socdPairedHint = await cdp.evaluate(
    "document.querySelector('.key-editor-list .action-group-label')?.textContent || ''"
  );
  await cdp.screenshot("keymap-socd-dark");
  const { errors: socdErrors, failed: socdFailed } = cdp.takeErrors();
  record("interaction:socd", {
    socdRows,
    socdSingleHint,
    socdPairedHint,
    errors: socdErrors,
    failed: socdFailed,
  });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await sleep(400);

  // --- lighting mode + sync ----------------------------------------------
  await cdp.navigate(`${BASE}?theme=dark&page=lighting`);
  await cdp.click(".mode-grid .mode-card:nth-child(8)");
  await sleep(1100);
  const selectedMode = await cdp.evaluate("document.querySelector('.mode-card[aria-pressed=\"true\"] .mode-name')?.textContent || ''");
  const syncText = await cdp.evaluate("document.querySelector('.lighting-sync .sync-status')?.textContent || ''");
  await cdp.screenshot("lighting-mode-dark");
  const { errors: lightErrors, failed: lightFailed } = cdp.takeErrors();
  record("interaction:lighting", { selectedMode, syncText, errors: lightErrors, failed: lightFailed });

  // --- external lighting override banner ----------------------------------
  await cdp.navigate(`${BASE}?theme=dark&page=lighting&lighting=off`);
  await sleep(900);
  // --- heartbeat sub-modes (mode 0xFE) ------------------------------------
  await cdp.evaluate(`(() => {
    const card = [...document.querySelectorAll('.mode-card')]
      .find((item) => item.getAttribute('aria-label') === '灯效 心动时刻');
    card?.click();
    return Boolean(card);
  })()`);
  await sleep(500);
  const heartbeatLabels = await cdp.evaluate(
    "document.querySelector('.submode-row')?.textContent || ''"
  );
  const heartbeatModes = await cdp.evaluate(
    "document.querySelectorAll('.submode-row .segmented button').length"
  );
  const { errors: heartbeatErrors, failed: heartbeatFailed } = cdp.takeErrors();
  record("interaction:lighting-heartbeat", {
    heartbeatModes,
    hasHeart: heartbeatLabels.includes('心形呼吸'),
    errors: heartbeatErrors,
    failed: heartbeatFailed,
  });

  // --- external lighting override banner ----------------------------------
  await cdp.navigate(`${BASE}?theme=dark&page=lighting&lighting=off`);
  await sleep(900);
  const lightingOverrideText = await cdp.evaluate(
    "document.body.innerText.includes('灯效已被外部程序关闭')"
  );
  await cdp.screenshot("lighting-override-dark");
  await cdp.evaluate(`(() => {
    const btn = [...document.querySelectorAll('button')]
      .find((item) => item.textContent.includes('恢复灯效'));
    btn?.click();
    return Boolean(btn);
  })()`);
  await sleep(1000);
  const lightingRestored = await cdp.evaluate(
    "!document.body.innerText.includes('灯效已被外部程序关闭')"
  );
  const { errors: overrideErrors, failed: overrideFailed } = cdp.takeErrors();
  record("interaction:lighting-override", {
    lightingOverrideText,
    lightingRestored,
    errors: overrideErrors,
    failed: overrideFailed,
  });

  // --- profile modal ------------------------------------------------------
  await cdp.navigate(`${BASE}?theme=dark&page=profiles`);
  await cdp.click(".profiles-toolbar .btn-primary");
  await sleep(500);
  const modalOpen = await cdp.evaluate("Boolean(document.querySelector('.dialog'))");
  const modalTitle = await cdp.evaluate("document.querySelector('.dialog-title')?.textContent || ''");
  await cdp.screenshot("profile-modal-dark");
  const { errors: modalErrors, failed: modalFailed } = cdp.takeErrors();
  record("interaction:profile-modal", { modalOpen, modalTitle, errors: modalErrors, failed: modalFailed });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await sleep(300);

  // --- performance reset modal -------------------------------------------
  await cdp.navigate(`${BASE}?theme=dark&page=performance`);
  await cdp.evaluate(`(() => {
    const buttons = [...document.querySelectorAll('.danger-card button')];
    buttons.find((btn) => btn.textContent.includes('恢复出厂设置'))?.click();
    return true;
  })()`);
  await sleep(500);
  const resetModal = await cdp.evaluate("document.querySelector('.dialog-title')?.textContent || ''");
  const resetDisabled = await cdp.evaluate("document.querySelector('.dialog-foot .btn-danger')?.disabled ?? null");
  await cdp.screenshot("performance-reset-modal-dark");
  const { errors: perfErrors, failed: perfFailed } = cdp.takeErrors();
  record("interaction:factory-reset", { resetModal, resetDisabled, errors: perfErrors, failed: perfFailed });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });

  // --- settings theme switch ---------------------------------------------
  await cdp.navigate(`${BASE}?theme=light&page=settings`);
  const themeBefore = await cdp.evaluate("document.documentElement.dataset.theme");
  await cdp.evaluate(`(() => {
    const buttons = [...document.querySelectorAll('.settings-card .segmented button')];
    buttons.find((btn) => btn.textContent.includes('深色'))?.click();
    return true;
  })()`);
  await sleep(900);
  const themeAfter = await cdp.evaluate("document.documentElement.dataset.theme");
  await cdp.screenshot("settings-theme-dark");
  const { errors: setErrors, failed: setFailed } = cdp.takeErrors();
  record("interaction:theme", { themeBefore, themeAfter, errors: setErrors, failed: setFailed });

  // --- disconnected + daemon-off states ----------------------------------
  await cdp.viewport(1440, 900);
  await cdp.navigate(`${BASE}?theme=dark&page=overview&disconnected=1`);
  const disconnectedText = await cdp.evaluate("document.querySelector('.hero-empty')?.innerText?.slice(0, 80) || document.querySelector('.hero')?.innerText?.slice(0, 80) || ''");
  await cdp.screenshot("overview-disconnected-dark");
  const { errors: discErrors, failed: discFailed } = cdp.takeErrors();
  record("state:disconnected", { disconnectedText, errors: discErrors, failed: discFailed });

  await cdp.navigate(`${BASE}?theme=dark&page=settings&daemon=off`);
  const daemonDownText = await cdp.evaluate("document.body.innerText.includes('守护进程未运行')");
  await cdp.screenshot("settings-daemon-off-dark");
  const { errors: daemonErrors, failed: daemonFailed } = cdp.takeErrors();
  record("state:daemon-off", { daemonDownText, errors: daemonErrors, failed: daemonFailed });

  // --- dedicated disable-key tab ------------------------------------------
  await cdp.navigate(`${BASE}?theme=dark&page=keymap`);
  await sleep(800);
  await cdp.click('.key[data-slot="100"]');
  await sleep(500);
  const hasDisableTab = await cdp.evaluate(
    "Boolean(document.querySelector('#tab-disabled'))"
  );
  await cdp.click("#tab-disabled");
  await sleep(400);
  const disableRows = await cdp.evaluate(
    "document.querySelectorAll('.key-editor-list button.action-row').length"
  );
  await cdp.evaluate(`(() => {
    document.querySelector('.key-editor-list button.action-row')?.click();
    return true;
  })()`);
  await sleep(500);
  const disableCurrent = await cdp.evaluate(
    "document.querySelector('.key-editor-list button.action-row.is-current')?.textContent || ''"
  );
  const { errors: disableErrors, failed: disableFailed } = cdp.takeErrors();
  record("interaction:disable-key", {
    hasDisableTab,
    disableRows,
    selected: disableCurrent.includes('禁用此键'),
    errors: disableErrors,
    failed: disableFailed,
  });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await sleep(400);

  // --- SOCD multi-pair editor ---------------------------------------------
  await cdp.navigate(`${BASE}?theme=dark&page=keymap`);
  await sleep(800);
  await cdp.click('.key[data-slot="49"]');
  await sleep(500);
  await cdp.click("#tab-socd");
  await sleep(500);
  const socdModes = await cdp.evaluate(
    "document.querySelectorAll('.key-editor-list button.action-row').length"
  );
  const peerOptions = await cdp.evaluate(
    "document.querySelectorAll('.key-editor-list select option').length"
  );
  await cdp.evaluate(`(() => {
    const rows = [...document.querySelectorAll('.key-editor-list button.action-row')];
    rows[3]?.click();
    return true;
  })()`);
  await sleep(400);
  await cdp.evaluate(`(() => {
    const select = document.querySelector('.key-editor-list select');
    if (!select) return false;
    select.value = '51';
    select.dispatchEvent(new Event('change', { bubbles: true }));
    return true;
  })()`);
  await sleep(900);
  const socdPaired = await cdp.evaluate(
    "document.querySelector('.key-editor-list .action-group-label')?.textContent || ''"
  );
  await cdp.screenshot("keymap-socd-paired-dark");
  const { errors: socdEditorErrors, failed: socdEditorFailed } = cdp.takeErrors();
  record("interaction:socd-editor", {
    socdModes,
    peerOptions,
    paired: socdPaired.includes('已与「D」配对'),
    socdPaired,
    errors: socdEditorErrors,
    failed: socdEditorFailed,
  });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await sleep(400);

  // --- software update card ------------------------------------------------
  await cdp.navigate(`${BASE}?theme=dark&page=settings&update=available`);
  await sleep(900);
  await cdp.evaluate(`(() => {
    const btn = [...document.querySelectorAll('.settings-card button')]
      .find((item) => item.textContent.includes('检查更新'));
    btn?.click();
    return Boolean(btn);
  })()`);
  await sleep(1200);
  const updateAvailableText = await cdp.evaluate(
    "document.body.innerText.includes('发现新版本')"
  );
  await cdp.screenshot("settings-update-dark");
  await cdp.evaluate(`(() => {
    const btn = [...document.querySelectorAll('.settings-card button')]
      .find((item) => item.textContent.includes('下载并安装'));
    btn?.click();
    return Boolean(btn);
  })()`);
  await sleep(1600);
  const updateInstalledText = await cdp.evaluate(
    "document.body.innerText.includes('更新已安装')"
  );
  const updateRestartVisible = await cdp.evaluate(
    "document.body.innerText.includes('重启界面')"
  );
  const { errors: updateErrors, failed: updateFailed } = cdp.takeErrors();
  record("interaction:update", {
    updateAvailableText,
    updateInstalledText,
    updateRestartVisible,
    errors: updateErrors,
    failed: updateFailed,
  });

  // --- profile quick switch menu -----------------------------------------
  await cdp.navigate(`${BASE}?theme=dark&page=overview`);
  await cdp.click(".profile-switch-btn");
  await sleep(350);
  const menuItems = await cdp.evaluate("document.querySelectorAll('.profile-menu-item').length");
  await cdp.screenshot("profile-menu-dark");
  const { errors: menuErrors, failed: menuFailed } = cdp.takeErrors();
  record("interaction:profile-menu", { menuItems, errors: menuErrors, failed: menuFailed });

  // --- selection must NOT write the keyboard; apply must ------------------
  const nameBefore = await cdp.evaluate(
    "document.querySelector('.profile-switch-name')?.textContent || ''"
  );
  await cdp.evaluate(`(() => {
    const items = [...document.querySelectorAll('.profile-menu-item')];
    const target = items.find((item) => item.textContent.includes('CS模式'));
    target?.click();
    return Boolean(target);
  })()`);
  await sleep(900);
  const nameAfterSelect = await cdp.evaluate(
    "document.querySelector('.profile-switch-name')?.textContent || ''"
  );
  const dirtyAfterSelect = await cdp.evaluate(
    "!document.querySelector('.dirty-chip').classList.contains('hidden')"
  );
  const stillOldOnKeyboard = await cdp.evaluate(
    "document.body.innerText.includes('键盘当前仍是「默认方案」')"
  );
  await cdp.screenshot("profile-select-dark");
  await cdp.click(".apply-btn");
  await sleep(1400);
  const dirtyAfterApply = await cdp.evaluate(
    "!document.querySelector('.dirty-chip').classList.contains('hidden')"
  );
  const writtenAfterApply = await cdp.evaluate(
    "document.body.innerText.includes('已写入键盘')"
  );
  const nameAfterApply = await cdp.evaluate(
    "document.querySelector('.profile-switch-name')?.textContent || ''"
  );
  const { errors: selectErrors, failed: selectFailed } = cdp.takeErrors();
  record("interaction:select-apply", {
    nameBefore,
    nameAfterSelect,
    dirtyAfterSelect,
    stillOldOnKeyboard,
    nameAfterApply,
    dirtyAfterApply,
    writtenAfterApply,
    errors: selectErrors,
    failed: selectFailed,
  });

  await cdp.send("Target.closeTarget", { targetId: target.id }).catch(() => {});
  await sleep(300);
  chrome.kill("SIGKILL");
  const summary = {
    total: results.length,
    withErrors: results.filter((r) => (r.errors?.length || 0) > 0 || (r.failed?.length || 0) > 0).length,
    results,
  };
  writeFileSync(`${OUT}../report.json`, JSON.stringify(summary, null, 2));
  console.log("SUMMARY", JSON.stringify({ total: summary.total, withErrors: summary.withErrors }));
}

main().catch(async (err) => {
  console.error("VERIFY FAILED", err);
  try {
    chrome.kill("SIGKILL");
  } catch {}
  process.exitCode = 1;
});
