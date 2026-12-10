// Read the live release sidebar after the shared journey has opened Research Atlas.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { join } from "node:path";

const [profile] = process.argv.slice(2);
const [port] = (await readFile(join(profile, "state", "DevToolsActivePort"), "utf8")).split("\n");
assert.match(port, /^\d+$/);
const pages = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();

function collect() {
  const sidebar = document.querySelector(".fm-sidebar");
  if (!sidebar) return null;
  const origin = sidebar.getBoundingClientRect();
  const parts = {
    icon: ":scope > :is(.fm-sidebar-icon, .fm-folder-identity, .fm-update-mark)",
    glyph: ":scope > :is(.fm-sidebar-icon, .fm-folder-identity, .fm-update-mark) > :is(svg, .fm-ic, .fm-update-dot)",
    title: ":scope > :is(.fm-sidebar-name, .fm-update-label), .fm-chat-name",
    detail: ".fm-chat-folder",
  };
  const box = element => {
    const { x, y, width, height } = element.getBoundingClientRect();
    return [x - origin.x, y - origin.y, width, height];
  };
  const identify = element => element.getAttribute("aria-label") || element.innerText.trim();
  const glyphBox = element => {
    const [x, y, width, height] = box(element);
    if (!element.matches(".fm-ic-folder")) return [x, y, width, height];
    const tab = parseFloat(getComputedStyle(element, "::before").top);
    return [x, y + tab, width, height - tab];
  };
  const folderArtwork = [...sidebar.querySelectorAll(".fm-ic-folder")].map(element => {
    const shell = getComputedStyle(element);
    const tab = getComputedStyle(element, "::before");
    const front = getComputedStyle(element, "::after");
    return {
      name: identify(element.closest("button")),
      base: shell.getPropertyValue("--fold-base").trim(),
      box: glyphBox(element),
      body: shell.backgroundColor,
      tab: { fill: tab.backgroundColor, width: tab.width, height: tab.height, top: tab.top,
             radius: tab.borderRadius },
      front: { fill: front.backgroundColor, top: front.top, radius: front.borderRadius,
               highlight: front.boxShadow },
    };
  });
  const typography = element => {
    const style = getComputedStyle(element);
    return { color: style.color, fontWeight: style.fontWeight, fontSize: style.fontSize };
  };
  const controls = [...sidebar.querySelectorAll(
    "button, .fm-sidebar-heading, .fm-sidebar-heading > span, .fm-sidebar-scroll, .fm-sidebar-foot",
  )].map(element => {
    const style = getComputedStyle(element);
    const control = { name: identify(element), classes: element.className, box: box(element),
                      opacity: Number(style.opacity), paddingLeft: style.paddingLeft,
                      ...typography(element) };
    if (element.matches(".fm-sidebar-heading > span")) control.part = "heading-title";
    for (const [part, selector] of Object.entries(parts)) {
      const child = element.querySelector(selector);
      if (child) control[part] = part === "glyph" ? glyphBox(child) : box(child);
    }
    if (element.matches(".fm-chats-disclosure")) control.glyph = box(element.querySelector("svg"));
    return control;
  });
  const surface = (container, selectors) => [...container.querySelectorAll(selectors)].map(element => {
    const glyph = element.querySelector("svg");
    return { name: identify(element), classes: element.className, box: box(element),
             ...typography(element), ...(glyph ? { glyph: box(glyph), glyphColor: getComputedStyle(glyph).color } : {}) };
  });
  const toolbar = document.querySelector(".fm-toolbar");
  const info = document.querySelector(".fm-panel");
  const browser = toolbar.querySelector('[aria-label="Browser"]')?.parentElement;
  return {
    scale: getComputedStyle(sidebar).getPropertyValue("--fm-scale"), width: origin.width,
    origin: [origin.x, origin.y], controls, folderArtwork,
    toolbar: surface(toolbar, "button, .fm-search, .fm-title, .fm-title-text"),
    browserSlot: browser ? browser.getBoundingClientRect().width + parseFloat(getComputedStyle(toolbar).gap) : 0,
    info: info ? surface(info, ".fm-seg-b, .fm-pv, .fm-pv-name, .fm-size-link, .fm-info-tile, .fm-automations-h > button, .fm-crow-btn, .fm-suggest, .fm-send, .fm-field") : [],
  };
}

for (const page of pages.filter(page => page.type === "page" && page.url.startsWith("amplefile-desktop://app"))) {
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  const result = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(Error("Timed out reading the sidebar")), 25000);
    socket.addEventListener("open", () => socket.send(JSON.stringify({
      id: 1, method: "Runtime.evaluate",
      params: { returnByValue: true, expression: `(${collect})()` },
    })));
    socket.addEventListener("message", ({ data }) => {
      const response = JSON.parse(data);
      if (response.id !== 1) return;
      clearTimeout(timer);
      if (response.error || response.result.exceptionDetails) reject(Error(JSON.stringify(response)));
      else resolve(response.result.result.value);
    });
    socket.addEventListener("error", reject);
  }).finally(() => socket.close());
  if (result) {
    console.log(JSON.stringify(result));
    process.exit(0);
  }
}
throw Error("The released sidebar was not found");
