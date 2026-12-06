import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { locks } from "node:worker_threads";
import { createDomHarness } from "./support/dom.js";
import { createElement, createFileManagerHarness } from "./support/file-manager.js";
import { firstTourStep, tourDoneKey, useProductTour } from "../web-local/src/components/file-manager/product-tour.js";

async function mount(t: test.TestContext, query = "") {
  const { dom, requests } = await createFileManagerHarness(t, undefined, {}, `http://localhost/?fixture=connected-folder&tour=1${query}`);
  Object.defineProperty(globalThis, "localStorage", { value: window.localStorage, configurable: true });
  t.after(() => { Reflect.deleteProperty(globalThis, "localStorage"); });
  const motion = Object.assign(new window.EventTarget(), { matches: false });
  window.matchMedia = (query => query.includes("reduced-motion") ? motion : Object.assign(new window.EventTarget(), { matches: false })) as typeof window.matchMedia;
  window.localStorage.setItem("amplefile.file-manager.panel.v1", "false");
  window.localStorage.setItem("amplefile.file-manager.chats-folded.v1", "true");
  const { App } = await import("../web-local/src/App.js");
  await dom.render(createElement(App));
  const title = () => document.querySelector("#fm-tour-title")?.textContent;
  await dom.waitFor(() => title() === "AmpleFile");
  const button = (label: string, root: ParentNode = document) => [...root.querySelectorAll("button")].find(b => b.textContent?.trim() === label);
  const click = async (label: string) => {
    const b = button(label, document.querySelector(".fm-tour-card") ?? document);
    assert.ok(b && !b.disabled, label);
    await dom.act(() => b.click());
    await dom.settle();
  };
  return { dom, button, click, title, requests, motion };
}

test("two restored windows offer first launch once between them", async t => {
  const dom = await createDomHarness("http://localhost");
  t.after(() => dom.cleanup());
  Object.defineProperty(window.navigator, "locks", { value: locks });
  document.hasFocus = () => true;
  function WindowTour() {
    const tour = useProductTour(false);
    return tour.step && createElement("button", { onClick: tour.finish }, "Skip");
  }
  await dom.render(createElement("div", null, createElement(WindowTour), createElement(WindowTour)));
  await dom.waitFor(() => document.querySelectorAll("button").length === 1);
  await dom.act(() => document.querySelector("button")!.click());
  await dom.settle();
  assert.equal(window.localStorage.getItem(tourDoneKey), "true");
  assert.equal(document.querySelectorAll("button").length, 0);
});

test("the tour runs over the file manager, reveals each target, and replays from About", async t => {
  const { dom, click, title, button, requests } = await mount(t);
  const cardFocused = () => document.activeElement?.matches(".fm-tour-card");
  assert.equal(cardFocused(), true);
  assert.ok(document.querySelector(".fm-title-text")?.textContent);
  await click("Start Tour");
  for (const [expected, target] of [
    ["Connected Folders", "#fm-connected-folders-heading"],
    ["AI Agent App", ".fm-comp .composer-model-chip"],
    ["Message the Worker", 'input[aria-label="Message the Worker"]'],
    ["Chats", '.fm-chats-disclosure[aria-expanded="true"]'],
    ["History", '[role="tab"][data-tour-target="history"]'],
    ["Browser", 'button[aria-label="Browser"]'],
    ["Settings", '.fm-sidebar-foot button[data-tour-target="settings"]'],
  ] as const) {
    assert.equal(title(), expected);
    assert.equal(cardFocused(), true, expected);
    assert.ok(document.querySelector(target), target);
    assert.notEqual(document.querySelector<HTMLElement>(".fm-tour")!.dataset.side, "center", expected);
    if (expected === "AI Agent App") {
      assert.equal(document.querySelector(".fm-tour-ready")?.textContent, "Ready: Claude Code, Codex");
      const others = document.querySelector<HTMLDetailsElement>(".fm-tour-other-apps")!;
      assert.equal(others.open, false);
      await dom.act(() => others.querySelector("summary")!.click());
      assert.equal(others.querySelectorAll(".fm-tour-app-row").length, 2);
      await dom.act(() => others.querySelector("summary")!.click());
      const picker = document.querySelector<HTMLButtonElement>("#fm-tour-model")!;
      await dom.act(() => picker.click());
      const catalog = document.getElementById("fm-tour-model-options")!;
      assert.deepEqual([...catalog.querySelectorAll('[role="group"]')].map(group => group.getAttribute("aria-label")), ["Claude Code", "Codex"]);
      await dom.press("Escape");
      assert.equal(title(), expected, "Escape closes the catalog first");
      assert.equal(document.activeElement, picker);
      await dom.act(() => picker.click());
      const search = document.querySelector<HTMLInputElement>('.fm-tour input[type="search"]')!;
      await dom.act(() => {
        Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(search, "mini");
        search.dispatchEvent(new window.Event("input", { bubbles: true }));
      });
      assert.equal(document.querySelectorAll('.fm-tour [role="option"]').length, 1);
      await dom.press("Enter");
      assert.match(document.querySelector(target)!.textContent!, /GPT-5.5 Mini/);
    }
    if (expected === "History") {
      await dom.act(() => document.querySelector<HTMLButtonElement>(target)!.click());
      assert.equal(document.querySelector(target)!.getAttribute("aria-selected"), "true");
    }
    await click(expected === "Settings" ? "Done" : "Next");
  }
  assert.equal(title(), undefined);
  await dom.act(() => button("Settings")!.click());
  await dom.act(() => document.querySelector<HTMLButtonElement>("#settings-tab-about")!.click());
  await click("Take the Tour");
  assert.equal(title(), "AmpleFile");
  await dom.press("Escape");
  assert.equal(title(), undefined);
  assert.deepEqual(requests, [], "the preview runs without the API");
});

