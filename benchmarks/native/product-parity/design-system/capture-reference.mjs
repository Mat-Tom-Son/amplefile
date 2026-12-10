// Read the shipped renderer over its private DevTools socket.
import assert from "node:assert/strict";
import { spawn, execFile } from "node:child_process";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { promisify } from "node:util";

const run = promisify(execFile);
const [release, out] = process.argv.slice(2);
const state = process.env.AMPLEFILE_DESKTOP_STATE_DIR;
const folder = join(process.env.HOME, "Project Notes");
const nested = join(folder, "Drafts");
await mkdir(nested, { recursive: true });
for (const file of ["Budget.csv", "Meeting notes.txt", "Quarterly plan.md"]) {
  await writeFile(join(folder, file), "Geometry capture fixture\n");
}
const logs = [];
const app = spawn(release, ["--disable-gpu", "--ozone-platform=x11", "--remote-debugging-port=0", folder], {
  detached: true, stdio: ["ignore", "pipe", "pipe"],
});
app.stdout.on("data", chunk => logs.push(String(chunk)));
app.stderr.on("data", chunk => logs.push(String(chunk)));
let socket;

async function until(probe, description) {
  for (let i = 0; i < 100; i++) {
    const result = await probe();
    if (result) return result;
    if (app.exitCode !== null || app.signalCode !== null) break;
    await delay(250);
  }
  throw Error(`Timed out waiting for ${description}\n${logs.join("")}`);
}

try {
  const page = await until(async () => {
    try {
      const port = (await readFile(join(state, "DevToolsActivePort"), "utf8")).split("\n")[0];
      const response = await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(1000) });
      return (await response.json()).find(item => item.type === "page" && item.url.startsWith("amplefile-desktop://app/index.html"));
    } catch {
      return null;
    }
  }, "the 0.4.1 renderer");
  socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    socket.addEventListener("open", resolve, { once: true });
    socket.addEventListener("error", reject, { once: true });
  });
  let id = 0;
  const pending = new Map();
  socket.addEventListener("message", event => {
    const message = JSON.parse(event.data);
    pending.get(message.id)?.(message);
  });
  const cdp = (method, params = {}) => new Promise((resolve, reject) => {
    const request = ++id;
    const timer = setTimeout(() => {
      pending.delete(request);
      reject(Error(`DevTools timed out in ${method}`));
    }, 12000);
    pending.set(request, message => {
      clearTimeout(timer);
      pending.delete(request);
      if (message.error) reject(Error(JSON.stringify(message.error)));
      else resolve(message.result);
    });
    socket.send(JSON.stringify({ id: request, method, params }));
  });
  const evalJs = async (expression, ...args) => {
    const result = await cdp("Runtime.evaluate", {
      expression: `(${expression})(...${JSON.stringify(args)})`, awaitPromise: true, returnByValue: true,
    });
    assert.ok(!result.exceptionDetails, result.result.description);
    return result.result.value;
  };
  await until(() => evalJs(() => Boolean(document.querySelector(".fm-shell"))), "the file window");
  assert.equal(await evalJs(() => window.ampleFileDesktop.app.version), "0.4.1");
  const fixture = new URL(page.url);
  fixture.search = "?fixture=connected-folder&platform=linux&appUpdates=codex,pi";
  await cdp("Page.navigate", { url: fixture.href });
  await cdp("Emulation.setDeviceMetricsOverride", {
    width: 1280, height: 800, deviceScaleFactor: 1, mobile: false,
  });
  const present = selector => evalJs(selector => Boolean(document.querySelector(selector)?.getClientRects().length), selector);
  const wait = selector => until(() => present(selector), selector);
  await wait(".fm-chat-row");
  const click = async (selector, label) => {
    assert.ok(await evalJs((selector, label) => {
      const hit = [...document.querySelectorAll(selector)].find(node =>
        node.getClientRects().length && (!label || (node.getAttribute("aria-label") ?? node.textContent.trim()) === label));
      hit?.click();
      return Boolean(hit);
    }, selector, label), `Cannot click ${selector} ${label ?? ""}`);
  };
  const select = async (label, value) => {
    await evalJs((label, value) => {
      const field = document.querySelector(`select[aria-label="${label}"]`);
      field.value = value;
      field.dispatchEvent(new Event("change", { bubbles: true }));
    }, label, value);
  };
  const key = async (key, code, windowsVirtualKeyCode) => {
    for (const type of ["keyDown", "keyUp"]) {
      await cdp("Input.dispatchKeyEvent", { type, key, code, windowsVirtualKeyCode });
    }
  };
  const escape = () => key("Escape", "Escape", 27);
  const list = [".fm-list-head", ".fm-col", ".fm-sort-arrow", ".fm-rows", ".fm-row",
    ".fm-row.is-selected", ".fm-cell", ".fm-row-icon", ".fm-row-name"];
  const path = [".fm-pathbar", ".fm-goto-button", ".fm-crumbs", ".fm-crumb", ".fm-crumb-sep", ".fm-status"];
  const selectors = {
    fileList: [...list, ...path],
    fileIcons: [".fm-grid", ".fm-grid-row", ".fm-tile", ".fm-tile-icon", ".fm-tile-caption",
      ".fm-tile-name", ".fm-tile.is-selected .fm-tile-name", ...path],
    folderTabs: [".fm-tab-bar", ".fm-tab-list", ".fm-tab", ".fm-tab-main", ".fm-tab-icon",
      ".fm-tab-title", ".fm-tab-close", ".fm-round-tool"],
    search: [".fm-scope", ".fm-pill", ".fm-search-note", ".fm-ask-row", ".fm-best", ".fm-best-h",
      ".fm-best-hit", ".fm-best-icon", ".fm-best-text", ".fm-best-meta", ".fm-best-excerpt", ...list, ...path],
    searchText: [".fm-col-match mark"],
    recents: [...list, ...path, ".fm-empty"],
    info: [
      ".fm-toolbar", ".fm-capsule", ".fm-tool", ".fm-tool svg", ".fm-search", ".fm-sidebar",
      ".fm-sidebar-heading", ".fm-heading-add", ".fm-heading-add svg", ".fm-chats-disclosure",
      ".fm-sidebar-item", ".fm-sidebar-name", ".fm-sidebar-node", ".fm-sidebar-caret",
      ".fm-sidebar-icon", ".fm-chat-row", ".fm-chat-lines", ".fm-chat-name", ".fm-chat-folder",
      ".fm-update", ".fm-update-button", ".fm-update-hide", ".fm-update-mark", ".fm-update-dot",
      ".fm-update-label", ".fm-row", ".fm-row-name", ".fm-info-tiles", ".fm-info-tile", ".fm-info-tile svg",
      ".fm-automations", ".fm-card", ".fm-crow", ".fm-automation-name", ".fm-sw", ".fm-sw-knob",
      ".fm-comp", ".fm-suggests", ".fm-suggest", ".fm-suggest span", ".fm-suggest svg", ".fm-field",
      ".fm-field input", ".fm-send", ".composer-panel-meta",
    ],
    nested: [".fm-sidebar-node", ".fm-sidebar-node .fm-sidebar-item", ".fm-sidebar-caret"],
    chat: [".fm-ph", ".fm-ph-t", ".fm-capbtn", ".fm-chat-name", ".fm-chat .composer", ".composer-input-shell",
      ".composer-input-shell textarea", ".composer-panel-meta", ".send-button", ".ui-control"],
    menu: [".fm-menu", ".fm-menu-i", ".fm-menu-sep"],
    contextMenu: [".fm-menu", ".fm-menu-i", ".fm-menu-sep"],
    welcome: [".fm-tour-card", ".fm-tour-content", ".fm-tour .amplefile-lockup",
      ".fm-tour-content > p", ".fm-tour footer", ".fm-tour-dots", ".fm-tour-dots i", ".fm-tour footer button"],
    tourIntro: [".fm-tour-card", ".fm-tour-content", ".fm-tour h2", ".fm-tour-content > p",
      ".fm-tour footer", ".fm-tour footer button"],
    tourModel: [".fm-tour-card", ".fm-tour-model", ".fm-tour-app-list", ".fm-tour .provider-row",
      ".model-catalog-trigger", ".model-catalog-popover", ".model-catalog-search",
      ".model-catalog-list", ".model-catalog-vendor", ".model-catalog-option"],
    infoTip: [".info-tip-button", ".info-tip-note"],
    contextUsage: [".composer-context-menu", ".composer-command-menu-heading",
      ".composer-context-body", ".composer-context-summary", ".composer-context-detail", ".composer-context-compact"],
    composerModels: [".composer-model-menu", ".composer-model-options", ".composer-model-provider",
      ".composer-model-options button", ".composer-model-settings", ".composer-model-filter"],
    notices: [".toast-stack", ".toast", ".toast-icon", ".toast-icon svg", ".toast-text", ".toast-dismiss"],
    item: [".fm-card", ".fm-crow", ".fm-crow-l", ".fm-crow-v", ".fm-capbtn", ".fm-btn"],
    settings: [".settings-window", ".modal-title", ".settings-tab", ".settings-page-title",
      ".appearance-settings-row", ".appearance-settings-row select", ".appearance-settings-save input", ".ui-control"],
    providers: [".settings-window", ".modal-title", ".settings-list-row", ".ui-control"],
    dialog: [".fm-goto-back", ".fm-goto", ".fm-goto-field", ".fm-goto-field input", ".fm-goto-row",
      ".fm-goto-list", ".modal-title", ".ui-control", ".fm-btn"],
    connect: [".text-input-modal", ".modal-title", ".modal-title h2", ".text-input-modal-content",
      ".text-input-modal-footer", ".settings-field", ".settings-field input", ".ui-control"],
    preview: [".fm-preview", ".fm-preview-bar", ".fm-preview-name", ".fm-preview-body",
      ".fm-preview-text", ".fm-btn", ".fm-btn.is-small", ".fm-preview-close"],
    trash: [".fm-trash", ".fm-trash-bar", ".fm-trash-about", ".fm-trash-actions", ".fm-empty",
      ".fm-btn", ".fm-btn.is-danger", ...list, ...path],
  };
  const fixtureData = { release: "linux-0.4.1", viewport: [1280, 800], runs: [] };
  const collect = async (run, name, landmark) => {
    await delay(400);
    const records = await evalJs(selectors => {
      const props = [
        "fontSize", "lineHeight", "fontWeight", "height", "minHeight", "minWidth", "gap",
        "paddingTop", "paddingRight", "paddingBottom", "paddingLeft",
        "marginTop", "marginRight", "marginBottom", "marginLeft",
        "borderTopWidth", "borderRightWidth", "borderBottomWidth", "borderLeftWidth", "borderTopLeftRadius",
        "whiteSpace", "textOverflow", "overflowX", "overflowY",
      ];
      const round = value => Math.round(value * 1000) / 1000;
      return Object.fromEntries(selectors.flatMap(selector => {
        const matches = [...document.querySelectorAll(selector)].filter(node => node.getClientRects().length);
        if (!matches.length) return [];
        return [[selector, matches.map(node => {
          const css = getComputedStyle(node);
          const { x, y, width, height } = node.getBoundingClientRect();
          return {
            label: (node.getAttribute("aria-label") ?? node.textContent).trim().replace(/\s+/g, " ").slice(0, 100),
            classes: node.getAttribute("class") ?? "",
            rect: [x, y, width, height].map(round),
            style: Object.fromEntries([
              ...props,
              ...(selector === ".fm-col-match mark" ? ["backgroundColor"] : []),
              ...(selector === ".fm-preview-text" ? ["fontFamily"] : []),
            ].map(prop => [prop, css[prop]])),
          };
        })]];
      }));
    }, selectors[name]);
    assert.ok(records[landmark]?.length, `Missing ${landmark} in ${name}`);
    const fileStates = ["fileList", "fileIcons", "folderTabs", "search", "recents", "preview", "trash"];
    run.states[name] = fileStates.includes(name)
      ? Object.fromEntries(Object.entries(records).map(([selector, elements]) => [
          selector,
          elements.slice(0, selector.startsWith(".fm-col") ? 4 : 2),
        ]))
      : records;
    if (["info", "nested", "chat", "menu", "settings", "connect", "dialog"].includes(name)) {
      const { data } = await cdp("Page.captureScreenshot", { format: "png" });
      const path = join(out, `${run.theme}-${run.scale}-${name}.png`);
      await writeFile(path, Buffer.from(data, "base64"));
      await runCommand("magick", [path, "-resize", "850x", "-strip", "-colors", "192", path]);
    }
  };
  const runCommand = (command, args) => run(command, args, { timeout: 10000 });

  if (await present(".fm-ph > .fm-capbtn")) await click(".fm-ph > .fm-capbtn");
  for (const theme of ["light", "dark"]) {
    for (const [size, scale] of [["standard", 1], ["large", 1.2]]) {
      const sample = { theme, scale, states: {} };
      fixtureData.runs.push(sample);
      await click(".fm-sidebar-foot > .fm-sidebar-item", "Settings");
      await wait(".appearance-settings");
      await select("Color Mode", theme);
      await select("Text Size", size);
      await select("Motion", "reduce");
      await until(() => evalJs((theme, scale) => {
        const shell = document.querySelector(".layout-file-manager");
        return shell.dataset.theme === theme && Number(getComputedStyle(shell).getPropertyValue("--fm-scale")) === scale;
      }, theme, scale), `${theme} at ${scale}`);
      sample.palette = await evalJs(() => {
        const variables = {
          window: "window", sidebar: "side-solid", panel: "panel", text: "text",
          muted: "text2", subtle: "text3", control: "btn", hover: "btn-hover",
          capsule: "cap", selected: "cap2", stripe: "stripe", accent: "accent",
          link: "link", on_accent: "on-accent", card: "card", card_border: "card-line",
          field: "field", field_border: "field-line", switch_on: "accent", switch_thumb: "on-accent",
        };
        const probe = document.createElement("i");
        probe.hidden = true;
        document.querySelector(".fm-shell").append(probe);
        const context = document.createElement("canvas").getContext("2d");
        const result = Object.fromEntries(Object.entries(variables).map(([name, variable]) => {
          probe.style.color = `var(--fm-${variable})`;
          context.clearRect(0, 0, 1, 1);
          context.fillStyle = getComputedStyle(probe).color;
          context.fillRect(0, 0, 1, 1);
          return [name, [...context.getImageData(0, 0, 1, 1).data]];
        }));
        probe.remove();
        return result;
      });
      await collect(sample, "settings", ".settings-window");
      await click("#settings-tab-ai-providers");
      await collect(sample, "providers", ".ui-control");
      await click("button[aria-label='Close Settings']");
      if (!await present(".fm-sidebar-caret.is-open")) await click(".fm-sidebar-caret");
      await click(".fm-sidebar-node .fm-sidebar-name", "Bathroom remodel");
      await click(".fm-sidebar-node .fm-sidebar-name", "Home projects");
      if (!await present(".fm-info-tile") && await present('.fm-toolbar button[aria-label="Show or hide the panel"][aria-pressed="false"]')) {
        await click('.fm-toolbar button[aria-label="Show or hide the panel"]');
      }
      await wait(".fm-info-tile");
      await collect(sample, "info", ".fm-suggest");
      assert.ok(sample.states.info[".fm-update-button"] && sample.states.info[".fm-sw"], "Missing update or Automations fixture");
      await click(".fm-sidebar-node .fm-sidebar-name", "Bathroom remodel");
      await collect(sample, "nested", ".fm-sidebar-node .fm-sidebar-item");
      await click(".fm-sidebar-node .fm-sidebar-name", "Home projects");
      await click(".fm-chat-row .fm-chat-name", "Draft a reply to the contractor");
      await collect(sample, "chat", ".composer-input-shell");
      if (await present(".conversation-context-meter")) {
        await click(".conversation-context-meter");
        await collect(sample, "contextUsage", ".composer-context-menu");
        await escape();
      }
      if (await present(".composer-model-chip.configured")) {
        await click(".composer-model-chip.configured");
        await collect(sample, "composerModels", ".composer-model-menu");
        await escape();
      }
      await click(".fm-ph > .fm-capbtn");
      await click(".fm-toolbar button[aria-label='Action']");
      await collect(sample, "menu", ".fm-menu-i");
      await escape();
      await evalJs(() => {
        const name = [...document.querySelectorAll(".fm-row-name")]
          .find(node => node.textContent.trim() === "weekend checklist.md");
        const { x, y, width, height } = name.getBoundingClientRect();
        name.dispatchEvent(new MouseEvent("contextmenu", {
          bubbles: true, button: 2, clientX: x + width / 2, clientY: y + height / 2,
        }));
      });
      await collect(sample, "contextMenu", ".fm-menu-i");
      await click(".fm-menu-i", "Copy File Path");
      await collect(sample, "notices", ".toast");
      await click(".fm-toolbar button[aria-label='Action']");
      await click(".fm-menu-i", "Customize Connected Folder");
      await wait("#folder-appearance-section-worker");
      await evalJs(() => document.querySelector("#folder-appearance-section-worker").scrollIntoView());
      await click(".info-tip-button", "About Instructions");
      await collect(sample, "infoTip", ".info-tip-note");
      await click('button[aria-label="Close Customize Connected Folder"]');
      await click(".fm-heading-add", "Add a Connected Folder");
      await click(".fm-menu-i", "New Connected Folder…");
      await collect(sample, "connect", ".text-input-modal-footer");
      await click(".text-input-modal-footer button", "Cancel");
      await click(".fm-row");
      await collect(sample, "item", ".fm-crow");
      await collect(sample, "fileList", ".fm-row.is-selected");
      await click('button[aria-label="Icons"]');
      await click(".fm-tile-name", "weekend checklist.md");
      await collect(sample, "fileIcons", ".fm-tile.is-selected .fm-tile-name");
      await click('button[aria-label="List"]');
      await evalJs(() => {
        const input = document.querySelector(".fm-search input");
        input.focus();
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(input, "weekend");
        input.dispatchEvent(new Event("input", { bubbles: true }));
      });
      await collect(sample, "search", ".fm-scope");
      await evalJs(() => {
        const input = document.querySelector(".fm-search input");
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(input, "drawer slides");
        input.dispatchEvent(new Event("input", { bubbles: true }));
      });
      await wait(".fm-col-match mark");
      await collect(sample, "searchText", ".fm-col-match mark");
      await click('button[aria-label="Clear search"]');
      await escape();
      await click(".fm-row-name", "weekend checklist.md");
      await key(" ", "Space", 32);
      await collect(sample, "preview", ".fm-btn.is-small");
      await escape();
      await click("button[aria-label='Go to Folder']");
      await collect(sample, "dialog", ".fm-goto-back");
      await escape();
      await click(".fm-sidebar-item", "Trash");
      await collect(sample, "trash", ".fm-btn.is-danger");
      sample.palette.danger = await evalJs(() => {
        const context = document.createElement("canvas").getContext("2d");
        context.fillStyle = getComputedStyle(document.querySelector(".fm-btn.is-danger")).color;
        context.fillRect(0, 0, 1, 1);
        return [...context.getImageData(0, 0, 1, 1).data];
      });
      await click(".fm-sidebar-item", "Recents");
      await collect(sample, "recents", ".fm-list-head");
      await click(".fm-sidebar-node .fm-sidebar-name", "Home projects");
      await cdp("Input.dispatchKeyEvent", {
        type: "keyDown", key: "t", code: "KeyT", windowsVirtualKeyCode: 84, modifiers: 2,
      });
      await cdp("Input.dispatchKeyEvent", {
        type: "keyUp", key: "t", code: "KeyT", windowsVirtualKeyCode: 84, modifiers: 2,
      });
      await collect(sample, "folderTabs", ".fm-tab");
      await click('.fm-tab.is-on .fm-tab-close');
      await click(".fm-sidebar-foot > .fm-sidebar-item", "Settings");
      await click("#settings-tab-about");
      await click(".settings-window button", "Take the Tour");
      await collect(sample, "welcome", ".fm-tour-card");
      await click(".fm-tour footer button", "Start Tour");
      await collect(sample, "tourIntro", ".fm-tour-card");
      await click(".fm-tour footer .is-primary", "Next");
      await wait('.fm-tour[data-step="folders"]');
      await click(".fm-tour footer .is-primary", "Next");
      await wait(".fm-tour .model-catalog-trigger");
      await click(".fm-tour .model-catalog-trigger");
      await collect(sample, "tourModel", ".model-catalog-popover");
      await escape();
      await escape();
    }
  }

  const json = JSON.stringify(fixtureData, null, 2).replace(
    /^( +)\{\n +"label":.*?\n\1\}(?=,?$)/gms,
    (match, indent) => indent + JSON.stringify(JSON.parse(match)),
  );
  await writeFile(join(out, "linux-0.4.1-geometry.json"), json + "\n");

} finally {
  socket?.close();
  try { process.kill(-app.pid, "SIGTERM"); } catch (error) { if (error.code !== "ESRCH") throw error; }
  await Promise.race([new Promise(resolve => app.once("exit", resolve)), delay(1500)]);
  try { process.kill(-app.pid, "SIGKILL"); } catch (error) { if (error.code !== "ESRCH") throw error; }
}