test("an empty profile can connect Documents and continue without a ready app", async t => {
  const { dom, click, title, button } = await mount(t, "&folders=none&ai=none");
  window.localStorage.setItem("amplefile.file-manager.welcome-done.v1", "true");
  assert.equal(firstTourStep(false), "opening");
  window.localStorage.setItem(tourDoneKey, "true");
  assert.equal(firstTourStep(false), null);
  assert.equal(firstTourStep(true), "opening", "explicit preview can replay");
  await click("Start Tour");
  assert.ok(button("Choose a Folder…") && button("New Folder…"));
  assert.equal(button("Next")?.disabled, true);
  await click("Documents");
  assert.equal(title(), "AI Agent App");
  assert.equal(document.querySelector(".fm-title-text")?.textContent, "Documents");
  assert.ok(document.querySelector(".fm-comp .composer-set-up-ai"));
  assert.ok(button("Copy") && button("Check Again"));
  const rows = document.querySelectorAll(".fm-tour-app-row");
  assert.equal(rows.length, 4);
  assert.equal(document.querySelector(".fm-tour-model"), null);
  for (const row of rows) assert.equal(row.querySelector("details")?.open, false);
  const pi = rows[3]!;
  await dom.act(() => pi.querySelector("summary")!.click());
  assert.match(pi.querySelector("details[open] code")!.textContent!, /pi-coding-agent/);
  let copied = "";
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (value: string) => { copied = value; } } });
  await dom.act(() => button("Copy", pi)!.click());
  assert.equal(copied, pi.querySelector("code")!.textContent);
  await click("Set Up Later");
  assert.equal(title(), "Message the Worker");
  assert.equal(button("What’s in here?")?.disabled, true);
  assert.equal(button("Organize this folder")?.disabled, true);
  await click("Next");
  assert.equal(title(), "Chats");
  assert.match(dom.container.querySelector("#fm-tour-body")!.textContent!, /will appear here/);
  assert.ok(document.querySelector(".fm-chats"));
});

test("New Folder creates the preview folder under the tour and selects it", async t => {
  const { dom, click, title, button, requests } = await mount(t, "&folders=none");
  await click("Start Tour");
  await click("New Folder…");
  const dialog = document.querySelector('[role="dialog"]')!;
  const field = dialog.querySelector("input")!;
  await dom.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")!.set!.call(field, "Clippings");
    field.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
  await dom.act(() => button("Create Folder", dialog)!.click());
  await dom.waitFor(() => title() === "AI Agent App");
  assert.equal(document.querySelector(".fm-title-text")?.textContent, "Clippings");
  assert.deepEqual(requests, []);
});

test("a tour suggestion starts a Chat in the folder shown", async t => {
  const { dom, click, title } = await mount(t);
  await click("Start Tour");
  await click("Next");
  await click("Next");
  await click("What’s in here?");
  assert.equal(title(), undefined);
  await dom.waitFor(() => Boolean(document.querySelector(".fm-panel.is-chat")?.textContent?.includes("What’s in here?")));
});

test("reduced motion reveals the new step immediately", async t => {
  const { dom, click, motion } = await mount(t);
  const css = document.createElement("style");
  css.textContent = await readFile("web-local/src/components/file-manager/file-manager-tour.css", "utf8");
  document.head.append(css);
  await click("Start Tour");
  await dom.act(() => { motion.matches = true; motion.dispatchEvent(new window.Event("change")); });
  assert.equal(document.documentElement.dataset.appearanceMotion, "reduce");
  assert.equal(getComputedStyle(document.querySelector(".fm-tour-ring")!).transition, "none");
  assert.equal(getComputedStyle(document.querySelector(".fm-tour-card")!).transitionProperty, "none");
  assert.equal(getComputedStyle(document.querySelector(".fm-tour-outline")!).animation, "none");
  assert.equal(document.querySelector(".fm-tour [data-exit-ghost]"), null);
});

test("the AI card points at its button near window edges and scrolls to fit a short window", async t => {
  await mount(t);
  const { tourPlacement } = await import("../web-local/src/components/file-manager/TourSpotlight.js");
  const roomy = tourPlacement(new window.DOMRect(980, 694, 100, 24), 388, 520, 1100, 760);
  assert.equal(roomy.side, "left");
  assert.ok(roomy.x >= 12 && roomy.x + 388 < 980 && roomy.y + 520 <= 748);
  for (const [width, height] of [[1024, 700], [1280, 800]]) {
    const modelButton = new window.DOMRect(width - 299, height - 26, 174, 20);
    const placement = tourPlacement(modelButton, 388, 224, width, height);
    assert.equal(placement.side, "top", "the bottom edge leaves too little room to center a side arrow");
    assert.equal(placement.x + placement.arrow, modelButton.left + modelButton.width / 2);
    assert.ok(placement.y + placement.height < modelButton.top);
  }
  const short = tourPlacement(new window.DOMRect(220, 340, 100, 24), 388, 520, 420, 400);
  assert.equal(short.side, "top");
  assert.ok(short.x >= 12 && short.x + 388 <= 408);
  assert.equal(short.y, 12);
  assert.ok(short.y + short.height < 340);
});
